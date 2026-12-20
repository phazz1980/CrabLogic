//! Multi-instance `zigbee-rs` integration for CrabLogic on ESP32-C6 (opt-in `zigbee-rs` feature).
//!
//! Independent stacks for populated project slots.

use core::future::Future;
use core::pin::pin;
use core::sync::atomic::AtomicBool;
use core::sync::atomic::AtomicI16;
use core::sync::atomic::AtomicI32;
use core::sync::atomic::AtomicU8;
use core::sync::atomic::AtomicU16;
use core::sync::atomic::AtomicU32;
use core::sync::atomic::Ordering;
use core::task::Context;
use core::task::RawWaker;
use core::task::RawWakerVTable;
use core::task::Waker;
use std::sync::OnceLock;
use std::time::Duration;
use std::time::Instant;

use zigbee::apl::descriptors::node_descriptor::FrequencyBands;
use zigbee::apl::descriptors::node_descriptor::NodeDescriptor;
use zigbee::apl::descriptors::node_power_descriptor::NodePowerDescriptor;
use zigbee::apl::descriptors::node_power_descriptor::PowerSources;
use zigbee::apl::descriptors::simple_descriptor::ClusterList;
use zigbee::apl::descriptors::simple_descriptor::SimpleDescriptor;
use zigbee::apl::descriptors::DeviceDescriptors;
use zigbee::aps::apsde::ApsdeSapConfirmStatus;
use zigbee::config::StackConfig;
use zigbee::nwk::nib;
use zigbee::nwk::nib::CapabilityInformation;
use zigbee::zdo::config::DiscoveryType;
use zigbee::zdo::ClusterReply;
use zigbee::zdo::ClusterRequest;
use zigbee::zdo::ClusterRequestHandler;
use zigbee::CurrentPowerMode;
use zigbee::CurrentPowerSourceLevel;
use zigbee::DeviceConfig;
use zigbee::LogicalType;
use zigbee::NetworkConfig;
use zigbee::PowerSource;
use zigbee::TimingConfig;
use zigbee_cluster_library::clusters::energy::metering;
use zigbee_cluster_library::clusters::energy::metering::MeteringDeviceType;
use zigbee_cluster_library::clusters::energy::metering::MeteringServer;
use zigbee_cluster_library::clusters::energy::metering::SummationFormatting;
use zigbee_cluster_library::clusters::energy::metering::UnitOfMeasure;
use zigbee_cluster_library::clusters::general::basic;
use zigbee_cluster_library::clusters::general::basic::BasicServer;
use zigbee_cluster_library::clusters::general::identify;
use zigbee_cluster_library::clusters::general::identify::IdentifyServer;
use zigbee_cluster_library::clusters::general::on_off;
use zigbee_cluster_library::clusters::general::on_off::OnOffServer;
use zigbee_cluster_library::clusters::lighting::color_control;
use zigbee_cluster_library::clusters::lighting::color_control::ColorControlServer;
use zigbee_cluster_library::clusters::lighting::level_control;
use zigbee_cluster_library::clusters::lighting::level_control::LevelControlServer;
use zigbee_cluster_library::clusters::measurement::pressure;
use zigbee_cluster_library::clusters::measurement::pressure::PressureMeasurementServer;
use zigbee_cluster_library::clusters::measurement::temperature;
use zigbee_cluster_library::clusters::measurement::temperature::TemperatureMeasurementServer;
use zigbee_cluster_library::profile;
use zigbee_cluster_library::reporting::AttributeReportBuilder;
use zigbee_cluster_library::reporting::ReportingTable;
use zigbee_cluster_library::sender::ZclReportTarget;
use zigbee_cluster_library::sender::ZclSender;
use zigbee_cluster_library::server::UnsupportedClusterResponder;
use zigbee_cluster_library::reporting::ReportFrame;
use zigbee_cluster_library::types::integers::Int16;
use zigbee_cluster_library::types::integers::Uint16;
use zigbee_cluster_library::types::integers::Uint8;
use zigbee_mac::mlme::Mlme;
use zigbee_types::IeeeAddress;
use zigbee_types::ShortAddress;

pub mod clusters;
pub mod esp_idf_flash;
pub mod esp_idf_radio;
mod queue;

pub use esp_idf_flash::EspIdfPartitionFlash;
pub use esp_idf_radio::EspIdfDelay;
pub use esp_idf_radio::EspIdfRadioManager;
pub use esp_idf_radio::NUM_SLOTS;

/// Disjoint 16 KiB flash ranges inside the 64 KiB (`0x10000`) `zb_storage` partition.
pub const SLOT_FLASH_RANGES: [core::ops::Range<u32>; NUM_SLOTS] = [
    // The partition grew towards lower addresses. Keep S0–S2 at their old physical offsets.
    0x4000..0x8000,
    0x8000..0xC000,
    0xC000..0x10000,
    0x0000..0x4000,
];

const CAPABILITY: u8 = 0x80;
const POLL_INTERVAL_MS: u32 = 500;
const SCAN_DURATION: u8 = 3;
const COORDINATOR_ENDPOINT: u8 = 1;
const MIN_TEMPERATURE: i16 = -4000;
const MAX_TEMPERATURE: i16 = 12_500;
const DEFAULT_REPORT_INTERVAL_SECS: u64 = 30;

static STARTED: AtomicBool = AtomicBool::new(false);
// +1: rising Join edge, -1: module unloaded.
static PAIRING_REQUEST: AtomicI32 = AtomicI32::new(0);
static PAIRING_OPEN: AtomicBool = AtomicBool::new(false);
static RESET_REQUESTED: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: AtomicI32 = AtomicI32::new(0);
static JOINED_MASK: AtomicI32 = AtomicI32::new(0);

static STATE: [AtomicBool; 64] = [const { AtomicBool::new(false) }; 64];
static TEMP: [AtomicI16; 64] = [const { AtomicI16::new(i16::MIN) }; 64];
static HUMIDITY: [AtomicU16; 64] = [const { AtomicU16::new(0xFFFF) }; 64];
static PRESSURE: [AtomicI16; 64] = [const { AtomicI16::new(1013) }; 64];
static LEVEL: [AtomicU8; 64] = [const { AtomicU8::new(254) }; 64];
static COLOR_HS: [AtomicU16; 64] = [const { AtomicU16::new(0) }; 64];
static OCCUPANCY: [AtomicBool; 64] = [const { AtomicBool::new(false) }; 64];
static CONTACT: [AtomicBool; 64] = [const { AtomicBool::new(false) }; 64];
static ILLUMINANCE: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];
static POWER_W: [AtomicI16; 64] = [const { AtomicI16::new(0) }; 64];
static ENERGY_WH: [AtomicU32; 64] = [const { AtomicU32::new(0) }; 64];
static THERM_SP: [AtomicI16; 64] = [const { AtomicI16::new(2100) }; 64];
static THERM_MIN: [AtomicI16; 64] = [const { AtomicI16::new(500) }; 64];
static THERM_MAX: [AtomicI16; 64] = [const { AtomicI16::new(4000) }; 64];
static THERM_MODE: [AtomicU8; 64] = [const { AtomicU8::new(4) }; 64];
static BUTTON_ACTION: [AtomicU16; 64] = [const { AtomicU16::new(0) }; 64];
static EP_KIND: [AtomicU8; 64] = [const { AtomicU8::new(0) }; 64];
static FORCE: [AtomicBool; 64] = [const { AtomicBool::new(false) }; 64];
static CONFIG: OnceLock<[u32; 3]> = OnceLock::new();
static RADIO_MUX: OnceLock<EspIdfRadioManager> = OnceLock::new();

static ONOFF_CLUSTERS: [u16; 3] = [basic::CLUSTER_ID, identify::CLUSTER_ID, on_off::CLUSTER_ID];
static CLIMATE_CLUSTERS: [u16; 5] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    temperature::CLUSTER_ID,
    clusters::humidity::CLUSTER_ID,
    pressure::CLUSTER_ID,
];
static DIMMER_CLUSTERS: [u16; 4] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    on_off::CLUSTER_ID,
    level_control::CLUSTER_ID,
];
static COLOR_CLUSTERS: [u16; 5] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    on_off::CLUSTER_ID,
    level_control::CLUSTER_ID,
    color_control::CLUSTER_ID,
];
static PLUG_METER_CLUSTERS: [u16; 5] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    on_off::CLUSTER_ID,
    metering::CLUSTER_ID,
    clusters::electrical::CLUSTER_ID,
];
static MOTION_CLUSTERS: [u16; 3] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    clusters::occupancy::CLUSTER_ID,
];
static CONTACT_CLUSTERS: [u16; 3] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    clusters::ias_zone::CLUSTER_ID,
];
static ILLUMINANCE_CLUSTERS: [u16; 3] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    clusters::illuminance::CLUSTER_ID,
];
static THERMOSTAT_CLUSTERS: [u16; 5] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    on_off::CLUSTER_ID,
    temperature::CLUSTER_ID,
    clusters::thermostat::CLUSTER_ID,
];
static BUTTON_CLUSTERS: [u16; 3] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    clusters::multistate_input::CLUSTER_ID,
];
static METER_CLUSTERS: [u16; 4] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    metering::CLUSTER_ID,
    clusters::electrical::CLUSTER_ID,
];
static EMPTY_CLUSTERS: [u16; 0] = [];

static BASIC_DEFS: [BasicServer; 15] = [
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Device", power_source: 0x01 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Lights", power_source: 0x01 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Plugs", power_source: 0x01 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Climate", power_source: 0x03 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Dimmer", power_source: 0x01 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Color", power_source: 0x01 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-PlugMeter", power_source: 0x01 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Motion", power_source: 0x03 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Contact", power_source: 0x03 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Lux", power_source: 0x03 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Thermostat", power_source: 0x01 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Switch", power_source: 0x01 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Button", power_source: 0x03 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Relay", power_source: 0x01 },
    BasicServer { zcl_version: 8, application_version: 1, stack_version: 0, hw_version: 1, manufacturer_name: "CrabLogic", model_identifier: "Zigbee-Meter", power_source: 0x01 },
];

const DEVICE_IDS: [u16; 15] = [
    0x0000, // 0: empty
    0x0100, // 1: light
    0x0051, // 2: plug
    0x0302, // 3: temp/climate
    0x0101, // 4: dimmer
    0x0102, // 5: color_light
    0x0051, // 6: plug_meter
    0x0107, // 7: motion
    0x0402, // 8: contact (IAS Zone)
    0x0106, // 9: illuminance
    0x0301, // 10: thermostat
    0x0103, // 11: switch
    0x0000, // 12: button (Multistate Input)
    0x0002, // 13: relay (On/Off Output)
    0x0007, // 14: meter (Simple Metering)
];

fn clusters_for_kind(kind: u32) -> &'static [u16] {
    match kind {
        1 | 2 | 11 | 13 => &ONOFF_CLUSTERS,
        3 => &CLIMATE_CLUSTERS,
        4 => &DIMMER_CLUSTERS,
        5 => &COLOR_CLUSTERS,
        6 => &PLUG_METER_CLUSTERS,
        7 => &MOTION_CLUSTERS,
        8 => &CONTACT_CLUSTERS,
        9 => &ILLUMINANCE_CLUSTERS,
        10 => &THERMOSTAT_CLUSTERS,
        12 => &BUTTON_CLUSTERS,
        14 => &METER_CLUSTERS,
        _ => &ONOFF_CLUSTERS,
    }
}

struct Endpoint {
    id: IdentifyServer,
    switch: OnOffServer<'static>,
    level: LevelControlServer<'static>,
    color: ColorControlServer<'static>,
    meter: MeteringServer<'static>,
    elec: clusters::electrical::ElectricalServer<'static>,
    temp: TemperatureMeasurementServer<'static>,
    humidity: clusters::humidity::HumidityServer<'static>,
    pressure: PressureMeasurementServer<'static>,
    occupancy: clusters::occupancy::OccupancyServer<'static>,
    contact: clusters::ias_zone::IasZoneServer,
    illuminance: clusters::illuminance::IlluminanceServer<'static>,
    thermostat: clusters::thermostat::ThermostatServer<'static>,
    button: clusters::multistate_input::MultistateInputServer<'static>,
}
struct Handler {
    slot: usize,
    kind: u32,
    endpoints: Vec<(u8, Endpoint)>,
}
impl ClusterRequestHandler for Handler {
    fn handle(&self, request: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
        let &(ep, ref server) = self
            .endpoints
            .iter()
            .find(|(ep, _)| *ep == request.dst_endpoint)?;
        let i = self.slot * 16 + ep as usize - 1;
        let kind = match EP_KIND[i].load(Ordering::Relaxed) {
            0 => self.kind,
            v => u32::from(v),
        };
        let basic = BASIC_DEFS.get(kind as usize).copied().unwrap_or(BASIC_DEFS[0]);
        let unsupported = UnsupportedClusterResponder::new(clusters_for_kind(kind));

        match kind {
            3 => {
                server.temp.set_measured_value(TEMP[i].load(Ordering::Relaxed));
                server.humidity.set_measured_value(HUMIDITY[i].load(Ordering::Relaxed));
                server.pressure.set_measured_value(PRESSURE[i].load(Ordering::Relaxed));
                (basic, &server.id, &server.temp)
                    .handle(request, out)
                    .or_else(|| (&server.humidity, &server.pressure, unsupported).handle(request, out))
            }
            4 => {
                server.switch.set_on_off(STATE[i].load(Ordering::Relaxed));
                server.level.set_current_level(LEVEL[i].load(Ordering::Relaxed));
                let before_on = server.switch.on_off();
                let before_lvl = server.level.current_level();
                let reply = (basic, &server.id, &server.switch)
                    .handle(request, out)
                    .or_else(|| (&server.level, unsupported).handle(request, out));
                let after_lvl = server.level.current_level();
                let mut after_on = server.switch.on_off();
                if let Some(effect) = server.level.take_on_off_change() {
                    after_on = effect;
                }
                if before_on != after_on {
                    STATE[i].store(after_on, Ordering::Relaxed);
                    FORCE[i].store(true, Ordering::Release);
                }
                if before_lvl != after_lvl {
                    LEVEL[i].store(after_lvl, Ordering::Relaxed);
                    FORCE[i].store(true, Ordering::Release);
                }
                reply
            }
            5 => {
                server.switch.set_on_off(STATE[i].load(Ordering::Relaxed));
                server.level.set_current_level(LEVEL[i].load(Ordering::Relaxed));
                let before_on = server.switch.on_off();
                let before_lvl = server.level.current_level();
                let (_, bh, bs) = server.color.color();
                let reply = (basic, &server.id, &server.switch)
                    .handle(request, out)
                    .or_else(|| (&server.level, &server.color, unsupported).handle(request, out));
                let after_lvl = server.level.current_level();
                let mut after_on = server.switch.on_off();
                if let Some(effect) = server.level.take_on_off_change() {
                    after_on = effect;
                }
                let (_, ah, a_s) = server.color.color();
                if before_on != after_on {
                    STATE[i].store(after_on, Ordering::Relaxed);
                    FORCE[i].store(true, Ordering::Release);
                }
                if before_lvl != after_lvl {
                    LEVEL[i].store(after_lvl, Ordering::Relaxed);
                    FORCE[i].store(true, Ordering::Release);
                }
                if (bh, bs) != (ah, a_s) {
                    COLOR_HS[i].store(u16::from(ah) | (u16::from(a_s) << 8), Ordering::Relaxed);
                }
                reply
            }
            6 => {
                server.switch.set_on_off(STATE[i].load(Ordering::Relaxed));
                server.elec.set_power_w(POWER_W[i].load(Ordering::Relaxed));
                server
                    .meter
                    .set_current_summation_delivered(u64::from(ENERGY_WH[i].load(Ordering::Relaxed)));
                let before = server.switch.on_off();
                let reply = (basic, &server.id, &server.switch)
                    .handle(request, out)
                    .or_else(|| (&server.meter, &server.elec, unsupported).handle(request, out));
                let after = server.switch.on_off();
                if before != after {
                    STATE[i].store(after, Ordering::Relaxed);
                    FORCE[i].store(true, Ordering::Release);
                }
                reply
            }
            7 => {
                server.occupancy.set_occupied(OCCUPANCY[i].load(Ordering::Relaxed));
                (basic, &server.id, &server.occupancy, unsupported).handle(request, out)
            }
            8 => {
                server.contact.set_open(CONTACT[i].load(Ordering::Relaxed));
                (basic, &server.id, &server.contact, unsupported).handle(request, out)
            }
            9 => {
                server.illuminance.set_lux(ILLUMINANCE[i].load(Ordering::Relaxed));
                (basic, &server.id, &server.illuminance, unsupported).handle(request, out)
            }
            10 => {
                let mode_before = THERM_MODE[i].load(Ordering::Relaxed);
                let sp = THERM_SP[i].load(Ordering::Relaxed);
                server.switch.set_on_off(mode_before != 0);
                server.temp.set_measured_value(TEMP[i].load(Ordering::Relaxed));
                server.thermostat.set_local_temp(TEMP[i].load(Ordering::Relaxed));
                server.thermostat.set_limits(
                    THERM_MIN[i].load(Ordering::Relaxed),
                    THERM_MAX[i].load(Ordering::Relaxed),
                );
                server.thermostat.set_heating_sp(sp);
                server.thermostat.set_cooling_sp(sp);
                server.thermostat.set_system_mode(mode_before);
                let sw_before = server.switch.on_off();
                let reply = (basic, &server.id, &server.switch)
                    .handle(request, out)
                    .or_else(|| (&server.temp, &server.thermostat, unsupported).handle(request, out));
                let sw_after = server.switch.on_off();
                if sw_before != sw_after {
                    let new_mode = if sw_after { 4 } else { 0 };
                    THERM_MODE[i].store(new_mode, Ordering::Relaxed);
                    STATE[i].store(sw_after, Ordering::Relaxed);
                    FORCE[i].store(true, Ordering::Release);
                    println!("[ZB S{} EP{ep}] THERM power={} -> mode={new_mode}", self.slot, sw_after);
                }
                if server.thermostat.take_changed() {
                    let new_sp = server.thermostat.heating_sp();
                    let new_mode = server.thermostat.system_mode();
                    THERM_SP[i].store(new_sp, Ordering::Relaxed);
                    THERM_MODE[i].store(new_mode, Ordering::Relaxed);
                    STATE[i].store(new_mode != 0, Ordering::Relaxed);
                    FORCE[i].store(true, Ordering::Release);
                    println!("[ZB S{} EP{ep}] THERM write sp={new_sp} mode={new_mode}", self.slot);
                }
                reply
            }
            12 => {
                server.button.set_present_value(BUTTON_ACTION[i].load(Ordering::Relaxed));
                (basic, &server.id, &server.button, unsupported).handle(request, out)
            }
            14 => {
                server.elec.set_power_w(POWER_W[i].load(Ordering::Relaxed));
                server
                    .meter
                    .set_current_summation_delivered(u64::from(ENERGY_WH[i].load(Ordering::Relaxed)));
                (basic, &server.id, &server.meter)
                    .handle(request, out)
                    .or_else(|| (&server.elec, unsupported).handle(request, out))
            }
            _ => {
                server.switch.set_on_off(STATE[i].load(Ordering::Relaxed));
                let before = server.switch.on_off();
                let reply = (basic, &server.id, &server.switch, unsupported).handle(request, out);
                let after = server.switch.on_off();
                if request.cluster_id == on_off::CLUSTER_ID {
                    if let [control, seq, cmd, ..] = request.asdu {
                        if control & 0x0f == 1 {
                            let name = match cmd {
                                0 => "Off",
                                1 => "On",
                                2 => "Toggle",
                                _ => "Other",
                            };
                            println!("[ZB S{} EP{ep}] RX {name} cmd={cmd:#04x} seq={seq} state={before}->{after}", self.slot);
                        }
                    }
                }
                if before != after {
                    STATE[i].store(after, Ordering::Relaxed);
                    FORCE[i].store(true, Ordering::Release);
                }
                reply
            }
        }
    }
}

fn stack_config(endpoints: &'static [SimpleDescriptor<'static>]) -> StackConfig<'static> {
    StackConfig::new(
        NetworkConfig {
            extended_pan_id: IeeeAddress(0),
            channels: 11..27,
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
    .with_rejoin(zigbee::RejoinConfig {
        // A failed automatic restore must never silently start pairing.
        steer_after_failure: false,
        attempts: Some(3),
        backoff_ms: 500,
        max_backoff_ms: 1000,
    })
}

fn noop_waker() -> Waker {
    const VTABLE: RawWakerVTable =
        RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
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

async fn send_report<H: ClusterRequestHandler, S: zigbee::storage::StorageDriver>(
    stack: &zigbee::Stack<'static, esp_idf_radio::VirtualRadio, EspIdfDelay, H, S>,
    ep: u8,
    report: ReportFrame<'_>,
) -> bool {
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

async fn send_kind_reports<H: ClusterRequestHandler, S: zigbee::storage::StorageDriver>(
    stack: &zigbee::Stack<'static, esp_idf_radio::VirtualRadio, EspIdfDelay, H, S>,
    kind: u32,
    ep: u8,
    i: usize,
    seq: &mut u8,
) {
    let mut buf = [0u8; 32];
    match kind {
        3 => {
            *seq = seq.wrapping_add(1);
            if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                .and_then(|f| f.push(&temperature::MEASURED_VALUE, Int16(TEMP[i].load(Ordering::Relaxed))))
                .and_then(AttributeReportBuilder::finish)
            {
                send_report(stack, ep, r).await;
            }
            let hum = HUMIDITY[i].load(Ordering::Relaxed);
            if hum <= 10000 {
                *seq = seq.wrapping_add(1);
                if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                    .and_then(|f| f.push(&clusters::humidity::MEASURED_VALUE, Uint16(hum)))
                    .and_then(AttributeReportBuilder::finish)
                {
                    send_report(stack, ep, r).await;
                }
            }
            *seq = seq.wrapping_add(1);
            if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                .and_then(|f| f.push(&pressure::MEASURED_VALUE, Int16(PRESSURE[i].load(Ordering::Relaxed))))
                .and_then(AttributeReportBuilder::finish)
            {
                send_report(stack, ep, r).await;
            }
        }
        7 => {
            *seq = seq.wrapping_add(1);
            let bits = u8::from(OCCUPANCY[i].load(Ordering::Relaxed));
            if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                .and_then(|f| f.push(&clusters::occupancy::OCCUPANCY, clusters::RawMap8(bits)))
                .and_then(AttributeReportBuilder::finish)
            {
                send_report(stack, ep, r).await;
            }
        }
        8 => {
            *seq = seq.wrapping_add(1);
            let bits = u16::from(CONTACT[i].load(Ordering::Relaxed));
            if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                .and_then(|f| {
                    f.push(
                        &clusters::ias_zone::ZONE_STATUS,
                        clusters::RawMap16(bits),
                    )
                })
                .and_then(AttributeReportBuilder::finish)
            {
                send_report(stack, ep, r).await;
            }
        }
        9 => {
            *seq = seq.wrapping_add(1);
            let zcl_lux = clusters::illuminance::lux_to_zcl(ILLUMINANCE[i].load(Ordering::Relaxed));
            if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                .and_then(|f| f.push(&clusters::illuminance::MEASURED_VALUE, Uint16(zcl_lux)))
                .and_then(AttributeReportBuilder::finish)
            {
                send_report(stack, ep, r).await;
            }
        }
        10 => {
            let mode = THERM_MODE[i].load(Ordering::Relaxed);
            let sp = THERM_SP[i].load(Ordering::Relaxed);
            *seq = seq.wrapping_add(1);
            if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                .and_then(|f| f.push(&clusters::thermostat::LOCAL_TEMP, Int16(TEMP[i].load(Ordering::Relaxed))))
                .and_then(|f| f.push(&clusters::thermostat::OCCUPIED_HEATING, Int16(sp)))
                .and_then(|f| f.push(&clusters::thermostat::OCCUPIED_COOLING, Int16(sp)))
                .and_then(|f| f.push(&clusters::thermostat::SYSTEM_MODE, clusters::RawEnum8(mode)))
                .and_then(AttributeReportBuilder::finish)
            {
                send_report(stack, ep, r).await;
            }
            *seq = seq.wrapping_add(1);
            if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                .and_then(|f| f.push(&on_off::ON_OFF, mode != 0))
                .and_then(AttributeReportBuilder::finish)
            {
                send_report(stack, ep, r).await;
            }
        }
        12 => {
            *seq = seq.wrapping_add(1);
            if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                .and_then(|f| {
                    f.push(
                        &clusters::multistate_input::PRESENT_VALUE,
                        Uint16(BUTTON_ACTION[i].load(Ordering::Relaxed)),
                    )
                })
                .and_then(AttributeReportBuilder::finish)
            {
                send_report(stack, ep, r).await;
            }
        }
        14 => {
            *seq = seq.wrapping_add(1);
            if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                .and_then(|f| f.push(&clusters::electrical::ACTIVE_POWER, Int16(POWER_W[i].load(Ordering::Relaxed))))
                .and_then(AttributeReportBuilder::finish)
            {
                send_report(stack, ep, r).await;
            }
        }
        _ => {
            *seq = seq.wrapping_add(1);
            if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                .and_then(|f| f.push(&on_off::ON_OFF, STATE[i].load(Ordering::Relaxed)))
                .and_then(AttributeReportBuilder::finish)
            {
                send_report(stack, ep, r).await;
            }
            if matches!(kind, 4 | 5) {
                *seq = seq.wrapping_add(1);
                if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                    .and_then(|f| f.push(&level_control::CURRENT_LEVEL, Uint8(LEVEL[i].load(Ordering::Relaxed))))
                    .and_then(AttributeReportBuilder::finish)
                {
                    send_report(stack, ep, r).await;
                }
            }
            if kind == 6 {
                *seq = seq.wrapping_add(1);
                if let Ok(r) = AttributeReportBuilder::new(&mut buf, *seq)
                    .and_then(|f| f.push(&clusters::electrical::ACTIVE_POWER, Int16(POWER_W[i].load(Ordering::Relaxed))))
                    .and_then(AttributeReportBuilder::finish)
                {
                    send_report(stack, ep, r).await;
                }
            }
        }
    }
}

fn run_stacks() {
    use embedded_storage_async::nor_flash::ReadNorFlash;
    let [kinds, low, high] = *CONFIG.get().unwrap();
    let masks = [
        low as u16,
        (low >> 16) as u16,
        high as u16,
        (high >> 16) as u16,
    ];
    let mut stacks = Vec::with_capacity(NUM_SLOTS);
    for (slot, &mask) in masks.iter().enumerate() {
        if mask == 0 {
            continue;
        }
        let kind = (kinds >> (4 * slot)) & 0x0f;
        let Some(flash) = EspIdfPartitionFlash::find(c"zb_storage") else {
            LAST_ERROR.store(-1, Ordering::Release);
            return;
        };
        let range = match flash.capacity() {
            0x10000 => SLOT_FLASH_RANGES[slot].clone(),
            0xC000 if slot < 3 && masks[3] == 0 => {
                let start = slot as u32 * 0x4000;
                start..start + 0x4000
            }
            _ => {
                LAST_ERROR.store(-2, Ordering::Release);
                return;
            }
        };
        if kind == 0 || (kind as usize) >= DEVICE_IDS.len() {
            LAST_ERROR.store(-2, Ordering::Release);
            return;
        }
        let mut descriptors = Vec::new();
        let mut endpoints = Vec::new();
        for ep in 1..=16u8 {
            if mask & (1 << (ep - 1)) == 0 {
                continue;
            }
            let i = slot * 16 + ep as usize - 1;
            let ek = match EP_KIND[i].load(Ordering::Relaxed) {
                0 => kind,
                v => u32::from(v),
            };
            descriptors.push(SimpleDescriptor {
                endpoint: ep,
                profile_id: profile::HOME_AUTOMATION,
                device_id: DEVICE_IDS.get(ek as usize).copied().unwrap_or(DEVICE_IDS[kind as usize]),
                device_version: 1,
                input_clusters: ClusterList::new(clusters_for_kind(ek)),
                output_clusters: ClusterList::new(&EMPTY_CLUSTERS),
            });
            let table = Box::leak(Box::new(ReportingTable::<4>::new()));
            endpoints.push((
                ep,
                Endpoint {
                    id: IdentifyServer::new(),
                    switch: OnOffServer::new().with_reporting(table),
                    level: LevelControlServer::new(254).with_reporting(table),
                    color: ColorControlServer::new(370).with_reporting(table),
                    meter: MeteringServer::new(
                        MeteringDeviceType::ELECTRIC,
                        UnitOfMeasure::binary(metering::Unit::KilowattHours),
                        SummationFormatting::new(3, 6, true),
                    )
                    .with_scaling(1, 1000)
                    .with_reporting(table),
                    elec: clusters::electrical::ElectricalServer::new().with_reporting(table),
                    temp: TemperatureMeasurementServer::new(MIN_TEMPERATURE, MAX_TEMPERATURE)
                        .with_reporting(table),
                    humidity: clusters::humidity::HumidityServer::new().with_reporting(table),
                    pressure: PressureMeasurementServer::new(300, 1200).with_reporting(table),
                    occupancy: clusters::occupancy::OccupancyServer::new().with_reporting(table),
                    contact: clusters::ias_zone::IasZoneServer::new(),
                    illuminance: clusters::illuminance::IlluminanceServer::new()
                        .with_reporting(table),
                    thermostat: clusters::thermostat::ThermostatServer::new().with_reporting(table),
                    button: clusters::multistate_input::MultistateInputServer::new()
                        .with_reporting(table),
                },
            ));
        }
        let mux = RADIO_MUX.get_or_init(EspIdfRadioManager::init);
        let storage = block_on(zigbee::storage::FlashStorage::new_in_slot(
            flash, range, slot,
        ));
        let stack = zigbee::Stack::new_in_slot(
            Mlme::new(mux.virtual_radio(slot)),
            EspIdfDelay,
            stack_config(descriptors.leak()),
            Handler {
                slot,
                kind,
                endpoints,
            },
            storage,
            slot,
        );
        stacks.push((slot, kind, Box::new(stack)));
    }
    let waker = noop_waker();
    let mut cx = Context::from_waker(&waker);
    let mut tasks: Vec<_> = stacks.iter().map(|(_, _, s)| Box::pin(s.run())).collect();
    let new_report = |index: usize| {
        let (slot, kind, ref stack) = stacks[index];
        let mask = masks[slot];
        Box::pin(async move {
            use embedded_hal_async::delay::DelayNs;
            let mut seq = 0u8;
            let mut last = Instant::now();
            loop {
                EspIdfDelay.delay_ms(10).await;
                if JOINED_MASK.load(Ordering::Acquire) & (1 << slot) == 0 {
                    continue;
                }
                let periodic = last.elapsed() >= Duration::from_secs(DEFAULT_REPORT_INTERVAL_SECS);
                if periodic {
                    last = Instant::now();
                }
                for ep in 1..=16u8 {
                    if mask & (1 << (ep - 1)) == 0 {
                        continue;
                    }
                    let i = slot * 16 + ep as usize - 1;
                    if FORCE[i].swap(false, Ordering::Acquire) || periodic {
                        let ek = match EP_KIND[i].load(Ordering::Relaxed) {
                            0 => kind,
                            v => u32::from(v),
                        };
                        send_kind_reports(stack, ek, ep, i, &mut seq).await;
                    }
                }
            }
        })
    };
    let mut reports: Vec<_> = (0..stacks.len()).map(new_report).collect();
    let mut stages = [""; NUM_SLOTS];
    let mut confirmations = [(0u8, None); NUM_SLOTS];
    let mut queue = queue::JoinQueue::new(
        stacks
            .iter()
            .map(|(slot, _, _)| nib::get_ref_slot(*slot).network_address() != 0xffff),
        Instant::now(),
    );
    let mut joined = 0i32;
    let mut pinned = None;
    let mut sent = [0u8; NUM_SLOTS];
    let mut dropped = [0u32; NUM_SLOTS];
    println!("[ZB] restore saved devices; one new device per Join");
    for (slot, kind, _) in &stacks {
        let saved = nib::get_ref_slot(*slot).network_address() != 0xffff;
        println!(
            "[ZB S{slot}] kind={kind} endpoints={:#06x} saved={saved}",
            masks[*slot]
        );
    }
    loop {
        if RESET_REQUESTED.swap(false, Ordering::AcqRel) {
            for (index, (_, _, stack)) in stacks.iter().enumerate() {
                reports[index] = new_report(index);
                tasks[index] = Box::pin(stack.run());
                block_on(stack.forget_network());
            }
            joined = 0;
            queue = queue::JoinQueue::new(stacks.iter().map(|_| false), Instant::now());
        }
        let now = Instant::now();
        if queue.window_expired(now) {
            queue.close();
            if queue.active_index().is_none() {
                LAST_ERROR.store(0x107, Ordering::Release);
            }
            println!("[ZB] Join window expired; no more retries");
        }
        match PAIRING_REQUEST.swap(0, Ordering::AcqRel) {
            1 => {
                if let Some(index) = queue.open(now) {
                    LAST_ERROR.store(0, Ordering::Release);
                    println!("[ZB S{}] Join: selected for 60s", stacks[index].0);
                } else {
                    println!("[ZB] Join ignored: busy or no unpaired slot");
                }
            }
            -1 => queue.close(),
            _ => {}
        }
        let channel = stacks.iter().find_map(|(slot, _, _)| {
            if joined & (1 << *slot) == 0 {
                return None;
            }
            let ch = nib::get_ref_slot(*slot).channel_in_use();
            (11..=26).contains(&ch).then_some(ch)
        });
        if channel != pinned {
            pinned = channel;
            for (_, _, stack) in &stacks {
                stack.set_scan_channel(channel);
            }
            println!("[ZB] shared scan channel={channel:?}");
        }
        if let Some(index) = queue.expired(now) {
            // Discard a stalled operation, retaining the slot's persisted network.
            tasks[index] = Box::pin(stacks[index].2.run());
            println!("[ZB S{}] join timeout", stacks[index].0);
            queue.finish(index, false, now);
        }
        if let Some(index) = queue.next(now) {
            println!("[ZB S{}] joining", stacks[index].0);
        }
        // Poll the joining stack first, so a transition out of discovery is
        // observed before any other slot can reconfigure the transceiver.
        let active = queue.active_index();
        let mut owner = None;
        for index in active
            .into_iter()
            .chain((0..stacks.len()).filter(|i| Some(*i) != active))
        {
            if owner.is_some() {
                break;
            }
            let (slot, _, stack) = &stacks[index];
            let bit = 1 << *slot;
            if joined & bit == 0 && !queue.running(index) {
                continue;
            }
            let result = tasks[index].as_mut().poll(&mut cx);
            let count = stack.bdb().verify_sent();
            if count != sent[*slot] {
                sent[*slot] = count;
                if count > 0 {
                    println!("[ZB S{slot}] VERIFY-KEY sent attempt={count}");
                }
            }
            let rejected = stack.device().dropped_poll_frames();
            if rejected != dropped[*slot] {
                dropped[*slot] = rejected;
                if active == Some(index) {
                    println!(
                        "[ZB S{slot}] undecodable poll frames={rejected} stage={}",
                        stack.bdb().stage()
                    );
                }
            }
            let confirmation = stack.bdb().confirm_result();
            if confirmations[*slot] != confirmation {
                confirmations[*slot] = confirmation;
                let (attempt, status) = confirmation;
                if attempt > 0 {
                    match status {
                        Some(code) => println!(
                            "[ZB S{slot}] CONFIRM-KEY attempt={attempt} status={code:#04x}"
                        ),
                        None => println!("[ZB S{slot}] CONFIRM-KEY attempt={attempt} timeout"),
                    }
                }
            }
            if let core::task::Poll::Ready(reason) = result {
                println!(
                    "[ZB S{slot}] stopped {reason:?} stage={}",
                    stack.bdb().stage()
                );
                let neighbors = nib::get_ref_slot(*slot).neighbor_table();
                println!("[ZB S{slot}] neighbors={}", neighbors.len());
                for n in neighbors.iter() {
                    println!(
                        "[ZB S{slot}] ch={} addr={:#06x} lqi={} permit={} capacity={} parent={}",
                        n.logical_channel,
                        n.network_address.0,
                        n.lqi,
                        n.permit_joining,
                        n.end_device_capacity,
                        n.potential_parent
                    );
                }
                if joined & bit != 0 {
                    reports[index] = new_report(index);
                }
                LAST_ERROR.store(-4, Ordering::Release);
                joined &= !bit;
                if queue.running(index) {
                    queue.finish(index, false, Instant::now());
                } else {
                    queue.disconnected(index, nib::get_ref_slot(*slot).network_address() != 0xffff);
                }
                tasks[index] = Box::pin(stack.run());
                continue;
            }
            // Restored keys alone do not prove that the parent accepted a rejoin.
            let stage = stack.bdb().stage();

            if stages[*slot] != stage {
                stages[*slot] = stage;
                println!("[ZB S{slot}] stage={stage}");
            }
            let associated = pin!(stack.wait_until_joined())
                .as_mut()
                .poll(&mut cx)
                .is_ready();
            let online = associated && stack.commissioned();
            if associated && !online && queue.running(index) {
                // Keep polling the active Trust Center exchange until its own bounded retries finish.
                queue.extend_exchange(Instant::now());
            }
            if active == Some(index) {
                owner = queue.radio_owner(stage, Instant::now());
            }
            if online && joined & bit == 0 {
                owner = None;
                println!(
                    "[ZB S{slot}] joined addr={:#06x}",
                    nib::get_ref_slot(*slot).network_address()
                );
                joined |= bit;
                queue.finish(index, true, Instant::now());
                LAST_ERROR.store(0, Ordering::Release);
            } else if !online && joined & bit != 0 {
                // Drop the pending report so it cannot hold the MAC across a new join.
                reports[index] = new_report(index);
                let addr = nib::get_ref_slot(*slot).network_address();
                if addr == 0xffff {
                    // Leave without rejoin clears the NIB and parks both RX and link
                    // maintenance. Polling that same run future cannot restart steering.
                    tasks[index] = Box::pin(stack.run());
                    block_on(stack.forget_network());
                    stages[*slot] = "";
                    println!("[ZB S{slot}] left network, waiting for Join");
                } else {
                    println!("[ZB S{slot}] link interrupted, preserving rejoin");
                }
                joined &= !bit;
                queue.disconnected(index, addr != 0xffff);
            }
        }
        if PAIRING_OPEN.swap(queue.busy(), Ordering::AcqRel) && !queue.busy() {
            println!("[ZB] idle, joined mask={joined:#04x}; next new device requires Join");
        }
        JOINED_MASK.store(joined, Ordering::Release);
        for (index, report) in reports.iter_mut().enumerate() {
            if owner.is_none() && joined & (1 << stacks[index].0) != 0 {
                let _ = report.as_mut().poll(&mut cx);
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

/// Command 18 packs four 2-bit kinds above the join bit and two pairs of EP masks.
/// Data commands use a one-based channel number (16 * slot + endpoint).
pub fn call(command: i32, value: i32, address: i32, bounds: i32) -> i32 {
    let i = match address {
        1..=64 => address as usize - 1,
        _ => 0,
    };
    match command {
        // A network block without any virtual device must not advertise a light.
        0 => 0,
        18 => {
            let cfg = [(value as u32) >> 1, address as u32, bounds as u32];
            if CONFIG.get_or_init(|| cfg) != &cfg {
                LAST_ERROR.store(-3, Ordering::Release);
                return -3;
            }
            if cfg[1] | cfg[2] == 0 {
                return 0;
            }
            if !STARTED.swap(true, Ordering::AcqRel) {
                if std::thread::Builder::new()
                    .name("crab-zigbee-rs".into())
                    .stack_size(24 * 1024)
                    .spawn(run_stacks)
                    .is_err()
                {
                    LAST_ERROR.store(-5, Ordering::Release);
                    STARTED.store(false, Ordering::Release);
                }
            }
            if value & 1 != 0 {
                PAIRING_REQUEST.store(1, Ordering::Release);
            }
            0
        }
        1 => i32::from(
            JOINED_MASK.load(Ordering::Relaxed) & (if address == 0 { -1 } else { 1 << (i / 16) })
                != 0,
        ),
        2 => i32::from(
            PAIRING_OPEN.load(Ordering::Relaxed) || RESET_REQUESTED.load(Ordering::Relaxed),
        ),
        3 => LAST_ERROR.load(Ordering::Relaxed),
        4 => i32::from(
            JOINED_MASK.load(Ordering::Acquire) & (1 << (i / 16)) != 0
                && STATE[i].load(Ordering::Relaxed),
        ),
        5 => {
            if STATE[i].swap(value != 0, Ordering::Relaxed) != (value != 0) {
                FORCE[i].store(true, Ordering::Release);
            }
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
            if TEMP[i].swap(v, Ordering::Relaxed) != v {
                FORCE[i].store(true, Ordering::Release);
            }
            0
        }
        12 => i32::from(LEVEL[i].load(Ordering::Relaxed)),
        13 => {
            let v = value.clamp(0, 254) as u8;
            if LEVEL[i].swap(v, Ordering::Relaxed) != v {
                FORCE[i].store(true, Ordering::Release);
            }
            0
        }
        14 => i32::from(COLOR_HS[i].load(Ordering::Relaxed)),
        15 => {
            COLOR_HS[i].store(value as u16, Ordering::Relaxed);
            0
        }
        16 => {
            let v = value.clamp(0, 10000) as u16;
            if HUMIDITY[i].swap(v, Ordering::Relaxed) != v {
                FORCE[i].store(true, Ordering::Release);
            }
            0
        }
        17 => {
            let v = value.clamp(300, 1200) as i16;
            if PRESSURE[i].swap(v, Ordering::Relaxed) != v {
                FORCE[i].store(true, Ordering::Release);
            }
            0
        }
        19 => {
            let v = value != 0;
            if OCCUPANCY[i].swap(v, Ordering::Relaxed) != v {
                FORCE[i].store(true, Ordering::Release);
            }
            0
        }
        20 => {
            let v = value != 0;
            if CONTACT[i].swap(v, Ordering::Relaxed) != v {
                FORCE[i].store(true, Ordering::Release);
            }
            0
        }
        21 => {
            let v = value.max(0) as u32;
            if ILLUMINANCE[i].swap(v, Ordering::Relaxed) != v {
                FORCE[i].store(true, Ordering::Release);
            }
            0
        }
        22 => {
            let v = value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            if POWER_W[i].swap(v, Ordering::Relaxed) != v {
                FORCE[i].store(true, Ordering::Release);
            }
            0
        }
        23 => {
            ENERGY_WH[i].store(value.max(0) as u32, Ordering::Relaxed);
            0
        }
        24 => i32::from(THERM_SP[i].load(Ordering::Relaxed)),
        25 => {
            let lo = THERM_MIN[i].load(Ordering::Relaxed);
            let hi = THERM_MAX[i].load(Ordering::Relaxed);
            let v = value.clamp(i32::from(lo.min(hi)), i32::from(lo.max(hi))) as i16;
            if THERM_SP[i].swap(v, Ordering::Relaxed) != v {
                FORCE[i].store(true, Ordering::Release);
            }
            0
        }
        26 => i32::from(THERM_MODE[i].load(Ordering::Relaxed)),
        27 => {
            let v = (value & 0xff) as u8;
            if THERM_MODE[i].swap(v, Ordering::Relaxed) != v {
                FORCE[i].store(true, Ordering::Release);
            }
            0
        }
        28 => {
            EP_KIND[i].store((value & 0x0f) as u8, Ordering::Relaxed);
            0
        }
        29 => {
            let v = value.clamp(0, 2) as u16;
            BUTTON_ACTION[i].store(v, Ordering::Relaxed);
            FORCE[i].store(true, Ordering::Release);
            0
        }
        30 => {
            let lo = (value & 0xffff) as i16;
            let hi = ((value >> 16) & 0xffff) as i16;
            let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
            THERM_MIN[i].store(lo, Ordering::Relaxed);
            THERM_MAX[i].store(hi, Ordering::Relaxed);
            0
        }
        _ => 0,
    }
}

/// Closes the active pairing window (matches `crab_zigbee_close_pairing`).
pub fn close_pairing() {
    PAIRING_REQUEST.store(-1, Ordering::Release);
}
