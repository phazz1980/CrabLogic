// Included only in the isolated staging copy of net.rs.
pub(super) fn management_start(c: &super::management::Config) {
    {
        let mut w = WANTED.lock_ceiling();
        w.mode = 1;
        w.wifi_set = true;
        w.ssid.clone_from(&c.wifi_ssid);
        w.password.clone_from(&c.wifi_password);
        w.dhcp = c.wifi_dhcp;
        w.ip.clone_from(&c.wifi_ip);
        w.gateway.clone_from(&c.wifi_gateway);
        w.subnet.clone_from(&c.wifi_subnet);
    }
    MODE_AT_MS.store(uptime_ms() as u32, Ordering::Release);
    WANTED_MODE.store(1, Ordering::Release);
    ensure_thread();
}
