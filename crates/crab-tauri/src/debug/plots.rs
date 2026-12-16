//! The scope window reads only existing debug history. It never polls the board.
use super::{with_running, AppHandle, Manager, Serialize, SignalType};
use tauri::{WebviewUrl, WebviewWindowBuilder};

#[derive(Serialize)]
pub struct Trace {
    name: String,
    digital: bool,
    points: Vec<(f64, f64)>,
}

#[derive(Serialize)]
pub struct Frame {
    now: f64,
    online: bool,
    traces: Vec<Trace>,
}

#[tauri::command]
pub async fn open_plot(app: AppHandle, port: Option<String>) -> Result<(), String> {
    if let Some(port) = port {
        with_running(&app, |run| {
            if !run
                .outputs
                .iter()
                .any(|o| o.key == port && o.text.is_none())
            {
                return Err("Выберите числовой или логический выход".into());
            }
            let mut ports = run.plots.lock().unwrap_or_else(|e| e.into_inner());
            if !ports.contains(&port) {
                ports.push(port);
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
        Ok(())
    })
}

#[tauri::command]
pub fn plot_frame(app: AppHandle, seconds: u32) -> Result<Frame, String> {
    with_running(&app, |run| {
        let ports = run.plots.lock().unwrap_or_else(|e| e.into_inner());
        let selected: Vec<_> = ports
            .iter()
            .filter_map(|p| run.outputs.iter().find(|o| o.key == *p))
            .collect();
        Ok(run.session.read_live(|live| {
            let now = live
                .clock
                .map_or(0.0, |clock| clock.elapsed().as_secs_f64());
            let start = now - f64::from(seconds.clamp(1, 120));
            let traces = selected
                .iter()
                .map(|o| {
                    let h = &live.history[o.index];
                    let first = h.partition_point(|(t, _)| *t < start).saturating_sub(1);
                    Trace {
                        name: o.key.clone(),
                        digital: o.ty == SignalType::Bool,
                        points: h[first..]
                            .iter()
                            .copied()
                            .filter(|(_, y)| y.is_finite())
                            .collect(),
                    }
                })
                .collect();
            Frame {
                now,
                traces,
                online: live.connected && live.schema_matches == Some(true),
            }
        }))
    })
}
