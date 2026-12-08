//! Thin Tauri URI scheme adapter over `crab_app::scheme::route`.

use std::sync::Mutex;

use crab_app::scheme::{route, Reply, PROJECT_CHANGED};
use crab_app::state::AppState;
use tauri::http::{Request, Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, Runtime, UriSchemeContext};

pub use crab_app::scheme::SCHEME;

fn into_response(reply: Reply) -> Response<Vec<u8>> {
    let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    Response::builder()
        .status(status)
        .header("Content-Type", reply.content_type)
        .header("Cache-Control", "no-store")
        // The app page and the scheme differ in origin; the frame of a page is same-origin.
        .header("Access-Control-Allow-Origin", "*")
        .header("Access-Control-Allow-Methods", "GET, POST, OPTIONS")
        .header("Access-Control-Allow-Headers", "Content-Type")
        .body(reply.body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

/// Protocol handler registered with the window builder.
pub fn handle<R: Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let app: AppHandle<R> = ctx.app_handle().clone();
    let state = app.state::<Mutex<AppState>>();
    let reply = route(
        &state,
        request.method().as_str(),
        request.uri().path(),
        request
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or(""),
        request.body(),
    );
    if reply.changed {
        let _ = app.emit(PROJECT_CHANGED, ());
    }
    into_response(reply)
}
