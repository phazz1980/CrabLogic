//! The scope window reads only existing debug history. It never polls the board.
use super::{with_running, AppHandle, Manager, Serialize, SignalType};
use tauri::{WebviewUrl, WebviewWindowBuilder};

fn update_capture(run: &super::Running) {
    let plots = run.plots.lock().unwrap_or_else(|e| e.into_inner());
    let visible = run.visible.lock().unwrap_or_else(|e| e.into_inner());
    let mut precise = Vec::new();
    for key in plots.iter() {
        if let Some(o) = run
            .outputs
            .iter()
            .find(|o| o.text.is_none() && o.key == *key)
        {
            if !precise.contains(&o.index) {
                precise.push(o.index);
            }
        }
    }
    let mut rate = Vec::new();
    for key in visible.iter() {
        if let Some(o) = run
            .outputs
            .iter()
            .find(|o| o.ty == SignalType::Bool && o.key == *key)
        {
            if !rate.contains(&o.index) {
                rate.push(o.index);
            }
        }
    }
    let observation = run.observation.lock().unwrap_or_else(|e| e.into_inner());
    let selected = observation.as_ref().map(|keys| {
        let mut o = super::Observation {
            numbers: Vec::new(),
            texts: Vec::new(),
        };
        for port in run.outputs.iter().filter(|p| keys.contains(&p.key)) {
            if let Some(text) = port.text {
                o.texts.push(text);
            } else {
                o.numbers.push(port.index);
                if let Some(var) = port.var {
                    o.numbers.push(var);
                }
                if port.ty == SignalType::Bool && !rate.contains(&port.index) {
                    rate.push(port.index);
                }
            }
        }
        o.numbers.sort_unstable();
        o.numbers.dedup();
        o.texts.sort_unstable();
        o.texts.dedup();
        o
    });
    let mut plan = run.capture.lock().unwrap_or_else(|e| e.into_inner());
    plan.precise = precise;
    plan.rate = rate;
    plan.observation = selected;
}

#[tauri::command]
pub fn debug_observation(app: AppHandle, ports: Option<Vec<String>>) -> Result<(), String> {
    with_running(&app, |run| {
        if ports.is_some() && !run.session.read_live(|live| live.watch_mask) {
            return Err("Для точечной отладки обновите ядро и залейте схему с отладкой".into());
        }
        *run.observation.lock().unwrap_or_else(|e| e.into_inner()) = ports;
        update_capture(run);
        Ok(())
    })
}

#[tauri::command]
pub fn visible_outputs(app: AppHandle, ports: Vec<String>) -> Result<(), String> {
    with_running(&app, |run| {
        *run.visible.lock().unwrap_or_else(|e| e.into_inner()) = ports;
        update_capture(run);
        Ok(())
    })
}

/// A closed plot window must immediately stop detailed capture.
pub(crate) fn stop_plots(app: &AppHandle) {
    let _ = with_running(app, |run| {
        run.plots.lock().unwrap_or_else(|e| e.into_inner()).clear();
        update_capture(run);
        Ok(())
    });
}

#[derive(Serialize)]
pub struct Trace {
    name: String,
    digital: bool,
    cursor: u64,
    reset: bool,
    points: Vec<(f64, f64)>,
}

#[derive(Serialize)]
pub struct Frame {
    session: u32,
    now: f64,
    online: bool,
    traces: Vec<Trace>,
}

#[tauri::command]
pub async fn open_plot(app: AppHandle, port: Option<String>) -> Result<(), String> {
    if let Some(port) = port {
        with_running(&app, |run| {
            run.outputs
                .iter()
                .find(|o| o.key == port && o.text.is_none())
                .ok_or("Выберите числовой или логический выход")?;
            let mut ports = run.plots.lock().unwrap_or_else(|e| e.into_inner());
            if !ports.contains(&port) {
                ports.push(port);
                drop(ports);
                update_capture(run);
            }
            Ok(())
        })?;
    }
    if let Some(window) = app.get_webview_window("plots") {
        window.unminimize().map_err(|e| e.to_string())?;
        return window.set_focus().map_err(|e| e.to_string());
    }
    WebviewWindowBuilder::new(&app, "plots", WebviewUrl::App("index.html".into()))
        .title("Графики · CrabLogic")
        .inner_size(820.0, 490.0)
        .min_inner_size(520.0, 300.0)
        .always_on_top(true)
        .build()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn pin_plot(app: AppHandle, pinned: bool) -> Result<(), String> {
    app.get_webview_window("plots")
        .ok_or("Окно графиков закрыто")?
        .set_always_on_top(pinned)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn remove_plot(app: AppHandle, port: String) -> Result<(), String> {
    with_running(&app, |run| {
        run.plots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|s| s != &port);
        update_capture(run);
        Ok(())
    })
}

#[tauri::command]
pub fn plot_frame(
    app: AppHandle,
    seconds: u32,
    session: Option<u32>,
    cursors: Option<std::collections::HashMap<String, u64>>,
) -> Result<Frame, String> {
    with_running(&app, |run| {
        let ports = run.plots.lock().unwrap_or_else(|e| e.into_inner());
        let selected: Vec<_> = ports
            .iter()
            .filter_map(|p| run.outputs.iter().find(|o| o.key == *p))
            .collect();
        drop(ports);
        Ok(run.session.read_live(|live| {
            let now = live
                .clock
                .map_or(0.0, |clock| clock.elapsed().as_secs_f64());
            // Never extrapolate a digital pulse train past the latest board packet.
            let now = if live.events && selected.iter().all(|o| o.ty == SignalType::Bool) {
                selected
                    .iter()
                    .filter_map(|o| live.history[o.index].last().map(|p| p.0))
                    .reduce(f64::max)
                    .unwrap_or(now)
            } else {
                now
            };
            let start = now - f64::from(seconds.clamp(1, 120));
            let traces = selected
                .iter()
                .map(|o| {
                    let h = &live.history[o.index];
                    let cursor = live.history_total[o.index];
                    let previous = cursors
                        .as_ref()
                        .filter(|_| session == Some(run.tune_id))
                        .and_then(|map| map.get(&o.key).copied());
                    let (first, reset) = history_start(h, cursor, previous, start);
                    Trace {
                        name: o.key.clone(),
                        digital: o.ty == SignalType::Bool,
                        cursor,
                        reset,
                        points: h[first..]
                            .iter()
                            .copied()
                            .filter(|p| p.1.is_finite())
                            .collect(),
                    }
                })
                .collect();
            Frame {
                session: run.tune_id,
                now,
                traces,
                online: live.connected && live.schema_matches == Some(true),
            }
        }))
    })
}

// Sequence numbers distinguish edges with identical board timestamps.
fn history_start(h: &[(f64, f64)], total: u64, previous: Option<u64>, start: f64) -> (usize, bool) {
    if let Some(count) = previous
        .and_then(|p| total.checked_sub(p))
        .filter(|&count| count <= h.len() as u64)
    {
        return (h.len() - count as usize, false);
    }
    (h.partition_point(|p| p.0 < start).saturating_sub(1), true)
}

#[test]
fn history_cursor_handles_equal_times_and_eviction() {
    let h = [(1., 0.), (2., 0.), (2., 1.), (3., 1.)];
    assert_eq!(history_start(&h, 11, Some(9), 1.), (2, false));
    assert_eq!(history_start(&h, 11, Some(11), 1.), (4, false));
    assert_eq!(history_start(&h, 11, Some(6), 3.), (2, true));
    assert_eq!(history_start(&h, 11, Some(12), 1.), (0, true));
    assert_eq!(history_start(&h, 11, None, 2.), (0, true));
}
