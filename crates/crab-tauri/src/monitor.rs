//! Port monitor slot for the Tauri shell: wraps `crab_debug::Monitor` and forwards its
//! status and incoming lines as `monitor` events to the front end.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use crab_debug::Monitor;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

/// Name of the Tauri event emitted when the monitor status or lines change.
pub const MONITOR_EVENT: &str = "monitor";

/// Payload of a `monitor` event (also returned as initial state from `monitor_start`).
#[derive(Debug, Clone, Serialize)]
pub struct MonitorEvent {
    pub connected: bool,
    pub status: String,
    pub lines: Vec<String>,
    pub note: Option<String>,
}

struct RunningMonitor {
    monitor: Arc<Monitor>,
    port: String,
    stop_flag: Arc<AtomicBool>,
    tx_wake: Sender<()>,
    relay: Option<JoinHandle<()>>,
}

/// Holds the active port monitor, if any.
#[derive(Default)]
pub struct MonitorSlot {
    inner: Mutex<Option<RunningMonitor>>,
}

/// Resolves which serial port to open: explicit toolbar selection -> project port -> single USB port.
pub fn resolve_port(
    explicit: Option<String>,
    project_port: Option<String>,
) -> Result<String, String> {
    if let Some(p) = explicit
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    {
        return Ok(p);
    }
    if let Some(p) = project_port
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    {
        return Ok(p);
    }
    let ports = crab_build::serial_ports().map_err(|e| e.to_string())?;
    if ports.len() == 1 {
        return Ok(ports[0].address.clone());
    }
    Err("Выберите порт платы на панели инструментов".to_owned())
}

impl MonitorSlot {
    /// Starts the port monitor on `(port, baud)`, stopping any previous instance first.
    pub fn start(&self, app: AppHandle, port: String, baud: u32) -> MonitorEvent {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        stop_running(guard.take(), &app, false);

        let (tx_wake, rx_wake) = mpsc::channel::<()>();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let tx_clone = tx_wake.clone();
        let monitor = Arc::new(Monitor::start(
            crab_debug::transport::serial_at(&port, baud),
            move || {
                let _ = tx_clone.send(());
            },
        ));

        let weak_mon = Arc::downgrade(&monitor);
        let relay_stop = stop_flag.clone();
        let relay_port = port.clone();
        let relay_app = app.clone();
        let relay = thread::spawn(move || {
            let mut prev_connected = false;
            while !relay_stop.load(Ordering::Acquire) {
                if rx_wake.recv().is_err() || relay_stop.load(Ordering::Acquire) {
                    break;
                }
                // Drain extra queued wakeups so we emit one batched event.
                while rx_wake.try_recv().is_ok() {}
                let Some(mon) = weak_mon.upgrade() else {
                    break;
                };
                let (connected, status) = mon.status();
                let lines = mon.take_lines();
                let note = if connected != prev_connected {
                    prev_connected = connected;
                    Some(if connected {
                        format!("подключено к {relay_port}, {baud} бод")
                    } else {
                        status.clone()
                    })
                } else {
                    None
                };
                let _ = relay_app.emit(
                    MONITOR_EVENT,
                    MonitorEvent {
                        connected,
                        status: format!("{relay_port}: {status}"),
                        lines,
                        note,
                    },
                );
            }
        });

        *guard = Some(RunningMonitor {
            monitor,
            port: port.clone(),
            stop_flag,
            tx_wake,
            relay: Some(relay),
        });

        MonitorEvent {
            connected: false,
            status: format!("{port}: Подключение..."),
            lines: Vec::new(),
            note: None,
        }
    }

    /// Stops the monitor and emits a disconnected event.
    pub fn stop(&self, app: &AppHandle) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        stop_running(guard.take(), app, true);
    }

    /// Releases the serial port before uploading/flashing firmware.
    pub fn release(&self, app: &AppHandle) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        stop_running(guard.take(), app, true);
    }

    /// Sends raw bytes to the connected board.
    pub fn send(&self, data: Vec<u8>) -> Result<(), String> {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(running) = guard.as_ref() else {
            return Err("Монитор не подключён".to_owned());
        };
        running.monitor.send(data);
        Ok(())
    }
}

fn stop_running(running: Option<RunningMonitor>, app: &AppHandle, emit_note: bool) {
    let Some(mut running) = running else {
        return;
    };
    running.stop_flag.store(true, Ordering::Release);
    let _ = running.tx_wake.send(());
    if let Some(handle) = running.relay.take() {
        let _ = handle.join();
    }
    if let Ok(mon) = Arc::try_unwrap(running.monitor) {
        mon.stop();
    }
    if emit_note {
        let _ = app.emit(
            MONITOR_EVENT,
            MonitorEvent {
                connected: false,
                status: "Отключено".to_owned(),
                lines: Vec::new(),
                note: Some(format!("{} освобождён", running.port)),
            },
        );
    }
}
