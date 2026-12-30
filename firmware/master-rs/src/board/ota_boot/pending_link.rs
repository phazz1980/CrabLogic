//! Management-only network for pending boots. Do not mount mapped logic or
//! start the normal network command, MQTT, web or Zigbee tasks. Wi-Fi uses
//! the existing saved settings in RAM. Cold RTC loss fails closed rather
//! than pretending the saved certificate-valid time is current.
#![allow(dead_code)]
use super::{ok, Err, Provision};
use crate::board::{net, ota_tls::SdkTls, recovery_config};
use crab_update::recovery_handoff::RecoveryHandoff;
use esp_idf_svc::{
    hal::peripherals::Peripherals,
    sys as s,
    wifi::{AuthMethod, ClientConfiguration, Configuration, EspWifi},
};
use std::{
    net::Ipv4Addr,
    time::{Duration, Instant},
};

struct ConfigGuard(crab_master_rs::recovery_config::Config);
impl Drop for ConfigGuard {
    #[optimize(size)]
    fn drop(&mut self) {
        // Zero only local owned strings. Zero is valid UTF-8. Never export
        // these values, write them to a new partition, or touch default NVS.
        for secret in [
            &mut self.0.password,
            &mut self.0.ap_password,
            &mut self.0.mqtt_password,
        ] {
            unsafe { secret.as_mut_vec().fill(0) }
        }
    }
}
#[optimize(size)]
fn current_time(floor: u64) -> Result<(), Err> {
    #[cfg(feature = "transient4-production-runtime-test")]
    if !super::trusted_clock::managed() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).map_err(|_| Err::State)?.as_secs();
        return if (1_577_836_800..4_102_444_800).contains(&now) && now >= floor {
            Ok(())
        } else { Err(Err::State) };
    }
    let now = super::clock_ms().ok_or(Err::State)? / 1000;
    if !(1_577_836_800..4_102_444_800).contains(&now) || now < floor {
        return Err(Err::State);
    }
    Ok(())
}
pub(super) struct PendingLink {
    wifi: EspWifi<'static>,
    floor: u64,
}
impl Drop for PendingLink {
    #[optimize(size)]
    fn drop(&mut self) {
        let _ = self.wifi.disconnect();
        let _ = self.wifi.stop();
    }
}
impl PendingLink {
    /// Call on the pending boot owner only after exact provision, journal,
    /// handoff and running image have been checked. No credentials in logs.
    #[optimize(size)]
    #[inline(never)]
    pub(super) fn start(handoff: &RecoveryHandoff,p:&Provision) -> Result<Self, Err> {
        // A signed durable MQTT route may bootstrap time over an open broker
        // after power loss; the board still verifies the independent time key
        // and never starts TLS or normal scan before trusted time is valid.
        let need_time=current_time(handoff.clock_floor).is_err();
        if need_time&&crate::board::ota_tls::MqttRouteGuard::session().is_none(){return Err(Err::State);}
        let (cfg, digest) = recovery_config::load_saved_config().map_err(|_| Err::Integrity)?;
        let cfg = ConfigGuard(cfg);
        if digest != handoff.config_sha256
            || !cfg.0.wifi_complete
            || cfg.0.wifi_mode & 1 == 0
            || cfg.0.ssid.is_empty()
        {
            return Err(Err::Denied);
        }
        unsafe { s::esp_log_level_set(c"wifi".as_ptr(), s::esp_log_level_t_ESP_LOG_NONE) };
        let peripheral = Peripherals::take().map_err(|_| Err::State)?;
        let sysloop = net::sysloop().map_err(|_| Err::Io)?;
        let mut wifi = EspWifi::new(peripheral.modem, sysloop, None).map_err(|_| Err::Io)?;
        ok(unsafe { s::esp_wifi_set_storage(s::wifi_storage_t_WIFI_STORAGE_RAM) })?;
        if cfg.0.prefix != 255 {
            let fixed = Some((
                Ipv4Addr::from(cfg.0.ip),
                Ipv4Addr::from(cfg.0.gateway),
                cfg.0.prefix,
            ));
            wifi.swap_netif_sta(net::sta_netif(fixed).map_err(|_| Err::Io)?)
                .map_err(|_| Err::Io)?;
        }
        let mut wifi_cfg = Configuration::Client(ClientConfiguration {
            ssid: cfg.0.ssid.as_str().try_into().map_err(|_| Err::Bounds)?,
            password: cfg
                .0
                .password
                .as_str()
                .try_into()
                .map_err(|_| Err::Bounds)?,
            auth_method: if cfg.0.password.is_empty() {
                AuthMethod::None
            } else {
                AuthMethod::WPA2Personal
            },
            ..Default::default()
        });
        let configured = wifi.set_configuration(&wifi_cfg).map_err(|_| Err::Io);
        if let Configuration::Client(ref mut c) = wifi_cfg {
            unsafe { c.password.as_mut_vec().fill(0) }
        }
        configured?;
        drop(cfg);
        wifi.start().map_err(|_| Err::Io)?;
        wifi.connect().map_err(|_| Err::Io)?;
        let link = Self {
            wifi,
            floor: handoff.clock_floor,
        };
        let start = Instant::now();
        while !link.wifi.sta_netif().get_ip_info().is_ok_and(|i|!i.ip.is_unspecified()) {
            if start.elapsed() > Duration::from_secs(30) {
                return Err(Err::Io);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if need_time{
            // An already admitted signed transaction may wait for the
            // editor/broker to return after power loss. Every attempt uses a
            // fresh nonce; this never runs on normal scan or a disabled route.
            let mut trusted=false;
            for attempt in 0..6 {
                if let Ok((proof,nonce,elapsed))=crate::board::ota_tls::MqttRouteGuard::cold_time(p){
                    if super::trusted_clock::install_lan(&proof,nonce,elapsed).is_ok() {trusted=true;break;}
                }
                if attempt<5 {std::thread::sleep(Duration::from_secs(5));}
            }
            if !trusted{return Err(Err::Io);}
        }
        current_time(handoff.clock_floor)?;
        Ok(link)
    }
    #[optimize(size)]
    fn ready(&self) -> bool {
        self.wifi
            .sta_netif()
            .get_ip_info()
            .is_ok_and(|i| !i.ip.is_unspecified())
            && current_time(self.floor).is_ok()
    }
    #[optimize(size)]
    pub(super) fn check(&self) -> Result<(), Err> {
        if self.ready() {
            Ok(())
        } else {
            Err(Err::Io)
        }
    }
    #[optimize(size)]
    pub(super) fn nonce(&self) -> Result<[u8; 32], Err> {
        if !self.ready() {
            return Err(Err::Io);
        }
        let mut b = [0; 32];
        unsafe { s::esp_fill_random(b.as_mut_ptr().cast(), b.len()) };
        if b == [0; 32] {
            return Err(Err::Integrity);
        }
        Ok(b)
    }
    #[optimize(size)]
    pub(super) fn connect(&self, p: &Provision) -> Result<SdkTls, Err> {
        if !self.ready() {
            return Err(Err::Io);
        }
        SdkTls::connect_enrolled(p).map_err(|_| Err::Io)
    }
}
#[cfg(feature = "transient4-runtime-test")]
#[optimize(size)]
pub(super) fn retain_link() {
    std::hint::black_box(PendingLink::start as *const ());
    std::hint::black_box(PendingLink::connect as *const ());
    std::hint::black_box(PendingLink::nonce as *const ());
}
