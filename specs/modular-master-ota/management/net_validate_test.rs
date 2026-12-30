// Host-only tests using the same pin and address validators as the master.
extern crate alloc;
extern crate self as crab_master_rs;
#[path = "../../../firmware/master-rs/src/eth_cfg.rs"]
pub mod eth_cfg;
#[path = "net_validate.rs"]
mod net_validate;
