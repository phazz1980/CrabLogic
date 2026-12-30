use crab_master_rs::eth_cfg::{check_pins, parse_fixed, Chip, Pins};

pub fn validate(
    wifi: Option<(bool, &str, &str, &str)>,
    eth: Option<(Pins, bool, &str, &str, &str)>,
) -> bool {
    if let Some((dhcp, ip, gateway, subnet)) = wifi {
        if parse_fixed(dhcp, ip, gateway, subnet).is_err() { return false; }
    }
    if let Some((pins, dhcp, ip, gateway, subnet)) = eth {
        if check_pins(Chip::Esp32c3, pins).is_err()
            || parse_fixed(dhcp, ip, gateway, subnet).is_err() { return false; }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_reserved_and_duplicate_pins() {
        let pins = Pins { sck: 4, miso: 5, mosi: 6, cs: 7 };
        let eth = |p| Some((p, true, "", "", ""));
        assert!(validate(None, eth(pins)));
        assert!(!validate(None, eth(Pins { cs: 18, ..pins })));
        assert!(!validate(None, eth(Pins { cs: 4, ..pins })));
    }
    #[test]
    fn rejects_invalid_static_addresses_without_dhcp_fallback() {
        let bad = (false, "192.0.2.2", "192.0.2.1", "255.0.255.0");
        assert!(!validate(Some(bad), None));
        let pins = Pins { sck: 4, miso: 5, mosi: 6, cs: 7 };
        assert!(!validate(None, Some((pins, bad.0, bad.1, bad.2, bad.3))));
        assert!(validate(Some((false, "192.0.2.2", "192.0.2.1", "255.255.255.0")), None));
    }
}
