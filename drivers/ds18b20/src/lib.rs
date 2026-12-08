//! DS18B20 driver block: temperature over 1-Wire through the master's bus functions
//! (`help/12-drivers.md`). Several sensors may share the pin: `index` picks one by the order of the
//! ROM search. A step never waits: it starts a conversion and reads it 750 ms later.
//!
//! Interface v2 (`specs/no-f64`): integers everywhere, `f32` only for the `float` output.
//!
//! Build: `drivers\build.ps1 ds18b20`.

#![cfg_attr(not(test), no_std)]

/// Dallas CRC-8 (polynomial x^8 + x^5 + x^4 + 1, reflected).
fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in bytes {
        let mut b = byte;
        for _ in 0..8 {
            let mix = (crc ^ b) & 1;
            crc >>= 1;
            if mix != 0 {
                crc ^= 0x8C;
            }
            b >>= 1;
        }
    }
    crc
}

/// Raw value (1/16 degree C) of a scratchpad, if it can be trusted: the CRC is good, the buffer
/// is not all zeros (a dead line reads zeros, and the CRC of zeros is 0), the reserved byte is
/// 0xFF, and 85 C (raw 0x0550, the power-on value: the conversion did not run) is accepted only
/// as a continuation: `last` (the previous valid raw since init/search) is within 2 C of it.
fn scratchpad(buf: &[u8; 9], last: Option<i32>) -> Option<i32> {
    if crc8(&buf[..8]) != buf[8] || buf.iter().all(|&b| b == 0) || buf[5] != 0xFF {
        return None;
    }
    let raw = i16::from_le_bytes([buf[0], buf[1]]) as i32;
    // shortcut: a first 85.0 C reading, or one right after a jump of over 2 C, is rejected as the power-on value; a real jump to exactly 85.0 C costs one scan.
    (raw != 0x0550 || last.is_some_and(|l| (l - raw).abs() <= 32)).then_some(raw)
}

#[cfg(target_arch = "wasm32")]
mod glue {
    use super::*;

    #[link(wasm_import_module = "crab")]
    extern "C" {
        fn param_i(index: i32) -> i32;
        fn output_i(index: i32, value: i32);
        fn output_f(index: i32, value: f32);
    }

    #[link(wasm_import_module = "bus")]
    extern "C" {
        fn ow_reset(pin: i32) -> i32;
        fn ow_write(pin: i32, ptr: *const u8, len: i32) -> i32;
        fn ow_read(pin: i32, ptr: *mut u8, len: i32) -> i32;
        fn ow_read_bit(pin: i32) -> i32;
        fn ow_write_bit(pin: i32, bit: i32) -> i32;
    }

    // Parameters and outputs in the order of block.toml.
    const P_PIN: i32 = 0;
    const P_INDEX: i32 = 1;
    const P_PERIOD: i32 = 2;
    const O_TEMP: i32 = 0;
    const O_OK: i32 = 1;

    const SKIP_ROM: u8 = 0xCC;
    const FAMILY: u8 = 0x28;
    const MATCH_ROM: u8 = 0x55;
    const SEARCH_ROM: u8 = 0xF0;
    const CONVERT: u8 = 0x44;
    const READ_SCRATCHPAD: u8 = 0xBE;
    /// A 12-bit conversion takes up to 750 ms.
    const CONVERT_MS: i32 = 750;
    /// Most sensors one search walks through.
    const MAX_INDEX: i32 = 16;

    static mut WAIT_MS: i32 = 0;
    static mut CONVERTING: bool = false;
    static mut ROM: [u8; 8] = [0; 8];
    static mut HAVE_ROM: bool = false;
    static mut BUF: [u8; 9] = [0; 9];
    /// The last valid raw value since init or the last ROM search (reset with the search).
    static mut LAST_RAW: Option<i32> = None;

    fn pin() -> i32 {
        unsafe { param_i(P_PIN) }
    }

    fn period() -> i32 {
        unsafe { param_i(P_PERIOD) }
    }

    /// Writes the bytes; false unless the host took all of them.
    fn write(bytes: &[u8]) -> bool {
        unsafe { ow_write(pin(), bytes.as_ptr(), bytes.len() as i32) == bytes.len() as i32 }
    }

    /// The state of the ROM search (Maxim application note 187) between steps: one pass per step.
    static mut S_ROM: [u8; 8] = [0; 8];
    static mut S_LAST: i32 = 0;
    static mut S_SEEN: i32 = 0;

    fn search_reset() {
        unsafe {
            S_ROM = [0; 8];
            S_LAST = 0;
            S_SEEN = 0;
            LAST_RAW = None;
        }
    }

    /// One search pass: the next device's ROM. `None` means the pass failed or the list is over;
    /// the search is then reset.
    unsafe fn search_pass() -> Option<[u8; 8]> {
        let pin = pin();
        let rom = &mut *core::ptr::addr_of_mut!(S_ROM);
        let result = (|| {
            if ow_reset(pin) != 1 || !write(&[SEARCH_ROM]) {
                return None;
            }
            let mut discrepancy = 0i32;
            for bit in 1..=64i32 {
                let (a, b) = (ow_read_bit(pin), ow_read_bit(pin));
                let byte = ((bit - 1) / 8) as usize;
                let mask = 1u8 << ((bit - 1) % 8);
                let take = match (a, b) {
                    (1, 1) => return None,
                    (0, 0) => {
                        let take = if bit < S_LAST {
                            rom[byte] & mask != 0
                        } else {
                            bit == S_LAST
                        };
                        if !take {
                            discrepancy = bit;
                        }
                        take
                    }
                    _ => a == 1,
                };
                if take {
                    rom[byte] |= mask;
                } else {
                    rom[byte] &= !mask;
                }
                ow_write_bit(pin, take as i32);
            }
            S_LAST = discrepancy;
            (crc8(&rom[..7]) == rom[7]).then_some(*rom)
        })();
        if result.is_none() {
            search_reset();
        }
        result
    }

    fn fail() {
        unsafe { output_i(O_OK, 0) };
    }

    #[no_mangle]
    pub extern "C" fn init() {
        unsafe {
            WAIT_MS = 0;
            CONVERTING = false;
            HAVE_ROM = false;
            search_reset();
        }
    }

    #[no_mangle]
    pub extern "C" fn step(dt_ms: i32) {
        unsafe {
            WAIT_MS -= dt_ms;
            if WAIT_MS > 0 {
                return;
            }
            if !CONVERTING {
                // All sensors on the pin convert at once.
                if ow_reset(pin()) != 1 || !write(&[SKIP_ROM, CONVERT]) {
                    HAVE_ROM = false;
                    fail();
                    WAIT_MS = period();
                    return;
                }
                CONVERTING = true;
                WAIT_MS = CONVERT_MS;
                return;
            }
            CONVERTING = false;
            WAIT_MS = (period() - CONVERT_MS).max(0);
            if !HAVE_ROM {
                // One pass per step keeps the step short; the n-th sensor is found after n+1 scans.
                let index = param_i(P_INDEX).clamp(0, MAX_INDEX);
                if S_SEEN > index {
                    search_reset();
                }
                let Some(rom) = search_pass() else {
                    return fail();
                };
                // Only DS18B20 (family 0x28) count towards `index`.
                if rom[0] == FAMILY && S_SEEN == index {
                    ROM = rom;
                    HAVE_ROM = true;
                    search_reset();
                } else {
                    if rom[0] == FAMILY {
                        S_SEEN += 1;
                    }
                    if S_LAST == 0 {
                        search_reset(); // no more devices on the bus
                    }
                    return fail();
                }
            }
            if ow_reset(pin()) != 1 {
                HAVE_ROM = false;
                return fail();
            }
            let rom = *core::ptr::addr_of!(ROM);
            let mut select = [MATCH_ROM, 0, 0, 0, 0, 0, 0, 0, 0, READ_SCRATCHPAD];
            select[1..9].copy_from_slice(&rom);
            let buf = &mut *core::ptr::addr_of_mut!(BUF);
            if !write(&select) || ow_read(pin(), buf.as_mut_ptr(), 9) != 9 {
                HAVE_ROM = false;
                return fail();
            }
            let Some(raw) = scratchpad(buf, LAST_RAW) else {
                // Wrong device or a broken line: search again next time.
                HAVE_ROM = false;
                return fail();
            };
            // Raw value in 1/16 degree C (exact in f32); the only float is the `temp` port.
            LAST_RAW = Some(raw);
        output_f(O_TEMP, raw as f32 / 16.0);
            output_i(O_OK, 1);
        }
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        loop {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(t: [u8; 2]) -> [u8; 9] {
        let mut b = [t[0], t[1], 0x4B, 0x46, 0x7F, 0xFF, 0x0C, 0x10, 0];
        b[8] = crc8(&b[..8]);
        b
    }

    #[test]
    fn good_scratchpad() {
        assert_eq!(scratchpad(&pad([0x91, 0x01]), None), Some(0x191)); // 25.0625 C
        assert_eq!(scratchpad(&pad([0x00, 0x00]), None), Some(0)); // a real 0 C
    }

    #[test]
    fn rejects_dead_line_stale_and_power_on() {
        assert_eq!(scratchpad(&[0; 9], None), None);
        assert_eq!(scratchpad(&[0xFF; 9], None), None);
        let mut b = pad([0x91, 0x01]);
        b[8] ^= 1;
        assert_eq!(scratchpad(&b, None), None);
        let mut b = pad([0x91, 0x01]);
        b[5] = 0x00;
        b[8] = crc8(&b[..8]);
        assert_eq!(scratchpad(&b, None), None);
        // 85 C as the first reading, or after 20 C: power-on value.
        assert_eq!(scratchpad(&pad([0x50, 0x05]), None), None);
        assert_eq!(scratchpad(&pad([0x50, 0x05]), Some(20 * 16)), None);
    }

    #[test]
    fn real_85_after_85() {
        // 84.9 C is raw 0x054D; 85.0 follows it.
        assert_eq!(scratchpad(&pad([0x50, 0x05]), Some(0x54D)), Some(0x550));
        assert_eq!(scratchpad(&pad([0x50, 0x05]), Some(0x550 - 32)), Some(0x550));
        assert_eq!(scratchpad(&pad([0x50, 0x05]), Some(0x550 - 33)), None);
    }
}
