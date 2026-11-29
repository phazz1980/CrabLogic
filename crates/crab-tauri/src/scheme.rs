//! The `crab://` scheme of the window: the pages of the web constructors (GET, from `crab-web`)
//! and `POST /api/<command>`, which runs the same command set as the canvas.

use std::sync::Mutex;

use serde_json::{json, Value};
use tauri::http::{Request, Response, StatusCode};
use tauri::{AppHandle, Emitter, Manager, Runtime, UriSchemeContext};

use crate::state::AppState;

/// Scheme name registered in the window; on Windows the page is `http://crab.localhost/…`.
pub const SCHEME: &str = "crab";
/// Event sent after a command from a page changed the project (the front end reloads its view).
pub const PROJECT_CHANGED: &str = "project-changed";
const API_PREFIX: &str = "/api/";
const BUSY_LOCK: &str = "Внутренняя ошибка: перезапустите программу";

/// Answer of the router, before it becomes an HTTP response.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: StatusCode,
    pub content_type: String,
    pub body: Vec<u8>,
    /// The command changed the project.
    pub changed: bool,
}

impl Reply {
    fn text(status: StatusCode, body: &str) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8".to_owned(),
            body: body.as_bytes().to_vec(),
            changed: false,
        }
    }

    fn json(status: StatusCode, value: &Value) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8".to_owned(),
            body: value.to_string().into_bytes(),
            changed: false,
        }
    }

    fn into_response(self) -> Response<Vec<u8>> {
        Response::builder()
            .status(self.status)
            .header("Content-Type", self.content_type)
            .header("Cache-Control", "no-store")
            // The app page and the scheme differ in origin; the frame of a page is same-origin.
            .header("Access-Control-Allow-Origin", "*")
            .header("Access-Control-Allow-Methods", "GET, POST, OPTIONS")
            .header("Access-Control-Allow-Headers", "Content-Type")
            .body(self.body)
            .unwrap_or_else(|_| Response::new(Vec::new()))
    }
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
    reply.into_response()
}

/// Answers one request. Takes the state lock only for a command.
pub fn route(
    state: &Mutex<AppState>,
    method: &str,
    path: &str,
    content_type: &str,
    body: &[u8],
) -> Reply {
    // The query string (`?display=lcd`) belongs to the page, not to the router.
    let path = path.split(['?', '#']).next().unwrap_or("");
    match method {
        "OPTIONS" => Reply {
            status: StatusCode::NO_CONTENT,
            content_type: "text/plain; charset=utf-8".to_owned(),
            body: Vec::new(),
            changed: false,
        },
        "GET" => match crab_web::asset(path) {
            Some((content_type, body)) => Reply {
                status: StatusCode::OK,
                content_type: content_type.to_owned(),
                body,
                changed: false,
            },
            None => Reply::text(StatusCode::NOT_FOUND, "not found"),
        },
        "POST" if path.starts_with(API_PREFIX) => {
            // A plain cross-site form cannot send JSON, so this blocks forged posts.
            if !content_type.starts_with("application/json") {
                return Reply::text(StatusCode::UNSUPPORTED_MEDIA_TYPE, "json only");
            }
            let args: Value = if body.is_empty() {
                json!({})
            } else {
                match serde_json::from_slice(body) {
                    Ok(v) => v,
                    Err(e) => {
                        let answer = json!({"ok": false, "error": format!("плохой JSON: {e}")});
                        return Reply::json(StatusCode::BAD_REQUEST, &answer);
                    }
                }
            };
            let command = &path[API_PREFIX.len()..];
            let Ok(mut app) = state.lock() else {
                let answer = json!({"ok": false, "error": BUSY_LOCK});
                return Reply::json(StatusCode::OK, &answer);
            };
            let before = app.revision();
            let result = app.run(command, &args);
            let changed = app.revision() != before;
            drop(app);
            let answer = match result {
                Ok(v) => json!({"ok": true, "result": v}),
                Err(e) => json!({"ok": false, "error": e}),
            };
            Reply {
                changed,
                ..Reply::json(StatusCode::OK, &answer)
            }
        }
        _ => Reply::text(StatusCode::NOT_FOUND, "not found"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pump_state() -> Mutex<AppState> {
        let mut state = AppState::new();
        let pump = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump");
        state.open(&pump).expect("examples/pump opens");
        Mutex::new(state)
    }

    fn json_of(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).expect("JSON answer")
    }

    #[test]
    fn get_serves_the_designer_page() {
        let state = pump_state();
        let reply = route(&state, "GET", "/", "", b"");
        assert_eq!(reply.status, StatusCode::OK);
        assert!(reply.content_type.starts_with("text/html"));
        assert!(!reply.body.is_empty());
        let screens = route(&state, "GET", "/screens?display=lcd", "", b"");
        assert_eq!(screens.status, StatusCode::OK);
        assert!(!reply.changed && !screens.changed);
    }

    #[test]
    fn post_runs_a_read_command_on_the_open_project() {
        let state = pump_state();
        let reply = route(&state, "POST", "/api/get_schema", "application/json", b"");
        assert_eq!(reply.status, StatusCode::OK);
        let answer = json_of(&reply);
        assert_eq!(answer["ok"], true);
        assert!(answer["result"]["logic"].is_object());
        assert!(!reply.changed, "a read does not change the project");
    }

    #[test]
    fn post_edit_reports_a_change() {
        let state = pump_state();
        let reply = route(
            &state,
            "POST",
            "/api/add_block",
            "application/json",
            br#"{"type":"add","id":"scheme_test_add"}"#,
        );
        assert_eq!(json_of(&reply)["ok"], true);
        assert!(reply.changed);
    }

    #[test]
    fn unknown_paths_and_methods_are_404() {
        let state = pump_state();
        assert_eq!(
            route(&state, "GET", "/nope", "", b"").status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            route(&state, "POST", "/other", "application/json", b"").status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            route(&state, "DELETE", "/", "", b"").status,
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn post_without_json_is_refused() {
        let state = pump_state();
        let reply = route(&state, "POST", "/api/get_schema", "text/plain", b"");
        assert_eq!(reply.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }

    #[test]
    fn post_without_project_says_so() {
        let state = Mutex::new(AppState::new());
        let reply = route(&state, "POST", "/api/get_schema", "application/json", b"");
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(json_of(&reply)["ok"], false);
        assert_eq!(json_of(&reply)["error"], "Проект не открыт");
    }
}
