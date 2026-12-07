//! Online debugging over USB: signal table, the host session with the Rust master
//! (text lines) and a plain port monitor.

pub mod board_report;
pub mod find;
pub mod master;
pub mod monitor;
#[cfg(feature = "net")]
pub mod net;
pub mod protocol;
pub mod table;
pub mod transport;

pub use master::{Command, Live, MasterSession, ModuleMap};
pub use monitor::Monitor;
pub use protocol::{BackgroundStats, CycleStats, SheetStats, Stats};
pub use table::{
    array_label, parse_array_label, DebugTable, Entry, Source, TextEntry, Value, ARRAY_WATCH,
};
pub use transport::{Connector, Transport};
