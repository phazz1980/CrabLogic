//! Portable parts of the Rust master firmware.
//!
//! The board binary is kept small and platform-specific, while the line
//! protocol is tested on the desktop. Protocol compatibility is intentional:
//! the editor already speaks this protocol to the C++ master.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod adc_acc;
pub mod boot_guard;
pub mod bus_cfg;
pub mod console_in;
pub mod cycle;
pub mod eth_cfg;
pub mod journal_lease;
pub mod maintenance;
pub mod modbus;
pub mod netauth;
pub mod pbkdf2;
#[cfg(feature = "scan-profile")]
pub mod profile;
pub mod protocol;
pub mod recovery_config;
pub mod restart;
pub mod retain_pending;
pub mod send_queue;
pub mod storage;
pub mod wamr;
pub mod watch;
pub mod web;
pub mod write_window;
