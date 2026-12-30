//! The line protocol of the master over USB, as the editor already speaks it to the C++ master
//! (`crab-build/src/mcu_module.rs`, `crab-debug/src/master.rs`).
//!
//! Lines end with `\n`. `put <name> <len> <crc32 hex> <allow,list|-> [mem=<bytes>]` is answered
//! `ready <chunk>`; then the image follows in chunks of up to `<chunk>` bytes, each answered
//! `ack <bytes so far>`; at the end `swap_us=<n>` and `ok`, or `err <reason>`.
//!
//! The debugger commands (`in`, `param`, `out`, `ev`, `force`, `unforce`, `reset`, `pins`) keep the
//! C++ master's wording; `format_*` build the answer lines (the caller adds `ok` / `end`).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Write as _};

use crate::storage::{MAX_ALLOW, MAX_NAME};

/// Commands the Rust master understands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Put {
        name: String,
        len: usize,
        crc32: u32,
        /// Hardware rights, comma separated; empty for none.
        allow: String,
        /// Bytes of linear memory (`crab.mem`), if the sender gave them.
        memory: Option<u32>,
    },
    /// `list` and `stats` are one command, as in the C++ master.
    List,
    /// The storage: free space and the stored images.
    Info,
    /// `spdump <ms>`: the Sparkplug messages as hex, nothing is sent.
    SpDump {
        ts_ms: u64,
    },
    /// `pulsetest <pin>`: the RMT pulse receiver measures a 5 kHz PWM made on the same pin.
    PulseTest {
        pin: i32,
    },
    /// `pulsebench <pin> <n>`: polled loop against the RMT receiver on a 5 kHz PWM, `n` runs each.
    PulseBench {
        pin: i32,
        runs: u32,
    },
    Tick {
        name: String,
        count: u32,
        dt_ms: u32,
    },
    Delete {
        name: String,
    },
    /// Restarts a module from its stored image.
    Swap {
        name: String,
    },
    /// Forgets the longest step times.
    ResetMax,
    /// The journal of module errors.
    Log,
    /// Refresh the diagnostic capture lease or stop it.
    Journal(bool),
    /// Sets input `index` of a module to the raw 32-bit `word`.
    SetInput {
        name: String,
        index: usize,
        word: u32,
    },
    /// Sets parameter `index` of a module to the raw 32-bit `word`.
    SetParam {
        name: String,
        index: usize,
        word: u32,
    },
    /// A parsed tuning request, retaining the request ID even when its arguments are invalid.
    Tune {
        request: u32,
        args: Result<TuneArgs, &'static str>,
    },
    /// Reads the first `count` outputs of a module.
    Outputs {
        name: String,
        count: usize,
    },
    /// Reads one bounded text sample of a module.
    DebugText {
        name: String,
        slot: usize,
    },
    /// Changes of 0/1 outputs since the previous `ev`.
    Events {
        name: String,
    },
    /// `scope add <module> <slot>`: captures changes of a numeric output every scan.
    ScopeAdd {
        name: String,
        slot: usize,
    },
    /// `scope del <module> <slot>`: stops capturing a numeric output.
    ScopeDel {
        name: String,
        slot: usize,
    },
    /// `scope clear`: removes all scope channels.
    ScopeClear,
    ScopeMask {
        name: String,
        numbers: u128,
        bits: u128,
    },
    /// A sparse debug subscription is bound to the exact image's slot map.
    WatchSelect {
        name: String,
        crc: u32,
        numbers: u128,
        texts: u32,
    },
    /// `scope read`: drains captured samples for all subscribed channels.
    ScopeRead,
    /// Forces output `index` to the raw 32-bit `word`.
    Force {
        name: String,
        index: usize,
        word: u32,
    },
    /// Releases one forced output; `index` is `None` for `all`.
    Unforce {
        name: String,
        index: Option<usize>,
    },
    /// Restarts a module with cleared state.
    Reset {
        name: String,
    },
    /// The held pins.
    Pins,
    /// `topic <name> <state|event> <maxlen>`: declares a bus topic.
    Topic {
        name: String,
        state: bool,
        max_len: usize,
    },
    /// `queue <module> <n>`: the event queue of a module.
    Queue {
        name: String,
        cap: usize,
    },
    /// `bus`: the queues of the modules and the topics.
    Bus,
    /// `core info`: whether a crash dump is stored, its length and CRC (`specs/bug-report`).
    CoreInfo,
    /// `core read <offset>`: up to [`CORE_CHUNK`] bytes of the dump from `offset`.
    CoreRead {
        offset: usize,
    },
    /// `core erase`: forgets the stored dump.
    CoreErase,
    /// `proj info`: whether a copy of the project is stored, its length and CRC (`specs/board-copy`).
    ProjInfo,
    /// `proj read <offset>`: up to [`PROJ_CHUNK`] bytes of the copy from `offset`.
    ProjRead {
        offset: usize,
    },
    /// `selftest panic`: crashes the master on purpose, to check the crash dump.
    SelfTestPanic,
    /// `selftest hang`: hangs the scan on purpose, to check the scan watchdog.
    SelfTestHang,
    /// `selftest pwm <pin> <hz> [<pin2>]`: a square wave on the pin with its input left on, for
    /// counters on the same pin (and `pin2` a quarter period later, an encoder).
    SelfTestPwm {
        pin: i32,
        hz: u32,
        pin2: Option<i32>,
    },
    /// `selftest dac <pin> <code>`: sets the DAC and reads the pad back through the ADC.
    SelfTestDac {
        pin: i32,
        code: i32,
    },
    /// `netkey <64 hex>` stores the key of the network command server, `netkey -` removes it
    /// (`specs/ota`). Accepted over USB only.
    NetKey(Option<[u8; 32]>),
    /// `netopen 1|0`: the network server also serves a board without a key (`specs/net-key`).
    /// Accepted over USB only.
    NetOpen(bool),
    /// `name <text>` sets the name the board shows in the network search (the project name),
    /// `name -` clears it. Kept in NVS; accepted over USB and from a logged-in network client.
    Name(Option<String>),
    /// `tin <hex>`: bytes typed in the debug console, for a `uart_read` block on USB. Answered
    /// `ok`, or `err full` (nothing taken) when the input ring has no room.
    ConsoleIn(Vec<u8>),
}

/// Longest board name, bytes (the search reply cuts at the same length, `crab-netfind`).
pub const BOARD_NAME_MAX: usize = 40;

/// Bytes of the crash dump in one `core read` answer (1024 hex digits on the line).
pub const CORE_CHUNK: usize = 512;
/// Bytes of the project copy in one `proj read` answer.
pub const PROJ_CHUNK: usize = 512;

/// Longest topic name, exclusive (as in the C++ master).
pub const MAX_TOPIC_NAME: usize = 24;
/// Longest message of a topic.
pub const MAX_TOPIC_LEN: usize = 64;
/// Longest queue of a module.
pub const MAX_QUEUE: usize = 16;

/// Inputs and parameters per module.
pub const MAX_SLOTS: usize = 8;
/// Outputs per module (force index `< 128`, `out` count `<= 128`).
pub const MAX_OUTPUTS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    Empty,
    UnknownCommand,
    MissingArgument,
    InvalidNumber,
    InvalidCrc,
    InvalidName,
    InvalidAllow,
    TooManyArguments,
    /// Index out of range, or the type is not `i`/`f`.
    BadIndexOrType,
    BadIndex,
    BadCount,
    /// A malformed `topic`, `queue` or `bus` line.
    BadBus,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Empty => "пустая команда",
            Self::UnknownCommand => "неизвестная команда",
            Self::MissingArgument => "не хватает аргумента",
            Self::InvalidNumber => "неверное число",
            Self::InvalidCrc => "неверный CRC32",
            Self::InvalidName => "неверное имя модуля",
            Self::InvalidAllow => "неверный список прав",
            Self::TooManyArguments => "лишние аргументы",
            // The editor matches these words of the C++ master.
            Self::BadIndexOrType => "bad index or type",
            Self::BadIndex => "bad index",
            Self::BadCount => "bad count",
            Self::BadBus => "bad bus command",
        };
        f.write_str(text)
    }
}

fn ident(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn name(value: &str) -> Result<String, ParseError> {
    if value.len() > MAX_NAME || !ident(value) {
        return Err(ParseError::InvalidName);
    }
    Ok(String::from(value))
}

fn one<'a>(args: &mut impl Iterator<Item = &'a str>) -> Result<&'a str, ParseError> {
    args.next().ok_or(ParseError::MissingArgument)
}

fn number<'a, T: core::str::FromStr>(
    args: &mut impl Iterator<Item = &'a str>,
) -> Result<T, ParseError> {
    one(args)?.parse().map_err(|_| ParseError::InvalidNumber)
}

fn no_more<'a>(args: &mut impl Iterator<Item = &'a str>) -> Result<(), ParseError> {
    if args.next().is_some() {
        Err(ParseError::TooManyArguments)
    } else {
        Ok(())
    }
}

/// `<idx> <i|f> <value>` of `in`, `param` and `force`: the slot and the raw word.
fn typed_word<'a>(
    args: &mut impl Iterator<Item = &'a str>,
    limit: usize,
) -> Result<(usize, u32), ParseError> {
    let index: usize = one(args)?.parse().map_err(|_| ParseError::BadIndexOrType)?;
    let ty = one(args)?;
    let value = one(args)?;
    if index >= limit {
        return Err(ParseError::BadIndexOrType);
    }
    let word = match ty {
        "i" => {
            let n = match value.parse::<i64>() {
                Ok(n) => n,
                // Like strtoll, a number too long for i64 saturates.
                Err(_) if is_integer(value) => {
                    if value.starts_with('-') {
                        i64::MIN
                    } else {
                        i64::MAX
                    }
                }
                Err(_) => return Err(ParseError::InvalidNumber),
            };
            n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32 as u32
        }
        "f" => value
            .parse::<f32>()
            .map_err(|_| ParseError::InvalidNumber)?
            .to_bits(),
        _ => return Err(ParseError::BadIndexOrType),
    };
    Ok((index, word))
}

fn is_integer(value: &str) -> bool {
    let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// `bus`, `topic <name> <state|event> <maxlen>` and `queue <module> <n>`; any slip is `BadBus`.
fn parse_bus<'a>(
    command: &str,
    mut args: impl Iterator<Item = &'a str>,
) -> Result<Command, ParseError> {
    let bad = ParseError::BadBus;
    let parsed = match command {
        "bus" => Command::Bus,
        "topic" => {
            let topic = args.next().filter(|n| ident(n)).ok_or(bad.clone())?;
            let state = match args.next() {
                Some("state") => true,
                Some("event") => false,
                _ => return Err(bad),
            };
            let max_len: usize = args
                .next()
                .and_then(|v| v.parse().ok())
                .filter(|n| (1..=MAX_TOPIC_LEN).contains(n))
                .ok_or(bad.clone())?;
            if topic.len() >= MAX_TOPIC_NAME {
                return Err(bad);
            }
            Command::Topic {
                name: String::from(topic),
                state,
                max_len,
            }
        }
        _ => {
            let module = args.next().filter(|n| ident(n)).ok_or(bad.clone())?;
            let cap: usize = args
                .next()
                .and_then(|v| v.parse().ok())
                .filter(|n| (1..=MAX_QUEUE).contains(n))
                .ok_or(bad.clone())?;
            Command::Queue {
                name: String::from(module),
                cap,
            }
        }
    };
    if args.next().is_some() {
        return Err(bad);
    }
    Ok(parsed)
}

pub const MAX_TUNE_SLOTS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TuneArgs {
    pub name: String,
    pub crc: u32,
    pub slot: usize,
    pub action: TuneAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuneAction {
    Get,
    Reset,
    Set { ty: u32, word: u32 },
}

fn tune_args<'a>(args: &mut impl Iterator<Item = &'a str>) -> Result<TuneArgs, &'static str> {
    let name = args.next().and_then(|s| name(s).ok()).ok_or("bad module")?;
    let crc = args
        .next()
        .filter(|s| s.len() == 8 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .ok_or("bad crc")?;
    let slot = args
        .next()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&x| x < MAX_TUNE_SLOTS)
        .ok_or("bad slot")?;
    let action = match args.next() {
        Some("get") => TuneAction::Get,
        Some("reset") => TuneAction::Reset,
        Some(kind @ ("b" | "i" | "f" | "ms")) => {
            let value = args.next().ok_or("missing value")?;
            let (ty, word) = match kind {
                "b" => (
                    1,
                    match value {
                        "0" => 0,
                        "1" => 1,
                        _ => return Err("bad bool"),
                    },
                ),
                "i" => (2, value.parse::<i32>().map_err(|_| "bad integer")? as u32),
                "f" => {
                    let v = value
                        .parse::<f32>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .ok_or("bad float")?;
                    (3, v.to_bits())
                }
                _ => {
                    let v = value
                        .parse::<i32>()
                        .ok()
                        .filter(|&v| v >= 0)
                        .ok_or("bad duration")?;
                    (4, v as u32)
                }
            };
            TuneAction::Set { ty, word }
        }
        _ => return Err("bad action"),
    };
    if args.next().is_some() {
        return Err("extra argument");
    }
    Ok(TuneArgs {
        name,
        crc,
        slot,
        action,
    })
}

/// Parses one command line (without its newline). The image of a `put` is not a line: see
/// [`Input`].
pub fn parse_command(line: &str) -> Result<Command, ParseError> {
    let mut args = line.split_ascii_whitespace();
    let command = args.next().ok_or(ParseError::Empty)?;
    let parsed = match command {
        "put" => {
            let module = name(one(&mut args)?)?;
            let len = number(&mut args)?;
            let crc32 =
                u32::from_str_radix(one(&mut args)?, 16).map_err(|_| ParseError::InvalidCrc)?;
            let allow = match one(&mut args)? {
                "-" => String::new(),
                list if list.len() <= MAX_ALLOW && list.split(',').all(ident) => String::from(list),
                _ => return Err(ParseError::InvalidAllow),
            };
            // `key=value` words after the rights; unknown ones are for newer masters.
            let mut memory = None;
            for word in args.by_ref() {
                match word.split_once('=') {
                    Some(("mem", v)) => {
                        memory = Some(v.parse().map_err(|_| ParseError::InvalidNumber)?)
                    }
                    Some(_) => {}
                    None => return Err(ParseError::TooManyArguments),
                }
            }
            Command::Put {
                name: module,
                len,
                crc32,
                allow,
                memory,
            }
        }
        "list" | "stats" => Command::List,
        "info" => Command::Info,
        "rmax" => Command::ResetMax,
        "log" => Command::Log,
        "journal" => match one(&mut args)? {
            "on" => Command::Journal(true),
            "off" => Command::Journal(false),
            _ => return Err(ParseError::UnknownCommand),
        },
        "tick" => Command::Tick {
            name: name(one(&mut args)?)?,
            count: number(&mut args)?,
            dt_ms: number(&mut args)?,
        },
        "del" => Command::Delete {
            name: name(one(&mut args)?)?,
        },
        "swap" => Command::Swap {
            name: name(one(&mut args)?)?,
        },
        "tune" => {
            let request = number::<u32>(&mut args)?;
            return Ok(Command::Tune {
                request,
                args: tune_args(&mut args),
            });
        }
        "in" | "param" | "force" => {
            let module = name(one(&mut args)?)?;
            let limit = if command == "force" {
                MAX_OUTPUTS
            } else {
                MAX_SLOTS
            };
            let (index, word) = typed_word(&mut args, limit)?;
            match command {
                "in" => Command::SetInput {
                    name: module,
                    index,
                    word,
                },
                "param" => Command::SetParam {
                    name: module,
                    index,
                    word,
                },
                _ => Command::Force {
                    name: module,
                    index,
                    word,
                },
            }
        }
        "unforce" => {
            let module = name(one(&mut args)?)?;
            let index = match one(&mut args)? {
                "all" => None,
                word => match word.parse::<usize>() {
                    Ok(i) if i < MAX_OUTPUTS => Some(i),
                    _ => return Err(ParseError::BadIndex),
                },
            };
            Command::Unforce {
                name: module,
                index,
            }
        }
        "out" => {
            let module = name(one(&mut args)?)?;
            let count = match one(&mut args)?.parse::<usize>() {
                Ok(n) if n <= MAX_OUTPUTS => n,
                _ => return Err(ParseError::BadCount),
            };
            Command::Outputs {
                name: module,
                count,
            }
        }
        "text" => {
            let module = name(one(&mut args)?)?;
            let slot = match one(&mut args)?.parse::<usize>() {
                Ok(n) if n < crab_kernel::host::MAX_DEBUG_TEXT_OUTPUTS => n,
                _ => return Err(ParseError::BadIndex),
            };
            Command::DebugText { name: module, slot }
        }
        "ev" => Command::Events {
            name: name(one(&mut args)?)?,
        },
        "watch" => match one(&mut args)? {
            "mask" => Command::WatchSelect {
                name: name(one(&mut args)?)?,
                crc: u32::from_str_radix(one(&mut args)?, 16).map_err(|_| ParseError::BadIndex)?,
                numbers: u128::from_str_radix(one(&mut args)?, 16)
                    .map_err(|_| ParseError::BadIndex)?,
                texts: u32::from_str_radix(one(&mut args)?, 16)
                    .map_err(|_| ParseError::BadIndex)?,
            },
            _ => return Err(ParseError::UnknownCommand),
        },
        "scope" => match one(&mut args)? {
            "mask" => Command::ScopeMask {
                name: name(one(&mut args)?)?,
                numbers: u128::from_str_radix(one(&mut args)?, 16)
                    .map_err(|_| ParseError::BadIndex)?,
                bits: u128::from_str_radix(one(&mut args)?, 16)
                    .map_err(|_| ParseError::BadIndex)?,
            },
            "add" => {
                let module = name(one(&mut args)?)?;
                let slot = one(&mut args)?
                    .parse::<usize>()
                    .map_err(|_| ParseError::BadIndex)?;
                Command::ScopeAdd { name: module, slot }
            }
            "del" => {
                let module = name(one(&mut args)?)?;
                let slot = one(&mut args)?
                    .parse::<usize>()
                    .map_err(|_| ParseError::BadIndex)?;
                Command::ScopeDel { name: module, slot }
            }
            "clear" => Command::ScopeClear,
            "read" => Command::ScopeRead,
            _ => return Err(ParseError::UnknownCommand),
        },
        "reset" => Command::Reset {
            name: name(one(&mut args)?)?,
        },
        "pins" => Command::Pins,
        "spdump" => Command::SpDump {
            ts_ms: one(&mut args)?
                .parse()
                .map_err(|_| ParseError::InvalidNumber)?,
        },
        "pulsetest" => Command::PulseTest {
            pin: number(&mut args)?,
        },
        "pulsebench" => Command::PulseBench {
            pin: number(&mut args)?,
            runs: number(&mut args)?,
        },
        "bus" | "topic" | "queue" => parse_bus(command, &mut args)?,
        "core" => match one(&mut args)? {
            "info" => Command::CoreInfo,
            "read" => Command::CoreRead {
                offset: number(&mut args)?,
            },
            "erase" => Command::CoreErase,
            _ => return Err(ParseError::UnknownCommand),
        },
        "proj" => match one(&mut args)? {
            "info" => Command::ProjInfo,
            "read" => Command::ProjRead {
                offset: number(&mut args)?,
            },
            _ => return Err(ParseError::UnknownCommand),
        },
        "netkey" => match one(&mut args)? {
            "-" => Command::NetKey(None),
            hex => Command::NetKey(Some(
                crate::netauth::from_hex(hex).ok_or(ParseError::InvalidNumber)?,
            )),
        },
        "netopen" => {
            let on = match one(&mut args)? {
                "1" => true,
                "0" => false,
                _ => return Err(ParseError::InvalidNumber),
            };
            no_more(&mut args)?;
            Command::NetOpen(on)
        }
        "tin" => {
            let hex = one(&mut args)?;
            no_more(&mut args)?;
            let digits = hex.as_bytes();
            if digits.is_empty()
                || digits.len() % 2 != 0
                || digits.len() > 2 * crate::console_in::MAX_CHUNK
            {
                return Err(ParseError::InvalidNumber);
            }
            let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
            let mut bytes = Vec::with_capacity(digits.len() / 2);
            for pair in digits.chunks(2) {
                match (digit(pair[0]), digit(pair[1])) {
                    (Some(hi), Some(lo)) => bytes.push(hi << 4 | lo),
                    _ => return Err(ParseError::InvalidNumber),
                }
            }
            Command::ConsoleIn(bytes)
        }
        "name" => {
            let mut text = String::new();
            for word in args.by_ref() {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(word);
            }
            if text.is_empty() {
                return Err(ParseError::MissingArgument);
            }
            if text == "-" {
                Command::Name(None)
            } else if text.len() > BOARD_NAME_MAX || text.chars().any(char::is_control) {
                return Err(ParseError::InvalidName);
            } else {
                Command::Name(Some(text))
            }
        }
        "selftest" => match one(&mut args)? {
            "panic" => Command::SelfTestPanic,
            "hang" => Command::SelfTestHang,
            "pwm" => Command::SelfTestPwm {
                pin: number(&mut args)?,
                hz: number(&mut args)?,
                pin2: match args.next() {
                    Some(p) => Some(p.parse().map_err(|_| ParseError::InvalidNumber)?),
                    None => None,
                },
            },
            "dac" => Command::SelfTestDac {
                pin: number(&mut args)?,
                code: number(&mut args)?,
            },
            _ => return Err(ParseError::UnknownCommand),
        },
        _ => return Err(ParseError::UnknownCommand),
    };
    no_more(&mut args)?;
    Ok(parsed)
}

/// One text sample, hex so spaces, newline and UTF-8 are never mistaken for protocol fields.
pub fn format_debug_text(name: &str, slot: usize, bytes: Option<&[u8]>) -> String {
    let mut line = alloc::format!("text {name} {slot} ");
    match bytes {
        None => line.push('~'),
        Some([]) => line.push('-'),
        Some(bytes) => {
            for b in bytes.iter().take(128) {
                let _ = write!(line, "{b:02x}");
            }
        }
    }
    line
}

/// `out 0000002a 3f800000`: the first `count` outputs, 8 hex digits each; missing ones are zero.
pub fn format_outputs(outputs: &[u32], count: usize) -> String {
    let mut line = String::from("out");
    for i in 0..count {
        let _ = write!(line, " {:08x}", outputs.get(i).copied().unwrap_or(0));
    }
    line
}

/// `ev <name> <now ms> <lost> <slot>:<value>:<ms> ...`
/// `core <offset> <hex> <crc32 hex>`: one piece of the crash dump; the CRC covers the piece.
pub fn format_core_chunk(offset: usize, data: &[u8]) -> String {
    let mut line = String::with_capacity(24 + data.len() * 2);
    let _ = write!(line, "core {offset} ");
    for b in data {
        let _ = write!(line, "{b:02x}");
    }
    let _ = write!(line, " {:08x}", crate::storage::crc32(data));
    line
}

/// `proj len=<n> crc=<hex>` or `proj none`: what `proj info` tells about the copy.
pub fn format_proj_info(copy: Option<(usize, u32)>) -> String {
    match copy {
        Some((len, crc)) => alloc::format!("proj len={len} crc={crc:08x}"),
        None => String::from("proj none"),
    }
}

/// The answer to `proj read <offset>` for a copy of `total` bytes: `proj <offset> <hex> <crc32
/// hex>` with the piece the CRC covers, or the `err` line. `read(at, buf)` fills `buf` from the
/// copy; it is called once.
pub fn proj_chunk_line(
    total: Option<usize>,
    offset: usize,
    read: impl FnOnce(usize, &mut [u8]) -> bool,
) -> Result<String, &'static str> {
    let total = total.ok_or("err no project")?;
    if offset >= total {
        return Err("err offset past the end");
    }
    let n = PROJ_CHUNK.min(total - offset);
    let mut piece = [0u8; PROJ_CHUNK];
    if !read(offset, &mut piece[..n]) {
        return Err("err flash");
    }
    let line = format_core_chunk(offset, &piece[..n]);
    Ok(line.replacen("core ", "proj ", 1))
}

/// A chronological batch; the host groups samples by module and output.
pub fn format_scope_line<'a>(
    now_ms: u32,
    lost: u32,
    samples: impl IntoIterator<Item = (&'a str, u8, u32, u32)>,
) -> String {
    let mut line = String::new();
    let _ = write!(line, "scope {now_ms} {lost}");
    for (name, slot, word, ms) in samples {
        let _ = write!(line, " {name}:{slot}:{word:x}:{ms}");
    }
    line
}

/// Cumulative rising edge counts for visible Boolean outputs, sampled with one clock.
pub fn format_rates(name: &str, now_ms: u32, steps: u32, mask: u128, counts: &[u32]) -> String {
    let mut line = String::new();
    let _ = write!(line, "rate {name} {now_ms} {steps}");
    for (slot, count) in counts.iter().take(128).enumerate() {
        if mask & (1u128 << slot) != 0 {
            let _ = write!(line, " {slot}:{count}");
        }
    }
    line
}

pub fn format_events(name: &str, now_ms: u32, lost: u32, events: &[(u8, u8, u32)]) -> String {
    let mut line = String::new();
    let _ = write!(line, "ev {name} {now_ms} {lost}");
    for (slot, value, ms) in events {
        let _ = write!(line, " {slot}:{value}:{ms}");
    }
    line
}

/// One line of `pins`: `<pin> <module> out|pwm|pullup fault=0|1|hold[ level=0|1]`.
pub fn format_pin(pin: u8, module: &str, use_: &str, fault: &str, level: Option<bool>) -> String {
    let mut line = String::new();
    let _ = write!(line, "{pin} {module} {use_} fault={fault}");
    if let Some(level) = level {
        let _ = write!(line, " level={}", u8::from(level));
    }
    line
}

/// `bus <module> queue=<cap> lost=<n>`
pub fn format_bus_module(name: &str, cap: usize, lost: u32) -> String {
    let mut line = String::new();
    let _ = write!(line, "bus {name} queue={cap} lost={lost}");
    line
}

/// `topic <name> <state|event> max=<n> refused=<n> last=<hex|->`; the value is shown for a
/// state topic only.
pub fn format_topic(
    name: &str,
    state: bool,
    max_len: usize,
    refused: u32,
    last: Option<&[u8]>,
) -> String {
    let mut line = String::new();
    let kind = if state { "state" } else { "event" };
    let _ = write!(
        line,
        "topic {name} {kind} max={max_len} refused={refused} last="
    );
    match last.filter(|_| state) {
        Some(bytes) => {
            for b in bytes {
                let _ = write!(line, "{b:02x}");
            }
        }
        None => line.push('-'),
    }
    line
}

/// Longest command line; a longer run of bytes with no newline is noise and is dropped.
const MAX_LINE: usize = 512;

/// What [`Input`] made of the bytes received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A command line, trimmed.
    Line(String),
    /// The next chunk of the image of a `put`.
    Chunk(Vec<u8>),
}

/// The bytes of the port as a stream of lines and, after an accepted `put`, of image chunks.
#[derive(Debug, Default)]
pub struct Input {
    buf: Vec<u8>,
    /// Image bytes still expected and the chunk size announced with `ready`.
    body: Option<(usize, usize)>,
}

impl Input {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// The next `len` bytes are an image, taken in chunks of `chunk` (the last one is shorter).
    pub fn expect_body(&mut self, len: usize, chunk: usize) {
        self.body = (len > 0).then_some((len, chunk.max(1)));
    }

    /// Back to lines; what was received of the image so far is dropped.
    /// Forgets what is buffered: a part line and an image body still expected (a network client
    /// came or went; what the other one left must not join the next command).
    pub fn clear(&mut self) {
        self.buf.clear();
        self.body = None;
    }

    pub fn cancel_body(&mut self) {
        self.body = None;
        self.buf.clear();
    }

    pub fn in_body(&self) -> bool {
        self.body.is_some()
    }

    /// The next whole line or chunk, `None` until more bytes come.
    pub fn next_event(&mut self) -> Option<Event> {
        if let Some((left, chunk)) = self.body {
            let n = left.min(chunk);
            if self.buf.len() < n {
                return None;
            }
            let data: Vec<u8> = self.buf.drain(..n).collect();
            self.body = (left > n).then_some((left - n, chunk));
            return Some(Event::Chunk(data));
        }
        loop {
            let Some(end) = self.buf.iter().position(|&b| b == b'\n') else {
                if self.buf.len() > MAX_LINE {
                    self.buf.clear();
                }
                return None;
            };
            let line: Vec<u8> = self.buf.drain(..=end).collect();
            let text = String::from_utf8_lossy(&line);
            let text = text.trim();
            if !text.is_empty() {
                return Some(Event::Line(String::from(text)));
            }
        }
    }
}

#[cfg(test)]
mod core_tests {
    use super::*;

    #[test]
    fn proj_commands_parse() {
        assert_eq!(parse_command("proj info"), Ok(Command::ProjInfo));
        assert_eq!(
            parse_command("proj read 512"),
            Ok(Command::ProjRead { offset: 512 })
        );
        assert!(parse_command("proj").is_err());
        assert!(parse_command("proj read").is_err());
        assert!(parse_command("proj read x").is_err());
        assert!(parse_command("proj erase").is_err());
    }

    #[test]
    fn proj_info_line() {
        assert_eq!(format_proj_info(None), "proj none");
        assert_eq!(
            format_proj_info(Some((1234, 0xdead_beef))),
            "proj len=1234 crc=deadbeef"
        );
    }

    #[test]
    fn proj_chunks_walk_the_whole_copy() {
        let copy: Vec<u8> = (0..1300u32).map(|i| (i * 7) as u8).collect();
        let mut got = Vec::new();
        let mut offset = 0;
        while offset < copy.len() {
            let line = proj_chunk_line(Some(copy.len()), offset, |at, buf| {
                buf.copy_from_slice(&copy[at..at + buf.len()]);
                true
            })
            .unwrap();
            let mut words = line.split(' ');
            assert_eq!(words.next(), Some("proj"));
            assert_eq!(words.next().unwrap().parse::<usize>().unwrap(), offset);
            let hex = words.next().unwrap();
            let piece: Vec<u8> = (0..hex.len() / 2)
                .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
                .collect();
            let crc = u32::from_str_radix(words.next().unwrap(), 16).unwrap();
            assert_eq!(crc, crate::storage::crc32(&piece));
            assert!(piece.len() <= PROJ_CHUNK);
            offset += piece.len();
            got.extend(piece);
        }
        assert_eq!(got, copy);
    }

    #[test]
    fn proj_chunk_errors() {
        let never = |_: usize, _: &mut [u8]| -> bool { unreachable!() };
        assert_eq!(proj_chunk_line(None, 0, never), Err("err no project"));
        assert_eq!(
            proj_chunk_line(Some(10), 10, never),
            Err("err offset past the end")
        );
        assert_eq!(proj_chunk_line(Some(10), 0, |_, _| false), Err("err flash"));
    }

    #[test]
    fn core_commands_parse() {
        assert_eq!(parse_command("core info"), Ok(Command::CoreInfo));
        assert_eq!(
            parse_command("core read 1024"),
            Ok(Command::CoreRead { offset: 1024 })
        );
        assert_eq!(parse_command("core erase"), Ok(Command::CoreErase));
        assert_eq!(parse_command("selftest panic"), Ok(Command::SelfTestPanic));
        assert!(parse_command("core").is_err());
        assert!(parse_command("core read").is_err());
        assert!(parse_command("core read x").is_err());
        assert!(parse_command("core info 1").is_err());
        assert!(parse_command("selftest").is_err());
        assert_eq!(parse_command("selftest hang"), Ok(Command::SelfTestHang));
        assert_eq!(
            parse_command("selftest pwm 4 1000"),
            Ok(Command::SelfTestPwm {
                pin: 4,
                hz: 1000,
                pin2: None
            })
        );
        assert_eq!(
            parse_command("selftest pwm 4 1000 5"),
            Ok(Command::SelfTestPwm {
                pin: 4,
                hz: 1000,
                pin2: Some(5)
            })
        );
        assert_eq!(
            parse_command("selftest dac 25 128"),
            Ok(Command::SelfTestDac { pin: 25, code: 128 })
        );
        assert_eq!(parse_command("netkey -"), Ok(Command::NetKey(None)));
        assert_eq!(
            parse_command(&format!("netkey {}", "0f".repeat(32))),
            Ok(Command::NetKey(Some([0x0f; 32])))
        );
        assert!(parse_command("netkey 0f").is_err());
        assert_eq!(parse_command("netopen 1"), Ok(Command::NetOpen(true)));
        assert_eq!(parse_command("netopen 0"), Ok(Command::NetOpen(false)));
        assert!(parse_command("netopen 2").is_err());
        assert!(parse_command("netopen").is_err());
        assert!(parse_command("netopen 1 1").is_err());
        assert_eq!(
            parse_command("name Pump  station"),
            Ok(Command::Name(Some("Pump station".into())))
        );
        assert_eq!(parse_command("name -"), Ok(Command::Name(None)));
        assert_eq!(
            parse_command("tin 6869 0a"),
            Err(ParseError::TooManyArguments)
        );
        assert_eq!(
            parse_command("tin 68690A"),
            Ok(Command::ConsoleIn(vec![0x68, 0x69, 0x0a]))
        );
        assert_eq!(parse_command("tin 686"), Err(ParseError::InvalidNumber));
        assert_eq!(parse_command("tin zz"), Err(ParseError::InvalidNumber));
        assert_eq!(parse_command("tin"), Err(ParseError::MissingArgument));
        let long = "41".repeat(crate::console_in::MAX_CHUNK + 1);
        assert_eq!(
            parse_command(&format!("tin {long}")),
            Err(ParseError::InvalidNumber)
        );
        assert!(parse_command("name").is_err());
        assert!(parse_command(&format!("name {}", "x".repeat(41))).is_err());
        assert!(parse_command("selftest other").is_err());
    }

    #[test]
    fn core_chunk_line() {
        let line = format_core_chunk(512, &[0x00, 0xab, 0x7f]);
        let crc = crate::storage::crc32(&[0x00, 0xab, 0x7f]);
        assert_eq!(line, alloc::format!("core 512 00ab7f {crc:08x}"));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn tune_words_and_bounds() {
        use super::*;
        let get = |text: &str| match parse_command(text).unwrap() {
            Command::Tune { request: 7, args } => args.map(|a| a.action),
            other => panic!("unexpected tuning response: {other:?}"),
        };
        assert_eq!(get("tune 7 logic deadBEEF 63 get"), Ok(TuneAction::Get));
        assert_eq!(get("tune 7 logic deadbeef 0 reset"), Ok(TuneAction::Reset));
        for (value, ty, word) in [
            ("b 0", 1, 0),
            ("b 1", 1, 1),
            ("i -2147483648", 2, 0x80000000),
            ("f 1.25e-1", 3, 0.125_f32.to_bits()),
            ("ms 2147483647", 4, 2147483647),
        ] {
            assert_eq!(
                get(&alloc::format!("tune 7 logic deadbeef 0 {value}")),
                Ok(TuneAction::Set { ty, word })
            );
        }
        for args in [
            "logic deadbeef 64 get",
            "logic ee 0 get",
            "logic deadbeeg 0 get",
            "logic deadbeef 0 get 1",
            "logic deadbeef 0 b 2",
            "logic deadbeef 0 i 2147483648",
            "logic deadbeef 0 f NaN",
            "logic deadbeef 0 f 1e40",
            "logic deadbeef 0 ms -1",
            "logic deadbeef 0 ms 2147483648",
            "logic deadbeef 0 i",
        ] {
            assert!(get(&alloc::format!("tune 7 {args}")).is_err(), "{args}");
        }
        assert!(parse_command("tune 4294967296 logic deadbeef 0 get").is_err());
        assert!(parse_command("param logic 8 i 1").is_err());
    }
    use super::*;

    #[test]
    fn parses_put_as_the_editor_sends_it() {
        assert_eq!(
            parse_command("put pump 1024 00a1b2c3 gpio_write,gpio_read mem=4096"),
            Ok(Command::Put {
                name: String::from("pump"),
                len: 1024,
                crc32: 0x00a1_b2c3,
                allow: String::from("gpio_write,gpio_read"),
                memory: Some(4096),
            })
        );
        // No rights, no memory, a word of a newer editor.
        assert_eq!(
            parse_command("put pump 8 0 - later=1"),
            Ok(Command::Put {
                name: String::from("pump"),
                len: 8,
                crc32: 0,
                allow: String::new(),
                memory: None,
            })
        );
    }

    #[test]
    fn parses_the_other_commands() {
        assert_eq!(parse_command("list"), Ok(Command::List));
        assert_eq!(parse_command("stats"), Ok(Command::List));
        assert_eq!(parse_command("info"), Ok(Command::Info));
        assert_eq!(parse_command("rmax"), Ok(Command::ResetMax));
        assert_eq!(parse_command("log"), Ok(Command::Log));
        assert_eq!(parse_command("journal on"), Ok(Command::Journal(true)));
        assert_eq!(parse_command("journal off"), Ok(Command::Journal(false)));
        assert!(parse_command("journal on extra").is_err());
        assert!(parse_command("journal invalid").is_err());
        assert_eq!(
            parse_command("tick sheet_1 3 20"),
            Ok(Command::Tick {
                name: String::from("sheet_1"),
                count: 3,
                dt_ms: 20
            })
        );
        assert_eq!(
            parse_command("del sheet_1"),
            Ok(Command::Delete {
                name: String::from("sheet_1")
            })
        );
        assert_eq!(
            parse_command("swap sheet_1"),
            Ok(Command::Swap {
                name: String::from("sheet_1")
            })
        );
    }

    #[test]
    fn rejects_bad_input_without_panicking() {
        assert_eq!(parse_command(""), Err(ParseError::Empty));
        assert_eq!(parse_command("fly"), Err(ParseError::UnknownCommand));
        assert_eq!(
            parse_command("put x nope 00 -"),
            Err(ParseError::InvalidNumber)
        );
        assert_eq!(parse_command("put x 1 zzzz -"), Err(ParseError::InvalidCrc));
        assert_eq!(
            parse_command("put x 1 00 gpio write"),
            Err(ParseError::TooManyArguments)
        );
        assert_eq!(
            parse_command("put x 1 00 gpio/write"),
            Err(ParseError::InvalidAllow)
        );
        assert_eq!(
            parse_command("put x 1 00 - mem=lots"),
            Err(ParseError::InvalidNumber)
        );
        assert_eq!(parse_command("del bad/name"), Err(ParseError::InvalidName));
        assert_eq!(
            parse_command("del a_name_longer_than_15"),
            Err(ParseError::InvalidName)
        );
        assert_eq!(parse_command("tick x 1"), Err(ParseError::MissingArgument));
        assert_eq!(
            parse_command("list extra"),
            Err(ParseError::TooManyArguments)
        );
    }

    fn typed(cmd: &str) -> Command {
        parse_command(cmd).unwrap()
    }

    #[test]
    fn parses_the_debugger_commands() {
        let n = || String::from("s");
        assert_eq!(
            typed("force s 3 i 1"),
            Command::Force {
                name: n(),
                index: 3,
                word: 1
            }
        );
        assert_eq!(
            typed("force s 4 f 2.5"),
            Command::Force {
                name: n(),
                index: 4,
                word: 2.5f32.to_bits()
            }
        );
        assert_eq!(
            typed("in s 0 i -5"),
            Command::SetInput {
                name: n(),
                index: 0,
                word: (-5i32) as u32
            }
        );
        assert_eq!(
            typed("in s 0 i 99999999999"),
            Command::SetInput {
                name: n(),
                index: 0,
                word: i32::MAX as u32
            }
        );
        assert_eq!(
            typed("param s 7 i -99999999999999999999999"),
            Command::SetParam {
                name: n(),
                index: 7,
                word: i32::MIN as u32
            }
        );
        assert_eq!(
            typed("unforce s all"),
            Command::Unforce {
                name: n(),
                index: None
            }
        );
        assert_eq!(
            typed("unforce s 7"),
            Command::Unforce {
                name: n(),
                index: Some(7)
            }
        );
        assert_eq!(
            typed("out s 12"),
            Command::Outputs {
                name: n(),
                count: 12
            }
        );
        assert_eq!(
            typed("out s 128"),
            Command::Outputs {
                name: n(),
                count: 128
            }
        );
        assert_eq!(typed("ev s"), Command::Events { name: n() });
        assert_eq!(typed("text s 2"), Command::DebugText { name: n(), slot: 2 });
        assert_eq!(
            format_debug_text("s", 2, Some(b"a\n b")),
            "text s 2 610a2062"
        );
        assert_eq!(format_debug_text("s", 2, Some(b"")), "text s 2 -");
        assert_eq!(typed("reset s"), Command::Reset { name: n() });
        assert_eq!(typed("pins"), Command::Pins);
        assert_eq!(
            typed("spdump 1700000000000"),
            Command::SpDump {
                ts_ms: 1_700_000_000_000
            }
        );
        assert_eq!(typed("pulsetest 4"), Command::PulseTest { pin: 4 });
        assert_eq!(parse_command("pulsetest"), Err(ParseError::MissingArgument));
        assert_eq!(
            typed("pulsebench 4 50"),
            Command::PulseBench { pin: 4, runs: 50 }
        );
        assert_eq!(
            parse_command("pulsebench 4"),
            Err(ParseError::MissingArgument)
        );
        assert_eq!(
            parse_command("pulsebench 4 x"),
            Err(ParseError::InvalidNumber)
        );
        assert_eq!(parse_command("spdump"), Err(ParseError::MissingArgument));
        assert_eq!(parse_command("spdump x"), Err(ParseError::InvalidNumber));
    }

    #[test]
    fn parses_floats_as_rust_prints_them() {
        let bits = |text: &str| match typed(&format!("in s 1 f {text}")) {
            Command::SetInput { word, .. } => word,
            other => panic!("{other:?}"),
        };
        assert_eq!(bits("1e20"), 1e20f32.to_bits());
        assert_eq!(bits("inf"), f32::INFINITY.to_bits());
        assert_eq!(bits("-inf"), f32::NEG_INFINITY.to_bits());
        assert!(f32::from_bits(bits("NaN")).is_nan());
        assert_eq!(bits("-0"), (-0.0f32).to_bits());
    }

    #[test]
    fn rejects_bad_debugger_commands() {
        let err = |cmd: &str| parse_command(cmd).unwrap_err();
        assert_eq!(err("in s 8 i 1"), ParseError::BadIndexOrType);
        assert_eq!(err("in s -1 i 1"), ParseError::BadIndexOrType);
        assert_eq!(err("force s 128 i 1"), ParseError::BadIndexOrType);
        assert_eq!(err("in s 0 x 1"), ParseError::BadIndexOrType);
        assert_eq!(err("in s 0 i abc"), ParseError::InvalidNumber);
        assert_eq!(err("in s 0 i 1.5"), ParseError::InvalidNumber);
        assert_eq!(err("in s 0 f abc"), ParseError::InvalidNumber);
        assert_eq!(err("out s 129"), ParseError::BadCount);
        assert_eq!(err("out s many"), ParseError::BadCount);
        assert_eq!(err("unforce s 128"), ParseError::BadIndex);
        assert_eq!(err("unforce s none"), ParseError::BadIndex);
        assert_eq!(err("unforce s"), ParseError::MissingArgument);
        assert_eq!(err("in s 0 i"), ParseError::MissingArgument);
        assert_eq!(err("in s"), ParseError::MissingArgument);
        assert_eq!(err("out s"), ParseError::MissingArgument);
        assert_eq!(err("ev"), ParseError::MissingArgument);
        assert_eq!(err("reset bad/name"), ParseError::InvalidName);
        assert_eq!(err("force bad/name 0 i 1"), ParseError::InvalidName);
        assert_eq!(err("pins x"), ParseError::TooManyArguments);
        assert_eq!(err("ev s x"), ParseError::TooManyArguments);
    }

    #[test]
    fn scope_commands_parse_and_format() {
        assert_eq!(
            typed("watch mask sheet1 1234abcd 80000000000000010000000180000000 80000001"),
            Command::WatchSelect {
                name: "sheet1".into(),
                crc: 0x1234abcd,
                numbers: 0x80000000000000010000000180000000,
                texts: 0x80000001,
            }
        );
        assert_eq!(
            parse_command("watch mask sheet1 nope 1 1"),
            Err(ParseError::BadIndex)
        );
        assert_eq!(
            parse_command("watch mask sheet1 1234 1 100000000"),
            Err(ParseError::BadIndex)
        );

        assert_eq!(
            typed("scope mask sheet1 10000000000000001 a"),
            Command::ScopeMask {
                name: "sheet1".into(),
                numbers: (1 << 64) | 1,
                bits: 10
            }
        );
        assert_eq!(
            typed("scope add sheet1 2"),
            Command::ScopeAdd {
                name: "sheet1".into(),
                slot: 2
            }
        );
        assert_eq!(
            typed("scope del sheet1 2"),
            Command::ScopeDel {
                name: "sheet1".into(),
                slot: 2
            }
        );
        assert_eq!(typed("scope clear"), Command::ScopeClear);
        assert_eq!(typed("scope read"), Command::ScopeRead);
        assert_eq!(
            format_scope_line(
                1000,
                3,
                [
                    ("sheet1", 2, 0x2a, 990),
                    ("sheet2", 1, 0x2b, 1000),
                    ("sheet1", 2, 0x2c, 1000)
                ]
            ),
            "scope 1000 3 sheet1:2:2a:990 sheet2:1:2b:1000 sheet1:2:2c:1000"
        );
    }

    #[test]
    fn debugger_errors_use_the_cpp_words() {
        assert_eq!(ParseError::BadIndexOrType.to_string(), "bad index or type");
        assert_eq!(ParseError::BadIndex.to_string(), "bad index");
        assert_eq!(ParseError::BadCount.to_string(), "bad count");
    }

    #[test]
    fn formats_the_debugger_answers() {
        assert_eq!(
            format_outputs(&[42, 0x3f80_0000], 3),
            "out 0000002a 3f800000 00000000"
        );
        assert_eq!(format_outputs(&[1], 0), "out");
        assert_eq!(
            format_events("s", 1000, 2, &[(3, 1, 990), (3, 0, 995)]),
            "ev s 1000 2 3:1:990 3:0:995"
        );
        assert_eq!(format_events("s", 1000, 0, &[]), "ev s 1000 0");
        assert_eq!(
            format_pin(2, "blink", "out", "0", Some(true)),
            "2 blink out fault=0 level=1"
        );
        assert_eq!(
            format_pin(4, "blink", "pwm", "hold", None),
            "4 blink pwm fault=hold"
        );
        assert_eq!(
            format_pin(5, "m", "out", "1", Some(false)),
            "5 m out fault=1 level=0"
        );
    }

    #[test]
    fn input_splits_lines_and_image_chunks() {
        let mut input = Input::new();
        input.push(b"\r\n  list\r\nput a 5 0 -");
        assert_eq!(input.next_event(), Some(Event::Line(String::from("list"))));
        assert_eq!(input.next_event(), None);
        input.push(b"\n");
        assert_eq!(
            input.next_event(),
            Some(Event::Line(String::from("put a 5 0 -")))
        );
        // The image may hold newlines and comes in pieces of any size.
        input.expect_body(5, 2);
        input.push(b"\n");
        assert_eq!(input.next_event(), None);
        input.push(b"\n\n\n\nlist\n");
        assert_eq!(input.next_event(), Some(Event::Chunk(b"\n\n".to_vec())));
        assert_eq!(input.next_event(), Some(Event::Chunk(b"\n\n".to_vec())));
        assert!(input.in_body());
        assert_eq!(input.next_event(), Some(Event::Chunk(b"\n".to_vec())));
        assert!(!input.in_body());
        assert_eq!(input.next_event(), Some(Event::Line(String::from("list"))));
    }

    #[test]
    fn input_drops_a_cancelled_image_and_noise() {
        let mut input = Input::new();
        input.expect_body(100, 10);
        input.push(b"12345");
        input.cancel_body();
        input.push(b"list\n");
        assert_eq!(input.next_event(), Some(Event::Line(String::from("list"))));
        input.push(&[b'x'; MAX_LINE + 1]);
        assert_eq!(input.next_event(), None);
        input.push(b"info\n");
        assert_eq!(input.next_event(), Some(Event::Line(String::from("info"))));
    }

    #[test]
    fn bus_commands_parse() {
        assert_eq!(parse_command("bus"), Ok(Command::Bus));
        assert_eq!(
            parse_command("topic temp state 4"),
            Ok(Command::Topic {
                name: "temp".into(),
                state: true,
                max_len: 4
            })
        );
        assert_eq!(
            parse_command("queue pump 16"),
            Ok(Command::Queue {
                name: "pump".into(),
                cap: 16
            })
        );
        for bad in [
            "bus x",
            "topic",
            "topic t",
            "topic t flag 4",
            "topic t state 0",
            "topic t state 65",
            "topic t state 4 5",
            "topic aaaaaaaaaaaaaaaaaaaaaaaa event 4",
            "topic bad-name event 4",
            "queue",
            "queue m",
            "queue m 0",
            "queue m 17",
            "queue m 2 3",
        ] {
            assert_eq!(parse_command(bad), Err(ParseError::BadBus), "{bad}");
        }
        assert_eq!(ParseError::BadBus.to_string(), "bad bus command");
    }

    #[test]
    fn bus_lines_format() {
        assert_eq!(format_bus_module("pump", 8, 3), "bus pump queue=8 lost=3");
        assert_eq!(
            format_topic("t", true, 4, 1, Some(&[0x0a, 0xff])),
            "topic t state max=4 refused=1 last=0aff"
        );
        assert_eq!(
            format_topic("t", true, 4, 0, None),
            "topic t state max=4 refused=0 last=-"
        );
        assert_eq!(
            format_topic("e", false, 8, 0, Some(&[1])),
            "topic e event max=8 refused=0 last=-"
        );
    }
}
