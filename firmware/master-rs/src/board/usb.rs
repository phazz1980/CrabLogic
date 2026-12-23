//! The USB console of the board as a byte port: the answers go out through `println!`, the input
//! is read raw, because a module image is binary and the console's line ending conversion would
//! damage it. ESP32-C3: the built-in USB Serial/JTAG; classic ESP32: UART0, which the board's
//! USB-UART bridge (CP2102/CH340) brings to USB.

use super::spin::Spin;
use esp_idf_svc::sys;
use std::sync::atomic::{AtomicBool, Ordering};

/// Bytes the driver keeps until the master reads them; a `put` chunk must fit.
const RX_BUFFER: u32 = 4096;
const TX_BUFFER: u32 = 2048;

#[cfg(any(chip = "esp32c3", chip = "esp32c6", chip = "esp32s3"))]
pub fn init() -> Result<(), String> {
    let mut config = sys::usb_serial_jtag_driver_config_t {
        tx_buffer_size: TX_BUFFER,
        rx_buffer_size: RX_BUFFER,
    };
    // SAFETY: called once, before anything reads the console.
    let err = unsafe { sys::usb_serial_jtag_driver_install(&mut config) };
    if err != sys::ESP_OK {
        return Err(format!("драйвер USB не запущен (ошибка {err})"));
    }
    // `println!` now goes through the driver as well and does not lose bytes.
    unsafe { sys::esp_vfs_usb_serial_jtag_use_driver() };
    Ok(())
}

#[cfg(chip = "esp32")]
pub fn init() -> Result<(), String> {
    const UART: sys::uart_port_t = 0;
    // SAFETY: called once, before anything reads the console; UART0 is already configured by
    // the console of ESP-IDF (115200 baud), only its driver is added.
    let err = unsafe {
        sys::uart_driver_install(
            UART,
            RX_BUFFER as i32,
            TX_BUFFER as i32,
            0,
            core::ptr::null_mut(),
            0,
        )
    };
    if err != sys::ESP_OK {
        return Err(format!("драйвер UART0 не запущен (ошибка {err})"));
    }
    // `println!` now goes through the driver as well and does not lose bytes.
    unsafe { sys::esp_vfs_dev_uart_use_driver(UART as i32) };
    UART_READY.store(true, Ordering::Release);
    Ok(())
}

/// The UART0 driver is installed: lines may go to it directly.
#[cfg(chip = "esp32")]
static UART_READY: AtomicBool = AtomicBool::new(false);

/// Only crab-io changes UART0, after the last byte at the old rate has left.
#[cfg(chip = "esp32")]
pub fn change_baud(rate: u32) -> bool {
    // SAFETY: UART0 is initialized before crab-io starts. No pointers are retained.
    unsafe {
        sys::uart_wait_tx_done(0, sys::configTICK_RATE_HZ / 2) == sys::ESP_OK
            && sys::uart_set_baudrate(0, rate) == sys::ESP_OK
    }
}

/// One line of the master's answer with CR LF. Classic ESP32: a single write to the UART0
/// driver. Its TX ring buffer stores every write as an item with a header, and the stdout of
/// ESP-IDF writes byte by byte, so a 2 KB buffer held about 70 characters and a `list` answer
/// waited for the 115200 baud line (the scan stood still up to ~35 ms).
/// One line of the master's answer. Once the thread `crab-io` runs, the line goes to [`OUT`] and
/// that thread writes it to the driver, so the scan never waits for the port (a full TX buffer
/// waits for the 115200 baud line). Before it (start, errors of `init`) the line is written at once.
pub fn write_line(text: &str) {
    if QUEUED.load(Ordering::Acquire) {
        let mut out = OUT.lock_any();
        if out.len() + text.len() + 2 <= OUT_MAX {
            out.extend_from_slice(text.as_bytes());
            out.extend_from_slice(NEWLINE);
            return;
        }
    }
    let mut line = Vec::with_capacity(text.len() + 2);
    line.extend_from_slice(text.as_bytes());
    line.extend_from_slice(NEWLINE);
    write_raw(&line);
}

/// Bytes of answers waiting for the port; beyond it a line is written at once by its writer.
const OUT_MAX: usize = 16 * 1024;
/// Written by any task (the scan above all), taken by `crab-io`: a `Spin` taken by priority
/// ([`Spin::lock_any`]), the sections only copy bytes (`specs/safety-audit`, item 11).
static OUT: Spin<Vec<u8>> = Spin::new(Vec::new());
/// Answers go through [`OUT`].
static QUEUED: AtomicBool = AtomicBool::new(false);

/// From now on the answers wait in the queue for [`take_answers`].
pub fn queue_answers(on: bool) {
    QUEUED.store(on, Ordering::Release);
}

/// Moves the queued answers into `buf` (swapped, nothing copied).
pub fn take_answers(buf: &mut Vec<u8>) {
    let mut out = OUT.lock_any();
    core::mem::swap(&mut *out, buf);
}

/// Raw bytes of a module for the console (`uart_send` to USB/UART0) go out with the answers, so
/// the step does not wait for the port. `false` before `crab-io` runs or when the queue is full.
pub fn queue_console(bytes: &[u8]) -> bool {
    if !QUEUED.load(Ordering::Acquire) {
        return false;
    }
    let mut out = OUT.lock_any();
    if out.len() + bytes.len() > OUT_MAX {
        return false;
    }
    out.extend_from_slice(bytes);
    true
}

#[cfg(chip = "esp32")]
const NEWLINE: &[u8] = b"\r\n";
#[cfg(any(chip = "esp32c3", chip = "esp32c6", chip = "esp32s3"))]
const NEWLINE: &[u8] = b"\n";

#[cfg(chip = "esp32")]
pub fn write_raw(bytes: &[u8]) {
    if !UART_READY.load(Ordering::Acquire) {
        std::print!("{}", String::from_utf8_lossy(bytes));
        return;
    }
    // SAFETY: the driver is installed; the bytes live through the call (they are copied).
    unsafe { sys::uart_write_bytes(0, bytes.as_ptr().cast(), bytes.len()) };
}

#[cfg(any(chip = "esp32c3", chip = "esp32c6", chip = "esp32s3"))]
pub fn write_raw(bytes: &[u8]) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(bytes);
    let _ = out.flush();
}

/// Reads what has come, waiting up to `wait_ms` for the first byte.
#[cfg(any(chip = "esp32c3", chip = "esp32c6", chip = "esp32s3"))]
pub fn read(buf: &mut [u8], wait_ms: u32) -> usize {
    let ticks = wait_ms * sys::configTICK_RATE_HZ / 1000;
    // SAFETY: `buf` is writable for its whole length.
    let n = unsafe {
        sys::usb_serial_jtag_read_bytes(buf.as_mut_ptr().cast(), buf.len() as u32, ticks)
    };
    n.max(0) as usize
}

/// Reads what has come, waiting up to `wait_ms` for the first byte.
#[cfg(chip = "esp32")]
pub fn read(buf: &mut [u8], wait_ms: u32) -> usize {
    if buf.is_empty() {
        return 0;
    }
    let ticks = wait_ms * sys::configTICK_RATE_HZ / 1000;
    // `uart_read_bytes` waits until the whole length has come or the time is out: wait for the
    // first byte only, then take what is already buffered, so a command is handled at once and
    // the next scan is not held back.
    // SAFETY: `buf` is writable for its whole length.
    let first = unsafe { sys::uart_read_bytes(0, buf.as_mut_ptr().cast(), 1, ticks) };
    if first <= 0 {
        return 0;
    }
    let mut ready = 0usize;
    // SAFETY: plain query of the installed driver.
    unsafe { sys::uart_get_buffered_data_len(0, &mut ready) };
    let more = ready.min(buf.len() - 1);
    if more == 0 {
        return 1;
    }
    // SAFETY: the rest of `buf` is writable; the bytes are already in the driver buffer.
    let n = unsafe { sys::uart_read_bytes(0, buf[1..].as_mut_ptr().cast(), more as u32, 0) };
    1 + n.max(0) as usize
}
