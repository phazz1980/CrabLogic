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
            let output = run
                .outputs
                .iter()
                .find(|o| o.key == port && o.text.is_none())
                .ok_or("Выберите числовой или логический выход")?;
            let mut ports = run.plots.lock().unwrap_or_else(|e| e.into_inner());
            if !ports.contains(&port) {
                ports.push(port);
                if output.ty != SignalType::Bool {
                    run.session.send(crab_debug::Command::Scope {
                        index: output.index,
                        on: true,
                    });
                }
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
        if let Some(output) = run.outputs.iter().find(|o| o.key == port && o.text.is_none()) {
            if output.ty != SignalType::Bool {
                run.session.send(crab_debug::Command::Scope {
                    index: output.index,
                    on: false,
                });
            }
        }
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
        drop(ports);
        let mut frame = run.session.read_live(|live| {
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
                        points: h[first..].to_vec(),
                    }
                })
                .collect();
            Frame {
                now,
                traces,
                online: live.connected && live.schema_matches == Some(true),
            }
        });
        for trace in &mut frame.traces {
            trace.points.retain(|(_, y)| y.is_finite());
            compact(
                &mut trace.points,
                trace.digital,
                frame.now,
                seconds.clamp(1, 120),
            );
        }
        Ok(frame)
    })
}

// Keep both edges of each pixel column and the extrema in chronological order.
fn compact(points: &mut Vec<(f64, f64)>, digital: bool, now: f64, seconds: u32) {
    if digital {
        points.dedup_by(|a, b| a.1 == b.1);
        return;
    }
    if points.len() <= 4000 {
        return;
    }
    let column = |t: f64| ((t - now) * 1000.0 / f64::from(seconds)).floor() as i64;
    let mut out = Vec::with_capacity(4004);
    for group in points.chunk_by(|a, b| column(a.0) == column(b.0)) {
        let mut low = 0;
        let mut high = 0;
        for (i, &(_, y)) in group.iter().enumerate() {
            if y < group[low].1 {
                low = i;
            }
            if y > group[high].1 {
                high = i;
            }
        }
        let indices = [0, low.min(high), low.max(high), group.len() - 1];
        for (i, &index) in indices.iter().enumerate() {
            if i == 0 || index != indices[i - 1] {
                out.push(group[index]);
            }
        }
    }
    *points = out;
}

#[test]
fn compact_keeps_peaks_and_edges() {
    let mut points = vec![(0., 0.); 5000];
    points[50].1 = 9.;
    points[100].1 = -5.;
    compact(&mut points, false, 1., 1);
    assert_eq!(points, [(0., 0.), (0., 9.), (0., -5.), (0., 0.)]);
    let mut edges = vec![(0., 0.), (1., 0.), (2., 1.), (3., 0.)];
    compact(&mut edges, true, 3., 3);
    assert_eq!(edges, [(0., 0.), (2., 1.), (3., 0.)]);
}
