//! ESP-IDF IEEE 802.15.4 radio adapter for `zigbee-rs`.
//!
//! Implements [`RadioDriver`] on top of ESP-IDF's `esp_ieee802154` C driver,
//! exposing `NUM_SLOTS` independent [`VirtualRadio`] instances with distinct
//! EUI-64 addresses over one physical ESP32-C6 radio.

use core::cell::UnsafeCell;
use core::sync::atomic::AtomicBool;
use core::sync::atomic::AtomicU8;
use core::sync::atomic::AtomicUsize;
use core::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use embedded_hal_async::delay::DelayNs;
use esp_idf_svc::sys;
use heapless::Deque;
use zigbee_mac::mlme::MacError;

const FCS_LEN: usize = 2;

// Minimal C FFI declarations matching ESP-IDF v5.3.3 `esp_ieee802154.h`
// (not included in default `esp-idf-sys` bindings.h).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct esp_ieee802154_frame_info_t {
    pub pending: bool,
    pub process: bool,
    pub channel: u8,
    pub rssi: i8,
    pub lqi: u8,
    pub timestamp: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub enum esp_ieee802154_tx_error_t {
    None = 0,
    CcaBusy = 1,
    Abort = 2,
    NoAck = 3,
    InvalidAck = 4,
    Coexist = 5,
    Security = 6,
}

extern "C" {
    fn esp_ieee802154_enable() -> sys::esp_err_t;
    fn esp_ieee802154_sleep() -> sys::esp_err_t;
    fn esp_ieee802154_receive() -> sys::esp_err_t;
    fn esp_ieee802154_set_channel(channel: u8) -> sys::esp_err_t;
    fn esp_ieee802154_set_panid(panid: u16) -> sys::esp_err_t;
    fn esp_ieee802154_set_short_address(short_address: u16) -> sys::esp_err_t;
    fn esp_ieee802154_set_extended_address(ext_addr: *const u8) -> sys::esp_err_t;
    fn esp_ieee802154_set_promiscuous(enable: bool) -> sys::esp_err_t;
    fn esp_ieee802154_set_rx_when_idle(enable: bool) -> sys::esp_err_t;
    fn esp_ieee802154_transmit(frame: *const u8, cca: bool) -> sys::esp_err_t;
    fn esp_ieee802154_receive_handle_done(frame: *const u8) -> sys::esp_err_t;
}
use zigbee_mac::radio::AckRequest;
use zigbee_mac::radio::RadioConfig;
use zigbee_mac::radio::RadioDriver;
use zigbee_mac::radio::RandomSource;
use zigbee_mac::radio::RxMeta;
use zigbee_mac::radio::RxWaiter;
use zigbee_mac::radio::TxOutcome;
use zigbee_types::sync::MultiWaiterEvent;

pub const NUM_SLOTS: usize = 4;
const MAX_PSDU_LEN: usize = 127;
const RX_QUEUE_DEPTH: usize = 8;
const TX_TIMEOUT_MS: u64 = 250;

// ---- ISR-safe globals fed by `esp_ieee802154_*` weak callbacks ----

static TX_DONE: AtomicBool = AtomicBool::new(false);
static TX_FAILED: AtomicBool = AtomicBool::new(false);
static TX_ACKED: AtomicBool = AtomicBool::new(false);
static TX_FRAME_PENDING: AtomicBool = AtomicBool::new(false);
static TX_ERR_CODE: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy)]
struct RawRx {
    rssi: i8,
    len: u8,
    lqi: u8,
    data: [u8; MAX_PSDU_LEN],
}

const ISR_RX_CAP: usize = 8;

struct IsrRxRing {
    buf: UnsafeCell<[RawRx; ISR_RX_CAP]>,
    head: AtomicUsize, // written only by ISR (producer)
    tail: AtomicUsize, // written only by Zigbee worker (consumer)
}

// SAFETY: Single-producer (ISR) / single-consumer (Zigbee worker) ring buffer
// synchronized via Acquire/Release on `head` and `tail`.
unsafe impl Sync for IsrRxRing {}

impl IsrRxRing {
    const fn new() -> Self {
        const EMPTY: RawRx = RawRx {
            rssi: 0,
            len: 0,
            lqi: 0,
            data: [0u8; MAX_PSDU_LEN],
        };
        Self {
            buf: UnsafeCell::new([EMPTY; ISR_RX_CAP]),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// ISR-safe push. Drops the newest frame if the ring is full.
    fn push(&self, pkt: RawRx) {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        let next = (head + 1) % ISR_RX_CAP;
        if next == tail {
            return;
        }
        // SAFETY: `head` slot is exclusively owned by the producer until released.
        unsafe {
            (*self.buf.get())[head] = pkt;
        }
        self.head.store(next, Ordering::Release);
    }

    /// Single-consumer pop.
    fn pop(&self) -> Option<RawRx> {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        if tail == head {
            return None;
        }
        // SAFETY: `tail` slot is exclusively owned by the consumer until released.
        let pkt = unsafe { (*self.buf.get())[tail] };
        self.tail.store((tail + 1) % ISR_RX_CAP, Ordering::Release);
        Some(pkt)
    }
}

static ISR_RX_QUEUE: IsrRxRing = IsrRxRing::new();

/// Called in ISR context by ESP-IDF IEEE 802.15.4 driver when a frame arrives.
#[no_mangle]
pub unsafe extern "C" fn esp_ieee802154_receive_done(
    frame: *mut u8,
    frame_info: *mut esp_ieee802154_frame_info_t,
) {
    if !frame.is_null() && !frame_info.is_null() {
        let phr = *frame as usize;
        if phr >= FCS_LEN && phr <= MAX_PSDU_LEN + FCS_LEN {
            let psdu_len = phr - FCS_LEN;
            let mut pkt = RawRx {
                rssi: (*frame_info).rssi,
                len: psdu_len as u8,
                lqi: (*frame_info).lqi,
                data: [0u8; MAX_PSDU_LEN],
            };
            let src = core::slice::from_raw_parts(frame.add(1), psdu_len);
            pkt.data[..psdu_len].copy_from_slice(src);
            ISR_RX_QUEUE.push(pkt);
        }
    }
    if !frame.is_null() {
        let _ = esp_ieee802154_receive_handle_done(frame);
    }
}

/// Called in ISR context when a frame transmission succeeds.
#[no_mangle]
pub unsafe extern "C" fn esp_ieee802154_transmit_done(
    _frame: *const u8,
    ack: *const u8,
    _ack_frame_info: *mut esp_ieee802154_frame_info_t,
) {
    if !ack.is_null() {
        TX_ACKED.store(true, Ordering::Relaxed);
        // ack[0] is PHR; ack[1] is FCF low byte; bit 4 is frame_pending
        let fcf_lo = *ack.add(1);
        TX_FRAME_PENDING.store((fcf_lo & 0x10) != 0, Ordering::Relaxed);
        let _ = esp_ieee802154_receive_handle_done(ack);
    } else {
        TX_ACKED.store(false, Ordering::Relaxed);
        TX_FRAME_PENDING.store(false, Ordering::Relaxed);
    }
    TX_DONE.store(true, Ordering::Release);
}

/// Called in ISR context when a frame transmission fails.
#[no_mangle]
pub unsafe extern "C" fn esp_ieee802154_transmit_failed(
    _frame: *const u8,
    error: esp_ieee802154_tx_error_t,
) {
    TX_ERR_CODE.store(error as u8, Ordering::Relaxed);
    TX_FAILED.store(true, Ordering::Release);
}

// ---- Platform Delay & Random for ESP-IDF std/FreeRTOS ----

#[derive(Clone, Copy, Default)]
pub struct EspIdfDelay;

impl DelayNs for EspIdfDelay {
    async fn delay_ns(&mut self, ns: u32) {
        // The single worker polls every stack every 2 ms.
        let until = Instant::now() + Duration::from_nanos(u64::from(ns));
        core::future::poll_fn(|_| {
            if Instant::now() >= until {
                core::task::Poll::Ready(())
            } else {
                core::task::Poll::Pending
            }
        }).await;
    }
}

#[derive(Clone, Copy, Default)]
pub struct EspIdfRandom;

impl RandomSource for EspIdfRandom {
    fn random_u32(&self) -> u32 {
        // SAFETY: esp_random is always safe to call on ESP32-C6.
        unsafe { sys::esp_random() }
    }
}

// ---- IEEE EUI-64 derivation ----

fn eui48_to_eui64(mac: [u8; 6]) -> u64 {
    u64::from_be_bytes([mac[0], mac[1], mac[2], 0xFF, 0xFE, mac[3], mac[4], mac[5]])
}

pub fn slot_ieee_address(slot: usize) -> u64 {
    let mut mac = [0u8; 6];
    // SAFETY: reads factory base MAC from eFuse.
    unsafe {
        let _ = sys::esp_efuse_mac_get_default(mac.as_mut_ptr());
    }
    let mut eui = eui48_to_eui64(mac).to_be_bytes();
    if slot > 0 {
        eui[0] |= 0x02; // locally administered bit
        eui[7] ^= slot as u8;
    }
    u64::from_be_bytes(eui)
}

// ---- MAC destination parser for RX demuxing ----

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
        return MacDest::None;
    }
    let dst_mode = (fcf >> 10) & 0x03;
    let offset = 3;
    match dst_mode {
        2 if psdu.len() >= offset + 4 => {
            let pan_id = u16::from_le_bytes([psdu[offset], psdu[offset + 1]]);
            let addr = u16::from_le_bytes([psdu[offset + 2], psdu[offset + 3]]);
            MacDest::Short { pan_id, addr }
        }
        3 if psdu.len() >= offset + 10 => {
            let pan_id = u16::from_le_bytes([psdu[offset], psdu[offset + 1]]);
            let mut ext = [0u8; 8];
            ext.copy_from_slice(&psdu[offset + 2..offset + 10]);
            MacDest::Extended {
                pan_id,
                addr: u64::from_le_bytes(ext),
            }
        }
        _ => MacDest::None,
    }
}

struct SlotState {
    ieee_address: u64,
    config: RadioConfig,
    rx_queue: Deque<RawRx, RX_QUEUE_DEPTH>,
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

/// Manages the single ESP-IDF `esp_ieee802154` peripheral across `NUM_SLOTS`
/// virtual [`RadioDriver`] instances.
pub struct EspIdfRadioManager {
    slots: [Mutex<SlotState>; NUM_SLOTS],
    rx_events: [MultiWaiterEvent<2>; NUM_SLOTS],
    tx_busy: AtomicBool,
    active_channel: AtomicU8,
}

impl EspIdfRadioManager {
    pub fn init() -> Self {
        // SAFETY: called once to initialize ESP-IDF IEEE 802.15.4 hardware.
        unsafe {
            let _ = esp_ieee802154_enable();
            let _ = esp_ieee802154_set_rx_when_idle(false);
        }
        Self {
            slots: [
                Mutex::new(SlotState::new(0)),
                Mutex::new(SlotState::new(1)),
                Mutex::new(SlotState::new(2)),
                Mutex::new(SlotState::new(3)),
            ],
            rx_events: [
                MultiWaiterEvent::new(),
                MultiWaiterEvent::new(),
                MultiWaiterEvent::new(),
                MultiWaiterEvent::new(),
            ],
            tx_busy: AtomicBool::new(false),
            active_channel: AtomicU8::new(11),
        }
    }

    pub fn virtual_radio(&'static self, slot: usize) -> VirtualRadio {
        assert!(slot < NUM_SLOTS);
        VirtualRadio { mux: self, slot }
    }

    pub fn ieee_address(&self, slot: usize) -> u64 {
        self.slots[slot].lock().unwrap().ieee_address
    }

    fn apply_hw(&self, slot: usize) {
        let (ieee, cfg) = {
            let st = self.slots[slot].lock().unwrap();
            (st.ieee_address, st.config)
        };
        self.active_channel.store(cfg.channel, Ordering::Relaxed);
        let ext_bytes = ieee.to_le_bytes();
        // SAFETY: configures ESP-IDF 802.15.4 hardware registers for this slot.
        unsafe {
            let _ = esp_ieee802154_sleep();
            let _ = esp_ieee802154_set_channel(cfg.channel);
            let _ = esp_ieee802154_set_panid(cfg.pan_id.unwrap_or(0xFFFF));
            let _ = esp_ieee802154_set_short_address(cfg.short_address.unwrap_or(0xFFFF));
            let _ = esp_ieee802154_set_extended_address(ext_bytes.as_ptr());
            let _ = esp_ieee802154_set_promiscuous(cfg.promiscuous);
            let _ = esp_ieee802154_set_rx_when_idle(cfg.rx_on_when_idle);
            if cfg.rx_on_when_idle {
                let _ = esp_ieee802154_receive();
            }
        }
    }

    fn drain_hw_rx(&self) {
        let ch = self.active_channel.load(Ordering::Relaxed);
        while let Some(pkt) = ISR_RX_QUEUE.pop() {
            let dest = parse_mac_dest(&pkt.data[..usize::from(pkt.len)]);
            let mut routed = false;
            for (idx, s) in self.slots.iter().enumerate() {
                let matched = {
                    let mut st = s.lock().unwrap();
                    if st.matches(dest, ch) {
                        if st.rx_queue.is_full() {
                            let _ = st.rx_queue.pop_front();
                        }
                        let _ = st.rx_queue.push_back(pkt);
                        true
                    } else {
                        false
                    }
                };
                if matched {
                    self.rx_events[idx].signal();
                    routed = true;
                }
            }
            if !routed {
                for (idx, s) in self.slots.iter().enumerate() {
                    let promisc = {
                        let mut st = s.lock().unwrap();
                        if st.config.promiscuous {
                            if st.rx_queue.is_full() {
                                let _ = st.rx_queue.pop_front();
                            }
                            let _ = st.rx_queue.push_back(pkt);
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

    async fn transmit_for_slot(
        &self,
        slot: usize,
        psdu: &[u8],
        ack: AckRequest,
    ) -> Result<TxOutcome, MacError> {
        while self
            .tx_busy
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            EspIdfDelay.delay_ms(1).await;
        }
        self.apply_hw(slot);

        let end = psdu.len() + FCS_LEN;
        if end > MAX_PSDU_LEN + 2 {
            self.tx_busy.store(false, Ordering::Release);
            return Err(MacError::FrameTooLong);
        }
        let mut frame = [0u8; MAX_PSDU_LEN + 3];
        frame[0] = end as u8;
        frame[1..1 + psdu.len()].copy_from_slice(psdu);

        TX_DONE.store(false, Ordering::Release);
        TX_FAILED.store(false, Ordering::Release);
        TX_ACKED.store(false, Ordering::Relaxed);
        TX_FRAME_PENDING.store(false, Ordering::Relaxed);

        // SAFETY: `frame` stays valid until TX_DONE / TX_FAILED / timeout.
        let rc = unsafe { esp_ieee802154_transmit(frame.as_ptr(), true) };
        if rc != sys::ESP_OK {
            self.tx_busy.store(false, Ordering::Release);
            return Err(MacError::TxFailed);
        }

        let start = Instant::now();
        let outcome = loop {
            if TX_DONE.load(Ordering::Acquire) {
                break Ok(TxOutcome {
                    acked: ack == AckRequest::None || TX_ACKED.load(Ordering::Relaxed),
                    frame_pending: TX_FRAME_PENDING.load(Ordering::Relaxed),
                });
            }
            if TX_FAILED.load(Ordering::Acquire) {
                break if ack == AckRequest::Expected {
                    Ok(TxOutcome {
                        acked: false,
                        frame_pending: false,
                    })
                } else {
                    Err(MacError::TxFailed)
                };
            }
            if start.elapsed() >= Duration::from_millis(TX_TIMEOUT_MS) {
                break Err(MacError::TxTimeout);
            }
            EspIdfDelay.delay_ms(1).await;
        };

        self.drain_hw_rx();
        if let Ok(TxOutcome {
            frame_pending: true,
            ..
        }) = outcome
        {
            for _ in 0..25 {
                self.drain_hw_rx();
                if !self.slots[slot].lock().unwrap().rx_queue.is_empty() {
                    break;
                }
                EspIdfDelay.delay_ms(1).await;
            }
        }
        self.tx_busy.store(false, Ordering::Release);
        outcome
    }

    fn try_receive_for_slot(&self, slot: usize, buf: &mut [u8]) -> Option<RxMeta> {
        self.drain_hw_rx();
        let (pkt, empty) = {
            let mut st = self.slots[slot].lock().unwrap();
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
        // Match esp-radio's RSSI scale used by the standalone zigbee-rs driver.
        let lqi = ((i16::from(pkt.rssi) + 80).clamp(0, 50) * 255 / 50) as u8;
        if len > 0 && pkt.data[0] & 7 == 0 {
            println!("[ZB S{slot}] beacon rssi={} raw_lqi={} lqi={lqi}", pkt.rssi, pkt.lqi);
        }
        Some(RxMeta { len, lqi })
    }
}

pub struct VirtualRxWaiter {
    mux: &'static EspIdfRadioManager,
    slot: usize,
}

impl RxWaiter for VirtualRxWaiter {
    async fn wait(&self) {
        self.mux.drain_hw_rx();
        if !self.mux.slots[self.slot].lock().unwrap().rx_queue.is_empty() {
            return;
        }
        EspIdfDelay.delay_ms(5).await;
        self.mux.drain_hw_rx();
    }
}

pub struct VirtualRadio {
    mux: &'static EspIdfRadioManager,
    slot: usize,
}

impl RadioDriver for VirtualRadio {
    type Error = MacError;
    type Delay = EspIdfDelay;
    type RxWaiter = VirtualRxWaiter;
    type Random = EspIdfRandom;

    fn delay(&self) -> Self::Delay {
        EspIdfDelay
    }

    fn rx_waiter(&self) -> Self::RxWaiter {
        VirtualRxWaiter {
            mux: self.mux,
            slot: self.slot,
        }
    }

    fn random(&self) -> Self::Random {
        EspIdfRandom
    }

    fn ieee_address(&self) -> u64 {
        self.mux.ieee_address(self.slot)
    }

    fn configure(&mut self, config: &RadioConfig) {
        self.mux.slots[self.slot].lock().unwrap().config = *config;
        if !self.mux.tx_busy.load(Ordering::Acquire) {
            self.mux.apply_hw(self.slot);
        }
    }

    async fn transmit(&mut self, psdu: &[u8], ack: AckRequest) -> Result<TxOutcome, Self::Error> {
        self.mux.transmit_for_slot(self.slot, psdu, ack).await
    }

    fn try_receive(&mut self, buf: &mut [u8]) -> Result<Option<RxMeta>, Self::Error> {
        Ok(self.mux.try_receive_for_slot(self.slot, buf))
    }
}
