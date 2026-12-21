//! Shared physical IEEE 802.15.4 radio manager exposing independent
//! [`VirtualRadio`] instances (each implementing [`RadioDriver`]) for multiple
//! `zigbee-rs` stacks on one ESP32-C6.

use core::cell::Cell;
use core::cell::RefCell;

use embassy_time::Delay;
use embassy_time::Timer;
use esp_hal::efuse;
use esp_hal::rng::Rng;
use esp_println::println;
use heapless::Deque;
use zigbee_mac::esp::Ieee802154Driver;
use zigbee_mac::mlme::MacError;
use zigbee_mac::radio::AckRequest;
use zigbee_mac::radio::RadioConfig;
use zigbee_mac::radio::RadioDriver;
use zigbee_mac::radio::RxMeta;
use zigbee_mac::radio::RxWaiter;
use zigbee_mac::radio::TxOutcome;
use zigbee_types::sync::MultiWaiterEvent;

pub const NUM_SLOTS: usize = 3;
const MAX_PSDU_LEN: usize = 127;
const RX_QUEUE_DEPTH: usize = 8;

/// Inserts 0xFF, 0xFE after the OUI per IEEE EUI-64 conversion.
fn eui48_to_eui64(mac: [u8; 6]) -> u64 {
    u64::from_be_bytes([mac[0], mac[1], mac[2], 0xFF, 0xFE, mac[3], mac[4], mac[5]])
}

/// Derives a unique, stable EUI-64 for each virtual radio slot from the chip's
/// factory eFuse MAC address.
/// - Slot 0: standard factory EUI-64.
/// - Slot `n > 0`: sets the IEEE locally-administered bit (byte 0 bit 1) and
///   XORs the low byte with `n`.
pub fn slot_ieee_address(slot: usize) -> u64 {
    let mac_bytes: [u8; 6] = efuse::base_mac_address()
        .as_bytes()
        .try_into()
        .expect("6-byte MAC");
    let mut eui = eui48_to_eui64(mac_bytes).to_be_bytes();
    if slot > 0 {
        eui[0] |= 0x02; // locally administered bit
        eui[7] ^= slot as u8;
    }
    u64::from_be_bytes(eui)
}

#[derive(Clone)]
struct RxPacket {
    len: u8,
    lqi: u8,
    data: [u8; MAX_PSDU_LEN],
}

/// Minimal parsed destination addressing from an IEEE 802.15.4 MAC header.
#[derive(Debug, Clone, Copy)]
enum MacDest {
    None,
    Short { pan_id: u16, addr: u16 },
    Extended { pan_id: u16, addr: u64 },
}

fn parse_mac_dest(psdu: &[u8]) -> MacDest {
    if psdu.len() < 3 {
        return MacDest::None;
    }
    let fcf = u16::from_le_bytes([psdu[0], psdu[1]]);
    let frame_type = fcf & 0x07;
    if frame_type == 0 || frame_type == 2 {
        // Beacon or ACK: broadcast to listeners on this channel
        return MacDest::None;
    }
    let pan_id_compression = (fcf & (1 << 6)) != 0;
    let dst_mode = (fcf >> 10) & 0x03;
    let _src_mode = (fcf >> 14) & 0x03;
    let _ = pan_id_compression;

    let mut offset = 3; // FCF (2) + Seq (1)
    match dst_mode {
        0 => MacDest::None,
        2 => {
            if psdu.len() < offset + 4 {
                return MacDest::None;
            }
            let pan_id = u16::from_le_bytes([psdu[offset], psdu[offset + 1]]);
            offset += 2;
            let addr = u16::from_le_bytes([psdu[offset], psdu[offset + 1]]);
            MacDest::Short { pan_id, addr }
        }
        3 => {
            if psdu.len() < offset + 10 {
                return MacDest::None;
            }
            let pan_id = u16::from_le_bytes([psdu[offset], psdu[offset + 1]]);
            offset += 2;
            let mut ext = [0u8; 8];
            ext.copy_from_slice(&psdu[offset..offset + 8]);
            let addr = u64::from_le_bytes(ext);
            MacDest::Extended { pan_id, addr }
        }
        _ => MacDest::None,
    }
}

struct SlotState {
    ieee_address: u64,
    config: RadioConfig,
    rx_queue: Deque<RxPacket, RX_QUEUE_DEPTH>,
}

impl SlotState {
    fn new(slot: usize) -> Self {
        Self {
            ieee_address: slot_ieee_address(slot),
            config: RadioConfig::default(),
            rx_queue: Deque::new(),
        }
    }

    fn matches(&self, dest: MacDest, active_channel: u8) -> bool {
        if self.config.channel != active_channel {
            return false;
        }
        match dest {
            MacDest::None => true,
            MacDest::Short { pan_id, addr } => {
                if addr == 0xFFFF {
                    return self.config.pan_id.is_none()
                        || self.config.pan_id == Some(pan_id)
                        || pan_id == 0xFFFF;
                }
                self.config.pan_id == Some(pan_id) && self.config.short_address == Some(addr)
            }
            MacDest::Extended { pan_id, addr } => {
                (self.config.pan_id.is_none()
                    || self.config.pan_id == Some(pan_id)
                    || pan_id == 0xFFFF)
                    && self.ieee_address == addr
            }
        }
    }
}

/// Coordinates access to the single physical `Ieee802154Driver` across
/// `NUM_SLOTS` virtual radio instances.
pub struct RadioManager {
    driver: RefCell<Ieee802154Driver<'static>>,
    slots: [RefCell<SlotState>; NUM_SLOTS],
    rx_events: [MultiWaiterEvent<2>; NUM_SLOTS],
    tx_busy: Cell<bool>,
    tx_free: MultiWaiterEvent<NUM_SLOTS>,
    active_channel: Cell<u8>,
}

impl RadioManager {
    pub fn new(driver: Ieee802154Driver<'static>) -> Self {
        Self {
            driver: RefCell::new(driver),
            slots: [
                RefCell::new(SlotState::new(0)),
                RefCell::new(SlotState::new(1)),
                RefCell::new(SlotState::new(2)),
            ],
            rx_events: [
                MultiWaiterEvent::new(),
                MultiWaiterEvent::new(),
                MultiWaiterEvent::new(),
            ],
            tx_busy: Cell::new(false),
            tx_free: MultiWaiterEvent::new(),
            active_channel: Cell::new(11),
        }
    }

    pub fn virtual_radio(&'static self, slot: usize) -> VirtualRadio {
        assert!(slot < NUM_SLOTS);
        VirtualRadio { mux: self, slot }
    }

    pub fn ieee_address(&self, slot: usize) -> u64 {
        self.slots[slot].borrow().ieee_address
    }

    fn configure_slot(&self, slot: usize, config: &RadioConfig) {
        self.slots[slot].borrow_mut().config = *config;
        if !self.tx_busy.get() {
            self.apply_hw(slot);
        }
    }

    fn apply_hw(&self, slot: usize) {
        let state = self.slots[slot].borrow();
        let ieee = state.ieee_address;
        let cfg = state.config;
        drop(state);

        self.active_channel.set(cfg.channel);
        let mut drv = self.driver.borrow_mut();
        drv.set_ieee_address(ieee);
        drv.configure(&cfg);
    }

    fn drain_hw_rx(&self, force: bool) {
        if !force && self.tx_busy.get() {
            return;
        }
        let ch = self.active_channel.get();
        let mut tmp = [0u8; MAX_PSDU_LEN];
        loop {
            let meta = {
                let Ok(mut drv) = self.driver.try_borrow_mut() else {
                    break;
                };
                drv.try_receive(&mut tmp)
            };
            let Ok(Some(meta)) = meta else {
                break;
            };
            let dest = parse_mac_dest(&tmp[..meta.len]);
            let mut pkt = RxPacket {
                len: meta.len as u8,
                lqi: meta.lqi,
                data: [0u8; MAX_PSDU_LEN],
            };
            pkt.data[..meta.len].copy_from_slice(&tmp[..meta.len]);

            let mut routed = false;
            for (idx, s) in self.slots.iter().enumerate() {
                let matches = {
                    let mut st = s.borrow_mut();
                    if st.matches(dest, ch) {
                        if st.rx_queue.is_full() {
                            let _ = st.rx_queue.pop_front();
                        }
                        let _ = st.rx_queue.push_back(pkt.clone());
                        true
                    } else {
                        false
                    }
                };
                if matches {
                    self.rx_events[idx].signal();
                    routed = true;
                }
            }
            if !routed {
                for (idx, s) in self.slots.iter().enumerate() {
                    let promisc = {
                        let mut st = s.borrow_mut();
                        if st.config.promiscuous {
                            if st.rx_queue.is_full() {
                                let _ = st.rx_queue.pop_front();
                            }
                            let _ = st.rx_queue.push_back(pkt.clone());
                            true
                        } else {
                            false
                        }
                    };
                    if promisc {
                        self.rx_events[idx].signal();
                    }
                }
            }
        }
    }

    async fn acquire_tx(&self) {
        while self.tx_busy.get() {
            self.tx_free.reset();
            self.tx_free.wait().await;
        }
        self.tx_busy.set(true);
    }

    fn release_tx(&self) {
        self.tx_busy.set(false);
        self.tx_free.signal();
    }

    async fn transmit_for_slot(
        &self,
        slot: usize,
        psdu: &[u8],
        ack: AckRequest,
    ) -> Result<TxOutcome, MacError> {
        self.acquire_tx().await;
        self.apply_hw(slot);

        let result = {
            let mut drv = self.driver.borrow_mut();
            drv.transmit(psdu, ack).await
        };

        // Drain any immediately queued frames before checking frame_pending.
        self.drain_hw_rx(true);

        // If the parent signaled frame_pending (indirect data waiting for our
        // poll or association request), hold the radio on this slot's address
        // briefly so the other slot cannot steal the channel mid-frame.
        if let Ok(outcome) = &result {
            if outcome.frame_pending {
                for _ in 0..25 {
                    self.drain_hw_rx(true);
                    if !self.slots[slot].borrow().rx_queue.is_empty() {
                        break;
                    }
                    Timer::after_millis(1).await;
                }
            }
        }

        // One final drain before releasing.
        self.drain_hw_rx(true);
        self.release_tx();

        result
    }

    fn try_receive_for_slot(&self, slot: usize, buf: &mut [u8]) -> Option<RxMeta> {
        self.drain_hw_rx(false);
        let (pkt, empty) = {
            let mut st = self.slots[slot].borrow_mut();
            let pkt = st.rx_queue.pop_front();
            let empty = st.rx_queue.is_empty();
            (pkt, empty)
        };
        if empty {
            self.rx_events[slot].reset();
        }
        let pkt = pkt?;
        let len = usize::from(pkt.len).min(buf.len());
        buf[..len].copy_from_slice(&pkt.data[..len]);
        Some(RxMeta { len, lqi: pkt.lqi })
    }

    pub fn print_addresses(&self) {
        for i in 0..NUM_SLOTS {
            println!(
                "[RADIO-MUX] slot={} ieee={:#018x}",
                i,
                self.ieee_address(i)
            );
        }
    }
}

/// Waiter that resolves when a frame arrives in this slot's queue.
pub struct VirtualRxWaiter {
    mux: &'static RadioManager,
    slot: usize,
}

impl RxWaiter for VirtualRxWaiter {
    async fn wait(&self) {
        // Yield briefly and check hardware RX before sleeping on the event, so
        // frames that arrive while another slot released RX are picked up.
        loop {
            self.mux.drain_hw_rx(false);
            if !self.mux.slots[self.slot].borrow().rx_queue.is_empty() {
                return;
            }
            self.mux.rx_events[self.slot].reset();
            zigbee_types::select! {
                () = self.mux.rx_events[self.slot].wait() => (),
                () = Timer::after_millis(5) => (),
            }
        }
    }
}

/// Per-stack virtual [`RadioDriver`] backed by the shared [`RadioManager`].
pub struct VirtualRadio {
    mux: &'static RadioManager,
    slot: usize,
}

impl RadioDriver for VirtualRadio {
    type Error = MacError;
    type Delay = Delay;
    type RxWaiter = VirtualRxWaiter;
    type Random = Rng;

    fn delay(&self) -> Self::Delay {
        Delay
    }

    fn rx_waiter(&self) -> Self::RxWaiter {
        VirtualRxWaiter {
            mux: self.mux,
            slot: self.slot,
        }
    }

    fn random(&self) -> Self::Random {
        Rng::new()
    }

    fn ieee_address(&self) -> u64 {
        self.mux.ieee_address(self.slot)
    }

    fn configure(&mut self, config: &RadioConfig) {
        self.mux.configure_slot(self.slot, config);
    }

    async fn transmit(&mut self, psdu: &[u8], ack: AckRequest) -> Result<TxOutcome, Self::Error> {
        self.mux.transmit_for_slot(self.slot, psdu, ack).await
    }

    fn try_receive(&mut self, buf: &mut [u8]) -> Result<Option<RxMeta>, Self::Error> {
        Ok(self.mux.try_receive_for_slot(self.slot, buf))
    }
}
