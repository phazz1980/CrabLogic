pub mod direct;
pub mod desktop_ota;
pub mod legacy_migration;
pub mod mqtt;
pub mod mqtt_discovery;
pub mod recovery;
pub mod transient_authority;
pub mod transient_frame;
pub mod upload_route;

mod enrollment_nvs;

#[cfg(windows)]
pub mod enrollment;

pub mod mqtt_stream;

pub mod mqtt_relay;
