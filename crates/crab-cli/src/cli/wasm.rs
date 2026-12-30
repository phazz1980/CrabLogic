use std::path::Path;
use std::process::ExitCode;

use crab_build::upload_plan::{self, SheetModule, StopReport, UploadReport};
use crab_codegen::{GenError, Program};
use crab_core::logic::SheetSpeed;
use crab_core::Project;

use super::common::{
    load, print_diagnostics, EXIT_BUILD_FAILED, EXIT_COPY_FAILED, EXIT_GEN_FAILED,
    EXIT_SCHEMA_ERRORS,
};
use super::link::{explicit_link, open_link, project_link_spec, LinkSpec};

/// Strictness flags of `gen-wasm --upload`.
#[derive(Clone, Copy)]
pub(crate) struct UploadFlags {
    pub(crate) require_aot: bool,
    pub(crate) allow_stop: bool,
    pub(crate) update_master: bool,
    pub(crate) force_master: bool,
    pub(crate) prepare_ota: bool,
}

/// Uploads one `.wasm` module to the master firmware over serial (as an AOT image if the master runs AOT).
pub(crate) fn run_upload_wasm(
    file: &Path,
    name: Option<String>,
    allow: Option<Vec<String>>,
    port: Option<String>,
    host: Option<String>,
    project: Option<&Path>,
) -> ExitCode {
    let failed = |message: String| {
        eprintln!("ошибка: {message}");
        ExitCode::from(EXIT_BUILD_FAILED)
    };
    let link = match explicit_link(port, host, project) {
        Ok(link) => link,
        Err(message) => return failed(message),
    };
    let wasm = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) => return failed(format!("не прочитан {}: {e}", file.display())),
    };
    let manifest_path = file.with_file_name("module.toml");
    let manifest = match std::fs::read_to_string(&manifest_path) {
        Ok(text) => match crab_sim::mcu::Manifest::parse(&text) {
            Ok(manifest) => Some(manifest),
            Err(e) => return failed(e),
        },
        Err(_) => None,
    };
    let name = name
        .or_else(|| {
            manifest
                .as_ref()
                .map(|m| m.name.clone())
                .filter(|n| !n.is_empty())
        })
        .or_else(|| file.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let allow = allow.unwrap_or_else(|| manifest.map(|m| m.allow).unwrap_or_default());
    let cache = file.parent().unwrap_or(Path::new("."));
    // The chip is known only with --project (already loaded once by `explicit_link`).
    let project = project.and_then(|p| Project::load(p).ok());
    push_module(&name, &wasm, &allow, &[], link, cache, project.as_ref())
}

/// Sends one module to the master firmware over serial: as an AOT image when the master runs AOT
/// (built into `cache`), otherwise as `.wasm` with a warning.
fn push_module(
    name: &str,
    wasm: &[u8],
    allow: &[String],
    needs: &[String],
    link: LinkSpec,
    cache: &Path,
    project: Option<&Project>,
) -> ExitCode {
    let failed = |message: String| {
        eprintln!("ошибка: {message}");
        ExitCode::from(EXIT_BUILD_FAILED)
    };
    let (mut serial, port) = match open_link(link) {
        Ok(opened) => opened,
        Err(message) => return failed(message),
    };
    let info = match crab_build::mcu_module::wait_for_master_info(
        &mut serial,
        std::time::Duration::from_secs(8),
    ) {
        Ok(info) => info,
        Err(e) => return failed(e.to_string()),
    };
    if let Some(message) =
        project.and_then(|p| crab_core::pins::master_chip_mismatch(&p.config.board, &info.caps))
    {
        return failed(message);
    }
    let missing = info.missing_caps(needs);
    if !missing.is_empty() {
        return failed(crab_build::mcu_module::missing_caps_message(name, &missing));
    }
    if info.keeps_modules_in_ram() {
        eprintln!(
            "предупреждение: {}",
            crab_build::mcu_module::OLD_STORAGE_MESSAGE
        );
    }
    if info.takes_aot() {
        if let Ok(Some(space)) = upload_plan::read_crabmod_space(&mut serial) {
            if space.areas.iter().any(|a| a.name == name) {
                println!("Модуль «{name}» уже есть на плате и будет заменён");
            }
        }
    }
    // No cancelling from the command line: Ctrl+C ends the process.
    let never_cancelled = std::sync::atomic::AtomicBool::new(false);
    let mut shown = 0;
    let image = match crab_build::mcu_module::module_image(&info, wasm, cache, &mut |target| {
        crab_build::wamrc::ensure_for(
            target,
            None,
            &never_cancelled,
            &mut |line| println!("{line}"),
            &mut |got, total| {
                let percent = (got * 100).checked_div(total).unwrap_or(0);
                if percent >= shown + 10 {
                    shown = percent / 10 * 10;
                    println!("  скачано {shown}%");
                }
            },
        )
    }) {
        Ok(image) => image,
        Err(e) => return failed(e.to_string()),
    };
    if let Some(warning) = &image.warning {
        eprintln!("предупреждение: {warning}");
    }
    let started = std::time::Instant::now();
    let uploaded = if image.aot {
        println!(
            "Модуль «{name}»: AOT {} байт (WASM {} байт) -> {port}...",
            image.bytes.len(),
            wasm.len()
        );
        match crab_build::mcu_module::module_memory(wasm) {
            Some(mem) => {
                crab_build::mcu_module::upload_image(&mut serial, name, &image.bytes, mem, allow)
            }
            None => Err(crab_build::mcu_module::ModuleUploadError::OldModule),
        }
    } else {
        println!("Модуль «{name}» ({} байт) -> {port}...", wasm.len());
        crab_build::mcu_module::upload_module(&mut serial, name, wasm, allow)
    };
    match uploaded {
        Ok(done) => {
            match done.swap_us {
                Some(us) => println!(
                    "Модуль «{name}» залит и запущен за {:.1} с (замена {} мс)",
                    started.elapsed().as_secs_f32(),
                    us / 1000
                ),
                None => println!(
                    "Модуль «{name}» залит и запущен за {:.1} с",
                    started.elapsed().as_secs_f32()
                ),
            }
            ExitCode::SUCCESS
        }
        Err(e) => failed(e.to_string()),
    }
}

/// What to do with the upload report: an error with `--require-aot`, a warning text otherwise.
pub(crate) fn report_verdict(
    report: Option<&UploadReport>,
    require_aot: bool,
) -> Result<Option<String>, String> {
    match report {
        None => Ok(None),
        Some(report) if require_aot => Err(report.message()),
        Some(report) => Ok(Some(report.message())),
    }
}

/// What to do with the stop report: an error without `--allow-stop` (with a hint), a warning text
/// with it.
pub(crate) fn stop_verdict(
    stops: Option<&StopReport>,
    allow_stop: bool,
) -> Result<Option<String>, String> {
    match stops {
        None => Ok(None),
        Some(stops) if allow_stop => Ok(Some(stops.message())),
        Some(stops) => Err(format!(
            "{}
Запустите с --allow-stop, чтобы остановить листы на время заливки.",
            stops.message()
        )),
    }
}

/// USB only wakes the enrolled worker. All update authority remains on mTLS.
fn wake_ota(link: &mut dyn crab_build::net_link::Link, start: bool) -> Result<(), String> {
    // Opening USB on some C6 adapters restarts the board; a valid signed
    // time acknowledgment may precede the STA acquiring an IP. Retry only
    // the explicit not-enqueued condition, never a busy or lost ACK.
    wake_ota_when_ready(
        link,
        start,
        std::time::Duration::from_secs(30),
        std::time::Duration::from_millis(500),
    )
}

fn wake_ota_when_ready(
    link: &mut dyn crab_build::net_link::Link,
    start: bool,
    within: std::time::Duration,
    interval: std::time::Duration,
) -> Result<(), String> {
    let deadline = std::time::Instant::now() + within;
    loop {
        match wake_ota_once(link, start) {
            Err(ref err)
                if err == "err ota link or trusted time unavailable"
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(interval);
            }
            result => return result,
        }
    }
}

fn wake_ota_once(link: &mut dyn crab_build::net_link::Link, start: bool) -> Result<(), String> {
    let command: &[u8] = if start {
        b"ota-start\n"
    } else {
        b"ota-probe\n"
    };
    link.write_all(command)
        .and_then(|()| link.flush())
        .map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut line = Vec::new();
    while std::time::Instant::now() < deadline {
        let mut byte = [0];
        match link.read(&mut byte) {
            Ok(0) => return Err("Связь с платой закрыта".into()),
            Ok(_) if byte[0] == b'\n' => {
                let text = String::from_utf8_lossy(&line);
                let text = text.trim();
                if text == "ok" {
                    return Ok(());
                }
                if text.starts_with("err ") {
                    return Err(text.to_owned());
                }
                line.clear();
            }
            Ok(_) if line.len() < 256 => line.push(byte[0]),
            Ok(_) => line.clear(),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Плата не подтвердила запуск защищённого обработчика".into())
}

fn decode_hash(text: &str) -> Result<[u8; 32], String> {
    if text.len() != 64 || !text.is_ascii() {
        return Err("Некорректный запрос доверенного времени".into());
    }
    let mut bytes = [0; 32];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16)
            .map_err(|_| "Некорректный запрос доверенного времени".to_owned())?;
    }
    Ok(bytes)
}

/// Optional signed time recovery. The provider requires an explicitly
/// provisioned separate time authority and trusted host clock policy.
fn sync_ota_time(link: &mut dyn crab_build::net_link::Link, config: &Path) -> Result<(), String> {
    link.write_all(b"ota-time-challenge\n")
        .and_then(|()| link.flush())
        .map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut line = Vec::new();
    let mut challenge = None;
    while std::time::Instant::now() < deadline {
        let mut byte = [0];
        match link.read(&mut byte) {
            Ok(0) => return Err("Связь с платой закрыта".into()),
            Ok(_) if byte[0] == b'\n' => {
                let text = String::from_utf8_lossy(&line);
                let text = text.trim();
                if text.starts_with("err ") {
                    return Err(text.to_owned());
                }
                if let Some(rest) = text.strip_prefix("ota-time ") {
                    let (board, nonce) =
                        rest.split_once(' ').ok_or("Некорректный запрос времени")?;
                    challenge = Some((decode_hash(board)?, decode_hash(nonce)?));
                    break;
                }
                line.clear();
            }
            Ok(_) if line.len() < 256 => line.push(byte[0]),
            Ok(_) => line.clear(),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let (board, nonce) = challenge.ok_or("Плата не выдала запрос времени")?;
    let proof = crab_update_host::desktop_ota::sign_time(config, board, nonce)?;
    let mut command = String::from("ota-time-proof ");
    for byte in proof {
        use std::fmt::Write as _;
        write!(&mut command, "{byte:02x}").map_err(|e| e.to_string())?;
    }
    command.push('\n');
    link.write_all(command.as_bytes())
        .and_then(|()| link.flush())
        .map_err(|e| e.to_string())?;
    line.clear();
    while std::time::Instant::now() < deadline {
        let mut byte = [0];
        match link.read(&mut byte) {
            Ok(0) => return Err("Связь с платой закрыта".into()),
            Ok(_) if byte[0] == b'\n' => {
                let text = String::from_utf8_lossy(&line);
                if text.trim() == "ok" {
                    return Ok(());
                }
                if text.trim().starts_with("err ") {
                    return Err(text.trim().to_owned());
                }
                line.clear();
            }
            Ok(_) if line.len() < 256 => line.push(byte[0]),
            Ok(_) => line.clear(),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::Interrupted
                ) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Плата не подтвердила доверенное время".into())
}

fn confirm_after_usb(
    port: &str,
    path: &Path,
    board_id: &str,
    board: &crab_core::BoardConfig,
    required: &[String],
    needs_aot: bool,
) -> Result<
    (
        Box<dyn crab_build::net_link::Link>,
        crab_build::mcu_module::MasterInfo,
    ),
    String,
> {
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(750));
        let Ok((mut serial, _)) = open_link(LinkSpec::serial(Some(port.to_owned()))) else {
            continue;
        };
        let Ok(info) = crab_build::mcu_module::wait_for_master_info(
            &mut serial,
            std::time::Duration::from_secs(3),
        ) else {
            continue;
        };
        remote_master_compatible(&Ok(info.clone()), board, required, needs_aot)?;
        let (after, _) =
            crab_update_host::desktop_ota::probe_transient_after_with_trigger(path, || {
                wake_ota(&mut *serial, false)
            })?;
        if after.board_id != board_id || after.transaction_active || after.transaction.is_some() {
            return Err("Плата не подтвердила завершение OTA. Логика не загружена.".into());
        }
        return Ok((serial, info));
    }
    Err("Плата не подтвердила запуск после OTA. Логика не загружена.".into())
}

fn report_image_event(
    event: crab_update_host::transient_authority::live::LiveEvent,
    recovery: &std::sync::atomic::AtomicUsize,
    main: &std::sync::atomic::AtomicUsize,
    revision: &std::sync::atomic::AtomicU32,
) {
    use crab_update_host::transient_authority::live::{ImageTransfer, LiveEvent, Phase};
    use std::sync::atomic::Ordering;
    match event {
        LiveEvent::WaitingForBoard => println!("@crab-progress kernel-wait -"),
        LiveEvent::Negotiating => println!("@crab-progress kernel-negotiate -"),
        LiveEvent::ImageSent { image, sent, total } => {
            let (phase, last) = match image {
                ImageTransfer::Recovery => ("recovery-send", recovery),
                ImageTransfer::Main => ("main-send", main),
            };
            let percent = (sent as u128 * 100 / total.max(1) as u128) as usize;
            if last.swap(percent, Ordering::Relaxed) != percent {
                println!("@crab-bytes {phase} {sent} {total}");
            }
        }
        LiveEvent::DurableProgress(p) => {
            if p.completion_receipt_sent {
                println!("@crab-progress reconnect -");
                return;
            }
            // Concurrent recovery connections may report a stale revision.
            // Zero is the unset sentinel; revision zero is the first
            // durable Prepared event and must show the backup stage.
            let order = p.revision.saturating_add(1);
            if revision.fetch_max(order, Ordering::AcqRel) >= order { return; }
            let phase = match p.phase {
                Phase::Prepared => "backup",
                Phase::BackupDurable => "recovery-preparing",
                Phase::RecoveryOwned if recovery.load(Ordering::Acquire) == usize::MAX => "recovery-preparing",
                Phase::RecoveryStaged => "recovery-boot",
                Phase::RecoveryReady => "main-preparing",
                Phase::MainWriting if main.load(Ordering::Acquire) == usize::MAX => "main-preparing",
                Phase::MainStaged => "main-verify",
                Phase::MainTrial => "main-boot",
                Phase::MainConfirmed | Phase::Handoff | Phase::Restoring => "restore",
                Phase::Complete => "reconnect",
                _ => return,
            };
            println!("@crab-progress {phase} -");
        }
        LiveEvent::SessionDenied(kind) => eprintln!("OTA: сеанс прерван ({kind:?}); ожидается повторное подключение"),
    }
}

/// Open the board-initiated mTLS stream and authenticate the existing logic
/// protocol inside it. The returned descriptor owns the verified TLS session.
fn open_secure_logic(
    path: &Path,
    host: &str,
    board_id: &str,
    password: &str,
    after: bool,
) -> Result<crab_update_host::desktop_ota::LogicStream, String> {
    if password.is_empty() {
        return Err("Для защищённой заливки нужен пароль проекта".into());
    }
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut stream =
        crab_update_host::desktop_ota::open_logic_stream(path, host, board_id, after, &cancel)?;
    crab_build::net_link::login_protected(&mut stream, password).map_err(|e| e.to_string())?;
    Ok(stream)
}

fn open_selected_logic(
    path:&Path,host:&str,board:&str,password:&str,after:bool,
    broker:Option<&crab_update_host::mqtt_stream::Broker>,
)->Result<crab_update_host::desktop_ota::LogicStream,String>{
    if let Some(broker)=broker{
        if password.is_empty(){return Err("Для защищённой заливки нужен пароль проекта.".into());}
        let cancel=std::sync::atomic::AtomicBool::new(false);
        let mut stream=crab_update_host::desktop_ota::open_logic_mqtt(path,board,broker.clone(),after,&cancel)?;
        crab_build::net_link::login_protected(&mut stream,password).map_err(|e|e.to_string())?;
        Ok(stream)
    }else{open_secure_logic(path,host,board,password,after)}
}

/// A network upload cannot install the master. Its numeric version is informational;
/// require the actual chip, module ABI, persistent storage, and every needed capability.
#[cfg(any(windows,test))]
fn needs_mqtt_capability(probe:&Result<crab_build::mcu_module::MasterInfo,crab_build::mcu_module::ModuleUploadError>,required:&[String])->bool{
    required.iter().any(|c|c=="mqtt_ota1")&&probe.as_ref().is_ok_and(|info|!info.caps.iter().any(|c|c=="mqtt_ota1"))
}
fn remote_master_compatible(
    probe: &Result<crab_build::mcu_module::MasterInfo, crab_build::mcu_module::ModuleUploadError>,
    board: &crab_core::BoardConfig,
    required: &[String],
    require_aot: bool,
) -> Result<(), String> {
    use crab_build::{flash::RUST_ID_PREFIX, mcu_module::ModuleUploadError};
    let info = match probe {
        Ok(info) => info,
        Err(ModuleUploadError::NoMaster) => {
            return Err("По сети не определено ядро CrabLogic. Подключите плату по USB; модули не загружены.".into());
        }
        Err(e) => return Err(e.to_string()),
    };
    if let Some(message) = crab_core::pins::master_chip_mismatch(board, &info.caps) {
        return Err(message);
    }
    if !info
        .id
        .as_deref()
        .and_then(|id| id.strip_prefix(RUST_ID_PREFIX))
        .is_some_and(|v| !v.is_empty())
    {
        return Err(
            "По сети не определено ядро CrabLogic. Подключите плату по USB; модули не загружены."
                .into(),
        );
    }
    let chip = crab_core::pins::Chip::of_board(board)
        .and_then(|chip| chip.cpu_cap())
        .ok_or_else(|| "Не удалось определить тип МК проекта; модули не загружены.".to_owned())?;
    let mut needed: std::collections::BTreeSet<String> = required.iter().cloned().collect();
    needed.extend([chip, "abi5", "flashmod"].map(str::to_owned));
    if require_aot {
        needed.insert("aot".to_owned());
    }
    let missing = info.missing_caps(&needed.into_iter().collect::<Vec<_>>());
    if !missing.is_empty() {
        return Err(format!("Ядро на плате не поддерживает необходимые возможности: {}. Модули не загружены. Для обновления ядра подключите плату по USB.", missing.join(", ")));
    }
    if require_aot && info.aot_target().is_none() {
        return Err("Ядро не подтвердило архитектуру AOT; модули не загружены.".into());
    }
    Ok(())
}

/// A transport error or wrong chip must never turn into a write to the board.
fn master_update_needed(
    probe: &Result<crab_build::mcu_module::MasterInfo, crab_build::mcu_module::ModuleUploadError>,
    board: &crab_core::BoardConfig,
    image: &crab_build::flash::ImageInfo,
    required: &[String],
    explicit_usb: bool,
) -> Result<bool, String> {
    use crab_build::{
        flash::{master_verdict, MasterVerdict},
        mcu_module::ModuleUploadError,
    };
    let version = &image.version;
    let expected: Vec<String> = image
        .modcaps
        .split(',')
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(str::to_owned)
        .collect();
    let needs_update = match probe {
        Ok(info) => {
            if let Some(message) = crab_core::pins::master_chip_mismatch(board, &info.caps) {
                return Err(message);
            }
            let verdict = master_verdict(info.id.as_deref(), Some(version));
            if verdict == MasterVerdict::NotRust && !explicit_usb {
                return Err("Выберите COM-порт платы явно для установки ядра".to_owned());
            }
            if verdict == MasterVerdict::Current {
                let missing = info.missing_caps(required);
                let same_version = info.id.as_deref() == Some(format!("rs-{version}").as_str());
                // Development builds may have the same version but different host ABIs.
                if same_version {
                    !missing.is_empty() || !info.missing_caps(&expected).is_empty()
                } else if !missing.is_empty() {
                    return Err(format!("Установленное ядро несовместимо со схемой: {}. Автоматическое понижение версии запрещено; используйте актуальный комплект редактора и ядра.", missing.join(", ")));
                } else {
                    false
                }
            } else {
                true
            }
        }
        Err(ModuleUploadError::NoMaster) => {
            if !explicit_usb {
                return Err("Выберите COM-порт платы явно для установки ядра".to_owned());
            }
            true
        }
        Err(e) => return Err(e.to_string()),
    };
    if needs_update {
        let missing: Vec<_> = required
            .iter()
            .filter(|cap| !expected.contains(cap))
            .collect();
        if !missing.is_empty() {
            return Err(format!("Ядро в комплекте редактора не поддерживает возможности схемы: {}. Обновите комплект; прошивка не начата.", missing.into_iter().map(String::as_str).collect::<Vec<_>>().join(", ")));
        }
    }
    Ok(needs_update)
}

/// Sends all the sheet modules over one opened port: the placement (AOT or plain) is decided for
/// all of them together. `numbers` are the sheet numbers of `modules`; the AOT image of a module
/// is also written next to its `.wasm`. `remove_stale`: modules on the board that are not among
/// `modules` are removed (the whole project is uploaded).
fn upload_sheets(
    project: &Project,
    modules: &[crab_codegen::WasmModule],
    numbers: &[u32],
    allows: &[Vec<String>],
    link: LinkSpec,
    flags: UploadFlags,
    remove_stale: bool,
    explicit_usb: bool,
    mqtt_broker: Option<crab_update_host::mqtt_stream::Broker>,
) -> ExitCode {
    let UploadFlags {
        require_aot,
        allow_stop,
        update_master,
        force_master,
        prepare_ota,
    } = flags;
    use crab_build::mcu_module as mm;
    let failed = |message: String| {
        eprintln!("ошибка: {message}");
        ExitCode::from(EXIT_BUILD_FAILED)
    };
    let previous = std::cell::Cell::new(None);
    let progress = |phase: &'static str, percent: Option<u8>| {
        if update_master && previous.replace(Some((phase, percent))) != Some((phase, percent)) {
            println!(
                "@crab-progress {phase} {}",
                percent.map_or("-".to_owned(), |n| n.to_string())
            );
        }
    };
    progress("check", None);
    let mut link = link;
    link.host = link.host.as_deref().map(|h|if h.starts_with("mqtt:"){h.to_owned()}else{crab_debug::net::with_port(h)});
    let over_net = link.host.is_some();
    let mqtt_board=link.host.as_deref().and_then(|h|h.strip_prefix("mqtt:")).map(str::to_owned);
    let secure_config = if let Some(board)=mqtt_board.as_deref() {
        if mqtt_broker.is_none(){return failed("Обновление через MQTT выключено или не настроен брокер.".into());}
        match crab_update_host::desktop_ota::mqtt_profile(crab_core::local::config_dir().as_deref(),board){
            Ok(profile)=>Some(profile),Err(e)=>return failed(e),
        }
    } else if let Some(host) = link.host.as_deref() {
        match crab_update_host::desktop_ota::resolve_network_profile(
            crab_core::local::config_dir().as_deref(),
            host,
            std::env::var_os("CRAB_OTA_CONFIG").map(std::path::PathBuf::from),
        ) {
            Ok(config) => config,
            Err(e) => return failed(e),
        }
    } else { None };
    let mut secure_target = None;
    let mut secure_observation = None;
    let (mut serial, port) = if let (Some(path), Some(host)) =
        (secure_config.as_deref(), link.host.as_deref())
    {
        let board_id = if let Some(id)=mqtt_board.clone(){id}else{
            match crab_update_host::desktop_ota::configured_logic_target(path, host) {
                Ok(id) => id,
                Err(e) => return failed(e),
            }
        };
        match open_selected_logic(path, host, &board_id, &link.password, false,mqtt_broker.as_ref()) {
            Ok(stream) => {
                secure_target = Some((host.to_owned(), board_id, link.password.clone()));
                secure_observation = Some((stream.inventory().clone(), stream.evidence()));
                (
                    Box::new(stream) as Box<dyn crab_build::net_link::Link>,
                    host.to_owned(),
                )
            }
            Err(e) => return failed(e),
        }
    } else {
        match open_link(link) {
            Ok(opened) => opened,
            Err(message) => return failed(message),
        }
    };
    let probe = mm::wait_for_master_info(&mut serial, std::time::Duration::from_secs(8));
    // For an already managed USB board the directly reported IP is a route
    // hint. The selected profile still authenticates the device and inventory.
    let usb_config = if update_master && !over_net {
        let explicit = std::env::var_os("CRAB_OTA_CONFIG").map(std::path::PathBuf::from);
        if explicit.is_some() { explicit }
        else if let Ok(info) = &probe {
            if info.caps.iter().any(|c| c == "transient4_managed") {
                if let Some(ip) = info.ip {
                    match crab_update_host::desktop_ota::resolve_network_profile(
                        crab_core::local::config_dir().as_deref(), &format!("{ip}:4040"), None,
                    ) {
                        Ok(profile) => profile,
                        Err(e) => return failed(e),
                    }
                } else { None }
            } else { None }
        } else { None }
    } else { None };
    let required: Vec<String> = modules
        .iter()
        .flat_map(|m| m.needs.iter().cloned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let needs_aot = require_aot
        || numbers.iter().any(|n| {
            project
                .logic
                .sheets
                .iter()
                .any(|s| s.number == *n && s.speed == SheetSpeed::Fast)
        });
    let mut resumed_info = None;
    if update_master && !over_net && probe.is_err() {
        if let Some(path) = usb_config.clone() {
            // A recovery image does not answer normal stats or ota-probe.
            // This listener can only continue an already durable transaction.
            if std::env::var_os("CRAB_OTA_SYNC_TIME").as_deref() == Some(std::ffi::OsStr::new("1")) || path.with_file_name("time.key").is_file()
            {
                if let Err(e) = sync_ota_time(&mut *serial, &path) {
                    return failed(e);
                }
            }
            let board_id = match crab_update_host::desktop_ota::configured_board_id(&path) {
                Ok(id) => id,
                Err(e) => return failed(e),
            };
            progress("kernel", None);
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let last_recovery = std::sync::atomic::AtomicUsize::new(usize::MAX);
            let last_main = std::sync::atomic::AtomicUsize::new(usize::MAX);
            let last_revision = std::sync::atomic::AtomicU32::new(0);
            let result = crab_update_host::desktop_ota::run_existing_transient(
                &path,
                &board_id,
                |event| report_image_event(event, &last_recovery, &last_main, &last_revision),
                &cancel,
            );
            match result {
                Ok(crab_update_host::transient_authority::live::LiveOutcome::ReceiptSent) => {}
                Ok(_) => return failed("Продолжение OTA не завершено".into()),
                Err(e) => return failed(e),
            }
            progress("reconnect", None);
            drop(serial);
            match confirm_after_usb(
                &port,
                &path,
                &board_id,
                &project.config.board,
                &required,
                needs_aot,
            ) {
                Ok((new_serial, info)) => {
                    serial = new_serial;
                    resumed_info = Some(info);
                }
                Err(e) => return failed(e),
            }
        }
    }
    let already_managed = probe.as_ref().is_ok_and(|info| info.caps.iter().any(|c| c == "transient4_managed"));
    let initial_enrollment = prepare_ota && !already_managed;
    if initial_enrollment {
        if over_net || !explicit_usb || !update_master
            || crab_build::flash::MasterChip::of_fqbn(&project.config.board.fqbn) != Some(crab_build::flash::MasterChip::Esp32c6) {
            return failed("Для первичной OTA-подготовки выберите USB-порт ESP32-C6.".into());
        }
        if project.config.project.password.is_empty() {
            return failed("Для защищённого OTA задайте пароль проекта.".into());
        }
        #[cfg(not(windows))]
        return failed("Первичная USB-подготовка OTA пока доступна на Windows.".into());
        #[cfg(windows)]
        {
            // Validate bundled assets before touching the board. First install
            // the selected project over normal USB (including Wi-Fi), then
            // migrate its actual modules and determine its real LAN address.
            let dir = match crab_build::flash::firmware_dir() {
                Some(dir)=>dir, None=>return failed("Не найдена папка firmware.".into()),
            };
            if let Err(e)=crab_update_host::enrollment::Assets::load(&dir.join("esp32c6-ota")) {return failed(e.to_string());}
        }
    }
    let mut info = if let Some(info) = resumed_info {
        info
    } else if update_master && !over_net && usb_config.is_none() {
        use crab_build::flash;
        if required.iter().any(|c|c=="mqtt_ota1"){return failed("Сначала подготовьте плату к защищённому OTA по USB с выключенной опцией MQTT OTA; затем включите её в проекте и повторите заливку.".into());}
        if probe.as_ref().is_ok_and(|info| info.caps.iter().any(|c| c == "transient4_managed")) {
            return failed("Для управляемого ядра необходим профиль CRAB_OTA_CONFIG.".into());
        }
        if force_master && !explicit_usb {
            return failed("Для принудительной заливки выберите COM-порт платы явно.".into());
        }
        let image = match flash::firmware_dir()
            .ok_or_else(|| "Не найдена папка firmware".to_owned())
            .and_then(|dir| {
                flash::find_image(&dir, &project.config.board.fqbn).map_err(|e| e.to_string())
            }) {
            Ok(image) if !image.info.version.is_empty() => image,
            Ok(_) => return failed("У образа ядра не указана версия".to_owned()),
            Err(e) => return failed(e),
        };
        let needs_update = match master_update_needed(
            &probe,
            &project.config.board,
            &image.info,
            &required,
            explicit_usb,
        ) {
            Ok(needed) => needed || (force_master && !initial_enrollment),
            Err(message) => return failed(message),
        };
        if needs_update {
            let expected: Vec<_> = image.info.modcaps.split(',').map(str::trim).collect();
            if required.iter().any(|cap| !expected.contains(&cap.as_str())) || (needs_aot && !expected.contains(&"aot")) {
                return failed("Образ ядра не поддерживает необходимые возможности схемы.".into());
            }
            drop(serial);
            progress("kernel", Some(0));
            let mut last = None;
            if let Err(e) = flash::flash_master_with_progress(
                &image,
                &port,
                &mut |line| println!("{line}"),
                &mut |n| {
                    if last != Some(n) {
                        last = Some(n);
                        progress("kernel", Some(n));
                    }
                },
            ) {
                return failed(e.to_string());
            }
            progress("reconnect", None);
            // Native USB may disappear briefly after a reset, but never choose another port.
            let mut opened = None;
            let mut last_error = String::new();
            for _ in 0..8 {
                std::thread::sleep(std::time::Duration::from_millis(750));
                match open_link(LinkSpec::serial(Some(port.clone()))) {
                    Ok((mut link, _)) => {
                        match mm::wait_for_master_info(&mut link, std::time::Duration::from_secs(3))
                        {
                            Ok(info) => {
                                opened = Some((link, info));
                                break;
                            }
                            Err(e) => last_error = e.to_string(),
                        }
                    }
                    Err(e) => last_error = e,
                }
            }
            let Some((new_serial, info)) = opened else {
                return failed(format!("Ядро записано, но плата не ответила: {last_error}"));
            };
            serial = new_serial;
            if info.id.as_deref() != Some(format!("rs-{}", image.info.version).as_str()) {
                return failed("После прошивки плата не сообщила ожидаемую версию ядра".to_owned());
            }
            if let Some(message) =
                crab_core::pins::master_chip_mismatch(&project.config.board, &info.caps)
            {
                return failed(message);
            }
            let expected = image
                .info
                .modcaps
                .split(',')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let missing = info.missing_caps(&expected);
            if !missing.is_empty() {
                return failed(format!("После прошивки ядро не подтвердило возможности образа: {}. Модули не загружены.", missing.join(", ")));
            }
            let settings = &project.config.project;
            if let Err(e) = crab_build::net_link::ensure_net_key(
                &mut serial,
                &settings.password,
                settings.open_network,
            ) {
                eprintln!("предупреждение: ключ сети не записан: {e}");
            }
            info
        } else {
            probe.expect("successful current probe")
        }
    } else if update_master {
        use crab_update_host::upload_route::{self, Compatibility, ImageSizes, Route};
        // An explicitly provisioned configuration identifies the authenticated
        // management endpoint. No port failure ever authorizes a flash.
        let compatible =
            remote_master_compatible(&probe, &project.config.board, &required, needs_aot);
        if over_net && secure_target.is_none() && (compatible.is_err() || force_master) {
            return failed("Плата не подготовлена для защищённого OTA. Первичную подготовку выполните по USB; обычное ядро без OTA-разметки по сети не обновляется. Логика не загружена.".into());
        }
        let config = if over_net { secure_config.clone() } else {
            usb_config.clone()
        };
        if let Some(path) = config.as_deref().filter(|_| !over_net) {
            if std::env::var_os("CRAB_OTA_SYNC_TIME").as_deref() == Some(std::ffi::OsStr::new("1")) || path.with_file_name("time.key").is_file()
            {
                if let Err(e) = sync_ota_time(&mut *serial, path) {
                    return failed(e);
                }
            }
        }
        let observation = if secure_observation.is_some() {
            secure_observation
        } else {
            match config.as_deref().filter(|_| !over_net) {
                Some(path) => {
                    match crab_update_host::desktop_ota::probe_transient_with_trigger(path, || {
                        wake_ota(&mut *serial, false)
                    }) {
                        Ok(value) => Some(value),
                        Err(e) => {
                            return failed(format!(
                                "Не удалось проверить защищённое состояние платы: {e}"
                            ))
                        }
                    }
                }
                None => None,
            }
        };
        #[cfg(windows)]
        let release_update = if let (Some(path), Some((inventory, evidence)), Some(firmware)) =
            (config.as_deref(), observation.as_ref(), crab_build::flash::firmware_dir()) {
            let assets=firmware.join("esp32c6-ota");
            // A project requiring mqtt_ota1 may upgrade an older managed
            // build of the same version, only if the bundled signed pair
            // explicitly supports the new durable MQTT route.
            let mqtt_upgrade=if needs_mqtt_capability(&probe,&required){
                match crab_update_host::desktop_ota::bundled_mqtt_assets(&assets){
                    Ok(true)=>true,
                    Ok(false)=>return failed("В комплекте редактора нет совместимого ядра и Recovery для MQTT OTA.".into()),
                    Err(e)=>return failed(e),
                }
            }else{false};
            match crab_update_host::desktop_ota::prepare_bundled_release(
                path, &assets, inventory, *evidence, force_master||mqtt_upgrade,
            ) {
                Ok(update) => update,
                Err(e) => return failed(e),
            }
        } else { false };
        #[cfg(not(windows))]
        let release_update = false;
        let compatibility = if compatible.is_ok() && (force_master || release_update) {
            Compatibility::ForceUpdate
        } else if compatible.is_ok() {
            Compatibility::Compatible
        } else {
            match &probe {
                Ok(info)
                    if crab_core::pins::master_chip_mismatch(&project.config.board, &info.caps)
                        .is_none()
                        && info.id.as_deref().is_some_and(|id| id.starts_with("rs-")) =>
                {
                    Compatibility::MissingRequiredCapability
                }
                _ => Compatibility::Unknown,
            }
        };
        // The provider verifies signed image bounds before it starts. The
        // candidate's exact sizes are supplied by the verified package.
        let sizes = match observation.as_ref() {
            Some(_) => {
                match crab_update_host::desktop_ota::package_sizes(config.as_deref().unwrap()) {
                    Ok(sizes) => sizes,
                    Err(e) => return failed(e),
                }
            }
            None => ImageSizes {
                main: 0,
                temporary: None,
            },
        };
        if force_master {
            if let (Some(path), Some((inventory, evidence))) = (config.as_deref(), observation.as_ref()) {
                if let Err(e) = crab_update_host::desktop_ota::ensure_fresh_candidate(path, inventory, *evidence) {
                    return failed(e);
                }
            }
        }
        let route = upload_route::select(
            compatibility,
            observation.as_ref().map(|v| &v.0),
            observation.as_ref().map(|v| v.1),
            sizes,
        );
        match route {
            Route::LogicOnly => match probe {
                Ok(info) => info,
                Err(e) => return failed(e.to_string()),
            },
            Route::ResumeExisting if secure_target.is_some() => {
                return failed("Идёт OTA. Продолжите через ota-core --resume; логика не загружена.".into());
            }
            Route::Transient4 if secure_target.is_some() => {
                let (Some(path), Some((host, board_id, password)), Some((inventory, _))) =
                    (secure_config.as_deref(), secure_target.as_ref(), observation.as_ref())
                else {
                    return failed("Не настроен защищённый OTA".into());
                };
                if &inventory.board_id != board_id {
                    return failed("Идентификатор платы не совпадает".into());
                }
                // Close the old logic stream before starting the signed update.
                drop(serial);
                progress("kernel", None);
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let recovery = std::sync::atomic::AtomicUsize::new(usize::MAX);
                let main = std::sync::atomic::AtomicUsize::new(usize::MAX);
                let last_revision = std::sync::atomic::AtomicU32::new(0);
                let events=|event| report_image_event(event, &recovery, &main, &last_revision);
                let result=if let Some(b)=mqtt_broker.as_ref(){
                    crab_update_host::desktop_ota::run_transient_mqtt(path,board_id,b.clone(),events,&cancel)
                }else{crab_update_host::desktop_ota::run_transient_remote(path,board_id,events,&cancel)};
                match result {
                    Ok(crab_update_host::transient_authority::live::LiveOutcome::ReceiptSent) => {}
                    Ok(_) => return failed("OTA не завершено. Продолжите через ota-core --resume.".into()),
                    Err(e) => return failed(e),
                }
                progress("reconnect", None);
                let mut stream = match open_selected_logic(path, host, board_id, password, true,mqtt_broker.as_ref()) {
                    Ok(stream) => stream,
                    Err(e) => return failed(e),
                };
                if stream.inventory().board_id != *board_id
                    || stream.inventory().transaction_active
                    || stream.inventory().transaction.is_some()
                {
                    return failed("Плата не подтвердила завершение OTA".into());
                }
                let info = match mm::wait_for_master_info(&mut stream, std::time::Duration::from_secs(8)) {
                    Ok(info) => info,
                    Err(e) => return failed(e.to_string()),
                };
                if let Err(e) = remote_master_compatible(&Ok(info.clone()), &project.config.board, &required, needs_aot) {
                    return failed(e);
                }
                serial = Box::new(stream);
                info
            }
            Route::Transient4 | Route::ResumeExisting => {
                let (Some(path), Some((inventory, _))) = (config.as_deref(), observation.as_ref()) else {
                    return failed("Не настроен защищённый OTA-провайдер".into());
                };
                progress("kernel", None);
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let last_recovery = std::sync::atomic::AtomicUsize::new(usize::MAX);
                let last_main = std::sync::atomic::AtomicUsize::new(usize::MAX);
                let last_revision = std::sync::atomic::AtomicU32::new(0);
                let events = |event| report_image_event(event, &last_recovery, &last_main, &last_revision);
                let result = if route == Route::ResumeExisting {
                    crab_update_host::desktop_ota::run_existing_transient(
                        path, &inventory.board_id, events, &cancel,
                    )
                } else {
                    crab_update_host::desktop_ota::run_transient_with_trigger(
                        path, &inventory.board_id, events, &cancel,
                        || wake_ota(&mut *serial, true),
                    )
                };
                match result {
                    Ok(crab_update_host::transient_authority::live::LiveOutcome::ReceiptSent) => {},
                    Ok(_) => return failed("OTA не завершено. Состояние сохранено для продолжения.".into()),
                    Err(e) => return failed(e),
                }
                progress("reconnect", None);
                drop(serial);
                match confirm_after_usb(&port, path, &inventory.board_id, &project.config.board, &required, needs_aot) {
                    Ok((new_serial, info)) => {
                        serial = new_serial;
                        info
                    }
                    Err(e) => return failed(e),
                }
            },
            Route::DirectAb => return failed("Для этой разметки требуется защищённый провайдер A/B. Логика не загружена.".into()),
            Route::InitialUsbSetup => return failed("Разметка требует проверенной начальной подготовки по USB. Автоматическая перепрошивка запрещена.".into()),
            Route::Reject => return failed(compatible.err().unwrap_or_else(|| "OTA отклонено проверкой".into())),
        }
    } else {
        match probe {
            Ok(info) => info,
            Err(e) => return failed(e.to_string()),
        }
    };
    progress("prepare", None);
    if let Some(message) = crab_core::pins::master_chip_mismatch(&project.config.board, &info.caps)
    {
        return failed(message);
    }
    for module in modules {
        let missing = info.missing_caps(&module.needs);
        if !missing.is_empty() {
            if update_master {
                return failed(format!(
                    "Модуль «{}» несовместим с ядром: {}. Модули не загружены.",
                    module.name,
                    missing.join(", ")
                ));
            }
            return failed(mm::missing_caps_message(&module.name, &missing));
        }
    }
    if info.keeps_modules_in_ram() {
        eprintln!("предупреждение: {}", mm::OLD_STORAGE_MESSAGE);
    }
    // A compatible network master may be WASM-only. Still ask for its flash
    // layout: planning replacements and reserving the project copy cannot
    // depend on whether AOT is available.
    let remote = update_master && over_net;
    let space = if info.takes_aot() || remote {
        match upload_plan::read_crabmod_space(&mut serial) {
            Ok(Some(space)) => Some(space),
            Ok(None) if remote => {
                return failed(
                    "Ядро не сообщило свободное место в flash. Модули не загружены.".into(),
                )
            }
            Ok(None) => None,
            Err(e) => return failed(e.to_string()),
        }
    } else {
        None
    };
    let sheet_modules: Vec<SheetModule> = modules
        .iter()
        .zip(numbers)
        .map(|(m, &sheet)| SheetModule {
            sheet,
            name: &m.name,
            wasm: &m.wasm,
            wasm_aot: &m.wasm_aot,
            speed: project
                .logic
                .sheets
                .iter()
                .find(|s| s.number == sheet)
                .map_or(SheetSpeed::Normal, |s| s.speed),
        })
        .collect();
    // The copy of the project goes up after the modules (`specs/board-copy`), only with the whole
    // project: a single sheet would leave the copy claiming the rest. Room for it is kept free.
    let copy = if remove_stale {
        match project.board_copy() {
            Ok(copy) => Some(copy),
            Err(e) => {
                if remote {
                    return failed(format!(
                        "Не удалось собрать копию проекта: {e}. Модули не загружены."
                    ));
                }
                eprintln!("предупреждение: копия проекта не собрана: {e}");
                None
            }
        }
    } else {
        None
    };
    if remote
        && space
            .as_ref()
            .zip(copy.as_ref())
            .is_some_and(|(space, copy)| space.free < upload_plan::area_bytes(copy.len()))
    {
        return failed("Недостаточно свободной flash для безопасной записи копии проекта. Модули не загружены.".into());
    }
    let reserved = space
        .as_ref()
        .zip(copy.as_ref())
        .map(|(space, copy)| space.reserving(copy.len()));
    let cache = project.work_dir().join("aot");
    // No cancelling from the command line: Ctrl+C ends the process.
    let never_cancelled = std::sync::atomic::AtomicBool::new(false);
    let mut shown = 0;
    let planned = upload_plan::plan_upload(
        &info,
        reserved.as_ref().or(space.as_ref()),
        &sheet_modules,
        &cache,
        &mut |target| {
            crab_build::wamrc::ensure_for(
                target,
                None,
                &never_cancelled,
                &mut |line| println!("{line}"),
                &mut |got, total| {
                    let percent = (got * 100).checked_div(total).unwrap_or(0);
                    if percent >= shown + 10 {
                        shown = percent / 10 * 10;
                        println!("  скачано {shown}%");
                    }
                },
            )
        },
    );
    let plan = match planned {
        Ok(plan) => plan,
        Err(e) => return failed(e.to_string()),
    };
    match report_verdict(plan.report.as_ref(), require_aot) {
        Ok(Some(text)) => eprintln!("предупреждение: {text}"),
        Ok(None) => {}
        Err(text) => return failed(text),
    }
    match stop_verdict(plan.stops.as_ref(), allow_stop) {
        Ok(Some(text)) => eprintln!("предупреждение: {text}"),
        Ok(None) => {}
        Err(text) => return failed(text),
    }
    // Modules of an earlier build that this one no longer has (a sheet joined into another
    // module, renamed or deleted) would run beside the new ones: remove them first.
    if let (true, Some(space)) = (remove_stale, &space) {
        let keep: Vec<&str> = modules.iter().map(|m| m.name.as_str()).collect();
        for name in space.stale(&keep) {
            if let Err(e) = mm::delete_module(&mut serial, &name) {
                return failed(e.to_string());
            }
            println!("Модуль «{name}» убран с платы: его нет в новой сборке");
        }
    }
    let total_bytes: usize = plan
        .images
        .iter()
        .map(|image| image.bytes.len())
        .sum::<usize>()
        + copy.as_ref().map_or(0, |copy| copy.len());
    let mut sent_bytes = 0usize;
    progress("modules", Some(0));
    for (((module, allow), image), &in_place) in modules
        .iter()
        .zip(allows)
        .zip(&plan.images)
        .zip(&plan.in_place)
    {
        let name = &module.name;
        if in_place {
            if let Err(e) = mm::delete_module(&mut serial, name) {
                return failed(e.to_string());
            }
            println!("Модуль «{name}» остановлен для замены на месте");
        }
        let started = std::time::Instant::now();
        let mut chunk_progress = |sent: usize| {
            progress(
                "modules",
                Some(((sent_bytes + sent) * 100 / total_bytes.max(1)).min(99) as u8),
            );
        };
        let uploaded = if image.aot {
            println!(
                "Модуль «{name}»: AOT {} байт (WASM {} байт) -> {port}...",
                image.bytes.len(),
                module.wasm.len()
            );
            let path = project
                .work_dir()
                .join("wasm")
                .join(name)
                .join(format!("{name}.aot"));
            if let Err(e) = std::fs::write(&path, &image.bytes) {
                return failed(format!("не записан {}: {e}", path.display()));
            }
            match mm::module_memory(&module.wasm) {
                Some(mem) => mm::upload_image_progress(
                    &mut serial,
                    name,
                    &image.bytes,
                    mem,
                    allow,
                    &mut chunk_progress,
                ),
                None => Err(mm::ModuleUploadError::OldModule),
            }
        } else {
            println!("Модуль «{name}» ({} байт) -> {port}...", module.wasm.len());
            mm::upload_module_progress(&mut serial, name, &module.wasm, allow, &mut chunk_progress)
        };
        match uploaded {
            Ok(done) => match done.swap_us {
                Some(us) => println!(
                    "Модуль «{name}» залит и запущен за {:.1} с (замена {} мс)",
                    started.elapsed().as_secs_f32(),
                    us / 1000
                ),
                None => println!(
                    "Модуль «{name}» залит и запущен за {:.1} с",
                    started.elapsed().as_secs_f32()
                ),
            },
            Err(e) => return failed(e.to_string()),
        }
        sent_bytes += image.bytes.len();
    }
    let mut copy_failed = false;
    if let Some(copy) = &copy {
        match mm::upload_project_copy_progress(&mut serial, copy, &mut |sent| {
            progress(
                "modules",
                Some(((sent_bytes + sent) * 100 / total_bytes.max(1)).min(99) as u8),
            );
        }) {
            Ok(()) => {
                println!("Копия проекта залита на плату ({} байт)", copy.len());
                if project.config.project.password.is_empty() {
                    eprintln!(
                        "предупреждение: копия проекта на плате не защищена: у проекта нет пароля"
                    );
                }
            }
            Err(e) => {
                eprintln!("ошибка: копия проекта на плату не записана: {e}");
                copy_failed = true;
            }
        }
    }
    // The project name for the network search; an old master that does not know it is skipped.
    let _ = mm::set_board_name(&mut serial, &project.config.project.name);
    if initial_enrollment {
        if copy_failed {return ExitCode::from(EXIT_COPY_FAILED);}
        #[cfg(windows)]
        {
            let preserve_aot=needs_aot || info.takes_aot();
            drop(serial);
            match super::ota_enrollment::prepare(&port, project, &required, preserve_aot,
                |path,host,board,password| open_secure_logic(path,host,board,password,false), sync_ota_time) {
                Ok((new_serial,new_info))=>{serial=new_serial;info=new_info;},
                Err(e)=>return failed(format!("Проект залит по USB; подготовка OTA не завершена: {e}")),
            }
        }
    }
    // Remember the board as the editor does (`board.toml`): the debugger (`monitor`, the editor)
    // recognises an AOT image by it. A failure here never fails the upload.
    if info.takes_aot() || remote {
        let remembered = upload_plan::read_crabmod_space(&mut serial)
            .map_err(|e| e.to_string())
            .and_then(|space| {
                let Some(space) = space else { return Ok(()) };
                let mut memo = crab_build::board_memo::BoardMemo::new(&info, &space);
                memo.modules = modules
                    .iter()
                    .zip(&plan.images)
                    .map(|(m, image)| crab_build::board_memo::MemoModule {
                        name: m.name.clone(),
                        wasm_crc: mm::crc32(&m.wasm),
                        image_crc: mm::crc32(&image.bytes),
                    })
                    .collect();
                crab_build::board_memo::save(&project.work_dir(), &memo).map_err(|e| e.to_string())
            });
        if let Err(e) = remembered {
            eprintln!("предупреждение: не удалось запомнить состояние платы: {e}");
        }
    }
    if copy_failed {
        return ExitCode::from(EXIT_COPY_FAILED);
    }
    progress("modules", Some(100));
    ExitCode::SUCCESS
}

#[cfg(test)]
mod ota_tests {
    use super::*;
    use crab_build::mcu_module::MasterInfo;
    use crab_core::BoardConfig;

    fn board() -> BoardConfig {
        BoardConfig {
            fqbn: "esp32:esp32:esp32c6".into(),
            model: None,
            port: None,
            host: None,
            options: Default::default(),
        }
    }

    #[test]
    fn compatible_older_core_needs_no_update() {
        let info = MasterInfo {
            id: Some("rs-2.5.9".into()),
            caps: vec!["esp32c6".into(), "abi5".into(), "flashmod".into()],
            ..Default::default()
        };
        assert!(remote_master_compatible(&Ok(info.clone()), &board(), &[], false).is_ok());
        assert!(
            remote_master_compatible(&Ok(info.clone()), &board(), &["aot".into()], false).is_err()
        );
        assert!(remote_master_compatible(&Ok(info), &board(), &[], true).is_err());
    }

    #[test]
    fn wake_command_never_contains_write_authority() {
        struct Fake {
            input: std::io::Cursor<Vec<u8>>,
            output: Vec<u8>,
        }
        impl std::io::Read for Fake {
            fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
                self.input.read(bytes)
            }
        }
        impl std::io::Write for Fake {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.output.write(bytes)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut fake = Fake {
            input: std::io::Cursor::new(b"boot log\r\nok\r\n".to_vec()),
            output: vec![],
        };
        wake_ota(&mut fake, false).unwrap();
        assert_eq!(fake.output, b"ota-probe\n");
        fake.input = std::io::Cursor::new(b"err ota busy\n".to_vec());
        fake.output.clear();
        assert!(wake_ota(&mut fake, true).is_err());
        assert_eq!(fake.output, b"ota-start\n");
        fake.input =
            std::io::Cursor::new(b"err ota link or trusted time unavailable\nok\n".to_vec());
        fake.output.clear();
        wake_ota_when_ready(
            &mut fake,
            true,
            std::time::Duration::from_secs(1),
            std::time::Duration::ZERO,
        )
        .unwrap();
        assert_eq!(fake.output, b"ota-start\nota-start\n");
        fake.input = std::io::Cursor::new(b"err ota link or trusted time unavailable\n".to_vec());
        fake.output.clear();
        assert!(wake_ota_when_ready(
            &mut fake,
            false,
            std::time::Duration::ZERO,
            std::time::Duration::ZERO
        )
        .is_err());
        assert_eq!(fake.output, b"ota-probe\n");
    }
}

/// Builds the sheets of the project as WASM modules into `.crab/<project>/wasm/<name>/`
/// (`<name>.wasm` + `module.toml`); with `upload` also sends them to the board (AOT-compiled, with
/// `<name>.aot` next to the `.wasm`, if the master runs AOT).
pub(crate) fn run_gen_wasm(
    project_dir: &Path,
    library: Option<&Path>,
    sheet: Option<u32>,
    watch: bool,
    upload: bool,
    mut link: LinkSpec,
    flags: UploadFlags,
) -> ExitCode {
    let (project, lib) = match load(project_dir, library) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    // Compile the same effective project as the debugger. Keep the original portable
    // project for the on-board archive; local values must not be copied into it.
    let store = match crab_core::LocalValues::open_default() {
        Ok(store) => store,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(super::common::EXIT_LOAD_FAILED);
        }
    };
    let effective = crab_codegen::prepare(&project.with_local(&lib, &store), &lib);
    let project = crab_codegen::prepare(&project, &lib);
    let mut program = match Program::build(&effective, &lib) {
        Ok(program) => program,
        Err(GenError::Schema(diagnostics)) => {
            print_diagnostics(&diagnostics);
            eprintln!("Генерация отменена: в схеме есть ошибки (подробнее — crablogic check)");
            return ExitCode::from(EXIT_SCHEMA_ERRORS);
        }
        Err(e) => {
            eprintln!("ошибка: {e}");
            return ExitCode::from(EXIT_GEN_FAILED);
        }
    };
    // One chosen sheet is built as it is; the rest are joined into modules (specs/module-ram).
    if sheet.is_none() {
        if let Err(e) = program.auto_group_for_board(watch) {
            eprintln!("ошибка: склейка листов: {e}");
            return ExitCode::from(EXIT_GEN_FAILED);
        }
    }
    let sheets = sheet.map_or_else(|| program.sheets(), |n| vec![n]);
    let mut modules = Vec::new();
    let numbers = sheets.clone();
    for n in sheets {
        match program.wasm_module_with(n, watch) {
            Ok(module) => modules.push(module),
            Err(e) => {
                eprintln!("ошибка: лист {n}: {e}");
                return ExitCode::from(EXIT_GEN_FAILED);
            }
        }
    }
    let mut allows = Vec::new();
    for module in &modules {
        let dir = project.work_dir().join("wasm").join(&module.name);
        let written = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(dir.join(format!("{}.wasm", module.name)), &module.wasm))
            .and_then(|()| std::fs::write(dir.join("module.toml"), &module.manifest));
        if let Err(e) = written {
            eprintln!("ошибка: не записан {}: {e}", dir.display());
            return ExitCode::from(EXIT_GEN_FAILED);
        }
        println!(
            "Модуль «{}»: {} байт -> {}",
            module.name,
            module.wasm.len(),
            dir.display()
        );
        allows.push(
            crab_sim::mcu::Manifest::parse(&module.manifest)
                .map(|m| m.allow)
                .unwrap_or_default(),
        );
    }
    if upload {
        let explicit_port = link.port.is_some();
        link.password = project.config.project.password.clone();
        // Without --port and --host: USB if the saved port is present, else the saved address.
        if link.port.is_none() && link.host.is_none() {
            match project_link_spec(&project) {
                Ok(chosen) => link = chosen,
                Err(message) => {
                    eprintln!("ошибка: {message}");
                    return ExitCode::from(EXIT_BUILD_FAILED);
                }
            }
        }
        let explicit_usb =
            explicit_port || (link.port.is_some() && link.port == project.config.board.port);
        let mqtt_broker=if link.host.as_deref().is_some_and(|h|h.starts_with("mqtt:")){
            match project.mqtt_maintenance_broker(&lib,&store){
                Ok(Some(b))=>Some(crab_update_host::mqtt_stream::Broker{host:b.host.clone(),port:b.port,user:b.user.clone(),password:b.password.clone(),keep_alive:b.keep_alive}),
                Ok(None)=>{eprintln!("Обновление через MQTT выключено.");return ExitCode::from(EXIT_BUILD_FAILED);},
                Err(e)=>{eprintln!("{e}");return ExitCode::from(EXIT_BUILD_FAILED);},
            }
        }else{None};
        return upload_sheets(
            &project,
            &modules,
            &numbers,
            &allows,
            link,
            flags,
            // A single chosen sheet must leave the other modules alone.
            sheet.is_none(),
            explicit_usb,
            mqtt_broker,
        );
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod update_tests {
    use super::{master_update_needed, remote_master_compatible};
    use crab_build::mcu_module::{MasterInfo, ModuleUploadError};
    use crab_core::BoardConfig;

    fn image() -> crab_build::flash::ImageInfo {
        crab_build::flash::ImageInfo {
            version: "2.5.11".into(),
            modcaps: "esp32c6,abi5,flashmod".into(),
        }
    }
    fn board() -> BoardConfig {
        BoardConfig {
            fqbn: "esp32:esp32:esp32c6".into(),
            model: None,
            port: None,
            host: None,
            options: Default::default(),
        }
    }
    fn info(version: &str, cap: &str) -> Result<MasterInfo, ModuleUploadError> {
        Ok(MasterInfo {
            id: Some(version.into()),
            caps: vec![cap.into(), "abi5".into(), "flashmod".into()],
            ..Default::default()
        })
    }
    #[test]
    fn mqtt_upgrade_is_driven_by_explicit_missing_capability_not_by_version_or_io_failure(){
        let old=info("rs-2.5.12","esp32c6");let required=vec!["mqtt_ota1".into()];
        assert!(super::needs_mqtt_capability(&old,&required));
        assert!(!super::needs_mqtt_capability(&old,&[]));
        assert!(!super::needs_mqtt_capability(&Err(ModuleUploadError::NoMaster),&required));
        let mut current=old.unwrap();current.caps.push("mqtt_ota1".into());
        assert!(!super::needs_mqtt_capability(&Ok(current),&required));
    }
    #[test]
    fn current_and_newer_master_are_never_reflashed() {
        for version in ["rs-2.5.11", "rs-2.5.12"] {
            assert_eq!(
                master_update_needed(&info(version, "esp32c6"), &board(), &image(), &[], false),
                Ok(false)
            );
            assert_eq!(
                remote_master_compatible(&info(version, "esp32c6"), &board(), &[], false),
                Ok(())
            );
        }
    }
    #[test]
    fn older_compatible_master_uploads_modules_over_network() {
        let old = info("rs-2.5.10", "esp32c6");
        assert_eq!(
            master_update_needed(&old, &board(), &image(), &[], true),
            Ok(true)
        );
        assert_eq!(remote_master_compatible(&old, &board(), &[], false), Ok(()));
        assert!(
            remote_master_compatible(&old, &board(), &["tune_mask32".into()], false)
                .unwrap_err()
                .contains("tune_mask32")
        );
    }
    #[test]
    fn unrecognized_board_requires_explicit_usb_and_io_errors_never_flash() {
        for probe in [Err(ModuleUploadError::NoMaster), Ok(MasterInfo::default())] {
            assert!(master_update_needed(&probe, &board(), &image(), &[], false).is_err());
            assert_eq!(
                master_update_needed(&probe, &board(), &image(), &[], true),
                Ok(true)
            );
            assert!(remote_master_compatible(&probe, &board(), &[], false).is_err());
        }
        let io = Err(ModuleUploadError::Io(std::io::Error::other("disconnected")));
        assert!(master_update_needed(&io, &board(), &image(), &[], true).is_err());
        assert!(
            master_update_needed(&info("rs-2.5.10", "rv32imc"), &board(), &image(), &[], true)
                .is_err()
        );
    }
    #[test]
    fn same_version_missing_capability_updates_only_over_usb() {
        let old = info("rs-2.5.11", "esp32c6");
        let image = crab_build::flash::ImageInfo {
            version: "2.5.11".into(),
            modcaps: "esp32c6,abi5,flashmod,tune_mask32".into(),
        };
        let required = vec!["tune_mask32".into()];
        assert_eq!(
            master_update_needed(&old, &board(), &image, &required, true),
            Ok(true)
        );
        assert!(remote_master_compatible(&old, &board(), &required, false)
            .unwrap_err()
            .contains("USB"));
        assert_eq!(
            master_update_needed(&old, &board(), &image, &[], true),
            Ok(true)
        );
        let mut compatible = old.unwrap();
        compatible.caps.push("tune_mask32".into());
        assert_eq!(
            master_update_needed(&Ok(compatible), &board(), &image, &required, true),
            Ok(false)
        );
    }
    #[test]
    fn no_downgrade_or_flash_of_incompatible_image() {
        let required = vec!["tune_mask32".into()];
        assert!(master_update_needed(
            &info("rs-2.5.12", "esp32c6"),
            &board(),
            &image(),
            &required,
            true
        )
        .is_err());
        assert!(master_update_needed(
            &info("rs-2.5.10", "esp32c6"),
            &board(),
            &image(),
            &required,
            true
        )
        .is_err());
    }
    #[test]
    fn remote_requires_verified_abi_storage_chip_and_aot_if_requested() {
        let valid = info("rs-2.5.9", "esp32c6").unwrap();
        for capability in ["abi5", "flashmod", "esp32c6"] {
            let mut old = valid.clone();
            old.caps.retain(|c| c != capability);
            assert!(remote_master_compatible(&Ok(old), &board(), &[], false)
                .unwrap_err()
                .contains(capability));
        }
        assert!(
            remote_master_compatible(&info("rs-2.5.9", "rv32imc"), &board(), &[], false).is_err()
        );
        assert!(
            remote_master_compatible(&info("legacy", "esp32c6"), &board(), &[], false).is_err()
        );
        assert!(
            remote_master_compatible(&Ok(valid.clone()), &board(), &[], true)
                .unwrap_err()
                .contains("aot")
        );
        let mut fast = valid;
        fast.caps.push("aot".into());
        assert_eq!(
            remote_master_compatible(&Ok(fast), &board(), &[], true),
            Ok(())
        );
    }
}
