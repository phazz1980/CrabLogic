//! Background jobs of the front end: uploading the modules and flashing the master. One job at a
//! time; progress and the result go to the front end as `job` events.

use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crab_build::flash;
use crab_build::net_link::{self, NetKeyState};
use crab_core::Project;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

/// Name of the event with the progress of a job.
pub const JOB_EVENT: &str = "job";
/// Refusal while a job runs.
const BUSY: &str = "Уже идёт заливка";
/// Tries to write the network key after flashing: the board reboots and the port comes back late.
const NET_KEY_TRIES: u32 = 6;

/// What a job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Upload,
    Flash,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Kind::Upload => "Подготовка схемы",
            Kind::Flash => "Заливка мастер-прошивки",
        }
    }
}

/// One `job` event: `state` is `running` (with progress), then `ok` or `error` once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobEvent {
    pub kind: Kind,
    pub state: &'static str,
    pub text: String,
    pub phase: Option<&'static str>,
    pub percent: Option<u8>,
}

/// Flag of the running job; a second job is refused while it is set.
#[derive(Debug, Default)]
pub struct Jobs {
    busy: Arc<AtomicBool>,
}

/// Holds the flag for the life of a job; dropping it (also on a panic) frees the flag.
#[derive(Debug)]
pub struct JobGuard {
    busy: Arc<AtomicBool>,
}

impl Jobs {
    /// Refuses while a job runs: the port must not be opened under a flash.
    pub fn ensure_idle(&self) -> Result<(), String> {
        if self.busy.load(Ordering::Acquire) {
            return Err("Идёт заливка — дождитесь окончания".to_owned());
        }
        Ok(())
    }

    /// Takes the flag, or refuses with «Уже идёт заливка».
    pub fn begin(&self) -> Result<JobGuard, String> {
        self.busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| BUSY.to_owned())?;
        Ok(JobGuard {
            busy: self.busy.clone(),
        })
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        self.busy.store(false, Ordering::Release);
    }
}

/// Runs `work` on its own thread and reports it with `job` events. `work` gets a progress
/// callback; its `Ok` text (or `Err` text) is the last event.
pub fn spawn<W>(app: AppHandle, kind: Kind, guard: JobGuard, work: W)
where
    W: FnOnce(&mut dyn FnMut(&str)) -> Result<String, String> + Send + 'static,
{
    std::thread::spawn(move || {
        // The flag is freed when this binding goes out of scope, after the last event.
        let _guard = guard;
        let emit = |state: &'static str, text: String, phase, percent| {
            let _ = app.emit(
                JOB_EVENT,
                JobEvent {
                    kind,
                    state,
                    text,
                    phase,
                    percent,
                },
            );
        };
        emit(
            "running",
            format!("{}...", kind.title()),
            Some("build"),
            None,
        );
        let mut progress = |line: &str| {
            if let Some((phase, title, sent, total)) = parse_bytes(line) {
                let percent = ((sent as u128 * 100) / total as u128).min(100) as u8;
                emit(
                    "running",
                    format!("{title} · отправлено {sent}/{total} байт"),
                    Some(phase),
                    Some(percent),
                );
            } else if let Some((phase, text, percent)) = parse_progress(line) {
                emit("running", text.to_owned(), Some(phase), percent);
            } else {
                emit("running", line.to_owned(), None, None);
            }
        };
        let outcome = std::panic::catch_unwind(AssertUnwindSafe(|| work(&mut progress)))
            .unwrap_or_else(|_| Err("внутренняя ошибка заливки".to_owned()));
        match outcome {
            Ok(text) => emit("ok", text, None, Some(100)),
            Err(text) => emit("error", text, None, None),
        }
    });
}

fn parse_bytes(line: &str) -> Option<(&'static str, &'static str, usize, usize)> {
    let mut parts = line.strip_prefix("@crab-bytes ")?.split_whitespace();
    let (phase, title) = match parts.next()? {
        "recovery-send" => ("recovery-send", "Передача временного ядра"),
        "main-send" => ("main-send", "Передача основного ядра"),
        _ => return None,
    };
    let sent = parts.next()?.parse::<usize>().ok()?;
    let total = parts.next()?.parse::<usize>().ok()?;
    (total > 0 && sent <= total && parts.next().is_none()).then_some((phase, title, sent, total))
}

fn parse_progress(line: &str) -> Option<(&'static str, &'static str, Option<u8>)> {
    let (phase, value) = line.strip_prefix("@crab-progress ")?.split_once(' ')?;
    let percent = if value == "-" {
        None
    } else {
        Some(value.parse::<u8>().ok().filter(|&n| n <= 100)?)
    };
    let (phase, title) = match phase {
        "check" => ("check", "Проверка ядра"),
        "kernel" => ("kernel", "Подготовка защищённого обновления"),
        "kernel-wait" => ("kernel-wait", "Ожидание защищённого подключения"),
        "kernel-negotiate" => ("kernel-negotiate", "Согласование обновления"),
        "backup" => ("backup", "Сохранение схемы и параметров"),
        "recovery-preparing" => ("recovery-preparing", "Подготовка временного ядра"),
        "recovery-boot" => ("recovery-boot", "Запуск временного ядра"),
        "main-preparing" => ("main-preparing", "Подготовка записи основного ядра"),
        "main-verify" => ("main-verify", "Проверка записанного ядра"),
        "main-boot" => ("main-boot", "Запуск нового ядра"),
        "restore" => ("restore", "Восстановление схемы и параметров"),
        "reconnect" => ("reconnect", "Подключение платы"),
        "prepare" => ("prepare", "Подготовка модулей"),
        "modules" => ("modules", "Заливка модулей"),
        _ => return None,
    };
    Some((phase, title, percent))
}

/// A serial port for the front end: `name` is what to pass back (`COM5`), `label` is for the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PortItem {
    pub name: String,
    pub label: String,
}

/// Serial ports of the computer, in natural order.
pub fn list_ports() -> Result<Vec<PortItem>, String> {
    let ports = crab_build::serial_ports().map_err(|e| e.to_string())?;
    Ok(ports
        .into_iter()
        .map(|p| {
            let label = if p.description.is_empty() {
                p.address.clone()
            } else {
                format!("{} — {}", p.address, p.description)
            };
            PortItem {
                name: p.address,
                label,
            }
        })
        .collect())
}

/// Flashes the prebuilt Rust master of the project's board. `port` is the port or address to use;
/// without it the one of the project settings, else the only USB port (as in the editor). Each
/// line of progress goes to `on_line`.
pub fn flash_master(
    project: &Project,
    port: Option<&str>,
    on_line: &mut dyn FnMut(&str),
) -> Result<String, String> {
    let board = &project.config.board;
    let dir = flash::firmware_dir().ok_or_else(|| {
        "Не найдена папка firmware с образами мастера рядом с программой".to_owned()
    })?;
    let image = flash::find_image(&dir, &board.fqbn).map_err(|e| e.to_string())?;
    let port = match port.map(str::to_owned).or_else(|| board.port.clone()) {
        Some(port) if crab_build::net_link::looks_like_address(&port) => {
            return Err("Мастер-прошивка заливается только по USB — выберите COM-порт".to_owned());
        }
        Some(port) => port,
        None => flash::single_usb_port().map_err(|e| e.to_string())?,
    };
    on_line(&format!("Заливка мастер-прошивки на {port}..."));
    flash::flash_master(&image, &port, &mut |line| on_line(line)).map_err(|e| e.to_string())?;
    on_line(&format!("Настройка сети на {port}..."));
    // A failed key does not fail the flash: the modules still run over USB.
    match set_net_state(&port, project) {
        Ok(state) => Ok(format!(
            "Мастер-прошивка залита на {port}, {}",
            net_state_text(state)
        )),
        Err(e) => Ok(format!(
            "Мастер-прошивка залита на {port}, ключ не записан: {e}"
        )),
    }
}

/// Russian text of the network state the board was left with.
pub fn net_state_text(state: NetKeyState) -> &'static str {
    match state {
        NetKeyState::KeyWritten => "ключ сети записан",
        NetKeyState::OpenSet => "сеть открыта без пароля (небезопасно)",
        NetKeyState::Closed => "сеть закрыта (нет ключа)",
    }
}

/// Makes the board on `port` match the project (key or open/closed network), retrying while it
/// reboots after flashing.
pub fn set_net_state(port: &str, project: &Project) -> Result<NetKeyState, String> {
    let mut last = String::new();
    for attempt in 0..NET_KEY_TRIES {
        if attempt > 0 {
            thread::sleep(Duration::from_secs(1));
        }
        match set_net_state_once(port, project) {
            Ok(state) => return Ok(state),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn set_net_state_once(port: &str, project: &Project) -> Result<NetKeyState, String> {
    let mut serial = serialport::new(port, 115_200)
        .timeout(Duration::from_millis(200))
        .open()
        .map_err(|e| format!("порт {port} не открыт: {e}"))?;
    // Do not reset the board by opening the port.
    let _ = serial.write_data_terminal_ready(false);
    let _ = serial.write_request_to_send(false);
    let info = &project.config.project;
    net_link::ensure_net_key(&mut serial, &info.password, info.open_network)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_structured_and_validated() {
        assert_eq!(
            parse_progress("@crab-progress kernel 62"),
            Some(("kernel", "Подготовка защищённого обновления", Some(62)))
        );
        assert_eq!(
            parse_progress("@crab-progress check -"),
            Some(("check", "Проверка ядра", None))
        );
        assert_eq!(parse_progress("@crab-progress modules 101"), None);
        assert_eq!(parse_progress("@crab-progress unknown 10"), None);
        for (phase, title) in [("backup", "Сохранение схемы и параметров"), ("recovery-boot", "Запуск временного ядра"), ("main-verify", "Проверка записанного ядра"), ("restore", "Восстановление схемы и параметров")] {
            assert_eq!(parse_progress(&format!("@crab-progress {phase} -")), Some((phase, title, None)));
        }
        assert_eq!(
            parse_bytes("@crab-bytes main-send 2048 4096"),
            Some(("main-send", "Передача основного ядра", 2048, 4096))
        );
        assert_eq!(parse_bytes("@crab-bytes recovery-send 2 1"), None);
        assert_eq!(parse_bytes("@crab-bytes main-send 0 0"), None);
        assert_eq!(parse_bytes("@crab-bytes unknown 1 2"), None);
    }

    #[test]
    fn second_job_is_refused_until_the_first_ends() {
        let jobs = Jobs::default();
        let first = jobs.begin().expect("the first job starts");
        assert_eq!(jobs.begin().unwrap_err(), "Уже идёт заливка");
        drop(first);
        assert!(jobs.begin().is_ok(), "the flag is free after the job");
    }

    #[test]
    fn ports_list_does_not_panic() {
        // The list depends on the computer; only the shape is checked.
        if let Ok(ports) = list_ports() {
            for p in &ports {
                assert!(!p.name.is_empty() && p.label.starts_with(&p.name));
            }
        }
    }
}
