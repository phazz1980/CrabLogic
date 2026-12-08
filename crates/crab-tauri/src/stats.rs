//! Anonymous usage statistics (specs/telemetry): consent, startup ping, preview of the payload.
//! Nothing leaves the machine unless the user answered "yes".

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use crab_telemetry::{Consent, Event};
use serde_json::{json, Value};

/// Receiver of the statistics (Cloudflare Worker). Empty: sending is off (set at deploy time).
const URL: &str = match option_env!("CRAB_TELEMETRY_URL") {
    Some(u) => u,
    None => "",
};

fn dir() -> Option<PathBuf> {
    crab_core::local::config_dir()
}

fn os_version() -> String {
    #[cfg(windows)]
    {
        use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};
        let key = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        if let Ok(k) = key {
            if let Ok(build) = k.get_value::<String, _>("CurrentBuild") {
                return format!("build{build}");
            }
        }
    }
    "unknown".to_owned()
}

fn install_event() -> Event {
    Event::Install {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        os: std::env::consts::OS.to_owned(),
        os_version: os_version(),
        arch: std::env::consts::ARCH.to_owned(),
        lang: crate::settings::load_editor_settings().language,
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Queues an event (no-op without consent) and sends the queue in the background.
pub fn track(event: Event) {
    let Some(dir) = dir() else { return };
    crab_telemetry::enqueue(&dir, event);
    flush_later(dir);
}

fn flush_later(dir: PathBuf) {
    if URL.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        crab_telemetry::flush(&dir, URL);
    });
}

/// Called at startup: a daily "alive" signal.
pub fn startup() {
    let Some(d) = dir() else { return };
    if crab_telemetry::load_settings(&d).consent != Consent::Yes {
        return;
    }
    if crab_telemetry::ping_due(&d, now_secs()) {
        crab_telemetry::enqueue(
            &d,
            Event::Ping {
                version: env!("CARGO_PKG_VERSION").to_owned(),
                os: std::env::consts::OS.to_owned(),
            },
        );
    }
    flush_later(d);
}

/// "unknown" (ask), "yes" or "no".
#[tauri::command]
pub fn telemetry_consent() -> &'static str {
    match dir().map(|d| crab_telemetry::load_settings(&d).consent) {
        Some(Consent::Yes) => "yes",
        Some(Consent::No) => "no",
        _ => "unknown",
    }
}

#[tauri::command]
pub fn telemetry_set_consent(yes: bool) -> Result<(), String> {
    let d = dir().ok_or("нет папки настроек")?;
    let mut s = crab_telemetry::load_settings(&d);
    let first = s.consent != Consent::Yes && yes;
    s.consent = if yes { Consent::Yes } else { Consent::No };
    crab_telemetry::save_settings(&d, &s).map_err(|e| e.to_string())?;
    if first {
        track(install_event());
    }
    Ok(())
}

/// The exact JSON that would be sent now: queued events, or the install event if nothing is queued.
#[tauri::command]
pub fn telemetry_preview() -> Value {
    let Some(d) = dir() else { return json!(null) };
    let mut s = crab_telemetry::load_settings(&d);
    if s.install_id.is_empty() {
        s.install_id = "(будет создан при согласии)".to_owned();
    }
    let mut events = crab_telemetry::load_queue(&d);
    if events.is_empty() {
        events.push(install_event());
    }
    serde_json::from_str(&crab_telemetry::payload(&s, &events)).unwrap_or(json!(null))
}

/// The `board` event after a successful upload or flash: chip and module of the project's board.
pub fn board(project: &crab_core::Project) {
    let b = &project.config.board;
    track(Event::Board {
        chip: b.fqbn.rsplit(':').next().unwrap_or("unknown").to_owned(),
        // Only built-in board ids leave the machine; user boards may carry private names.
        board: match b.model.as_deref() {
            None => "generic".to_owned(),
            Some(m) if crab_core::pins::BOARD_MODELS.iter().any(|x| x.id == m) => m.to_owned(),
            Some(_) => "custom".to_owned(),
        },
        master_version: env!("CARGO_PKG_VERSION").to_owned(),
    });
}

/// The `features` event: sizes and families only, never names. Sent once a day at most.
pub fn features(project: &crab_core::Project, debug: bool, ai: bool, sim: bool) {
    let Some(d) = dir() else { return };
    if !crab_telemetry::feature_due(&d, now_secs()) {
        return;
    }
    // Built-in kinds only: user blocks may have private names. Without a library nothing is named.
    let lib = crate::state::find_library()
        .and_then(|d| crab_core::Library::load(d).ok())
        .map(|(l, _)| l);
    let mut families: Vec<String> = project
        .logic
        .blocks
        .iter()
        .map(|b| match &lib {
            Some(l) if l.is_builtin(&b.kind) => b.kind.clone(),
            _ => "custom".to_owned(),
        })
        .collect();
    families.sort();
    families.dedup();
    let blocks = project.logic.blocks.len() as u32;
    track(Event::Features {
        sheets: project.logic.sheets.len().max(1) as u32,
        // Buckets (1, 10, 50, 200, 1000), not exact counts.
        blocks_bucket: [1, 10, 50, 200, 1000]
            .into_iter()
            .rev()
            .find(|&n| blocks >= n)
            .unwrap_or(0),
        families,
        debug,
        panel: !project.panel.devices.is_empty(),
        ai,
        sim,
        ota: project.config.board.host.is_some(),
    });
}

/// The `error` events of a check: the kind ids of the errors found, once each (no messages).
pub fn check_errors(project: &crab_core::Project, lib: &crab_core::Library) {
    let mut kinds: Vec<&'static str> = crab_core::check::check_project(project, lib)
        .errors()
        .map(|d| d.kind.id())
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    for code in kinds.into_iter().take(10) {
        track(Event::Error {
            code: code.to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        });
    }
}
