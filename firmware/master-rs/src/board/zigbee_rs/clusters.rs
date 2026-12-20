//! Lightweight ZCL cluster servers for CrabLogic `zigbee-rs` virtual devices.
//!
//! Covers clusters not implemented as servers in upstream `zigbee-cluster-library`:
//! - Relative Humidity Measurement (`0x0405`)
//! - Illuminance Measurement (`0x0400`)
//! - Occupancy Sensing (`0x0406`)
//! - IAS Zone (`0x0500`, contact switch `ZoneType = 0x0015`)
//! - Thermostat (`0x0201`, local temp + heating/cooling setpoints + system mode)
//! - Electrical Measurement (`0x0B04`, RMS voltage/current + active power)

use core::sync::atomic::{AtomicBool, AtomicI16, AtomicU8, AtomicU16, Ordering};

use zigbee::zdo::{ClusterReply, ClusterRequest, ClusterRequestHandler};
use zigbee_cluster_library::frame::Status;
use zigbee_cluster_library::reporting::AttributeReporting;
use zigbee_cluster_library::server::{ClusterCommand, ClusterServer, CommandOutcome};
use zigbee_cluster_library::types::bitmaps::{Bitmap8, Bitmap16, ZclBitmap8, ZclBitmap16};
use zigbee_cluster_library::types::descriptors::{
    AttrInfo, Attribute, Cluster, ReadOnly, ReadWrite, Reportable,
};
use zigbee_cluster_library::types::enums::{Enum8, Enum16, ZclEnum8, ZclEnum16};
use zigbee_cluster_library::types::ids::{AttributeId, ClusterId, TypeId};
use zigbee_cluster_library::types::integers::{Int16, Uint8, Uint16};

// --- Raw enum/bitmap wrappers ---

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RawMap8(pub u8);
impl ZclBitmap8 for RawMap8 {
    fn from_bits(bits: u8) -> Self { Self(bits) }
    fn into_bits(self) -> u8 { self.0 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RawMap16(pub u16);
impl ZclBitmap16 for RawMap16 {
    fn from_bits(bits: u16) -> Self { Self(bits) }
    fn into_bits(self) -> u16 { self.0 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RawEnum8(pub u8);
impl ZclEnum8 for RawEnum8 {
    fn from_raw(raw: u8) -> Option<Self> { Some(Self(raw)) }
    fn into_raw(self) -> u8 { self.0 }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RawEnum16(pub u16);
impl ZclEnum16 for RawEnum16 {
    fn from_raw(raw: u16) -> Option<Self> { Some(Self(raw)) }
    fn into_raw(self) -> u16 { self.0 }
}

// --- 1. Relative Humidity Measurement (0x0405) ---

pub mod humidity {
    use super::*;
    pub const CLUSTER: Cluster = Cluster::new(ClusterId(0x0405), "HumidityMeasurement");
    pub const CLUSTER_ID: u16 = 0x0405;
    pub const MEASURED_VALUE: Attribute<Uint16, ReadOnly, Reportable> =
        CLUSTER.attribute(AttributeId(0x0000), "MeasuredValue");
    pub const MIN_MEASURED_VALUE: Attribute<Uint16> =
        CLUSTER.attribute(AttributeId(0x0001), "MinMeasuredValue");
    pub const MAX_MEASURED_VALUE: Attribute<Uint16> =
        CLUSTER.attribute(AttributeId(0x0002), "MaxMeasuredValue");
    const ATTRS: &[AttrInfo] = &[
        MEASURED_VALUE.attr_info(),
        MIN_MEASURED_VALUE.attr_info(),
        MAX_MEASURED_VALUE.attr_info(),
    ];

    pub struct HumidityServer<'a> {
        value: AtomicU16,
        reporting: Option<&'a dyn AttributeReporting>,
    }
    impl<'a> HumidityServer<'a> {
        pub const fn new() -> Self {
            Self { value: AtomicU16::new(0xFFFF), reporting: None }
        }
        pub const fn with_reporting(mut self, store: &'a dyn AttributeReporting) -> Self {
            self.reporting = Some(store);
            self
        }
        pub fn set_measured_value(&self, v: u16) {
            self.value.store(v.min(10000), Ordering::Relaxed);
        }
    }
    impl ClusterServer for HumidityServer<'_> {
        fn cluster(&self) -> Cluster { CLUSTER }
        fn attributes(&self) -> &'static [AttrInfo] { ATTRS }
        fn encode_value(&self, id: AttributeId, out: &mut [u8], offset: &mut usize) -> Status {
            let r = match id.0 {
                0x0000 => MEASURED_VALUE.encode(Uint16(self.value.load(Ordering::Relaxed)), out, offset),
                0x0001 => MIN_MEASURED_VALUE.encode(Uint16(0), out, offset),
                0x0002 => MAX_MEASURED_VALUE.encode(Uint16(10000), out, offset),
                _ => return Status::UnsupportedAttribute,
            };
            r.map_or(Status::InsufficientSpace, |_| Status::Success)
        }
        fn reporting(&self) -> Option<&dyn AttributeReporting> { self.reporting }
    }
    impl ClusterRequestHandler for HumidityServer<'_> {
        fn handle(&self, req: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
            self.handle_request(req, out)
        }
    }
}

// --- 2. Illuminance Measurement (0x0400) ---

pub mod illuminance {
    use super::*;
    pub const CLUSTER: Cluster = Cluster::new(ClusterId(0x0400), "IlluminanceMeasurement");
    pub const CLUSTER_ID: u16 = 0x0400;
    pub const MEASURED_VALUE: Attribute<Uint16, ReadOnly, Reportable> =
        CLUSTER.attribute(AttributeId(0x0000), "MeasuredValue");
    pub const MIN_MEASURED_VALUE: Attribute<Uint16> =
        CLUSTER.attribute(AttributeId(0x0001), "MinMeasuredValue");
    pub const MAX_MEASURED_VALUE: Attribute<Uint16> =
        CLUSTER.attribute(AttributeId(0x0002), "MaxMeasuredValue");
    const ATTRS: &[AttrInfo] = &[
        MEASURED_VALUE.attr_info(),
        MIN_MEASURED_VALUE.attr_info(),
        MAX_MEASURED_VALUE.attr_info(),
    ];

    /// Converts lux (0..=65535) to ZCL Illuminance `MeasuredValue` (`10000 * log10(lux) + 1`).
    pub fn lux_to_zcl(lux: u32) -> u16 {
        if lux == 0 {
            return 0;
        }
        let v = (10000.0 * (lux as f32).log10() + 1.0) as i32;
        v.clamp(1, 0xFFFE) as u16
    }

    pub struct IlluminanceServer<'a> {
        value: AtomicU16,
        reporting: Option<&'a dyn AttributeReporting>,
    }
    impl<'a> IlluminanceServer<'a> {
        pub const fn new() -> Self {
            Self { value: AtomicU16::new(0), reporting: None }
        }
        pub const fn with_reporting(mut self, store: &'a dyn AttributeReporting) -> Self {
            self.reporting = Some(store);
            self
        }
        pub fn set_lux(&self, lux: u32) {
            self.value.store(lux_to_zcl(lux), Ordering::Relaxed);
        }
    }
    impl ClusterServer for IlluminanceServer<'_> {
        fn cluster(&self) -> Cluster { CLUSTER }
        fn attributes(&self) -> &'static [AttrInfo] { ATTRS }
        fn encode_value(&self, id: AttributeId, out: &mut [u8], offset: &mut usize) -> Status {
            let r = match id.0 {
                0x0000 => MEASURED_VALUE.encode(Uint16(self.value.load(Ordering::Relaxed)), out, offset),
                0x0001 => MIN_MEASURED_VALUE.encode(Uint16(1), out, offset),
                0x0002 => MAX_MEASURED_VALUE.encode(Uint16(0xFFFE), out, offset),
                _ => return Status::UnsupportedAttribute,
            };
            r.map_or(Status::InsufficientSpace, |_| Status::Success)
        }
        fn reporting(&self) -> Option<&dyn AttributeReporting> { self.reporting }
    }
    impl ClusterRequestHandler for IlluminanceServer<'_> {
        fn handle(&self, req: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
            self.handle_request(req, out)
        }
    }
}

// --- 3. Occupancy Sensing (0x0406) ---

pub mod occupancy {
    use super::*;
    pub const CLUSTER: Cluster = Cluster::new(ClusterId(0x0406), "OccupancySensing");
    pub const CLUSTER_ID: u16 = 0x0406;
    pub const OCCUPANCY: Attribute<Bitmap8<RawMap8>, ReadOnly, Reportable> =
        CLUSTER.attribute(AttributeId(0x0000), "Occupancy");
    pub const SENSOR_TYPE: Attribute<Enum8<RawEnum8>> =
        CLUSTER.attribute(AttributeId(0x0001), "OccupancySensorType");
    const ATTRS: &[AttrInfo] = &[OCCUPANCY.attr_info(), SENSOR_TYPE.attr_info()];

    pub struct OccupancyServer<'a> {
        occupied: AtomicBool,
        reporting: Option<&'a dyn AttributeReporting>,
    }
    impl<'a> OccupancyServer<'a> {
        pub const fn new() -> Self {
            Self { occupied: AtomicBool::new(false), reporting: None }
        }
        pub const fn with_reporting(mut self, store: &'a dyn AttributeReporting) -> Self {
            self.reporting = Some(store);
            self
        }
        pub fn set_occupied(&self, v: bool) {
            self.occupied.store(v, Ordering::Relaxed);
        }
    }
    impl ClusterServer for OccupancyServer<'_> {
        fn cluster(&self) -> Cluster { CLUSTER }
        fn attributes(&self) -> &'static [AttrInfo] { ATTRS }
        fn encode_value(&self, id: AttributeId, out: &mut [u8], offset: &mut usize) -> Status {
            let r = match id.0 {
                0x0000 => {
                    let bits = u8::from(self.occupied.load(Ordering::Relaxed));
                    OCCUPANCY.encode(RawMap8(bits), out, offset)
                }
                0x0001 => SENSOR_TYPE.encode(RawEnum8(0), out, offset), // PIR
                _ => return Status::UnsupportedAttribute,
            };
            r.map_or(Status::InsufficientSpace, |_| Status::Success)
        }
        fn reporting(&self) -> Option<&dyn AttributeReporting> { self.reporting }
    }
    impl ClusterRequestHandler for OccupancyServer<'_> {
        fn handle(&self, req: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
            self.handle_request(req, out)
        }
    }
}

// --- 4. IAS Zone (0x0500) — Door/Window Contact Switch (ZoneType = 0x0015) ---

pub mod ias_zone {
    use super::*;
    pub const CLUSTER: Cluster = Cluster::new(ClusterId(0x0500), "IasZone");
    pub const CLUSTER_ID: u16 = 0x0500;
    pub const ZONE_STATE: Attribute<Enum8<RawEnum8>> =
        CLUSTER.attribute(AttributeId(0x0000), "ZoneState");
    pub const ZONE_TYPE: Attribute<Enum16<RawEnum16>> =
        CLUSTER.attribute(AttributeId(0x0001), "ZoneType");
    pub const ZONE_STATUS: Attribute<Bitmap16<RawMap16>, ReadOnly, Reportable> =
        CLUSTER.attribute(AttributeId(0x0002), "ZoneStatus");
    pub const ZONE_ID: Attribute<Uint8> = CLUSTER.attribute(AttributeId(0x0011), "ZoneId");
    const ATTRS: &[AttrInfo] = &[
        ZONE_STATE.attr_info(),
        ZONE_TYPE.attr_info(),
        ZONE_STATUS.attr_info(),
        ZONE_ID.attr_info(),
    ];

    pub struct IasZoneServer {
        open: AtomicBool,
        enrolled: AtomicBool,
        zone_id: AtomicU8,
    }
    impl IasZoneServer {
        pub const fn new() -> Self {
            Self {
                open: AtomicBool::new(false),
                enrolled: AtomicBool::new(false),
                zone_id: AtomicU8::new(0xFF),
            }
        }
        pub fn set_open(&self, v: bool) {
            self.open.store(v, Ordering::Relaxed);
        }
        pub fn is_open(&self) -> bool {
            self.open.load(Ordering::Relaxed)
        }
        pub fn zone_id(&self) -> u8 {
            self.zone_id.load(Ordering::Relaxed)
        }
        pub fn enrolled(&self) -> bool {
            self.enrolled.load(Ordering::Relaxed)
        }
    }
    impl ClusterServer for IasZoneServer {
        fn cluster(&self) -> Cluster { CLUSTER }
        fn attributes(&self) -> &'static [AttrInfo] { ATTRS }
        fn encode_value(&self, id: AttributeId, out: &mut [u8], offset: &mut usize) -> Status {
            let r = match id.0 {
                0x0000 => ZONE_STATE.encode(RawEnum8(u8::from(self.enrolled.load(Ordering::Relaxed))), out, offset),
                0x0001 => ZONE_TYPE.encode(RawEnum16(0x0015), out, offset), // contact switch
                0x0002 => ZONE_STATUS.encode(RawMap16(u16::from(self.open.load(Ordering::Relaxed))), out, offset),
                0x0011 => ZONE_ID.encode(Uint8(self.zone_id.load(Ordering::Relaxed)), out, offset),
                _ => return Status::UnsupportedAttribute,
            };
            r.map_or(Status::InsufficientSpace, |_| Status::Success)
        }
        fn decode_value(&self, id: AttributeId, _type_id: TypeId, bytes: &[u8], offset: &mut usize) -> Status {
            if id.0 == 0x0010 && bytes.len().saturating_sub(*offset) >= 8 {
                *offset += 8;
                Status::Success
            } else {
                Status::UnsupportedAttribute
            }
        }
        fn command(&self, cmd: ClusterCommand<'_>, _out: &mut [u8]) -> CommandOutcome {
            if cmd.id.0 == 0x00 && cmd.data.len() >= 2 {
                // Zone Enroll Response: [status, zone_id]
                if cmd.data[0] == 0x00 {
                    self.zone_id.store(cmd.data[1], Ordering::Relaxed);
                    self.enrolled.store(true, Ordering::Relaxed);
                }
                CommandOutcome::Status(Status::Success)
            } else {
                CommandOutcome::Status(Status::UnsupCommand)
            }
        }
    }
    impl ClusterRequestHandler for IasZoneServer {
        fn handle(&self, req: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
            self.handle_request(req, out)
        }
    }
}

// --- 5. Thermostat (0x0201) ---

pub mod thermostat {
    use super::*;
    pub const CLUSTER: Cluster = Cluster::new(ClusterId(0x0201), "Thermostat");
    pub const CLUSTER_ID: u16 = 0x0201;
    pub const LOCAL_TEMP: Attribute<Int16, ReadOnly, Reportable> =
        CLUSTER.attribute(AttributeId(0x0000), "LocalTemperature");
    pub const ABS_MIN_HEAT: Attribute<Int16> =
        CLUSTER.attribute(AttributeId(0x0003), "AbsMinHeatSetpointLimit");
    pub const ABS_MAX_HEAT: Attribute<Int16> =
        CLUSTER.attribute(AttributeId(0x0004), "AbsMaxHeatSetpointLimit");
    pub const OCCUPIED_COOLING: Attribute<Int16, ReadWrite, Reportable> =
        CLUSTER.attribute(AttributeId(0x0011), "OccupiedCoolingSetpoint");
    pub const OCCUPIED_HEATING: Attribute<Int16, ReadWrite, Reportable> =
        CLUSTER.attribute(AttributeId(0x0012), "OccupiedHeatingSetpoint");
    pub const MIN_HEAT: Attribute<Int16, ReadWrite> =
        CLUSTER.attribute(AttributeId(0x0015), "MinHeatSetpointLimit");
    pub const MAX_HEAT: Attribute<Int16, ReadWrite> =
        CLUSTER.attribute(AttributeId(0x0016), "MaxHeatSetpointLimit");
    pub const CONTROL_SEQ: Attribute<Enum8<RawEnum8>, ReadWrite> =
        CLUSTER.attribute(AttributeId(0x001B), "ControlSequenceOfOperation");
    pub const SYSTEM_MODE: Attribute<Enum8<RawEnum8>, ReadWrite, Reportable> =
        CLUSTER.attribute(AttributeId(0x001C), "SystemMode");
    const ATTRS: &[AttrInfo] = &[
        LOCAL_TEMP.attr_info(),
        ABS_MIN_HEAT.attr_info(),
        ABS_MAX_HEAT.attr_info(),
        OCCUPIED_COOLING.attr_info(),
        OCCUPIED_HEATING.attr_info(),
        MIN_HEAT.attr_info(),
        MAX_HEAT.attr_info(),
        CONTROL_SEQ.attr_info(),
        SYSTEM_MODE.attr_info(),
    ];

    pub struct ThermostatServer<'a> {
        local_temp: AtomicI16,
        cooling_sp: AtomicI16,
        heating_sp: AtomicI16,
        min_sp: AtomicI16,
        max_sp: AtomicI16,
        system_mode: AtomicU8,
        changed: AtomicBool,
        reporting: Option<&'a dyn AttributeReporting>,
    }
    impl<'a> ThermostatServer<'a> {
        pub const fn new() -> Self {
            Self {
                local_temp: AtomicI16::new(2200),
                cooling_sp: AtomicI16::new(2600),
                heating_sp: AtomicI16::new(2100),
                min_sp: AtomicI16::new(500),
                max_sp: AtomicI16::new(4000),
                system_mode: AtomicU8::new(4), // Heat
                changed: AtomicBool::new(false),
                reporting: None,
            }
        }
        pub const fn with_reporting(mut self, store: &'a dyn AttributeReporting) -> Self {
            self.reporting = Some(store);
            self
        }
        pub fn set_limits(&self, min_sp: i16, max_sp: i16) {
            let (lo, hi) = if min_sp <= max_sp { (min_sp, max_sp) } else { (max_sp, min_sp) };
            self.min_sp.store(lo, Ordering::Relaxed);
            self.max_sp.store(hi, Ordering::Relaxed);
        }
        fn clamp_sp(&self, v: i16) -> i16 {
            let lo = self.min_sp.load(Ordering::Relaxed);
            let hi = self.max_sp.load(Ordering::Relaxed);
            v.clamp(lo.min(hi), lo.max(hi))
        }
        pub fn set_local_temp(&self, v: i16) {
            self.local_temp.store(v, Ordering::Relaxed);
        }
        pub fn set_heating_sp(&self, v: i16) {
            self.heating_sp.store(self.clamp_sp(v), Ordering::Relaxed);
        }
        pub fn heating_sp(&self) -> i16 {
            self.heating_sp.load(Ordering::Relaxed)
        }
        pub fn set_cooling_sp(&self, v: i16) {
            self.cooling_sp.store(self.clamp_sp(v), Ordering::Relaxed);
        }
        pub fn cooling_sp(&self) -> i16 {
            self.cooling_sp.load(Ordering::Relaxed)
        }
        pub fn set_system_mode(&self, m: u8) {
            self.system_mode.store(m, Ordering::Relaxed);
        }
        pub fn system_mode(&self) -> u8 {
            self.system_mode.load(Ordering::Relaxed)
        }
        pub fn take_changed(&self) -> bool {
            self.changed.swap(false, Ordering::AcqRel)
        }
    }
    impl ClusterServer for ThermostatServer<'_> {
        fn cluster(&self) -> Cluster { CLUSTER }
        fn attributes(&self) -> &'static [AttrInfo] { ATTRS }
        fn encode_value(&self, id: AttributeId, out: &mut [u8], offset: &mut usize) -> Status {
            let r = match id.0 {
                0x0000 => LOCAL_TEMP.encode(Int16(self.local_temp.load(Ordering::Relaxed)), out, offset),
                0x0003 | 0x0015 => MIN_HEAT.encode(Int16(self.min_sp.load(Ordering::Relaxed)), out, offset),
                0x0004 | 0x0016 => MAX_HEAT.encode(Int16(self.max_sp.load(Ordering::Relaxed)), out, offset),
                0x0011 => OCCUPIED_COOLING.encode(Int16(self.cooling_sp.load(Ordering::Relaxed)), out, offset),
                0x0012 => OCCUPIED_HEATING.encode(Int16(self.heating_sp.load(Ordering::Relaxed)), out, offset),
                0x001B => CONTROL_SEQ.encode(RawEnum8(4), out, offset), // CoolingAndHeating
                0x001C => SYSTEM_MODE.encode(RawEnum8(self.system_mode.load(Ordering::Relaxed)), out, offset),
                _ => return Status::UnsupportedAttribute,
            };
            r.map_or(Status::InsufficientSpace, |_| Status::Success)
        }
        fn decode_value(&self, id: AttributeId, _type_id: TypeId, bytes: &[u8], offset: &mut usize) -> Status {
            let data = bytes.get(*offset..).unwrap_or(&[]);
            match (id.0, data) {
                (0x0011, [lo, hi, ..]) => {
                    let v = self.clamp_sp(i16::from_le_bytes([*lo, *hi]));
                    self.cooling_sp.store(v, Ordering::Relaxed);
                    self.heating_sp.store(v, Ordering::Relaxed);
                    self.changed.store(true, Ordering::Release);
                    *offset += 2;
                    Status::Success
                }
                (0x0012, [lo, hi, ..]) => {
                    let v = self.clamp_sp(i16::from_le_bytes([*lo, *hi]));
                    self.heating_sp.store(v, Ordering::Relaxed);
                    self.cooling_sp.store(v, Ordering::Relaxed);
                    self.changed.store(true, Ordering::Release);
                    *offset += 2;
                    Status::Success
                }
                (0x001C, [m, ..]) => {
                    self.system_mode.store(*m, Ordering::Relaxed);
                    self.changed.store(true, Ordering::Release);
                    *offset += 1;
                    Status::Success
                }
                _ => Status::UnsupportedAttribute,
            }
        }
        fn command(&self, cmd: ClusterCommand<'_>, _out: &mut [u8]) -> CommandOutcome {
            // Setpoint Raise/Lower (0x00): [mode, amount_int8_tenths_deg]
            if cmd.id.0 == 0x00 && cmd.data.len() >= 2 {
                let mode = cmd.data[0];
                let delta = (cmd.data[1] as i8) as i16 * 10;
                if mode == 0 || mode == 2 {
                    let v = self.clamp_sp(self.heating_sp.load(Ordering::Relaxed) + delta);
                    self.heating_sp.store(v, Ordering::Relaxed);
                    self.changed.store(true, Ordering::Release);
                }
                if mode == 1 || mode == 2 {
                    let v = self.clamp_sp(self.cooling_sp.load(Ordering::Relaxed) + delta);
                    self.cooling_sp.store(v, Ordering::Relaxed);
                    self.changed.store(true, Ordering::Release);
                }
                CommandOutcome::Status(Status::Success)
            } else {
                CommandOutcome::Status(Status::UnsupCommand)
            }
        }
        fn reporting(&self) -> Option<&dyn AttributeReporting> { self.reporting }
    }
    impl ClusterRequestHandler for ThermostatServer<'_> {
        fn handle(&self, req: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
            self.handle_request(req, out)
        }
    }
}

// --- 6. Electrical Measurement (0x0B04) ---

pub mod electrical {
    use super::*;
    pub const CLUSTER: Cluster = Cluster::new(ClusterId(0x0B04), "ElectricalMeasurement");
    pub const CLUSTER_ID: u16 = 0x0B04;
    pub const RMS_VOLTAGE: Attribute<Uint16, ReadOnly, Reportable> =
        CLUSTER.attribute(AttributeId(0x0505), "RmsVoltage");
    pub const RMS_CURRENT: Attribute<Uint16, ReadOnly, Reportable> =
        CLUSTER.attribute(AttributeId(0x0508), "RmsCurrent");
    pub const ACTIVE_POWER: Attribute<Int16, ReadOnly, Reportable> =
        CLUSTER.attribute(AttributeId(0x050B), "ActivePower");
    const ATTRS: &[AttrInfo] = &[
        RMS_VOLTAGE.attr_info(),
        RMS_CURRENT.attr_info(),
        ACTIVE_POWER.attr_info(),
    ];

    pub struct ElectricalServer<'a> {
        voltage: AtomicU16,
        current: AtomicU16,
        power: AtomicI16,
        reporting: Option<&'a dyn AttributeReporting>,
    }
    impl<'a> ElectricalServer<'a> {
        pub const fn new() -> Self {
            Self {
                voltage: AtomicU16::new(230),
                current: AtomicU16::new(0),
                power: AtomicI16::new(0),
                reporting: None,
            }
        }
        pub const fn with_reporting(mut self, store: &'a dyn AttributeReporting) -> Self {
            self.reporting = Some(store);
            self
        }
        pub fn set_power_w(&self, w: i16) {
            self.power.store(w, Ordering::Relaxed);
        }
        pub fn set_voltage_v(&self, v: u16) {
            self.voltage.store(v, Ordering::Relaxed);
        }
        pub fn set_current_ma(&self, ma: u16) {
            self.current.store(ma, Ordering::Relaxed);
        }
    }
    impl ClusterServer for ElectricalServer<'_> {
        fn cluster(&self) -> Cluster { CLUSTER }
        fn attributes(&self) -> &'static [AttrInfo] { ATTRS }
        fn encode_value(&self, id: AttributeId, out: &mut [u8], offset: &mut usize) -> Status {
            let r = match id.0 {
                0x0505 => RMS_VOLTAGE.encode(Uint16(self.voltage.load(Ordering::Relaxed)), out, offset),
                0x0508 => RMS_CURRENT.encode(Uint16(self.current.load(Ordering::Relaxed)), out, offset),
                0x050B => ACTIVE_POWER.encode(Int16(self.power.load(Ordering::Relaxed)), out, offset),
                _ => return Status::UnsupportedAttribute,
            };
            r.map_or(Status::InsufficientSpace, |_| Status::Success)
        }
        fn reporting(&self) -> Option<&dyn AttributeReporting> { self.reporting }
    }
    impl ClusterRequestHandler for ElectricalServer<'_> {
        fn handle(&self, req: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
            self.handle_request(req, out)
        }
    }
}

// --- 7. Multistate Input (0x0012) — Wireless Button (0=long, 1=single, 2=double) ---

pub mod multistate_input {
    use super::*;
    pub const CLUSTER: Cluster = Cluster::new(ClusterId(0x0012), "MultistateInput");
    pub const CLUSTER_ID: u16 = 0x0012;
    pub const NUM_STATES: Attribute<Uint16> =
        CLUSTER.attribute(AttributeId(0x004A), "NumberOfStates");
    pub const PRESENT_VALUE: Attribute<Uint16, ReadOnly, Reportable> =
        CLUSTER.attribute(AttributeId(0x0055), "PresentValue");
    const ATTRS: &[AttrInfo] = &[NUM_STATES.attr_info(), PRESENT_VALUE.attr_info()];

    pub struct MultistateInputServer<'a> {
        value: AtomicU16,
        reporting: Option<&'a dyn AttributeReporting>,
    }
    impl<'a> MultistateInputServer<'a> {
        pub const fn new() -> Self {
            Self { value: AtomicU16::new(0), reporting: None }
        }
        pub const fn with_reporting(mut self, store: &'a dyn AttributeReporting) -> Self {
            self.reporting = Some(store);
            self
        }
        pub fn set_present_value(&self, v: u16) {
            self.value.store(v, Ordering::Relaxed);
        }
    }
    impl ClusterServer for MultistateInputServer<'_> {
        fn cluster(&self) -> Cluster { CLUSTER }
        fn attributes(&self) -> &'static [AttrInfo] { ATTRS }
        fn encode_value(&self, id: AttributeId, out: &mut [u8], offset: &mut usize) -> Status {
            let r = match id.0 {
                0x004A => NUM_STATES.encode(Uint16(3), out, offset),
                0x0055 => PRESENT_VALUE.encode(Uint16(self.value.load(Ordering::Relaxed)), out, offset),
                _ => return Status::UnsupportedAttribute,
            };
            r.map_or(Status::InsufficientSpace, |_| Status::Success)
        }
        fn reporting(&self) -> Option<&dyn AttributeReporting> { self.reporting }
    }
    impl ClusterRequestHandler for MultistateInputServer<'_> {
        fn handle(&self, req: &ClusterRequest<'_>, out: &mut [u8]) -> Option<ClusterReply> {
            self.handle_request(req, out)
        }
    }
}
