//! The copy of the project kept in `crabmod` (`specs/board-copy`). The editor reads it back with
//! `proj info` and `proj read`; like the crash dump these are answered by the thread `crab-io`, so
//! the scan never waits for them. The copy is read through the memory mapping of the partition
//! (no flash access that would stop the other core). The scan publishes the copy after every
//! change of it, before the older copy's sectors are freed.

use std::sync::Mutex;

use crab_master_rs::protocol::{format_proj_info, proj_chunk_line};

/// The stored copy as mapped into memory, and its CRC32.
static COPY: Mutex<Option<(&'static [u8], u32)>> = Mutex::new(None);

/// Sets (or, with `None`, forgets) the copy the editor can read. Called by the scan only.
pub fn publish(copy: Option<(&'static [u8], u32)>) {
    *COPY.lock().unwrap_or_else(|e| e.into_inner()) = copy;
}

/// `proj info`: `proj len=<n> crc=<hex>` or `proj none`.
pub fn answer_info() {
    let info = COPY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .map(|(bytes, crc)| (bytes.len(), crc));
    println!("{}", format_proj_info(info));
    println!("ok");
}

/// `proj read <offset>`: one piece of the copy with its CRC.
pub fn answer_read(offset: usize) {
    let line = {
        let guard = COPY.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = guard.map(|(bytes, _)| bytes);
        proj_chunk_line(bytes.map(<[u8]>::len), offset, |at, buf| {
            // `proj_chunk_line` only asks for bytes inside the copy.
            bytes.is_some_and(|b| {
                buf.copy_from_slice(&b[at..at + buf.len()]);
                true
            })
        })
    };
    match line {
        Ok(line) => {
            println!("{line}");
            println!("ok");
        }
        Err(e) => println!("{e}"),
    }
}
