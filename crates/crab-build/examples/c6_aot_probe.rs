//! Non-I/O ESP32-C6 A/B probe. No flash/reset, no full-board bench and no GPIO.
//! Explicit --confirm is required; run only after disconnecting any live loads.
use crab_build::mcu_module::{self as mm, MasterInfo};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

const NAME: &str = "c6aotprobe";

fn query(
    port: &mut dyn serialport::SerialPort,
    cmd: &str,
    end: &str,
) -> Result<Vec<String>, String> {
    port.write_all(format!("{cmd}\n").as_bytes())
        .map_err(|e| e.to_string())?;
    port.flush().map_err(|e| e.to_string())?;
    let limit = Instant::now() + Duration::from_secs(8);
    let mut lines = Vec::new();
    let mut buf = Vec::new();
    while Instant::now() < limit {
        let mut b = [0];
        match port.read(&mut b) {
            Ok(0) => continue,
            Ok(_) if b[0] == b'\n' => {
                let s = String::from_utf8_lossy(&buf).trim().to_owned();
                buf.clear();
                if s.contains("Guru Meditation") || s.contains("Stack protection fault") {
                    return Err(format!("board fault: {s}"));
                }
                if s == end {
                    return Ok(lines);
                }
                if s.starts_with("err") {
                    return Err(format!("{cmd}: {s}"));
                }
                lines.push(s);
            }
            Ok(_) => {
                if buf.len() >= 8192 {
                    return Err("line too long".into());
                }
                buf.push(b[0]);
            }
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err(format!("timeout: {cmd}"))
}

fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_whitespace()
        .filter_map(|s| s.split_once('='))
        .find_map(|(k, v)| (k == key).then_some(v))
}
fn number(line: &str, key: &str) -> Result<u64, String> {
    field(line, key)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("missing {key}: {line}"))
}
fn modules(lines: &[String]) -> Vec<(String, String, String)> {
    let mut out: Vec<_> = lines
        .iter()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let name = w.next()?;
            matches!(w.next()?, "run" | "stop").then_some(())?;
            (name != NAME).then(|| {
                (
                    name.to_owned(),
                    field(l, "crc").unwrap_or("").to_owned(),
                    field(l, "restarts").unwrap_or("").to_owned(),
                )
            })
        })
        .collect();
    out.sort();
    out
}
fn probe(lines: &[String]) -> Option<&str> {
    lines
        .iter()
        .find(|l| l.split_whitespace().next() == Some(NAME))
        .map(String::as_str)
}
fn uptime(lines: &[String]) -> Result<u64, String> {
    lines
        .iter()
        .find(|l| l.starts_with("free="))
        .ok_or_else(|| "no uptime".into())
        .and_then(|l| number(l, "uptime_ms"))
}
fn sum_us(line: &str) -> Result<u64, String> {
    field(line, "us")
        .and_then(|s| s.split('/').nth(3))
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| "missing sum_us".into())
}
// Compute LCG state after n complete 256-iteration scans using affine exponentiation.
fn expected(steps: u32) -> u32 {
    let mut n = u64::from(steps) * 256;
    let (mut mul, mut add) = (1664525u32, 1013904223u32);
    let mut result = 1u32;
    while n != 0 {
        if n & 1 != 0 {
            result = mul.wrapping_mul(result).wrapping_add(add);
        }
        add = mul.wrapping_mul(add).wrapping_add(add);
        mul = mul.wrapping_mul(mul);
        n >>= 1;
    }
    result
}
fn verify_output(port: &mut dyn serialport::SerialPort) -> Result<(), String> {
    let ls = query(port, &format!("out {NAME} 3"), "ok")?;
    let s = ls
        .iter()
        .find(|l| l.starts_with("out "))
        .ok_or("no output")?;
    let words: Vec<u32> = s
        .split_whitespace()
        .skip(1)
        .map(|w| u32::from_str_radix(w, 16))
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    if words.len() != 3
        || words[2] == 0
        || words[0] != expected(words[2])
        || words[1] != 8160.0f32.to_bits()
    {
        return Err(format!("probe output mismatch: {s}"));
    }
    Ok(())
}
fn run_one<P: serialport::SerialPort>(
    port: &mut P,
    image: &[u8],
    mem: u32,
    mode: &str,
    base: &[(String, String, String)],
    start_uptime: u64,
) -> Result<f64, String> {
    let before = query(port, "list", "end")?;
    if probe(&before).is_some()
        || modules(&before) != base
        || uptime(&before)? < start_uptime
        || before.iter().any(|l| l.starts_with("safe="))
    {
        return Err("board state changed or probe name occupied; not uploading".into());
    }
    let crc = format!("{:08x}", mm::crc32(image));
    let measure = (|| {
        mm::upload_image(port, NAME, image, mem, &[]).map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_secs(2));
        verify_output(port)?;
        let a = query(port, "list", "end")?;
        let first = probe(&a).ok_or("probe missing")?;
        if field(first, "mode") != Some(mode)
            || field(first, "crc") != Some(&crc)
            || number(first, "restarts")? != 0
            || !first.split_whitespace().nth(1).is_some_and(|s| s == "run")
        {
            return Err(format!("unexpected probe: {first}"));
        }
        std::thread::sleep(Duration::from_secs(4));
        verify_output(port)?;
        let b = query(port, "list", "end")?;
        let last = probe(&b).ok_or("probe disappeared")?;
        if modules(&b) != base
            || uptime(&b)? < uptime(&a)?
            || field(last, "mode") != Some(mode)
            || number(last, "restarts")? != 0
            || b.iter().any(|l| l.starts_with("safe="))
        {
            return Err("board or probe state changed".into());
        }
        let steps = number(last, "steps")?
            .checked_sub(number(first, "steps")?)
            .ok_or("step reset")?;
        let total = sum_us(last)?
            .checked_sub(sum_us(first)?)
            .ok_or("time counter reset")?;
        if steps < 100 {
            return Err(format!("only {steps} steps"));
        }
        let avg = total as f64 / steps as f64;
        println!("{mode}: {steps} steps, avg={avg:.3} us, {last}");
        Ok(avg)
    })();
    // Never delete a pre-existing module or a module whose bytes are not ours.
    let cleanup: Result<(), String> = (|| {
        let state = query(port, "list", "end")?;
        if let Some(line) = probe(&state) {
            if field(line, "crc") != Some(&crc) {
                return Err("probe name now has different CRC; not deleting".into());
            }
            mm::delete_module(port, NAME).map_err(|e| e.to_string())?;
        }
        let final_state = query(port, "list", "end")?;
        if probe(&final_state).is_some() || modules(&final_state) != base {
            return Err("cleanup or original module verification failed".into());
        }
        Ok(())
    })();
    match (measure, cleanup) {
        (Ok(v), Ok(())) => Ok(v),
        (Err(e), Ok(())) => Err(e),
        (r, Err(e)) => Err(format!(
            "probe cleanup needs attention: {e}; measurement={r:?}"
        )),
    }
}
fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 4 || args[0] != "--confirm" {
        return Err("Usage: c6_aot_probe --confirm <PORT> aot_probe.wasm aot_probe.aot (only on a board without live loads)".into());
    }
    let wasm = std::fs::read(Path::new(&args[2])).map_err(|e| e.to_string())?;
    let aot = std::fs::read(Path::new(&args[3])).map_err(|e| e.to_string())?;
    if !wasm.starts_with(b"\0asm") || !aot.starts_with(b"\0aot") {
        return Err("bad image format".into());
    }
    let mem = mm::module_memory(&wasm).ok_or("missing crab.mem")?;
    if mem != 64 {
        return Err("unexpected probe memory".into());
    }
    let mut port = serialport::new(&args[1], 115200)
        .timeout(Duration::from_millis(100))
        .open_native()
        .map_err(|e| e.to_string())?;
    let info: MasterInfo =
        mm::wait_for_master_info(&mut port, Duration::from_secs(8)).map_err(|e| e.to_string())?;
    if !info.caps.iter().any(|c| c == "esp32c6") || !info.takes_aot() || info.safe_boots != 0 {
        return Err("not an AOT-enabled normal ESP32-C6".into());
    }
    let baseline = query(&mut port, "list", "end")?;
    if probe(&baseline).is_some() {
        return Err("probe name already in use".into());
    }
    let base = modules(&baseline);
    let started = uptime(&baseline)?;
    let proj = query(&mut port, "proj info", "ok")?;
    let interp = run_one(&mut port, &wasm, mem, "interp", &base, started)?;
    let aot_avg = run_one(&mut port, &aot, mem, "aot", &base, started)?;
    if query(&mut port, "proj info", "ok")? != proj {
        return Err("project record changed".into());
    }
    if aot_avg > 0.0 {
        println!(
            "speedup={:.2}x; original modules and project copy verified",
            interp / aot_avg
        );
    }
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn affine_reference() {
        let mut v = 1u32;
        for steps in 1..=16 {
            for _ in 0..256 {
                v = v.wrapping_mul(1664525).wrapping_add(1013904223);
            }
            assert_eq!(expected(steps), v);
        }
    }
}
