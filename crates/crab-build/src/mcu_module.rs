//! Uploading one module image (`.wasm`, or the `.aot` built from it) to the master firmware over a
//! serial link. The master tells the kind by the magic of the image; the protocol is the same.
//!
//! Protocol (lines end with `\n`): `put <name> <len> <crc32 hex> <allow,list|-> mem=<bytes>`, the
//! master answers `ready <chunk>`, then the bytes follow in chunks of up to `<chunk>`, each answered
//! `ack <bytes so far>`; at the end the master answers `swap_us=…` and `ok`, or `err …`. The module
//! is stored in the flash of the board and (re)started without a reset (`specs/mcu-memory`).
//! A master before that answers a bare `ready` and takes all the bytes at once.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::wamrc::{self, AotTarget, WamrcError};

/// Longest module name the master accepts.
pub const MAX_NAME: usize = 15;
/// How long to wait for any answer of the master.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

/// Why a module could not be uploaded.
#[derive(Debug, thiserror::Error)]
pub enum ModuleUploadError {
    #[error("имя модуля «{0}» не подходит: до {MAX_NAME} символов, только a-z, 0-9 и «_»")]
    BadName(String),
    #[error("в списке прав недопустимое имя «{0}»")]
    BadAllow(String),
    #[error("файл не похож на модуль (нет заголовка \\0asm или \\0aot)")]
    NotWasm,
    #[error("ошибка связи с платой: {0}")]
    Io(#[from] io::Error),
    #[error("плата не ответила за {} с", ANSWER_TIMEOUT.as_secs())]
    Timeout,
    #[error("мастер-прошивка не отвечает: на плате другая прошивка, не тот порт или плата ещё загружается")]
    NoMaster,
    #[error("плата отклонила модуль: {0}")]
    Rejected(String),
    #[error("модуль собран старой версией CrabLogic (нет сведений о памяти): пересоберите его")]
    OldModule,
    #[error("мастер не удалил модуль «{0}»")]
    NotDeleted(String),
    #[error("копия проекта на плате не помещается: {0} байт, больше {MAX_PROJECT_COPY}")]
    ProjectCopyTooBig(usize),
    #[error("на плате нет копии проекта: залейте модули (📦)")]
    NoProjectCopy,
    #[error("мастер на плате не умеет хранить копию проекта: перепрошейте мастер")]
    OldMasterNoCopy,
    #[error("копия проекта на плате повреждена: {0}")]
    BadProjectCopy(String),
}

/// The area of the master that holds the copy of the project (`specs/board-copy`). It is data, not
/// a module: the lists of modules to remove never include it.
pub const PROJECT_AREA: &str = "_project";
/// Longest copy of the project the master takes.
/// Longest board line accepted (the longest legit one is a `proj` piece in hex).
const MAX_LINE: usize = 64 * 1024;

pub const MAX_PROJECT_COPY: usize = 128 * 1024;

/// What the master reported about a stored module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleUploaded {
    /// Time the master spent storing and restarting the module, microseconds.
    pub swap_us: Option<u32>,
}

/// CRC-32 (IEEE 802.3), as the master computes it.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// For a master that takes a module at once (bare `ready`): bytes sent at once, and the pause after
/// each piece.
const UPLOAD_PIECE: usize = 1024;
const PIECE_PAUSE: Duration = Duration::from_millis(15);

/// Bytes of memory the module needs, from its `crab.mem` section (`specs/mcu-memory`); `None` for a
/// module built before the section existed.
pub fn module_memory(wasm: &[u8]) -> Option<u32> {
    for payload in wasmparser::Parser::new(0).parse_all(wasm) {
        if let Ok(wasmparser::Payload::CustomSection(section)) = payload {
            if section.name() == crab_codegen::wasm::MEM_SECTION {
                let bytes: [u8; 4] = section.data().try_into().ok()?;
                return Some(u32::from_le_bytes(bytes));
            }
        }
    }
    None
}

fn check_name_and_allow(name: &str, allow: &[String]) -> Result<(), ModuleUploadError> {
    let valid_ident = |s: &str| {
        !s.is_empty()
            && s.len() <= MAX_NAME
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    };
    if !valid_ident(name) {
        return Err(ModuleUploadError::BadName(name.to_owned()));
    }
    if let Some(bad) = allow.iter().find(|a| !valid_ident(a)) {
        return Err(ModuleUploadError::BadAllow(bad.clone()));
    }
    Ok(())
}

/// Longest board name the master takes, bytes.
pub const BOARD_NAME_MAX: usize = 40;

/// Tells the master the project name it shows in the network search (`name <text>`; an empty
/// name clears it). The name is cut to [`BOARD_NAME_MAX`] bytes on a char boundary and control
/// characters become spaces. A master that does not know the command answers `err`: returned as
/// `false`, not as a failure, so callers can ignore it.
pub fn set_board_name<P: Read + Write>(
    port: &mut P,
    name: &str,
) -> Result<bool, ModuleUploadError> {
    let mut text = String::new();
    for word in name.split_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.extend(word.chars().filter(|c| !c.is_control()));
    }
    while text.len() > BOARD_NAME_MAX {
        text.pop();
    }
    let text = text.trim_end();
    let command = if text.is_empty() {
        "name -\n".to_owned()
    } else {
        format!("name {text}\n")
    };
    port.write_all(command.as_bytes())?;
    port.flush()?;
    // The board may print log lines before it answers.
    for _ in 0..16 {
        match read_line_within(port, Duration::from_millis(700)) {
            Ok(line) if line == "ok" => return Ok(true),
            Ok(line) if line.starts_with("err") => return Ok(false),
            Ok(_) => {}
            Err(ModuleUploadError::Timeout) => return Ok(false),
            Err(e) => return Err(e),
        }
    }
    Ok(false)
}

/// Sends `wasm` to the master as module `name` with the hardware rights in `allow`.
pub fn upload_module<P: Read + Write>(
    port: &mut P,
    name: &str,
    wasm: &[u8],
    allow: &[String],
) -> Result<ModuleUploaded, ModuleUploadError> {
    upload_module_progress(port, name, wasm, allow, &mut |_| {})
}

pub fn upload_module_progress<P: Read + Write>(
    port: &mut P,
    name: &str,
    wasm: &[u8],
    allow: &[String],
    progress: &mut dyn FnMut(usize),
) -> Result<ModuleUploaded, ModuleUploadError> {
    // Same order of errors as before: name, rights, header, memory section.
    check_name_and_allow(name, allow)?;
    if !wasm.starts_with(b"\0asm") {
        return Err(ModuleUploadError::NotWasm);
    }
    let mem = module_memory(wasm).ok_or(ModuleUploadError::OldModule)?;
    upload_image_progress(port, name, wasm, mem, allow, progress)
}

/// Sends a ready image (`.wasm` or the `.aot` built from it) to the master as module `name`.
/// `mem` is the memory the module needs (`module_memory` of its `.wasm`).
pub fn upload_image<P: Read + Write>(
    port: &mut P,
    name: &str,
    image: &[u8],
    mem: u32,
    allow: &[String],
) -> Result<ModuleUploaded, ModuleUploadError> {
    upload_image_progress(port, name, image, mem, allow, &mut |_| {})
}

pub fn upload_image_progress<P: Read + Write>(
    port: &mut P,
    name: &str,
    image: &[u8],
    mem: u32,
    allow: &[String],
    progress: &mut dyn FnMut(usize),
) -> Result<ModuleUploaded, ModuleUploadError> {
    check_name_and_allow(name, allow)?;
    if !(image.starts_with(b"\0asm") || image.starts_with(b"\0aot")) {
        return Err(ModuleUploadError::NotWasm);
    }
    let rights = if allow.is_empty() {
        "-".to_owned()
    } else {
        allow.join(",")
    };
    put_image(port, name, image, &format!("{rights} mem={mem}"), progress)
}

/// Sends the copy of the project (`Project::board_copy`) to the master as the area
/// [`PROJECT_AREA`]. The old copy stays until the new one is stored whole. A master without the
/// copy answers that the data is not a module: told apart as [`ModuleUploadError::OldMasterNoCopy`].
pub fn upload_project_copy<P: Read + Write>(
    port: &mut P,
    copy: &[u8],
) -> Result<(), ModuleUploadError> {
    upload_project_copy_progress(port, copy, &mut |_| {})
}

pub fn upload_project_copy_progress<P: Read + Write>(
    port: &mut P,
    copy: &[u8],
    progress: &mut dyn FnMut(usize),
) -> Result<(), ModuleUploadError> {
    if copy.len() > MAX_PROJECT_COPY {
        return Err(ModuleUploadError::ProjectCopyTooBig(copy.len()));
    }
    put_image(port, PROJECT_AREA, copy, "-", progress)
        .map(|_| ())
        .map_err(|e| match e {
            ModuleUploadError::Rejected(r) if r.contains("not a module") => {
                ModuleUploadError::OldMasterNoCopy
            }
            other => other,
        })
}

/// The `put` exchange: header, chunks, answer. `tail` is what follows name, length and CRC.
fn put_image<P: Read + Write>(
    port: &mut P,
    name: &str,
    image: &[u8],
    tail: &str,
    progress: &mut dyn FnMut(usize),
) -> Result<ModuleUploaded, ModuleUploadError> {
    // The board may have printed boot messages or answers to earlier commands.
    drain(port)?;
    // One overall limit however many log lines the board prints; generous per byte for slow links.
    let deadline = Instant::now() + ANSWER_TIMEOUT + Duration::from_millis(image.len() as u64);
    let header = format!("put {name} {} {:08x} {tail}\n", image.len(), crc32(image));
    port.write_all(header.as_bytes())?;
    port.flush()?;
    // `None` for a master that takes the module at once.
    let chunk = loop {
        let line = read_line(port)?;
        check_deadline(deadline)?;
        if line == "ready" {
            break None;
        }
        if let Some(n) = line.strip_prefix("ready ") {
            match n.trim().parse::<usize>() {
                Ok(n) if n > 0 => break Some(n),
                _ => {
                    return Err(ModuleUploadError::Rejected(format!(
                        "непонятный ответ «{line}»"
                    )))
                }
            }
        }
        if let Some(reason) = line.strip_prefix("err") {
            return Err(ModuleUploadError::Rejected(reason.trim().to_owned()));
        }
    };
    match chunk {
        // Each chunk waits for the master to write the one before into the flash.
        Some(chunk) => {
            let mut sent = 0;
            for piece in image.chunks(chunk) {
                port.write_all(piece)?;
                port.flush()?;
                sent += piece.len();
                loop {
                    let line = read_line(port)?;
                    check_deadline(deadline)?;
                    if let Some(at) = line.strip_prefix("ack ") {
                        if at.trim().parse::<usize>().ok() != Some(sent) {
                            return Err(ModuleUploadError::Rejected(format!(
                                "плата приняла не столько байт: «{line}», отправлено {sent}"
                            )));
                        }
                        progress(sent);
                        break;
                    }
                    if let Some(reason) = line.strip_prefix("err") {
                        return Err(ModuleUploadError::Rejected(reason.trim().to_owned()));
                    }
                }
            }
        }
        // In pieces: the native USB of an ESP32-C3 has a receive buffer of a few KB and drops what
        // does not fit when the master has not read yet (a module of 8 KB came out with a wrong CRC).
        None => {
            let mut sent = 0;
            for piece in image.chunks(UPLOAD_PIECE) {
                port.write_all(piece)?;
                port.flush()?;
                std::thread::sleep(PIECE_PAUSE);
                sent += piece.len();
                progress(sent);
            }
        }
    }
    let mut swap_us = None;
    loop {
        let line = read_line(port)?;
        check_deadline(deadline)?;
        if let Some(value) = line.strip_prefix("swap_us=") {
            swap_us = value.trim().parse().ok();
        } else if line == "ok" {
            return Ok(ModuleUploaded { swap_us });
        } else if let Some(reason) = line.strip_prefix("err") {
            return Err(ModuleUploadError::Rejected(reason.trim().to_owned()));
        }
    }
}

/// Reads the copy of the project back from the master (`proj info`, `proj read`), each piece with
/// its CRC and the whole against the CRC the master reported. The bytes are what
/// `Project::board_copy` made: open them with `Project::from_board_copy`.
pub fn read_project_copy<P: Read + Write>(port: &mut P) -> Result<Vec<u8>, ModuleUploadError> {
    drain(port)?;
    port.write_all(b"proj info\n")?;
    port.flush()?;
    let mut info = None;
    let info_deadline = Instant::now() + ANSWER_TIMEOUT;
    loop {
        let line = read_line(port)?;
        check_deadline(info_deadline)?;
        if line == "ok" {
            break;
        }
        if line.starts_with("err") {
            return Err(ModuleUploadError::OldMasterNoCopy);
        }
        if line.starts_with("proj") {
            info = Some(line);
        }
    }
    let info = info
        .ok_or_else(|| ModuleUploadError::BadProjectCopy("нет ответа на proj info".to_owned()))?;
    let (len, crc) = match parse_proj_info(&info).map_err(ModuleUploadError::BadProjectCopy)? {
        Some(found) => found,
        None => return Err(ModuleUploadError::NoProjectCopy),
    };
    let mut copy = Vec::with_capacity(len);
    // Each piece is a short exchange; the whole read is bounded by the size.
    let deadline = Instant::now() + ANSWER_TIMEOUT + Duration::from_millis(len as u64);
    while copy.len() < len {
        port.write_all(format!("proj read {}\n", copy.len()).as_bytes())?;
        port.flush()?;
        let mut piece = None;
        loop {
            let line = read_line(port)?;
            check_deadline(deadline)?;
            if line == "ok" {
                break;
            }
            if let Some(reason) = line.strip_prefix("err") {
                return Err(ModuleUploadError::BadProjectCopy(reason.trim().to_owned()));
            }
            if line.starts_with("proj") {
                piece = Some(line);
            }
        }
        let bytes = piece
            .ok_or_else(|| ModuleUploadError::BadProjectCopy("нет куска копии".into()))
            .and_then(|l| {
                parse_proj_chunk(&l, copy.len()).map_err(ModuleUploadError::BadProjectCopy)
            })?;
        copy.extend_from_slice(&bytes);
    }
    if copy.len() != len || crc32(&copy) != crc {
        return Err(ModuleUploadError::BadProjectCopy(
            "длина или CRC не совпали".into(),
        ));
    }
    Ok(copy)
}

/// `proj none` is `Ok(None)`, `proj len=<n> crc=<hex>` is the length and CRC.
fn parse_proj_info(line: &str) -> Result<Option<(usize, u32)>, String> {
    let bad = || format!("непонятный ответ «{line}»");
    let rest = line.strip_prefix("proj").ok_or_else(bad)?.trim();
    if rest == "none" {
        return Ok(None);
    }
    let (mut len, mut crc) = (None, None);
    for word in rest.split_whitespace() {
        match word.split_once('=') {
            Some(("len", v)) => len = v.parse().ok(),
            Some(("crc", v)) => crc = u32::from_str_radix(v, 16).ok(),
            _ => {}
        }
    }
    match (len, crc) {
        (Some(len), Some(_)) if len > MAX_PROJECT_COPY => Err(format!(
            "копия проекта на плате слишком велика: {len} байт, больше {MAX_PROJECT_COPY}"
        )),
        (Some(len), Some(crc)) => Ok(Some((len, crc))),
        _ => Err(bad()),
    }
}

/// `proj <offset> <hex> <crc>`: the piece at `offset`, checked against its CRC.
fn parse_proj_chunk(line: &str, offset: usize) -> Result<Vec<u8>, String> {
    let mut words = line.split_whitespace();
    let (Some("proj"), Some(at), Some(hex), Some(crc), None) = (
        words.next(),
        words.next(),
        words.next(),
        words.next(),
        words.next(),
    ) else {
        return Err(format!("непонятный кусок «{line}»"));
    };
    if at.parse::<usize>().ok() != Some(offset) {
        return Err(format!(
            "кусок не с того места: ждали {offset}, пришло {at}"
        ));
    }
    if hex.len() % 2 != 0 || !hex.is_ascii() {
        return Err("в куске нечётное число цифр".into());
    }
    let bytes: Option<Vec<u8>> = (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok())
        .collect();
    let bytes = bytes.ok_or("в куске не шестнадцатеричные цифры")?;
    if u32::from_str_radix(crc, 16).ok() != Some(crc32(&bytes)) {
        return Err(format!("CRC куска с места {offset} не совпал"));
    }
    Ok(bytes)
}

/// Deletes module `name` from the master (`del`): its outputs go to the safe state and its flash
/// area is freed.
pub fn delete_module<P: Read + Write>(port: &mut P, name: &str) -> Result<(), ModuleUploadError> {
    check_name_and_allow(name, &[])?;
    drain(port)?;
    port.write_all(format!("del {name}\n").as_bytes())?;
    port.flush()?;
    loop {
        let line = read_line(port)?;
        if line == "ok" {
            return Ok(());
        }
        if line.starts_with("err") {
            return Err(ModuleUploadError::NotDeleted(name.to_owned()));
        }
    }
}

/// What goes to the board for one module.
pub struct ModuleImage {
    pub bytes: Vec<u8>,
    /// AOT image; otherwise the `.wasm` itself.
    pub aot: bool,
    /// Why the module goes as `.wasm` although the master takes AOT (shown to the user as a warning).
    pub warning: Option<String>,
}

/// Picks the image for a master: AOT when it runs AOT and the compiler is at hand, else the `.wasm`.
/// `wamrc` is asked for the compiler only when there is no cached image (it may download it).
/// The only error is `Cancelled`; any other failure falls back to the `.wasm` with a warning, so
/// work does not stop without internet.
pub fn module_image(
    info: &MasterInfo,
    wasm: &[u8],
    cache: &Path,
    wamrc: &mut dyn FnMut(AotTarget) -> Result<PathBuf, WamrcError>,
) -> Result<ModuleImage, WamrcError> {
    let plain = |warning| ModuleImage {
        bytes: wasm.to_vec(),
        aot: false,
        warning,
    };
    let Some(target) = info.aot_target() else {
        return Ok(plain(None));
    };
    let aot = |bytes| ModuleImage {
        bytes,
        aot: true,
        warning: None,
    };
    if let Some(bytes) = wamrc::cached(wasm, target, cache) {
        return Ok(aot(bytes));
    }
    let built = wamrc(target).and_then(|exe| wamrc::compile(&exe, wasm, target, cache));
    match built {
        Ok(bytes) => Ok(aot(bytes)),
        Err(WamrcError::Cancelled) => Err(WamrcError::Cancelled),
        Err(e) => Ok(plain(Some(format!(
            "Модуль залит без AOT-компиляции и будет работать медленнее (в интерпретаторе): {e}"
        )))),
    }
}

/// What a master says about itself in the answer to `stats`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MasterInfo {
    /// `id=`: the fingerprint of the firmware; `None` for a master that does not report one.
    pub id: Option<String>,
    /// `native=`: native parts of blocks built in, as (block type, instances).
    pub natives: Vec<(String, u32)>,
    /// `modcaps=`: features of modules this master has beyond its first version; empty for a
    /// master that does not report any (an old one).
    pub caps: Vec<String>,
    /// `safe=`: resets by a watchdog or a panic in a row that put the master into safe mode (its
    /// stored modules not started); 0 when it runs normally.
    pub safe_boots: u32,
    /// Routing hint from the directly connected master; never a signing identity.
    pub ip: Option<std::net::Ipv4Addr>,
}

impl MasterInfo {
    /// A master before `specs/mcu-memory` keeps the modules in RAM (no `flashmod` in `modcaps=`): it
    /// still runs them, but has much less memory left; flashing the master again fixes it.
    pub fn keeps_modules_in_ram(&self) -> bool {
        !self.caps.iter().any(|c| c == "flashmod")
    }

    /// The master runs AOT images (`aot` in `modcaps=`).
    pub fn takes_aot(&self) -> bool {
        self.caps.iter().any(|c| c == "aot")
    }

    /// CPU to build AOT images for: only when the master runs AOT and names its CPU, so an image
    /// for another architecture is never built.
    pub fn aot_target(&self) -> Option<AotTarget> {
        let has = |cap: &str| self.caps.iter().any(|c| c == cap);
        if !has("aot") {
            None
        } else if has("esp32c6") {
            Some(AotTarget::Riscv32ImcC6)
        } else if has("rv32imc") {
            Some(AotTarget::Riscv32Imc)
        } else if has("xtensa-esp32") {
            Some(AotTarget::XtensaEsp32)
        } else if has("xtensa-esp32s3") {
            Some(AotTarget::XtensaEsp32S3)
        } else {
            None
        }
    }

    /// What of `needs` this master does not have, in the order of `needs`.
    pub fn missing_caps(&self, needs: &[String]) -> Vec<String> {
        needs
            .iter()
            .filter(|n| !self.caps.contains(n))
            .cloned()
            .collect()
    }

    /// Takes `id=...` and `native=type:n,...` lines; other lines are not about this.
    fn take_line(&mut self, line: &str) {
        if let Some(id) = line.strip_prefix("id=") {
            self.id = Some(id.trim().to_owned());
        } else if let Some(n) = line.strip_prefix("safe=") {
            self.safe_boots = n.trim().parse().unwrap_or(0);
        } else if let Some(ip) = line.strip_prefix("ip=") {
            self.ip = ip.trim().parse::<std::net::Ipv4Addr>().ok().filter(|ip| !ip.is_unspecified());
        } else if let Some(list) = line.strip_prefix("modcaps=") {
            self.caps = list
                .split(',')
                .map(|c| c.trim().to_owned())
                .filter(|c| !c.is_empty())
                .collect();
        } else if let Some(list) = line.strip_prefix("native=") {
            self.natives = list
                .split(',')
                .filter_map(|item| {
                    let (kind, count) = item.trim().split_once(':')?;
                    Some((kind.to_owned(), count.parse().ok()?))
                })
                .collect();
        }
    }
}

/// The error for a module the master on the board cannot run: it lacks features the module uses.
pub fn missing_caps_message(module: &str, missing: &[String]) -> String {
    let what = missing
        .iter()
        .map(|c| cap_title(c))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "модулю «{module}» нужно от мастера: {what}. Мастер на плате старее — перезалейте мастер («Залить мастер-прошивку»)"
    )
}

/// Shown when the master on the board keeps the modules in RAM ([`MasterInfo::keeps_modules_in_ram`]).
pub const OLD_STORAGE_MESSAGE: &str = "Мастер на плате старой версии: держит модули в ОЗУ, и памяти \
     на Wi-Fi и MQTT остаётся мало. Перезалейте мастер («Залить мастер-прошивку»); после этого модули \
     заливаются заново";

/// What a master feature of `modcaps=` is for, in words.
fn cap_title(cap: &str) -> &str {
    match cap {
        "math" => "математика (sin/cos/tan/pow, остаток float)",
        "retain" => "сохранение значений во флеш",
        "tag_text" => "текстовые теги между листами",
        "retain_text" => "сохранение текста во флеш",
        "uart_format" => "смена формата UART",
        "pcf_expander" => "расширители PCF8574/PCF8575",
        "uart_input" => "ввод из консоли отладки в блок чтения UART (USB)",
        "uart_console" => "вывод в консоль мастера (UART0/USB)",
        "sparkplug_ncmd" => "Команды Sparkplug B (NCMD)",
        "sparkplug" => "Sparkplug B (MQTT-узел)",
        "sparkplug_text" => "строковые метрики Sparkplug B",
        "modbus" => "Modbus RTU/TCP",
        "web_chart_series" => "график с несколькими независимо типизированными тегами",
        "dac" => "аналоговые выходы (ЦАП)",
        "restart" => "перезапуск платы блоком «Перезапуск»",
        "abi5" => "модули нового формата (ABI 5)",
        "bus" => {
            "шины для драйверов (GPIO, I²C, SPI, UART, 1-Wire из block.wasm; только мастер на Rust)"
        }
        other => other,
    }
}

/// Waits until the master answers: opening the port can reset a board with native USB
/// (ESP32-C3), and a command sent while it boots is lost. Pings with `stats` until the
/// answer ends with `end`.
pub fn wait_for_master<P: Read + Write>(
    port: &mut P,
    within: Duration,
) -> Result<(), ModuleUploadError> {
    wait_for_master_info(port, within).map(|_| ())
}

/// Like [`wait_for_master`], and returns what the master reported about itself.
pub fn wait_for_master_info<P: Read + Write>(
    port: &mut P,
    within: Duration,
) -> Result<MasterInfo, ModuleUploadError> {
    const PING_ANSWER: Duration = Duration::from_millis(700);
    // An answer without `id=` may be the tail of an earlier one (the port was opened in the middle
    // of a reply): ask again a few times before taking the board for a master that has no id.
    const BARE_ANSWERS: u32 = 3;
    let started = Instant::now();
    let mut bare: Option<MasterInfo> = None;
    let mut bare_count = 0;
    while started.elapsed() < within {
        port.write_all(b"stats\n")?;
        port.flush()?;
        let ping = Instant::now();
        let mut info = MasterInfo::default();
        while ping.elapsed() < PING_ANSWER {
            match read_line_within(port, PING_ANSWER) {
                Ok(line) if line == "end" => {
                    if info.id.is_some() {
                        return Ok(info);
                    }
                    bare_count += 1;
                    bare = Some(info);
                    if bare_count >= BARE_ANSWERS {
                        return Ok(bare.unwrap_or_default());
                    }
                    break;
                }
                Ok(line) => info.take_line(&line),
                Err(ModuleUploadError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }
    }
    bare.ok_or(ModuleUploadError::NoMaster)
}

/// Reads and drops whatever is waiting on the port. Stops after a moment even if the
/// board keeps talking (a module that logs errors in a loop never lets the port go quiet).
fn drain<P: Read>(port: &mut P) -> Result<(), ModuleUploadError> {
    const LIMIT: Duration = Duration::from_millis(300);
    let started = Instant::now();
    let mut buf = [0u8; 256];
    while started.elapsed() < LIMIT {
        match port.read(&mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) if is_timeout(&e) => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

fn check_deadline(deadline: Instant) -> Result<(), ModuleUploadError> {
    if Instant::now() > deadline {
        Err(ModuleUploadError::Timeout)
    } else {
        Ok(())
    }
}

fn is_timeout(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

/// Reads one trimmed line; read timeouts of the port are retried until `ANSWER_TIMEOUT`.
pub(crate) fn read_line<P: Read>(port: &mut P) -> Result<String, ModuleUploadError> {
    read_line_within(port, ANSWER_TIMEOUT)
}

fn read_line_within<P: Read>(port: &mut P, limit: Duration) -> Result<String, ModuleUploadError> {
    let started = Instant::now();
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match port.read(&mut byte) {
            Ok(0) => return Err(ModuleUploadError::Timeout),
            Ok(_) if byte[0] == b'\n' => {
                return Ok(String::from_utf8_lossy(&line).trim().to_owned())
            }
            Ok(_) if line.len() >= MAX_LINE => {
                return Err(ModuleUploadError::BadProjectCopy(
                    "слишком длинный ответ платы".into(),
                ))
            }
            Ok(_) => line.push(byte[0]),
            Err(e) if is_timeout(&e) => {}
            Err(e) => return Err(e.into()),
        }
        if started.elapsed() > limit {
            return Err(ModuleUploadError::Timeout);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A fake master: records what was written, answers from a script once the header is in.
    struct Fake {
        written: Vec<u8>,
        replies: VecDeque<u8>,
        ready: Vec<u8>,
        done: Vec<u8>,
        sent_ready: bool,
    }

    impl Fake {
        fn new(ready: &str, done: &str) -> Self {
            Fake {
                written: Vec::new(),
                replies: VecDeque::new(),
                ready: ready.as_bytes().to_vec(),
                done: done.as_bytes().to_vec(),
                sent_ready: false,
            }
        }
    }

    impl Read for Fake {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.replies.pop_front() {
                Some(b) => {
                    buf[0] = b;
                    Ok(1)
                }
                None => Err(io::ErrorKind::TimedOut.into()),
            }
        }
    }

    impl Write for Fake {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.written.extend_from_slice(data);
            if !self.sent_ready && self.written.ends_with(b"\n") {
                self.sent_ready = true;
                self.replies.extend(self.ready.clone());
            } else if self.sent_ready && (data.starts_with(b"\0asm") || data.starts_with(b"\0aot"))
            {
                self.replies.extend(self.done.clone());
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A master that takes the module in chunks: answers `ack` to each one, or what `script` says
    /// for the chunk with that number (0 = the answer to the header, instead of `ready`).
    struct ChunkMaster {
        chunk: usize,
        len: usize,
        written: Vec<u8>,
        header_len: Option<usize>,
        chunks: usize,
        out: VecDeque<u8>,
        script: Vec<(usize, &'static str)>,
        done: &'static str,
    }

    impl ChunkMaster {
        fn new(chunk: usize, len: usize, done: &'static str) -> Self {
            ChunkMaster {
                chunk,
                len,
                written: Vec::new(),
                header_len: None,
                chunks: 0,
                out: VecDeque::new(),
                script: Vec::new(),
                done,
            }
        }

        fn data(&self) -> &[u8] {
            &self.written[self.header_len.unwrap_or(self.written.len())..]
        }
    }

    impl Read for ChunkMaster {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.out.pop_front() {
                Some(b) => {
                    buf[0] = b;
                    Ok(1)
                }
                None => Err(io::ErrorKind::TimedOut.into()),
            }
        }
    }

    impl Write for ChunkMaster {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.written.extend_from_slice(data);
            let scripted =
                |m: &Self, n: usize| m.script.iter().find(|(i, _)| *i == n).map(|(_, t)| *t);
            match self.header_len {
                None if self.written.ends_with(b"\n") => {
                    self.header_len = Some(self.written.len());
                    let answer = scripted(self, 0)
                        .map(str::to_owned)
                        .unwrap_or(format!("ready {}\n", self.chunk));
                    self.out.extend(answer.into_bytes());
                }
                None => {}
                Some(_) => {
                    assert!(
                        data.len() <= self.chunk,
                        "a chunk longer than the master takes"
                    );
                    self.chunks += 1;
                    let got = self.data().len();
                    let answer = match scripted(self, self.chunks) {
                        Some(t) => t.to_owned(),
                        None if got == self.len => format!("ack {got}\n{}", self.done),
                        None => format!("ack {got}\n"),
                    };
                    self.out.extend(answer.into_bytes());
                }
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// An empty module with a `crab.mem` section of 4096 bytes.
    const WASM: &[u8] = b"\0asm\x01\0\0\0\0\x0d\x08crab.mem\0\x10\0\0";

    /// A master that answers `stats` with the given text.
    struct StatsMaster {
        answer: Vec<u8>,
        out: std::collections::VecDeque<u8>,
    }

    impl Read for StatsMaster {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.out.pop_front() {
                Some(b) => {
                    buf[0] = b;
                    Ok(1)
                }
                None => Err(io::ErrorKind::TimedOut.into()),
            }
        }
    }

    impl Write for StatsMaster {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            if data
                == b"stats
"
            {
                self.out.extend(self.answer.clone());
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn proj_info_rejects_huge_len() {
        assert!(parse_proj_info("proj len=99999999999 crc=1").is_err());
        assert!(parse_proj_info("proj len=10 crc=1").unwrap().is_some());
    }

    #[test]
    fn read_line_caps_endless_line() {
        struct Endless;
        impl Read for Endless {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                buf[0] = b'a';
                Ok(1)
            }
        }
        assert!(read_line(&mut Endless).is_err());
    }

    #[test]
    fn master_info_comes_from_the_stats_answer() {
        let mut port = StatsMaster {
            answer: b"blink run steps=5 restarts=0 out0=00000000 crc=00000000
id=00ab12cd34ef5678
native=bmp:2,twice:1
safe=3
free=1 largest=1
end
"
            .to_vec(),
            out: Default::default(),
        };
        let info = wait_for_master_info(&mut port, Duration::from_secs(2)).unwrap();
        assert_eq!(info.id.as_deref(), Some("00ab12cd34ef5678"));
        assert_eq!(info.safe_boots, 3);
        assert_eq!(
            info.natives,
            [("bmp".to_owned(), 2), ("twice".to_owned(), 1)]
        );
        // An older master says nothing about itself.
        let mut old = StatsMaster {
            answer: b"free=1 largest=1
end
"
            .to_vec(),
            out: Default::default(),
        };
        assert_eq!(
            wait_for_master_info(&mut old, Duration::from_secs(2)).unwrap(),
            MasterInfo::default()
        );
    }

    #[test]
    fn the_tail_of_an_earlier_answer_does_not_hide_the_id() {
        // The port is opened in the middle of a reply: the first `end` is not ours.
        let mut port = StatsMaster {
            answer: b"id=rs-2.0.0
free=1 largest=1
end
"
            .to_vec(),
            out: b"cycle period=1000 steps=1
end
"
            .iter()
            .copied()
            .collect(),
        };
        let info = wait_for_master_info(&mut port, Duration::from_secs(5)).unwrap();
        assert_eq!(info.id.as_deref(), Some("rs-2.0.0"));
    }

    #[test]
    fn old_web_renderer_rejects_multi_series_requirement() {
        let needs = vec!["abi5".to_owned(), "web_chart_series".to_owned()];
        let mut old = MasterInfo::default();
        old.caps = vec!["abi5".to_owned(), "web".to_owned()];
        assert_eq!(old.missing_caps(&needs), ["web_chart_series"]);
        old.caps.push("web_chart_series".to_owned());
        assert!(old.missing_caps(&needs).is_empty());
    }

    #[test]
    fn caps_of_the_master_decide_which_modules_it_can_run() {
        let mut port = StatsMaster {
            answer: b"free=1 largest=1
caps=ev,us
modcaps=math,retain
end
"
            .to_vec(),
            out: Default::default(),
        };
        let info = wait_for_master_info(&mut port, Duration::from_secs(2)).unwrap();
        assert_eq!(info.caps, ["math", "retain"]);
        let needs = ["math".to_owned(), "uart_format".to_owned()];
        assert_eq!(info.missing_caps(&needs), ["uart_format"]);
        assert!(info.missing_caps(&[]).is_empty());
        // An old master reports nothing: everything new is missing.
        assert_eq!(MasterInfo::default().missing_caps(&needs), needs);
        let text = missing_caps_message("main", &["uart_format".to_owned()]);
        assert!(
            text.contains("«main»") && text.contains("перезалейте мастер"),
            "{text}"
        );
    }

    /// A module of `n` bytes with a `crab.mem` section.
    fn big_module(n: usize) -> Vec<u8> {
        let mut wasm = WASM.to_vec();
        let pad = n - wasm.len() - 6;
        // A custom section "x" with padding (section id 0, LEB128 size).
        wasm.push(0);
        let size = (pad + 2) as u32;
        wasm.extend([
            (size & 0x7f) as u8 | 0x80,
            ((size >> 7) & 0x7f) as u8 | 0x80,
            (size >> 14) as u8,
        ]);
        wasm.extend([1, b'x']);
        wasm.resize(n, 0xAB);
        wasm
    }

    #[test]
    fn uploads_in_chunks_answered_by_ack() {
        let wasm = big_module(1300);
        let mut port = ChunkMaster::new(512, wasm.len(), "swap_us=120\nok\n");
        let mut accepted = Vec::new();
        let done = upload_module_progress(&mut port, "big", &wasm, &[], &mut |n| accepted.push(n))
            .unwrap();
        assert_eq!(accepted, vec![512, 1024, 1300]);
        assert_eq!(done.swap_us, Some(120));
        assert_eq!(port.chunks, 3);
        assert_eq!(port.data(), wasm.as_slice());
    }

    #[test]
    fn chunk_upload_stops_on_board_error() {
        let wasm = big_module(1300);
        // The cable is pulled: the master gives up waiting for the second chunk.
        let mut port = ChunkMaster::new(512, wasm.len(), "ok\n");
        port.script.push((2, "err timeout\n"));
        let mut accepted = Vec::new();
        let e = upload_module_progress(&mut port, "big", &wasm, &[], &mut |n| accepted.push(n))
            .unwrap_err();
        assert_eq!(accepted, vec![512]);
        assert!(matches!(e, ModuleUploadError::Rejected(r) if r == "timeout"));
        assert_eq!(port.chunks, 2, "nothing is sent after the error");
        // A wrong CRC at the end.
        let mut port = ChunkMaster::new(512, wasm.len(), "err crc/len\n");
        let e = upload_module(&mut port, "big", &wasm, &[]).unwrap_err();
        assert!(matches!(e, ModuleUploadError::Rejected(r) if r == "crc/len"));
        // No free area.
        let mut port = ChunkMaster::new(512, wasm.len(), "ok\n");
        port.script.push((0, "err no space\n"));
        let e = upload_module(&mut port, "big", &wasm, &[]).unwrap_err();
        assert!(matches!(e, ModuleUploadError::Rejected(r) if r == "no space"));
        assert!(port.data().is_empty());
    }

    #[test]
    fn chunk_upload_checks_the_ack_offset() {
        let wasm = big_module(1300);
        let mut port = ChunkMaster::new(512, wasm.len(), "ok\n");
        port.script.push((1, "ack 100\n"));
        let e = upload_module(&mut port, "big", &wasm, &[]).unwrap_err();
        assert!(matches!(e, ModuleUploadError::Rejected(r) if r.contains("ack 100")));
    }

    #[test]
    fn master_without_flashmod_keeps_modules_in_ram() {
        let info = |caps: &str| {
            let mut port = StatsMaster {
                answer: format!("modcaps={caps}\nend\n").into_bytes(),
                out: Default::default(),
            };
            wait_for_master_info(&mut port, Duration::from_secs(2)).unwrap()
        };
        assert!(info("math,retain").keeps_modules_in_ram());
        assert!(!info("math,flashmod,retain").keeps_modules_in_ram());
        assert!(MasterInfo::default().keeps_modules_in_ram());
        assert!(OLD_STORAGE_MESSAGE.contains("Перезалейте мастер"));
    }

    #[test]
    fn uploads_an_aot_image_with_its_own_length_and_crc() {
        let aot = b"\0aot\x05\0\0\0some code bytes";
        let mut port = Fake::new("ready\n", "ok\n");
        let allow = vec!["gpio_write".to_owned()];
        upload_image(&mut port, "blink", aot, 4096, &allow).unwrap();
        let header = format!(
            "put blink {} {:08x} gpio_write mem=4096\n",
            aot.len(),
            crc32(aot)
        );
        assert!(port.written.starts_with(header.as_bytes()));
        assert!(port.written.ends_with(aot));
    }

    #[test]
    fn upload_image_refuses_garbage_and_module_entry_refuses_aot() {
        let mut port = Fake::new("ready\n", "ok\n");
        assert!(matches!(
            upload_image(&mut port, "m", b"hello world", 4096, &[]),
            Err(ModuleUploadError::NotWasm)
        ));
        assert!(matches!(
            upload_module(&mut port, "m", b"\0aot\x05\0\0\0", &[]),
            Err(ModuleUploadError::NotWasm)
        ));
        assert!(port.written.is_empty());
    }

    #[test]
    fn takes_aot_comes_from_modcaps() {
        let info = |answer: &str| {
            let mut port = StatsMaster {
                answer: answer.as_bytes().to_vec(),
                out: Default::default(),
            };
            wait_for_master_info(&mut port, Duration::from_secs(2)).unwrap()
        };
        assert!(info("modcaps=flashmod,abi5,aot\nend\n").takes_aot());
        assert!(!info("modcaps=math,retain\nend\n").takes_aot());
        assert!(!info("free=1 largest=1\nend\n").takes_aot());
    }

    fn info_with(caps: &[&str]) -> MasterInfo {
        MasterInfo {
            caps: caps.iter().map(|c| c.to_string()).collect(),
            ..Default::default()
        }
    }

    fn temp_cache(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("crab-image-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    const TINY_WASM: &[u8] = b"\0asm\x01\0\0\0";

    #[test]
    fn aot_target_needs_aot_and_cpu() {
        assert_eq!(
            info_with(&["aot", "rv32imc"]).aot_target(),
            Some(AotTarget::Riscv32Imc)
        );
        assert_eq!(
            info_with(&["aot", "xtensa-esp32"]).aot_target(),
            Some(AotTarget::XtensaEsp32)
        );
        assert_eq!(
            info_with(&["aot", "xtensa-esp32s3"]).aot_target(),
            Some(AotTarget::XtensaEsp32S3)
        );
        assert_eq!(
            info_with(&["aot", "esp32c6"]).aot_target(),
            Some(AotTarget::Riscv32ImcC6)
        );
        assert_eq!(info_with(&["esp32c6"]).aot_target(), None);
        assert_eq!(AotTarget::Riscv32ImcC6.args(), AotTarget::Riscv32Imc.args());
        assert_eq!(info_with(&["aot"]).aot_target(), None);
        assert_eq!(info_with(&["rv32imc"]).aot_target(), None);
        assert_eq!(info_with(&["xtensa-esp32"]).aot_target(), None);
        assert_eq!(info_with(&[]).aot_target(), None);
    }

    #[test]
    fn image_is_wasm_when_master_cannot_aot() {
        let cache = temp_cache("noaot");
        for caps in [
            &["flashmod"][..],
            &["aot"][..],
            &["flashmod", "esp32c6"][..],
        ] {
            let mut asked = false;
            let image = module_image(&info_with(caps), TINY_WASM, &cache, &mut |_| {
                asked = true;
                Err(WamrcError::Cancelled)
            })
            .unwrap();
            assert!(!asked);
            assert!(!image.aot);
            assert_eq!(image.bytes, TINY_WASM);
            assert!(image.warning.is_none());
        }
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn image_cache_hit_skips_compiler() {
        let cache = temp_cache("hit");
        let key = wamrc::cache_key(TINY_WASM, AotTarget::Riscv32Imc);
        std::fs::write(cache.join(format!("{key}.aot")), b"\0aot cached").unwrap();
        let mut asked = false;
        let image = module_image(
            &info_with(&["aot", "rv32imc"]),
            TINY_WASM,
            &cache,
            &mut |_| {
                asked = true;
                Err(WamrcError::Cancelled)
            },
        )
        .unwrap();
        assert!(!asked);
        assert!(image.aot);
        assert_eq!(image.bytes, b"\0aot cached");
        assert!(image.warning.is_none());
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn image_falls_back_to_wasm_with_warning() {
        let cache = temp_cache("fallback");
        let info = info_with(&["aot", "rv32imc"]);
        let image = module_image(&info, TINY_WASM, &cache, &mut |_| {
            Err(WamrcError::Download("нет сети".to_owned()))
        })
        .unwrap();
        assert!(!image.aot);
        assert_eq!(image.bytes, TINY_WASM);
        let warning = image.warning.unwrap();
        assert!(warning.contains("нет сети"), "{warning}");
        assert!(warning.contains("медленнее"), "{warning}");

        let missing = cache.join("no-such-wamrc.exe");
        let image = module_image(&info, TINY_WASM, &cache, &mut |_| Ok(missing.clone())).unwrap();
        assert!(!image.aot);
        assert!(image.warning.is_some());
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn image_cancel_is_an_error() {
        let cache = temp_cache("cancel");
        let result = module_image(
            &info_with(&["aot", "rv32imc"]),
            TINY_WASM,
            &cache,
            &mut |_| Err(WamrcError::Cancelled),
        );
        assert!(matches!(result, Err(WamrcError::Cancelled)));
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn uploads_and_reports_swap_time() {
        let mut port = Fake::new("ready\n", "swap_us=9274\nok\n");
        let allow = vec!["gpio_write".to_owned(), "millis".to_owned()];
        let done = upload_module(&mut port, "blink", WASM, &allow).unwrap();
        assert_eq!(done.swap_us, Some(9274));
        let header = format!(
            "put blink {} {:08x} gpio_write,millis mem=4096\n",
            WASM.len(),
            crc32(WASM)
        );
        assert!(port.written.starts_with(header.as_bytes()));
        assert!(port.written.ends_with(WASM));
    }

    #[test]
    fn no_rights_are_sent_as_dash() {
        let mut port = Fake::new("ready\n", "ok\n");
        upload_module(&mut port, "hang", WASM, &[]).unwrap();
        assert!(String::from_utf8_lossy(&port.written).contains(" - mem=4096\n"));
    }

    #[test]
    fn board_error_after_data_is_reported() {
        let mut port = Fake::new("ready\n", "err crc/len\n");
        let e = upload_module(&mut port, "blink", WASM, &[]).unwrap_err();
        assert!(matches!(e, ModuleUploadError::Rejected(r) if r == "crc/len"));
    }

    #[test]
    fn board_error_before_data_is_reported() {
        let mut port = Fake::new("err no memory\n", "");
        let e = upload_module(&mut port, "blink", WASM, &[]).unwrap_err();
        assert!(matches!(e, ModuleUploadError::Rejected(r) if r == "no memory"));
        assert!(!port.written.ends_with(WASM));
    }

    #[test]
    fn rejects_bad_input_without_touching_the_port() {
        let mut port = Fake::new("ready\n", "ok\n");
        assert!(matches!(
            upload_module(&mut port, "Bad Name", WASM, &[]),
            Err(ModuleUploadError::BadName(_))
        ));
        assert!(matches!(
            upload_module(&mut port, "m", b"hello", &[]),
            Err(ModuleUploadError::NotWasm)
        ));
        assert!(matches!(
            upload_module(&mut port, "m", WASM, &["a b".to_owned()]),
            Err(ModuleUploadError::BadAllow(_))
        ));
        assert!(matches!(
            upload_module(&mut port, "m", b"\0asm\x01\0\0\0", &[]),
            Err(ModuleUploadError::OldModule)
        ));
        assert!(port.written.is_empty());
    }

    #[test]
    fn delete_module_sends_del_and_waits_for_ok() {
        let mut port = Fake::new(
            "noise
ok
",
            "",
        );
        delete_module(&mut port, "sheet1").unwrap();
        assert_eq!(
            port.written,
            b"del sheet1
"
        );
    }

    #[test]
    fn delete_module_reports_err() {
        let mut port = Fake::new(
            "err no such module
",
            "",
        );
        let err = delete_module(&mut port, "sheet1").unwrap_err();
        assert!(matches!(err, ModuleUploadError::NotDeleted(_)));
        assert!(err.to_string().contains("«sheet1»"));
    }

    /// A master with a stored copy of the project, answering `proj info` and `proj read`.
    struct CopyMaster {
        copy: Option<Vec<u8>>,
        /// Piece number (counted from 0) whose bytes are damaged on the way.
        damage_piece: Option<usize>,
        pieces: usize,
        out: VecDeque<u8>,
        line: Vec<u8>,
    }

    impl CopyMaster {
        fn new(copy: Option<Vec<u8>>) -> Self {
            CopyMaster {
                copy,
                damage_piece: None,
                pieces: 0,
                out: VecDeque::new(),
                line: Vec::new(),
            }
        }

        fn answer(&mut self, line: &str) {
            let text = match (line.split_whitespace().nth(1), &self.copy) {
                (Some("info"), None) => "proj none\nok\n".to_owned(),
                (Some("info"), Some(c)) => {
                    format!("proj len={} crc={:08x}\nok\n", c.len(), crc32(c))
                }
                (Some("read"), Some(c)) => {
                    let at: usize = line.split_whitespace().nth(2).unwrap().parse().unwrap();
                    let mut piece = c[at..(at + 512).min(c.len())].to_vec();
                    let crc = crc32(&piece);
                    if self.damage_piece == Some(self.pieces) {
                        piece[0] ^= 1;
                    }
                    self.pieces += 1;
                    let hex: String = piece.iter().map(|b| format!("{b:02x}")).collect();
                    format!("proj {at} {hex} {crc:08x}\nok\n")
                }
                _ => "err no project\n".to_owned(),
            };
            self.out.extend(text.into_bytes());
        }
    }

    impl Read for CopyMaster {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.out.pop_front() {
                Some(b) => {
                    buf[0] = b;
                    Ok(1)
                }
                None => Err(io::ErrorKind::TimedOut.into()),
            }
        }
    }

    impl Write for CopyMaster {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.line.extend_from_slice(data);
            while let Some(end) = self.line.iter().position(|b| *b == b'\n') {
                let line = String::from_utf8(self.line.drain(..=end).collect()).unwrap();
                self.answer(line.trim());
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn copy_of(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 31 + 7) as u8).collect()
    }

    #[test]
    fn the_project_copy_is_read_back_in_pieces() {
        for len in [1, 511, 512, 513, 3000] {
            let copy = copy_of(len);
            let mut master = CopyMaster::new(Some(copy.clone()));
            assert_eq!(read_project_copy(&mut master).unwrap(), copy, "{len}");
        }
    }

    #[test]
    fn a_board_without_a_copy_says_so() {
        let mut master = CopyMaster::new(None);
        assert!(matches!(
            read_project_copy(&mut master),
            Err(ModuleUploadError::NoProjectCopy)
        ));
    }

    #[test]
    fn an_old_master_does_not_know_the_command() {
        struct Old(VecDeque<u8>);
        impl Read for Old {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                match self.0.pop_front() {
                    Some(b) => {
                        buf[0] = b;
                        Ok(1)
                    }
                    None => Err(io::ErrorKind::TimedOut.into()),
                }
            }
        }
        impl Write for Old {
            fn write(&mut self, data: &[u8]) -> io::Result<usize> {
                self.0.extend(b"err unknown command\n");
                Ok(data.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        assert!(matches!(
            read_project_copy(&mut Old(VecDeque::new())),
            Err(ModuleUploadError::OldMasterNoCopy)
        ));
    }

    #[test]
    fn a_damaged_piece_is_not_accepted() {
        let mut master = CopyMaster::new(Some(copy_of(1500)));
        master.damage_piece = Some(1);
        let err = read_project_copy(&mut master).unwrap_err();
        assert!(
            matches!(&err, ModuleUploadError::BadProjectCopy(t) if t.contains("CRC куска")),
            "{err}"
        );
    }

    #[test]
    fn the_copy_goes_up_as_the_project_area_without_a_memory_word() {
        let copy = b"PK\x03\x04 project".to_vec();
        let mut master = ChunkMaster::new(64, copy.len(), "ok\n");
        upload_project_copy(&mut master, &copy).unwrap();
        let header =
            String::from_utf8(master.written[..master.header_len.unwrap()].to_vec()).unwrap();
        assert_eq!(
            header,
            format!("put _project {} {:08x} -\n", copy.len(), crc32(&copy))
        );
        assert_eq!(master.data(), copy);
    }

    #[test]
    fn a_master_that_calls_the_copy_not_a_module_is_old() {
        let copy = b"PK\x03\x04 project".to_vec();
        let mut master = ChunkMaster::new(64, copy.len(), "ok\n");
        master.script.push((1, "err not a module\n"));
        assert!(matches!(
            upload_project_copy(&mut master, &copy),
            Err(ModuleUploadError::OldMasterNoCopy)
        ));
    }

    #[test]
    fn a_copy_over_the_limit_is_not_sent() {
        let mut master = ChunkMaster::new(64, 0, "ok\n");
        let big = vec![b'P'; MAX_PROJECT_COPY + 1];
        assert!(matches!(
            upload_project_copy(&mut master, &big),
            Err(ModuleUploadError::ProjectCopyTooBig(_))
        ));
        assert!(master.written.is_empty());
    }
}
