//! Small, platform-neutral WAMR configuration shared by the board runtime.

use crab_kernel::abi::id;
use crab_kernel::host::{Host, Mem, Val};

/// WAMR raw output slots. Use the same host callback for forcing, edges and events.
#[inline(always)]
pub fn watch_output(host: &mut impl Host, import: usize, slot: i32, bits: u32) -> u32 {
    let value = if import == id::OUTPUT_F {
        Val::F32(f32::from_bits(bits))
    } else {
        Val::I32(bits as i32)
    };
    host.call(import, &[Val::I32(slot), value], Mem::new(None))
        .map_or(0, |v| v.i() as u32)
}

/// Execution backend selected for one module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    /// WAMR AOT image executed directly from flash (XIP).
    AotXip,
    /// Classic WAMR interpreter; bytecode is copied to RAM.
    Interpreter,
}

impl ExecutionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AotXip => "aot",
            Self::Interpreter => "interp",
        }
    }
}

fn leb(bytes: &[u8], pos: &mut usize) -> Option<u32> {
    let mut value = 0u32;
    for shift in (0..35).step_by(7) {
        let byte = *bytes.get(*pos)?;
        *pos += 1;
        value |= u32::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Bytes of linear memory a module needs: its custom section `crab.mem` (u32 LE,
/// `specs/mcu-memory`). `None` if `wasm` is not a module or has no such section.
pub fn crab_mem(wasm: &[u8]) -> Option<u32> {
    if !wasm.starts_with(b"\0asm") {
        return None;
    }
    let mut pos = 8;
    while pos < wasm.len() {
        let id = wasm[pos];
        pos += 1;
        let size = leb(wasm, &mut pos)? as usize;
        let section = wasm.get(pos..pos.checked_add(size)?)?;
        pos += size;
        if id != 0 {
            continue;
        }
        let mut at = 0;
        let name_len = leb(section, &mut at)? as usize;
        let name = section.get(at..at.checked_add(name_len)?)?;
        let data = &section[at + name_len..];
        if name == b"crab.mem" && data.len() == 4 {
            return Some(u32::from_le_bytes([data[0], data[1], data[2], data[3]]));
        }
    }
    None
}

/// Initial memory in a module without a crab.mem override (one defined WASM32 memory).
pub fn declared_memory(wasm: &[u8]) -> Option<u32> {
    let mut pos = 8;
    if !wasm.starts_with(b"\0asm\x01\0\0\0") {
        return None;
    }
    while let Some(&id) = wasm.get(pos) {
        pos += 1;
        let size = leb(wasm, &mut pos)? as usize;
        let section = wasm.get(pos..pos.checked_add(size)?)?;
        pos += size;
        if id == 5 {
            let mut at = 0;
            if leb(section, &mut at)? != 1 || leb(section, &mut at)? > 1 {
                return None;
            }
            return Some(leb(section, &mut at)?.saturating_mul(65536));
        }
    }
    Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_watches_preserve_bits_and_return_the_forced_word() {
        use crab_kernel::abi::{id, Ty::*, IMPORTS};
        use crab_kernel::host::{Host, Mem, Val};
        struct Probe;
        impl Host for Probe {
            fn call(&mut self, import: usize, args: &[Val], mut mem: Mem<'_>) -> Option<Val> {
                assert!(mem.bytes().is_none());
                assert_eq!(args[0], Val::I32(-1));
                match import {
                    id::OUTPUT_I => assert_eq!(args[1], Val::I32(-23)),
                    id::OUTPUT_F => {
                        assert!(matches!(args[1], Val::F32(v) if v.to_bits() == 0x80000000))
                    }
                    _ => unreachable!(),
                }
                Some(Val::F32(f32::from_bits(0x7fc01234)))
            }
        }
        for (id, ty, word) in [
            (id::OUTPUT_I, I32, -23i32 as u32),
            (id::OUTPUT_F, F32, 0x80000000),
        ] {
            assert_eq!(IMPORTS[id].params, &[I32, ty]);
            assert_eq!(IMPORTS[id].results, &[ty]);
            assert_eq!(Probe.watch_word(id, -1, word), 0x7fc01234);
        }
    }

    #[test]
    fn memory_without_custom_section() {
        assert_eq!(
            declared_memory(b"\0asm\x01\0\0\0\x05\x03\x01\0\x02"),
            Some(131072)
        );
        assert_eq!(declared_memory(b"\0asm\x01\0\0\0\x05\x03\x01\0"), None);
    }

    #[test]
    fn crab_mem_is_read_from_the_custom_section() {
        let mut wasm = alloc::vec![0, b'a', b's', b'm', 1, 0, 0, 0];
        // A type section to skip, then `crab.mem` = 4096.
        wasm.extend_from_slice(&[1, 1, 0]);
        wasm.extend_from_slice(&[0, 13, 8]);
        wasm.extend_from_slice(b"crab.mem");
        wasm.extend_from_slice(&4096u32.to_le_bytes());
        assert_eq!(crab_mem(&wasm), Some(4096));
        assert_eq!(crab_mem(&wasm[..11]), None);
        assert_eq!(crab_mem(&wasm[..20]), None);
        assert_eq!(crab_mem(b"\0aot"), None);
    }

    #[test]
    fn modes_are_protocol_stable() {
        assert_eq!(ExecutionMode::AotXip.as_str(), "aot");
        assert_eq!(ExecutionMode::Interpreter.as_str(), "interp");
    }
}
