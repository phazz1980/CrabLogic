//! Multi-instance `zigbee-rs` integration for CrabLogic on ESP32-C6 (opt-in `zigbee-rs` feature).
//!
//! Runs up to 3 independent Zigbee stacks (one per device category, 2 endpoints
//! each) over one shared ESP-IDF `esp_ieee802154` radio via [`EspIdfRadioManager`]
//! and disjoint 16 KiB slices of the 48 KiB (`0xC000`) `zb_storage` partition:
//! - Slot 0 (`0x0000..0x4000`): 2× Lights (`0x0100`, `power_source = 0x01`)
//! - Slot 1 (`0x4000..0x8000`): 2× Smart Plugs (`0x0051`, `power_source = 0x01`)
//! - Slot 2 (`0x8000..0xC000`): 2× Temperature Sensors (`0x0302`, `power_source = 0x03`)

use core::future::Future;
use core::pin::pin;
use core::sync::atomic::AtomicBool;
use core::sync::atomic::AtomicI16;
use core::sync::atomic::AtomicI32;
use core::sync::atomic::Ordering;
use core::task::Context;
use core::task::RawWaker;
use core::task::RawWakerVTable;
use core::task::Waker;
use std::sync::OnceLock;
use std::time::Duration;
use std::time::Instant;

use zigbee::CurrentPowerMode;
use zigbee::CurrentPowerSourceLevel;
use zigbee::DeviceConfig;
use zigbee::LogicalType;
use zigbee::NetworkConfig;
use zigbee::PowerSource;
use zigbee::TimingConfig;
use zigbee::apl::descriptors::DeviceDescriptors;
use zigbee::apl::descriptors::node_descriptor::FrequencyBands;
use zigbee::apl::descriptors::node_descriptor::NodeDescriptor;
use zigbee::apl::descriptors::node_power_descriptor::NodePowerDescriptor;
use zigbee::apl::descriptors::node_power_descriptor::PowerSources;
use zigbee::apl::descriptors::simple_descriptor::ClusterList;
use zigbee::apl::descriptors::simple_descriptor::SimpleDescriptor;
use zigbee::aps::apsde::ApsdeSapConfirmStatus;
use zigbee::config::StackConfig;
use zigbee::nwk::nib;
use zigbee::nwk::nib::CapabilityInformation;
use zigbee::zdo::ClusterReply;
use zigbee::zdo::ClusterRequest;
use zigbee::zdo::ClusterRequestHandler;
use zigbee::zdo::config::DiscoveryType;
use zigbee_cluster_library::clusters::general::basic;
use zigbee_cluster_library::clusters::general::basic::BasicServer;
use zigbee_cluster_library::clusters::general::identify;
use zigbee_cluster_library::clusters::general::identify::IdentifyServer;
use zigbee_cluster_library::clusters::general::on_off;
use zigbee_cluster_library::clusters::general::on_off::OnOffServer;
use zigbee_cluster_library::clusters::measurement::temperature;
use zigbee_cluster_library::clusters::measurement::temperature::TemperatureMeasurementServer;
use zigbee_cluster_library::profile;
use zigbee_cluster_library::reporting::AttributeReportBuilder;
use zigbee_cluster_library::reporting::ReportingTable;
use zigbee_cluster_library::sender::ZclReportTarget;
use zigbee_cluster_library::sender::ZclSender;
use zigbee_cluster_library::server::UnsupportedClusterResponder;
use zigbee_cluster_library::types::integers::Int16;
use zigbee_mac::mlme::Mlme;
use zigbee_types::IeeeAddress;
use zigbee_types::ShortAddress;

pub mod esp_idf_flash;
pub mod esp_idf_radio;

pub use esp_idf_flash::EspIdfPartitionFlash;
pub use esp_idf_radio::EspIdfDelay;
pub use esp_idf_radio::EspIdfRadioManager;
pub use esp_idf_radio::NUM_SLOTS;

/// Disjoint 16 KiB flash ranges inside the 48 KiB (`0xC000`) `zb_storage` partition.
pub const SLOT_FLASH_RANGES: [core::ops::Range<u32>; NUM_SLOTS] = [
    0x0000..0x4000,
    0x4000..0x8000,
    0x8000..0xC000,
];

const CAPABILITY: u8 = 0x80;
const POLL_INTERVAL_MS: u32 = 500;
const SCAN_DURATION: u8 = 5;
const COORDINATOR_ENDPOINT: u8 = 1;
const MIN_TEMPERATURE: i16 = -4000;
const MAX_TEMPERATURE: i16 = 12_500;
const DEFAULT_REPORT_INTERVAL_SECS: u64 = 30;

static STARTED: AtomicBool = AtomicBool::new(false);
static PAIRING_OPEN: AtomicBool = AtomicBool::new(false);
static RESET_REQUESTED: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: AtomicI32 = AtomicI32::new(0);
static JOINED_MASK: AtomicI32 = AtomicI32::new(0);

static LIGHT_STATE: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
static PLUG_STATE: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
static TEMP_CDEG: [AtomicI16; 2] = [AtomicI16::new(2250), AtomicI16::new(2400)];

static FORCE_LIGHT: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
static FORCE_PLUG: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
static FORCE_TEMP: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

static RADIO_MUX: OnceLock<EspIdfRadioManager> = OnceLock::new();

static ONOFF_CLUSTERS: [u16; 3] = [basic::CLUSTER_ID, identify::CLUSTER_ID, on_off::CLUSTER_ID];
static TEMP_CLUSTERS: [u16; 3] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    temperature::CLUSTER_ID,
];
static EMPTY_CLUSTERS: [u16; 0] = [];

static LIGHT_EPS: [SimpleDescriptor; 2] = [
    SimpleDescriptor {
        endpoint: 1,
        profile_id: profile::HOME_AUTOMATION,
        device_id: 0x0100,
        device_version: 1,
        input_clusters: ClusterList::new(&ONOFF_CLUSTERS),
        output_clusters: ClusterList::new(&EMPTY_CLUSTERS),
    },
    SimpleDescriptor {
        endpoint: 2,
        profile_id: profile::HOME_AUTOMATION,
        device_id: 0x0100,
        device_version: 1,
        input_clusters: ClusterList::new(&ONOFF_CLUSTERS),
        output_clusters: ClusterList::new(&EMPTY_CLUSTERS),
    },
];
static PLUG_EPS: [SimpleDescriptor; 2] = [
    SimpleDescriptor {
        endpoint: 1,
        profile_id: profile::HOME_AUTOMATION,
        device_id: 0x0051,
        device_version: 1,
        input_clusters: ClusterList::new(&ONOFF_CLUSTERS),
        output_clusters: ClusterList::new(&EMPTY_CLUSTERS),
    },
    SimpleDescriptor {
        endpoint: 2,
        profile_id: profile::HOME_AUTOMATION,
        device_id: 0x0051,
        device_version: 1,
        input_clusters: ClusterList::new(&ONOFF_CLUSTERS),
        output_clusters: ClusterList::new(&EMPTY_CLUSTERS),
    },
];
static TEMP_EPS: [SimpleDescriptor; 2] = [
    SimpleDescriptor {
        endpoint: 1,
        profile_id: profile::HOME_AUTOMATION,
        device_id: 0x0302,
        device_version: 1,
        input_clusters: ClusterList::new(&TEMP_CLUSTERS),
        output_clusters: ClusterList::new(&EMPTY_CLUSTERS),
    },
    SimpleDescriptor {
        endpoint: 2,
        profile_id: profile::HOME_AUTOMATION,
        device_id: 0x0302,
        device_version: 1,
        input_clusters: ClusterList::new(&TEMP_CLUSTERS),
        output_clusters: ClusterList::new(&EMPTY_CLUSTERS),
    },
];

static LIGHT_BASIC: BasicServer = BasicServer {
    zcl_version: 8,
    application_version: 1,
    stack_version: 0,
    hw_version: 1,
    manufacturer_name: "CrabLogic",
    model_identifier: "Zigbee-Lights",
    power_source: 0x01,
};
static PLUG_BASIC: BasicServer = BasicServer {
    zcl_version: 8,
    application_version: 1,
    stack_version: 0,
    hw_version: 1,
    manufacturer_name: "CrabLogic",
    model_identifier: "Zigbee-Plugs",
    power_source: 0x01,
};
static TEMP_BASIC: BasicServer = BasicServer {
    zcl_version: 8,
    application_version: 1,
    stack_version: 0,
    hw_version: 1,
    manufacturer_name: "CrabLogic",
    model_identifier: "Zigbee-Temps",
    power_source: 0x03,
};

static LIGHT_ID1: IdentifyServer = IdentifyServer::new();
static LIGHT_ID2: IdentifyServer = IdentifyServer::new();
static PLUG_ID1: IdentifyServer = IdentifyServer::new();
static PLUG_ID2: IdentifyServer = IdentifyServer::new();
static TEMP_ID1: IdentifyServer = IdentifyServer::new();
static TEMP_ID2: IdentifyServer = IdentifyServer::new();

static LIGHT_REP1: ReportingTable<4> = ReportingTable::new();
static LIGHT_REP2: ReportingTable<4> = ReportingTable::new();
static PLUG_REP1: ReportingTable<4> = ReportingTable::new();
static PLUG_REP2: ReportingTable<4> = ReportingTable::new();
static TEMP_REP1: ReportingTable<4> = ReportingTable::new();
static TEMP_REP2: ReportingTable<4> = ReportingTable::new();

static LIGHT_SRV: [OnOffServer<'static>; 2] = [
    OnOffServer::new().with_reporting(&LIGHT_REP1),
    OnOffServer::new().with_reporting(&LIGHT_REP2),
];
static PLUG_SRV: [OnOffServer<'static>; 2] = [
    OnOffServer::new().with_reporting(&PLUG_REP1),
    OnOffServer::new().with_reporting(&PLUG_REP2),
];
static TEMP_SRV: [TemperatureMeasurementServer<'static>; 2] = [
    TemperatureMeasurementServer::new(MIN_TEMPERATURE, MAX_TEMPERATURE).with_reporting(&TEMP_REP1),
    TemperatureMeasurementServer::new(MIN_TEMPERATURE, MAX_TEMPERATURE).with_reporting(&TEMP_REP2),
];

struct LightHandler;
impl ClusterRequestHandler for LightHandler {
    fn handle(&self, request: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
        let (idx, id) = match request.dst_endpoint {
            1 => (0, &LIGHT_ID1),
            2 => (1, &LIGHT_ID2),
            _ => return None,
        };
        let before = LIGHT_SRV[idx].on_off();
        let reply = (
            LIGHT_BASIC,
            id,
            &LIGHT_SRV[idx],
            UnsupportedClusterResponder::new(&ONOFF_CLUSTERS),
        )
            .handle(request, out);
        let after = LIGHT_SRV[idx].on_off();
        if before != after {
            LIGHT_STATE[idx].store(after, Ordering::Relaxed);
            FORCE_LIGHT[idx].store(true, Ordering::Relaxed);
        }
        reply
    }
}

struct PlugHandler;
impl ClusterRequestHandler for PlugHandler {
    fn handle(&self, request: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
        let (idx, id) = match request.dst_endpoint {
            1 => (0, &PLUG_ID1),
            2 => (1, &PLUG_ID2),
            _ => return None,
        };
        let before = PLUG_SRV[idx].on_off();
        let reply = (
            PLUG_BASIC,
            id,
            &PLUG_SRV[idx],
            UnsupportedClusterResponder::new(&ONOFF_CLUSTERS),
        )
            .handle(request, out);
        let after = PLUG_SRV[idx].on_off();
        if before != after {
            PLUG_STATE[idx].store(after, Ordering::Relaxed);
            FORCE_PLUG[idx].store(true, Ordering::Relaxed);
        }
        reply
    }
}

struct TempHandler;
impl ClusterRequestHandler for TempHandler {
    fn handle(&self, request: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
        let (idx, id) = match request.dst_endpoint {
            1 => (0, &TEMP_ID1),
            2 => (1, &TEMP_ID2),
            _ => return None,
        };
        TEMP_SRV[idx].set_measured_value(TEMP_CDEG[idx].load(Ordering::Relaxed));
        (
            TEMP_BASIC,
            id,
            &TEMP_SRV[idx],
            UnsupportedClusterResponder::new(&TEMP_CLUSTERS),
        )
            .handle(request, out)
    }
}

fn stack_config(endpoints: &'static [SimpleDescriptor<'static>]) -> StackConfig<'static> {
    StackConfig::new(
        NetworkConfig {
            extended_pan_id: IeeeAddress(0),
            channels: 11..12,
            scan_duration: SCAN_DURATION,
        },
        DeviceConfig {
            logical_type: LogicalType::EndDevice,
            capability_information: CapabilityInformation(CAPABILITY),
            discovery_type: DiscoveryType::default(),
            tc_link_key_exchange: true,
        },
        TimingConfig {
            poll_interval_ms: POLL_INTERVAL_MS,
            ..TimingConfig::default()
        },
        DeviceDescriptors {
            node: NodeDescriptor {
                frequency_bands: FrequencyBands(0x08),
                manufacturer_code: 0x1037,
                maximum_buffer_size: 80,
                maximum_incoming_transfer_size: 128,
                maximum_outgoing_transfer_size: 128,
                ..NodeDescriptor::default()
            },
            power: NodePowerDescriptor {
                current_power_mode: CurrentPowerMode::Stimulated,
                available_power_sources: PowerSources::new(&[PowerSource::DisposableBattery]),
                current_power_source: PowerSource::DisposableBattery,
                current_power_source_level: CurrentPowerSourceLevel::Full,
            },
            endpoints,
        },
    )
}

fn noop_waker() -> Waker {
    const VTABLE: RawWakerVTable = RawWakerVTable::new(
        |p| RawWaker::new(p, &VTABLE),
        |_| {},
        |_| {},
        |_| {},
    );
    // SAFETY: vtable functions are pure no-ops with null pointer.
    unsafe { Waker::from_raw(RawWaker::new(core::ptr::null(), &VTABLE)) }
}

fn block_on<F: Future>(fut: F) -> F::Output {
    let waker = noop_waker();
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(fut);
    loop {
        if let core::task::Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

async fn send_on_off_report<H: ClusterRequestHandler, S: zigbee::storage::StorageDriver>(
    stack: &zigbee::Stack<'static, esp_idf_radio::VirtualRadio, EspIdfDelay, H, S>,
    ep: u8,
    value: bool,
    seq: u8,
) -> bool {
    let mut buf = [0u8; 32];
    let Ok(report) = AttributeReportBuilder::new(&mut buf, seq)
        .and_then(|f| f.push(&on_off::ON_OFF, value))
        .and_then(AttributeReportBuilder::finish)
    else {
        return false;
    };
    matches!(
        stack
            .device()
            .send_attribute_report(
                ZclReportTarget {
                    dst_short: ShortAddress::COORDINATOR.0,
                    src_endpoint: ep,
                    dst_endpoint: COORDINATOR_ENDPOINT,
                    profile_id: profile::HOME_AUTOMATION,
                },
                report,
                &mut EspIdfDelay,
            )
            .await,
        Ok(c) if c.status == ApsdeSapConfirmStatus::Success
    )
}

async fn send_temp_report<H: ClusterRequestHandler, S: zigbee::storage::StorageDriver>(
    stack: &zigbee::Stack<'static, esp_idf_radio::VirtualRadio, EspIdfDelay, H, S>,
    ep: u8,
    value: i16,
    seq: u8,
) -> bool {
    let mut buf = [0u8; 32];
    let Ok(report) = AttributeReportBuilder::new(&mut buf, seq)
        .and_then(|f| f.push(&temperature::MEASURED_VALUE, Int16(value)))
        .and_then(AttributeReportBuilder::finish)
    else {
        return false;
    };
    matches!(
        stack
            .device()
            .send_attribute_report(
                ZclReportTarget {
                    dst_short: ShortAddress::COORDINATOR.0,
                    src_endpoint: ep,
                    dst_endpoint: COORDINATOR_ENDPOINT,
                    profile_id: profile::HOME_AUTOMATION,
                },
                report,
                &mut EspIdfDelay,
            )
            .await,
        Ok(c) if c.status == ApsdeSapConfirmStatus::Success
    )
}

fn run_stacks() {
    let (Some(f0), Some(f1), Some(f2)) = (
        EspIdfPartitionFlash::find(c"zb_storage"),
        EspIdfPartitionFlash::find(c"zb_storage"),
        EspIdfPartitionFlash::find(c"zb_storage"),
    ) else {
        LAST_ERROR.store(-1, Ordering::Relaxed);
        return;
    };

    let mux: &'static EspIdfRadioManager = RADIO_MUX.get_or_init(EspIdfRadioManager::init);

    let (st0, st1, st2) = block_on(async {
        let s0 =
            zigbee::storage::FlashStorage::new_in_slot(f0, SLOT_FLASH_RANGES[0].clone(), 0).await;
        let s1 =
            zigbee::storage::FlashStorage::new_in_slot(f1, SLOT_FLASH_RANGES[1].clone(), 1).await;
        let s2 =
            zigbee::storage::FlashStorage::new_in_slot(f2, SLOT_FLASH_RANGES[2].clone(), 2).await;
        (s0, s1, s2)
    });

    let s0 = zigbee::Stack::new_in_slot(
        Mlme::new(mux.virtual_radio(0)),
        EspIdfDelay,
        stack_config(&LIGHT_EPS),
        LightHandler,
        st0,
        0,
    );
    let s1 = zigbee::Stack::new_in_slot(
        Mlme::new(mux.virtual_radio(1)),
        EspIdfDelay,
        stack_config(&PLUG_EPS),
        PlugHandler,
        st1,
        1,
    );
    let s2 = zigbee::Stack::new_in_slot(
        Mlme::new(mux.virtual_radio(2)),
        EspIdfDelay,
        stack_config(&TEMP_EPS),
        TempHandler,
        st2,
        2,
    );

    let waker = noop_waker();
    let mut cx = Context::from_waker(&waker);
    let mut f0 = pin!(s0.run());
    let mut f1 = pin!(s1.run());
    let mut f2 = pin!(s2.run());

    let mut seq = 0u8;
    let mut last_report = Instant::now();

    loop {
        if RESET_REQUESTED.swap(false, Ordering::AcqRel) {
            block_on(async {
                s0.forget_network().await;
                s1.forget_network().await;
                s2.forget_network().await;
            });
            JOINED_MASK.store(0, Ordering::Relaxed);
            break;
        }

        let _ = f0.as_mut().poll(&mut cx);
        let _ = f1.as_mut().poll(&mut cx);
        let _ = f2.as_mut().poll(&mut cx);

        let mut mask = 0i32;
        for slot in 0..NUM_SLOTS {
            if !nib::get_ref_slot(slot).security_material_set().is_empty() {
                mask |= 1 << slot;
            }
        }
        JOINED_MASK.store(mask, Ordering::Relaxed);

        let periodic = last_report.elapsed() >= Duration::from_secs(DEFAULT_REPORT_INTERVAL_SECS);
        if periodic {
            last_report = Instant::now();
        }

        if (mask & 1) != 0 {
            for idx in 0..2 {
                if FORCE_LIGHT[idx].swap(false, Ordering::Relaxed) || periodic {
                    seq = seq.wrapping_add(1);
                    let val = LIGHT_SRV[idx].on_off();
                    let _ = block_on(send_on_off_report(&s0, (idx + 1) as u8, val, seq));
                }
            }
        }
        if (mask & 2) != 0 {
            for idx in 0..2 {
                if FORCE_PLUG[idx].swap(false, Ordering::Relaxed) || periodic {
                    seq = seq.wrapping_add(1);
                    let val = PLUG_SRV[idx].on_off();
                    let _ = block_on(send_on_off_report(&s1, (idx + 1) as u8, val, seq));
                }
            }
        }
        if (mask & 4) != 0 {
            for idx in 0..2 {
                if FORCE_TEMP[idx].swap(false, Ordering::Relaxed) || periodic {
                    seq = seq.wrapping_add(1);
                    let val = TEMP_CDEG[idx].load(Ordering::Relaxed);
                    TEMP_SRV[idx].set_measured_value(val);
                    let _ = block_on(send_temp_report(&s2, (idx + 1) as u8, val, seq));
                }
            }
        }

        std::thread::sleep(Duration::from_millis(2));
    }
}

// `critical-section` implementation for `zigbee-rs` inside ESP-IDF std/FreeRTOS.
static CS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static mut CS_GUARD: Option<std::sync::MutexGuard<'static, ()>> = None;

#[no_mangle]
extern "C" fn _critical_section_1_0_acquire() -> u8 {
    let guard = CS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: protected by CS_LOCK itself until matching release.
    unsafe {
        CS_GUARD = Some(guard);
    }
    0
}

#[no_mangle]
extern "C" fn _critical_section_1_0_release(_token: u8) {
    // SAFETY: called strictly paired with `_critical_section_1_0_acquire`.
    unsafe {
        CS_GUARD = None;
    }
}

/// Exact CrabLogic ABI entry point matching `crab_zigbee_call(command, value, sensor_mask, bounds)`.
/// - `0`: start 3-stack background thread; if `value != 0`, open pairing window.
/// - `1`: returns `1` when joined (`JOINED_MASK != 0`).
/// - `2`: returns `1` when busy (`starting || pairing || resetting`).
/// - `3`: returns last error code (`0` = OK).
/// - `4`: returns current light EP1 On/Off state (`0` or `1`).
/// - `5`: sets light EP1 On/Off state and triggers immediate report.
/// - `6`: resets all 3 slots if `value != 0`.
/// - `11`: sets temperature EP1 (hundredths of °C) and triggers immediate report.
pub fn call(command: i32, value: i32, _sensor_mask: i32, _bounds: i32) -> i32 {
    match command {
        0 => {
            if !STARTED.swap(true, Ordering::AcqRel) {
                let _ = std::thread::Builder::new()
                    .name("crab-zigbee-rs".into())
                    .stack_size(24 * 1024)
                    .spawn(run_stacks);
            }
            if value != 0 {
                PAIRING_OPEN.store(true, Ordering::Release);
            }
            0
        }
        1 => i32::from(JOINED_MASK.load(Ordering::Relaxed) != 0),
        2 => i32::from(
            (STARTED.load(Ordering::Relaxed) && JOINED_MASK.load(Ordering::Relaxed) == 0)
                || PAIRING_OPEN.load(Ordering::Relaxed)
                || RESET_REQUESTED.load(Ordering::Relaxed),
        ),
        3 => LAST_ERROR.load(Ordering::Relaxed),
        4 => i32::from(
            (JOINED_MASK.load(Ordering::Relaxed) & 1) != 0
                && LIGHT_STATE[0].load(Ordering::Relaxed),
        ),
        5 => {
            let on = value != 0;
            LIGHT_SRV[0].set_on_off(on);
            LIGHT_STATE[0].store(on, Ordering::Relaxed);
            FORCE_LIGHT[0].store(true, Ordering::Relaxed);
            0
        }
        6 => {
            if value != 0 {
                RESET_REQUESTED.store(true, Ordering::Release);
            }
            0
        }
        11 => {
            let v = value.clamp(i32::from(MIN_TEMPERATURE), i32::from(MAX_TEMPERATURE)) as i16;
            TEMP_CDEG[0].store(v, Ordering::Relaxed);
            TEMP_SRV[0].set_measured_value(v);
            FORCE_TEMP[0].store(true, Ordering::Relaxed);
            0
        }
        _ => 0,
    }
}

/// Closes the active pairing window (matches `crab_zigbee_close_pairing`).
pub fn close_pairing() {
    PAIRING_OPEN.store(false, Ordering::Release);
}
