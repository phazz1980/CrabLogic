// Included only in the isolated staging copy of eth.rs.
pub(super) fn management_start(c: &super::management::Config) -> Result<(), String> {
    let pins = Pins { sck: c.eth_sck, miso: c.eth_miso, mosi: c.eth_mosi, cs: c.eth_cs };
    check_pins(CHIP, pins)?;
    parse_fixed(c.eth_dhcp, &c.eth_ip, &c.eth_gateway, &c.eth_subnet).map_err(str::to_owned)?;
    {
        let mut w = WANTED.lock_ceiling();
        w.pins = pins;
        w.mac = c.eth_mac;
        w.dhcp = c.eth_dhcp;
        w.ip.clone_from(&c.eth_ip);
        w.gateway.clone_from(&c.eth_gateway);
        w.subnet.clone_from(&c.eth_subnet);
        w.complete = true;
    }
    start();
    Ok(())
}
