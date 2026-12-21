#![no_std]
#![no_main]

mod radio_mux;
mod shared_flash;

use core::cell::RefCell;
use core::ops::Range;
use core::sync::atomic::AtomicBool;
use core::sync::atomic::Ordering;

use embassy_time::Delay;
use embassy_time::Timer;
use esp_alloc as _;
use esp_backtrace as _;
use esp_hal::timer::timg::TimerGroup;
use esp_hal::usb::usb_serial_jtag::Config as UsbConfig;
use esp_hal::usb::usb_serial_jtag::UsbSerialJtag;
use esp_println::println;
use esp_radio::ieee802154::Ieee802154;
use esp_storage::FlashStorage;
use heapless::String;
use static_cell::StaticCell;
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
use zigbee::aps::aib;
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
use zigbee_cluster_library::reporting::AttributeReporting;
use zigbee_cluster_library::reporting::ReportingTable;
use zigbee_cluster_library::sender::ZclReportTarget;
use zigbee_cluster_library::sender::ZclSender;
use zigbee_cluster_library::server::UnsupportedClusterResponder;
use zigbee_cluster_library::types::integers::Int16;
use zigbee_mac::esp::Ieee802154Driver;
use zigbee_mac::mlme::Mlme;
use zigbee_types::IeeeAddress;
use zigbee_types::ShortAddress;

use crate::radio_mux::RadioManager;
use crate::radio_mux::VirtualRadio;
use crate::shared_flash::SharedFlash;

esp_bootloader_esp_idf::esp_app_desc!();

#[unsafe(no_mangle)]
extern "Rust" fn _esp_println_timestamp() -> u64 {
    esp_hal::time::Instant::now()
        .duration_since_epoch()
        .as_millis()
}

/// Disjoint flash regions for 3 independent Zigbee stacks (4 KiB sectors each).
const FLASH_RANGE_S0: Range<u32> = 0x3f_0000..0x3f_4000;
const FLASH_RANGE_S1: Range<u32> = 0x3f_4000..0x3f_8000;
const FLASH_RANGE_S2: Range<u32> = 0x3f_8000..0x3f_c000;

const EXTENDED_PAN_ID: u64 = 0;
const SCAN_DURATION: u8 = 5;
const CAPABILITY: u8 = 0x80;
const POLL_INTERVAL_MS: u32 = 500;
const MIN_TEMPERATURE: i16 = -4000;
const MAX_TEMPERATURE: i16 = 12_500;
const DEFAULT_REPORT_INTERVAL_SECS: u32 = 30;
const COORDINATOR_ENDPOINT: u8 = 1;

static ONOFF_CLUSTERS: [u16; 3] = [basic::CLUSTER_ID, identify::CLUSTER_ID, on_off::CLUSTER_ID];
static TEMP_CLUSTERS: [u16; 3] = [
    basic::CLUSTER_ID,
    identify::CLUSTER_ID,
    temperature::CLUSTER_ID,
];
static EMPTY_CLUSTERS: [u16; 0] = [];

// === Slot 0: Lights (2x 0x0100, mains) ===
static LIGHT_ENDPOINTS: [SimpleDescriptor; 2] = [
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
static LIGHT_BASIC: BasicServer = BasicServer {
    zcl_version: 8,
    application_version: 1,
    stack_version: 0,
    hw_version: 1,
    manufacturer_name: "CrabLogic",
    model_identifier: "Zigbee-Lights",
    power_source: 0x01,
};
static LIGHT_ID1: IdentifyServer = IdentifyServer::new();
static LIGHT_ID2: IdentifyServer = IdentifyServer::new();
static LIGHT_REP1: ReportingTable<4> = ReportingTable::new();
static LIGHT_REP2: ReportingTable<4> = ReportingTable::new();
static LIGHT_EP1: OnOffServer = OnOffServer::new().with_reporting(&LIGHT_REP1);
static LIGHT_EP2: OnOffServer = OnOffServer::new().with_reporting(&LIGHT_REP2);
static S0_JOINED: AtomicBool = AtomicBool::new(false);
static S0_FORCE: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

// === Slot 1: Smart Plugs (2x 0x0051, mains) ===
static PLUG_ENDPOINTS: [SimpleDescriptor; 2] = [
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
static PLUG_BASIC: BasicServer = BasicServer {
    zcl_version: 8,
    application_version: 1,
    stack_version: 0,
    hw_version: 1,
    manufacturer_name: "CrabLogic",
    model_identifier: "Zigbee-Plugs",
    power_source: 0x01,
};
static PLUG_ID1: IdentifyServer = IdentifyServer::new();
static PLUG_ID2: IdentifyServer = IdentifyServer::new();
static PLUG_REP1: ReportingTable<4> = ReportingTable::new();
static PLUG_REP2: ReportingTable<4> = ReportingTable::new();
static PLUG_EP1: OnOffServer = OnOffServer::new().with_reporting(&PLUG_REP1);
static PLUG_EP2: OnOffServer = OnOffServer::new().with_reporting(&PLUG_REP2);
static S1_JOINED: AtomicBool = AtomicBool::new(false);
static S1_FORCE: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

// === Slot 2: Temperature Sensors (2x 0x0302, battery) ===
static TEMP_ENDPOINTS: [SimpleDescriptor; 2] = [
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
static TEMP_BASIC: BasicServer = BasicServer {
    zcl_version: 8,
    application_version: 1,
    stack_version: 0,
    hw_version: 1,
    manufacturer_name: "CrabLogic",
    model_identifier: "Zigbee-Temps",
    power_source: 0x03,
};
static TEMP_ID1: IdentifyServer = IdentifyServer::new();
static TEMP_ID2: IdentifyServer = IdentifyServer::new();
static TEMP_REP1: ReportingTable<4> = ReportingTable::new();
static TEMP_REP2: ReportingTable<4> = ReportingTable::new();
static TEMP_EP1: TemperatureMeasurementServer =
    TemperatureMeasurementServer::new(MIN_TEMPERATURE, MAX_TEMPERATURE).with_reporting(&TEMP_REP1);
static TEMP_EP2: TemperatureMeasurementServer =
    TemperatureMeasurementServer::new(MIN_TEMPERATURE, MAX_TEMPERATURE).with_reporting(&TEMP_REP2);
static S2_JOINED: AtomicBool = AtomicBool::new(false);
static S2_FORCE: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

struct LightHandler;
impl ClusterRequestHandler for LightHandler {
    fn handle(&self, request: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
        let b1 = LIGHT_EP1.on_off();
        let b2 = LIGHT_EP2.on_off();
        let reply = match request.dst_endpoint {
            1 => (LIGHT_BASIC, &LIGHT_ID1, &LIGHT_EP1, UnsupportedClusterResponder::new(&ONOFF_CLUSTERS)).handle(request, out),
            2 => (LIGHT_BASIC, &LIGHT_ID2, &LIGHT_EP2, UnsupportedClusterResponder::new(&ONOFF_CLUSTERS)).handle(request, out),
            _ => None,
        };
        if b1 != LIGHT_EP1.on_off() {
            println!("[S0 LIGHT EP1] -> {}", u8::from(LIGHT_EP1.on_off()));
            S0_FORCE[0].store(true, Ordering::Relaxed);
        }
        if b2 != LIGHT_EP2.on_off() {
            println!("[S0 LIGHT EP2] -> {}", u8::from(LIGHT_EP2.on_off()));
            S0_FORCE[1].store(true, Ordering::Relaxed);
        }
        reply
    }
}

struct PlugHandler;
impl ClusterRequestHandler for PlugHandler {
    fn handle(&self, request: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
        let b1 = PLUG_EP1.on_off();
        let b2 = PLUG_EP2.on_off();
        let reply = match request.dst_endpoint {
            1 => (PLUG_BASIC, &PLUG_ID1, &PLUG_EP1, UnsupportedClusterResponder::new(&ONOFF_CLUSTERS)).handle(request, out),
            2 => (PLUG_BASIC, &PLUG_ID2, &PLUG_EP2, UnsupportedClusterResponder::new(&ONOFF_CLUSTERS)).handle(request, out),
            _ => None,
        };
        if b1 != PLUG_EP1.on_off() {
            println!("[S1 PLUG EP1] -> {}", u8::from(PLUG_EP1.on_off()));
            S1_FORCE[0].store(true, Ordering::Relaxed);
        }
        if b2 != PLUG_EP2.on_off() {
            println!("[S1 PLUG EP2] -> {}", u8::from(PLUG_EP2.on_off()));
            S1_FORCE[1].store(true, Ordering::Relaxed);
        }
        reply
    }
}

struct TempHandler;
impl ClusterRequestHandler for TempHandler {
    fn handle(&self, request: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
        match request.dst_endpoint {
            1 => (TEMP_BASIC, &TEMP_ID1, &TEMP_EP1, UnsupportedClusterResponder::new(&TEMP_CLUSTERS)).handle(request, out),
            2 => (TEMP_BASIC, &TEMP_ID2, &TEMP_EP2, UnsupportedClusterResponder::new(&TEMP_CLUSTERS)).handle(request, out),
            _ => None,
        }
    }
}

type ZigbeeFlash = zigbee::storage::FlashStorage<SharedFlash<'static>>;
type LightStack = zigbee::Stack<'static, VirtualRadio, Delay, LightHandler, ZigbeeFlash>;
type PlugStack = zigbee::Stack<'static, VirtualRadio, Delay, PlugHandler, ZigbeeFlash>;
type TempStack = zigbee::Stack<'static, VirtualRadio, Delay, TempHandler, ZigbeeFlash>;

static SHARED_FLASH: StaticCell<RefCell<FlashStorage<'static>>> = StaticCell::new();
static RADIO_MUX: StaticCell<RadioManager> = StaticCell::new();
static S0_STACK: StaticCell<LightStack> = StaticCell::new();
static S1_STACK: StaticCell<PlugStack> = StaticCell::new();
static S2_STACK: StaticCell<TempStack> = StaticCell::new();

fn stack_config(endpoints: &'static [SimpleDescriptor<'static>]) -> StackConfig<'static> {
    StackConfig::new(
        NetworkConfig {
            extended_pan_id: IeeeAddress(EXTENDED_PAN_ID),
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

fn print_slot(slot: usize, name: &str, joined: bool) {
    let nib = nib::get_ref_slot(slot);
    let aib = aib::get_ref_slot(slot);
    println!(
        "[S{} {}] joined={} ieee={:#018x} addr={:#06x} pan={:#06x} ch={} nwk={} link={}",
        slot,
        name,
        joined,
        nib.ieee_address().0,
        nib.network_address(),
        nib.panid(),
        nib.channel_in_use(),
        !nib.security_material_set().is_empty(),
        !aib.device_key_pair_set().is_empty(),
    );
}

fn print_status() {
    print_slot(0, "LIGHTS", S0_JOINED.load(Ordering::Relaxed));
    print_slot(1, "PLUGS ", S1_JOINED.load(Ordering::Relaxed));
    print_slot(2, "TEMPS ", S2_JOINED.load(Ordering::Relaxed));
    println!(
        "[VALUES] L=({}, {}) P=({}, {}) T=({}, {})",
        u8::from(LIGHT_EP1.on_off()),
        u8::from(LIGHT_EP2.on_off()),
        u8::from(PLUG_EP1.on_off()),
        u8::from(PLUG_EP2.on_off()),
        TEMP_EP1.measured_value(),
        TEMP_EP2.measured_value(),
    );
}

fn print_help() {
    println!("Commands: help | status | l <1|2> <0|1> | p <1|2> <0|1> | t <1|2> <cdeg> | reset <0|1|2|all>");
}

async fn send_on_off<H: ClusterRequestHandler>(
    tag: &str,
    stack: &'static zigbee::Stack<'static, VirtualRadio, Delay, H, ZigbeeFlash>,
    ep: u8,
    val: bool,
    seq: u8,
) -> bool {
    let mut buf = [0u8; 32];
    let Ok(report) = AttributeReportBuilder::new(&mut buf, seq)
        .and_then(|f| f.push(&on_off::ON_OFF, val))
        .and_then(AttributeReportBuilder::finish)
    else {
        return false;
    };
    match stack
        .device()
        .send_attribute_report(
            ZclReportTarget {
                dst_short: ShortAddress::COORDINATOR.0,
                src_endpoint: ep,
                dst_endpoint: COORDINATOR_ENDPOINT,
                profile_id: profile::HOME_AUTOMATION,
            },
            report,
            &mut Delay,
        )
        .await
    {
        Ok(c) if c.status == ApsdeSapConfirmStatus::Success => {
            println!("[{} EP{}] on={} (seq={})", tag, ep, u8::from(val), seq);
            true
        }
        _ => false,
    }
}

async fn send_temp(stack: &'static TempStack, ep: u8, val: i16, seq: u8) -> bool {
    let mut buf = [0u8; 32];
    let Ok(report) = AttributeReportBuilder::new(&mut buf, seq)
        .and_then(|f| f.push(&temperature::MEASURED_VALUE, Int16(val)))
        .and_then(AttributeReportBuilder::finish)
    else {
        return false;
    };
    match stack
        .device()
        .send_attribute_report(
            ZclReportTarget {
                dst_short: ShortAddress::COORDINATOR.0,
                src_endpoint: ep,
                dst_endpoint: COORDINATOR_ENDPOINT,
                profile_id: profile::HOME_AUTOMATION,
            },
            report,
            &mut Delay,
        )
        .await
    {
        Ok(c) if c.status == ApsdeSapConfirmStatus::Success => {
            println!("[S2 TEMP EP{}] temp={} (seq={})", ep, val, seq);
            true
        }
        _ => false,
    }
}

#[embassy_executor::task]
async fn s0_task(stack: &'static LightStack) {
    let r = stack.run().await;
    S0_JOINED.store(false, Ordering::Relaxed);
    println!("[S0 LIGHTS] stopped: {:?}", r);
}

#[embassy_executor::task]
async fn s1_task(stack: &'static PlugStack) {
    Timer::after_millis(1200).await;
    let r = stack.run().await;
    S1_JOINED.store(false, Ordering::Relaxed);
    println!("[S1 PLUGS] stopped: {:?}", r);
}

#[embassy_executor::task]
async fn s2_task(stack: &'static TempStack) {
    Timer::after_millis(2400).await;
    let r = stack.run().await;
    S2_JOINED.store(false, Ordering::Relaxed);
    println!("[S2 TEMPS] stopped: {:?}", r);
}

#[embassy_executor::task]
async fn s0_report_task(stack: &'static LightStack) {
    stack.wait_until_joined().await;
    S0_JOINED.store(true, Ordering::Relaxed);
    print_slot(0, "LIGHTS", true);
    let (c, a) = (on_off::CLUSTER.id(), on_off::ON_OFF.id());
    let (mut seq, mut now, mut last) = (0u8, 0u32, [0u32; 2]);
    let servers = [&LIGHT_EP1, &LIGHT_EP2];
    let reps = [&LIGHT_REP1, &LIGHT_REP2];
    loop {
        Timer::after_secs(1).await;
        now += 1;
        if nib::get_ref_slot(0).security_material_set().is_empty() {
            S0_JOINED.store(false, Ordering::Relaxed);
            continue;
        }
        for i in 0..2 {
            let v = servers[i].on_off();
            let due = S0_FORCE[i].swap(false, Ordering::Relaxed)
                || if reps[i].configuration(c, a).is_some() {
                    reps[i].should_report(c, a, now, i64::from(u8::from(v)))
                } else {
                    now.saturating_sub(last[i]) >= DEFAULT_REPORT_INTERVAL_SECS
                };
            if due {
                seq = seq.wrapping_add(1);
                if send_on_off("S0 LIGHT", stack, (i + 1) as u8, v, seq).await {
                    reps[i].reported(c, a, now, i64::from(u8::from(v)));
                    last[i] = now;
                }
            }
        }
    }
}

#[embassy_executor::task]
async fn s1_report_task(stack: &'static PlugStack) {
    stack.wait_until_joined().await;
    S1_JOINED.store(true, Ordering::Relaxed);
    print_slot(1, "PLUGS ", true);
    let (c, a) = (on_off::CLUSTER.id(), on_off::ON_OFF.id());
    let (mut seq, mut now, mut last) = (0u8, 0u32, [0u32; 2]);
    let servers = [&PLUG_EP1, &PLUG_EP2];
    let reps = [&PLUG_REP1, &PLUG_REP2];
    loop {
        Timer::after_secs(1).await;
        now += 1;
        if nib::get_ref_slot(1).security_material_set().is_empty() {
            S1_JOINED.store(false, Ordering::Relaxed);
            continue;
        }
        for i in 0..2 {
            let v = servers[i].on_off();
            let due = S1_FORCE[i].swap(false, Ordering::Relaxed)
                || if reps[i].configuration(c, a).is_some() {
                    reps[i].should_report(c, a, now, i64::from(u8::from(v)))
                } else {
                    now.saturating_sub(last[i]) >= DEFAULT_REPORT_INTERVAL_SECS
                };
            if due {
                seq = seq.wrapping_add(1);
                if send_on_off("S1 PLUG", stack, (i + 1) as u8, v, seq).await {
                    reps[i].reported(c, a, now, i64::from(u8::from(v)));
                    last[i] = now;
                }
            }
        }
    }
}

#[embassy_executor::task]
async fn s2_report_task(stack: &'static TempStack) {
    stack.wait_until_joined().await;
    S2_JOINED.store(true, Ordering::Relaxed);
    print_slot(2, "TEMPS ", true);
    let (c, a) = (temperature::CLUSTER.id(), temperature::MEASURED_VALUE.id());
    let (mut seq, mut now, mut last) = (0u8, 0u32, [0u32; 2]);
    let servers = [&TEMP_EP1, &TEMP_EP2];
    let reps = [&TEMP_REP1, &TEMP_REP2];
    loop {
        Timer::after_secs(1).await;
        now += 1;
        if nib::get_ref_slot(2).security_material_set().is_empty() {
            S2_JOINED.store(false, Ordering::Relaxed);
            continue;
        }
        for i in 0..2 {
            let v = servers[i].measured_value();
            let due = S2_FORCE[i].swap(false, Ordering::Relaxed)
                || if reps[i].configuration(c, a).is_some() {
                    reps[i].should_report(c, a, now, i64::from(v))
                } else {
                    now.saturating_sub(last[i]) >= DEFAULT_REPORT_INTERVAL_SECS
                };
            if due {
                seq = seq.wrapping_add(1);
                if send_temp(stack, (i + 1) as u8, v, seq).await {
                    reps[i].reported(c, a, now, i64::from(v));
                    last[i] = now;
                }
            }
        }
    }
}

#[embassy_executor::task]
async fn usb_cmd_task(
    mut usb: UsbSerialJtag<'static, esp_hal::Blocking>,
    s0: &'static LightStack,
    s1: &'static PlugStack,
    s2: &'static TempStack,
) {
    let mut rx_buf = [0u8; 64];
    let mut line: String<128> = String::new();
    loop {
        Timer::after_millis(20).await;
        let count = usb.read_buffered(&mut rx_buf).unwrap_or(0);
        for &b in &rx_buf[..count] {
            if b == b'\r' || b == b'\n' {
                let cmd = line.trim();
                if !cmd.is_empty() {
                    println!("> {}", cmd);
                    match cmd {
                        "help" => print_help(),
                        "status" => print_status(),
                        "l 1 0" => { LIGHT_EP1.set_on_off(false); S0_FORCE[0].store(true, Ordering::Relaxed); }
                        "l 1 1" => { LIGHT_EP1.set_on_off(true); S0_FORCE[0].store(true, Ordering::Relaxed); }
                        "l 2 0" => { LIGHT_EP2.set_on_off(false); S0_FORCE[1].store(true, Ordering::Relaxed); }
                        "l 2 1" => { LIGHT_EP2.set_on_off(true); S0_FORCE[1].store(true, Ordering::Relaxed); }
                        "p 1 0" => { PLUG_EP1.set_on_off(false); S1_FORCE[0].store(true, Ordering::Relaxed); }
                        "p 1 1" => { PLUG_EP1.set_on_off(true); S1_FORCE[0].store(true, Ordering::Relaxed); }
                        "p 2 0" => { PLUG_EP2.set_on_off(false); S1_FORCE[1].store(true, Ordering::Relaxed); }
                        "p 2 1" => { PLUG_EP2.set_on_off(true); S1_FORCE[1].store(true, Ordering::Relaxed); }
                        "reset 0" => { s0.forget_network().await; Timer::after_millis(200).await; esp_hal::system::software_reset(); }
                        "reset 1" => { s1.forget_network().await; Timer::after_millis(200).await; esp_hal::system::software_reset(); }
                        "reset 2" => { s2.forget_network().await; Timer::after_millis(200).await; esp_hal::system::software_reset(); }
                        "reset all" => {
                            s0.forget_network().await;
                            s1.forget_network().await;
                            s2.forget_network().await;
                            Timer::after_millis(200).await;
                            esp_hal::system::software_reset();
                        }
                        _ if cmd.starts_with("t 1 ") => {
                            if let Ok(v) = cmd[4..].trim().parse::<i16>() {
                                TEMP_EP1.set_measured_value(v);
                                S2_FORCE[0].store(true, Ordering::Relaxed);
                            }
                        }
                        _ if cmd.starts_with("t 2 ") => {
                            if let Ok(v) = cmd[4..].trim().parse::<i16>() {
                                TEMP_EP2.set_measured_value(v);
                                S2_FORCE[1].store(true, Ordering::Relaxed);
                            }
                        }
                        _ => print_help(),
                    }
                    line.clear();
                }
            } else if b.is_ascii() {
                let _ = line.push(b as char);
            }
        }
    }
}

#[esp_rtos::main]
async fn main(spawner: embassy_executor::Spawner) -> ! {
    esp_println::logger::init_logger_from_env();
    let peripherals = esp_hal::init(esp_hal::Config::default());
    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0);
    esp_alloc::heap_allocator!(size: 64 * 1024);

    println!("=== CrabLogic zigbee-rs-lab HYBRID (S0=2xLight, S1=2xPlug, S2=2xTemp) ===");
    print_help();

    let usb = UsbSerialJtag::new(
        peripherals.USB_DEVICE,
        peripherals.GPIO13,
        peripherals.GPIO12,
        UsbConfig::default(),
    )
    .expect("usb");

    let raw_flash = SHARED_FLASH.init(RefCell::new(FlashStorage::new(peripherals.FLASH)));
    let st0 = zigbee::storage::FlashStorage::new_in_slot(SharedFlash::new(raw_flash), FLASH_RANGE_S0, 0).await;
    let st1 = zigbee::storage::FlashStorage::new_in_slot(SharedFlash::new(raw_flash), FLASH_RANGE_S1, 1).await;
    let st2 = zigbee::storage::FlashStorage::new_in_slot(SharedFlash::new(raw_flash), FLASH_RANGE_S2, 2).await;

    let ieee802154 = Ieee802154::new(peripherals.IEEE802154).expect("802.15.4");
    let hw_driver = Ieee802154Driver::new(ieee802154, esp_radio::ieee802154::Config::default());
    let mux: &'static RadioManager = RADIO_MUX.init(RadioManager::new(hw_driver));
    mux.print_addresses();

    TEMP_EP1.set_measured_value(2250);
    TEMP_EP2.set_measured_value(2400);

    let s0 = S0_STACK.init(LightStack::new_in_slot(Mlme::new(mux.virtual_radio(0)), Delay, stack_config(&LIGHT_ENDPOINTS), LightHandler, st0, 0));
    let s1 = S1_STACK.init(PlugStack::new_in_slot(Mlme::new(mux.virtual_radio(1)), Delay, stack_config(&PLUG_ENDPOINTS), PlugHandler, st1, 1));
    let s2 = S2_STACK.init(TempStack::new_in_slot(Mlme::new(mux.virtual_radio(2)), Delay, stack_config(&TEMP_ENDPOINTS), TempHandler, st2, 2));

    print_status();

    spawner.spawn(s0_task(s0).expect("s0_task"));
    spawner.spawn(s1_task(s1).expect("s1_task"));
    spawner.spawn(s2_task(s2).expect("s2_task"));
    spawner.spawn(s0_report_task(s0).expect("s0_report_task"));
    spawner.spawn(s1_report_task(s1).expect("s1_report_task"));
    spawner.spawn(s2_report_task(s2).expect("s2_report_task"));
    spawner.spawn(usb_cmd_task(usb, s0, s1, s2).expect("usb_cmd_task"));

    // Observe the three independent tasks without changing their start times.
    // Never log key material or raw security frames.
    let mut last = [("", 0u8, (0u8, None::<u8>), false, 0u32); 3];
    loop {
        Timer::after_millis(50).await;
        macro_rules! trace_slot {
            ($idx:expr, $stack:expr) => {{
                let bdb = $stack.bdb();
                let state = (bdb.stage(), bdb.verify_sent(), bdb.confirm_result(),
                             $stack.commissioned(), $stack.device().dropped_poll_frames());
                let (stage, sent, (attempt, status), ready, dropped) = state;
                let prev = last[$idx];
                if stage != prev.0 {
                    println!("[LAB S{}] stage={}", $idx, stage);
                }
                if sent != prev.1 && sent != 0 {
                    println!("[LAB S{}] VERIFY-KEY sent attempt={}", $idx, sent);
                }
                if state.2 != prev.2 && attempt != 0 {
                    match status {
                        Some(code) => println!("[LAB S{}] CONFIRM-KEY attempt={} status={:#04x}", $idx, attempt, code),
                        None => println!("[LAB S{}] CONFIRM-KEY attempt={} timeout", $idx, attempt),
                    }
                }
                if ready != prev.3 || dropped != prev.4 {
                    println!("[LAB S{}] commissioned={} addr={:#06x} dropped={}",
                        $idx, ready, nib::get_ref_slot($idx).network_address(), dropped);
                }
                last[$idx] = state;
            }};
        }
        trace_slot!(0, s0);
        trace_slot!(1, s1);
        trace_slot!(2, s2);
    }
}
