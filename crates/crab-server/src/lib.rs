//! HTTP + WebSocket server for the CrabLogic landing page (`/`) and interactive Tauri-UI
//! browser demo (`/demo/`).

pub mod commands;
pub mod sessions;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, COOKIE, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use crab_app::newproject;
use crab_app::scheme::{route as scheme_route, PROJECT_CHANGED};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::broadcast::error::RecvError;
use tower_http::services::ServeDir;

use crate::sessions::{Session, SessionStore, SESSION_COOKIE};

/// Configuration of the demo server (loaded from `CRAB_*` environment variables).
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind: String,
    pub docs_dir: PathBuf,
    pub ui_dir: PathBuf,
    pub library_dir: PathBuf,
    pub examples_dir: PathBuf,
    pub max_sessions: usize,
    pub session_ttl: Duration,
    pub max_sims: usize,
    pub max_upload_bytes: usize,
}

impl ServerConfig {
    /// Reads configuration from environment variables with repo-relative defaults for local runs.
    pub fn from_env() -> Self {
        let root = find_repo_root().unwrap_or_else(|| PathBuf::from("."));
        let env_path = |key: &str, default: PathBuf| -> PathBuf {
            std::env::var_os(key).map(PathBuf::from).unwrap_or(default)
        };
        let env_usize = |key: &str, default: usize| -> usize {
            std::env::var(key)
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|&n| n > 0)
                .unwrap_or(default)
        };
        Self {
            bind: std::env::var("CRAB_BIND").unwrap_or_else(|_| "127.0.0.1:8090".to_owned()),
            docs_dir: env_path("CRAB_DOCS_DIR", root.join("docs")),
            ui_dir: env_path("CRAB_UI_DIR", root.join("ui").join("dist")),
            library_dir: env_path(
                "CRAB_LIBRARY",
                crab_app::state::find_library().unwrap_or_else(|| root.join("library")),
            ),
            examples_dir: env_path("CRAB_EXAMPLES_DIR", root.join("examples")),
            max_sessions: env_usize("CRAB_MAX_SESSIONS", 64),
            session_ttl: Duration::from_secs(env_usize("CRAB_SESSION_TTL_SECS", 1200) as u64),
            max_sims: env_usize("CRAB_MAX_SIMS", 10),
            max_upload_bytes: env_usize("CRAB_MAX_UPLOAD_BYTES", 2 * 1024 * 1024),
        }
    }
}

fn find_repo_root() -> Option<PathBuf> {
    let starts = [
        std::env::current_dir().ok(),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf)),
    ];
    starts
        .into_iter()
        .flatten()
        .flat_map(|s| s.ancestors().map(Path::to_path_buf).collect::<Vec<_>>())
        .find(|d| d.join("library").is_dir() && d.join("examples").is_dir())
}

/// Shared state passed to Axum handlers.
pub struct ServerState {
    pub store: Arc<SessionStore>,
    pub ui_dir: PathBuf,
    pub max_upload_bytes: usize,
}

/// Builds the full Axum router and returns it together with the shared `SessionStore`
/// (so `main.rs` can spawn the periodic TTL reaper).
pub fn build_router(config: &ServerConfig) -> (Router, Arc<SessionStore>) {
    let store = Arc::new(SessionStore::new(
        config.library_dir.clone(),
        config.examples_dir.clone(),
        config.max_sessions,
        config.session_ttl,
        config.max_sims,
    ));
    let state = Arc::new(ServerState {
        store: Arc::clone(&store),
        ui_dir: config.ui_dir.clone(),
        max_upload_bytes: config.max_upload_bytes,
    });

    let upload_route = post(upload_project).layer(DefaultBodyLimit::max(
        config.max_upload_bytes.saturating_add(4096),
    ));

    let docs_static = ServeDir::new(&config.docs_dir).append_index_html_on_directories(true);

    let router = Router::new()
        .route("/healthz", get(healthz))
        // Demo UI entry & injected index.html
        .route("/demo", get(|| async { Redirect::permanent("/demo/") }))
        .route("/demo/", get(demo_index))
        .route("/demo/index.html", get(demo_index))
        // Demo backend API & WebSocket
        .route("/demo/api/cmd/{name}", post(run_cmd))
        .route("/demo/api/examples", get(list_examples))
        .route("/demo/api/open-example", post(open_example))
        .route("/demo/api/upload-project", upload_route)
        .route("/demo/api/download-project", get(download_project))
        .route("/demo/ws", get(ws_handler))
        // Static assets of ui/dist under /demo/
        .nest_service("/demo/assets", ServeDir::new(config.ui_dir.join("assets")))
        // Built-in crab-web constructors (web designer & display screens) on same origin
        .route("/ping", get(|| async { "ok" }))
        .route("/designer", get(web_asset_designer))
        .route("/view.html", get(web_asset_view))
        .route("/src/{file}", get(web_asset_src))
        .route("/screens", get(web_asset_screens))
        .route("/common.js", get(web_asset_common_js))
        .route("/dispfont.js", get(web_asset_dispfont_js))
        .route("/common.css", get(web_asset_common_css))
        .route("/ui_page.html", get(web_asset_ui_page))
        .route("/api/{name}", post(web_api_cmd))
        .fallback_service(docs_static)
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .with_state(state);

    (router, store)
}

/// Extracts a valid `crab_demo_session` id from request cookies.
fn session_id_from_headers(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let (k, v) = part.trim().split_once('=')?;
        if k.trim() == SESSION_COOKIE {
            let v = v.trim();
            if (16..=64).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Some(v.to_owned());
            }
        }
    }
    None
}

fn is_https(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("https"))
}

fn attach_session_cookie(headers: &HeaderMap, resp: &mut Response, id: &str, created: bool) {
    if !created {
        return;
    }
    let secure = if is_https(headers) { "; Secure" } else { "" };
    let val =
        format!("{SESSION_COOKIE}={id}; Path=/; HttpOnly; SameSite=Lax; Max-Age=86400{secure}");
    if let Ok(hv) = HeaderValue::from_str(&val) {
        resp.headers_mut().append(SET_COOKIE, hv);
    }
}

fn resolve_session(state: &ServerState, headers: &HeaderMap) -> (String, bool, Arc<Session>) {
    let existing = session_id_from_headers(headers);
    state.store.get_or_create(existing.as_deref())
}

async fn healthz(State(state): State<Arc<ServerState>>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "sessions": state.store.session_count(),
        "active_sims": state.store.active_sims(),
    }))
}

async fn demo_index(State(state): State<Arc<ServerState>>, headers: HeaderMap) -> Response {
    let (id, created, _session) = resolve_session(&state, &headers);
    let path = state.ui_dir.join("index.html");
    let html = match std::fs::read_to_string(&path) {
        Ok(text) => inject_server_flag(&text),
        Err(_) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "Фронтенд ui/dist не собран (выполните npm --prefix ui run build)",
            )
                .into_response();
        }
    };
    let mut resp = (
        StatusCode::OK,
        [
            (CONTENT_TYPE, "text/html; charset=utf-8"),
            (CACHE_CONTROL, "no-store"),
        ],
        html,
    )
        .into_response();
    attach_session_cookie(&headers, &mut resp, &id, created);
    resp
}

/// Injects `window.__CRAB_SERVER_MODE__ = true` into the built `ui/dist/index.html`
/// so the same build works unmodified in Tauri and on the demo server.
pub fn inject_server_flag(html: &str) -> String {
    const SCRIPT: &str = "<script>window.__CRAB_SERVER_MODE__=true;</script>";
    if let Some(pos) = html.find("</head>") {
        let mut out = String::with_capacity(html.len() + SCRIPT.len());
        out.push_str(&html[..pos]);
        out.push_str(SCRIPT);
        out.push_str(&html[pos..]);
        out
    } else {
        format!("{SCRIPT}{html}")
    }
}

async fn run_cmd(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    AxumPath(name): AxumPath<String>,
    body: Bytes,
) -> Response {
    let (id, created, session) = resolve_session(&state, &headers);
    let args: Value = if body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(e) => {
                let mut resp = (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("неверный JSON: {e}") })),
                )
                    .into_response();
                attach_session_cookie(&headers, &mut resp, &id, created);
                return resp;
            }
        }
    };
    let mut resp = match commands::execute(Arc::clone(&state.store), session, &name, args).await {
        Ok(val) => (StatusCode::OK, Json(val)).into_response(),
        Err(msg) => (StatusCode::BAD_REQUEST, Json(json!({ "error": msg }))).into_response(),
    };
    attach_session_cookie(&headers, &mut resp, &id, created);
    resp
}

async fn list_examples(State(state): State<Arc<ServerState>>) -> Json<Value> {
    let list = newproject::examples_in(state.store.examples_dir());
    Json(serde_json::to_value(list).unwrap_or_else(|_| json!([])))
}

#[derive(Deserialize)]
struct OpenExampleArgs {
    id: String,
}

async fn open_example(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Json(args): Json<OpenExampleArgs>,
) -> Response {
    let (id, created, session) = resolve_session(&state, &headers);
    session.stop_sim();
    let result = (|| -> Result<Value, String> {
        let project = newproject::load_example(state.store.examples_dir(), &args.id)?;
        let mut app = session.lock_state()?;
        app.open_project_obj(project)?;
        serde_json::to_value(app.status()).map_err(|e| e.to_string())
    })();
    let mut resp = match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    attach_session_cookie(&headers, &mut resp, &id, created);
    resp
}

async fn upload_project(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    Query(params): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let (id, created, session) = resolve_session(&state, &headers);
    if body.is_empty() {
        let mut resp = (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Файл проекта пустой" })),
        )
            .into_response();
        attach_session_cookie(&headers, &mut resp, &id, created);
        return resp;
    }
    if body.len() > state.max_upload_bytes {
        let limit_mb = state.max_upload_bytes / (1024 * 1024);
        let mut resp = (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "error": format!("Файл превышает лимит демо ({limit_mb} МБ)") })),
        )
            .into_response();
        attach_session_cookie(&headers, &mut resp, &id, created);
        return resp;
    }
    let name = params
        .get("name")
        .map(String::as_str)
        .unwrap_or("project.crab");
    session.stop_sim();
    let result = (|| -> Result<Value, String> {
        let mut app = session.lock_state()?;
        app.open_archive_bytes(name, &body)?;
        serde_json::to_value(app.status()).map_err(|e| e.to_string())
    })();
    let mut resp = match result {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    attach_session_cookie(&headers, &mut resp, &id, created);
    resp
}

async fn download_project(State(state): State<Arc<ServerState>>, headers: HeaderMap) -> Response {
    let (id, created, session) = resolve_session(&state, &headers);
    let exported = (|| -> Result<(String, Vec<u8>), String> {
        let app = session.lock_state()?;
        app.export_archive_bytes()
    })();
    let mut resp = match exported {
        Ok((filename, bytes)) => {
            let ascii_name: String = filename
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let encoded = percent_encode_filename(&filename);
            let disp = format!("attachment; filename=\"{ascii_name}\"; filename*=UTF-8''{encoded}");
            let mut r = (StatusCode::OK, bytes).into_response();
            r.headers_mut().insert(
                CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            r.headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
            if let Ok(hv) = HeaderValue::from_str(&disp) {
                r.headers_mut().insert(CONTENT_DISPOSITION, hv);
            }
            r
        }
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    };
    attach_session_cookie(&headers, &mut resp, &id, created);
    resp
}

fn percent_encode_filename(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
) -> Response {
    let (id, created, session) = resolve_session(&state, &headers);
    let mut resp = ws.on_upgrade(move |socket| handle_ws(socket, session));
    attach_session_cookie(&headers, &mut resp, &id, created);
    resp
}

async fn handle_ws(mut socket: WebSocket, session: Arc<Session>) {
    let mut rx = session.events.subscribe();
    loop {
        tokio::select! {
            msg = rx.recv() => {
                match msg {
                    Ok(text) => {
                        if socket.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(Message::Ping(data))) => {
                        session.touch();
                        if socket.send(Message::Pong(data)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(_)) => session.touch(),
                    Some(Err(_)) => break,
                }
            }
        }
    }
}

// ---- built-in crab-web constructor routes (/designer, /screens, /api/*) ----

fn serve_web_asset(path: &str) -> Response {
    match crab_web::asset(path) {
        Some((ct, body)) => {
            let mut r = (StatusCode::OK, body).into_response();
            if let Ok(hv) = HeaderValue::from_str(ct) {
                r.headers_mut().insert(CONTENT_TYPE, hv);
            }
            r.headers_mut()
                .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
            r
        }
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

async fn web_asset_designer() -> Response {
    serve_web_asset("/designer")
}
async fn web_asset_view() -> Response {
    serve_web_asset("/view.html")
}
async fn web_asset_src(AxumPath(file): AxumPath<String>) -> Response {
    serve_web_asset(&format!("/src/{file}"))
}
async fn web_asset_screens() -> Response {
    serve_web_asset("/screens")
}
async fn web_asset_common_js() -> Response {
    serve_web_asset("/common.js")
}
async fn web_asset_dispfont_js() -> Response {
    serve_web_asset("/dispfont.js")
}
async fn web_asset_common_css() -> Response {
    serve_web_asset("/common.css")
}
async fn web_asset_ui_page() -> Response {
    serve_web_asset("/ui_page.html")
}

async fn web_api_cmd(
    State(state): State<Arc<ServerState>>,
    headers: HeaderMap,
    AxumPath(name): AxumPath<String>,
    body: Bytes,
) -> Response {
    let (id, created, session) = resolve_session(&state, &headers);
    let ct = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let reply = scheme_route(&session.state, "POST", &format!("/api/{name}"), ct, &body);
    if reply.changed {
        session.emit(PROJECT_CHANGED, Value::Null);
    }
    let status = StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut resp = (status, reply.body).into_response();
    if let Ok(hv) = HeaderValue::from_str(&reply.content_type) {
        resp.headers_mut().insert(CONTENT_TYPE, hv);
    }
    resp.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    attach_session_cookie(&headers, &mut resp, &id, created);
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use http::Request;
    use tower::ServiceExt;

    fn test_config() -> ServerConfig {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        ServerConfig {
            bind: "127.0.0.1:0".to_owned(),
            docs_dir: root.join("docs"),
            ui_dir: root.join("ui").join("dist"),
            library_dir: root.join("library"),
            examples_dir: root.join("examples"),
            max_sessions: 4,
            session_ttl: Duration::from_secs(60),
            max_sims: 2,
            max_upload_bytes: 2 * 1024 * 1024,
        }
    }

    async fn body_bytes(resp: Response) -> Vec<u8> {
        axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap()
            .to_vec()
    }

    async fn body_json(resp: Response) -> Value {
        serde_json::from_slice(&body_bytes(resp).await).unwrap()
    }

    fn extract_cookie(resp: &Response) -> String {
        resp.headers()
            .get(SET_COOKIE)
            .expect("Set-Cookie header")
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn landing_page_and_healthz_are_served() {
        let (app, _) = build_router(&test_config());
        let r = app
            .clone()
            .oneshot(Request::get("/healthz").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(body_json(r).await["ok"], true);

        let landing = app
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(landing.status(), StatusCode::OK);
        let html = String::from_utf8(body_bytes(landing).await).unwrap();
        assert!(html.contains("CrabLogic"));
        assert!(html.contains("2.7.3"));
    }

    #[tokio::test]
    async fn guest_sessions_are_isolated_and_support_edit_check_build_and_crab_roundtrip() {
        let (app, _) = build_router(&test_config());

        // Visitor A gets default pump project.
        let r_a = app
            .clone()
            .oneshot(
                Request::post("/demo/api/cmd/status")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_a.status(), StatusCode::OK);
        let cookie_a = extract_cookie(&r_a);
        let status_a = body_json(r_a).await;
        assert_eq!(status_a["name"], "pump");
        let initial_blocks = status_a["blocks_count"].as_u64().unwrap();
        assert!(initial_blocks > 0);

        // Visitor A adds a block.
        let add_a = app
            .clone()
            .oneshot(
                Request::post("/demo/api/cmd/run_command")
                    .header(CONTENT_TYPE, "application/json")
                    .header(COOKIE, &cookie_a)
                    .body(Body::from(
                        r#"{"name":"add_block","args":{"type":"add","id":"demo_iso_add"}}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(add_a.status(), StatusCode::OK);

        // Visitor B gets a clean pump project without Visitor A's block.
        let r_b = app
            .clone()
            .oneshot(
                Request::post("/demo/api/cmd/status")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(r_b.status(), StatusCode::OK);
        let cookie_b = extract_cookie(&r_b);
        assert_ne!(cookie_a, cookie_b);
        assert_eq!(body_json(r_b).await["blocks_count"], initial_blocks);

        // Visitor A downloads .crab and Visitor B uploads it -> Visitor B now has initial_blocks + 1.
        let dl = app
            .clone()
            .oneshot(
                Request::get("/demo/api/download-project")
                    .header(COOKIE, &cookie_a)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(dl.status(), StatusCode::OK);
        let crab_bytes = body_bytes(dl).await;
        assert!(crab_bytes.starts_with(b"PK"));

        let up = app
            .clone()
            .oneshot(
                Request::post("/demo/api/upload-project?name=custom.crab")
                    .header(COOKIE, &cookie_b)
                    .body(Body::from(crab_bytes))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(up.status(), StatusCode::OK);
        let up_status = body_json(up).await;
        assert_eq!(up_status["blocks_count"], initial_blocks + 1);

        // Check and build modules work on the server.
        let chk = app
            .clone()
            .oneshot(
                Request::post("/demo/api/cmd/check_project")
                    .header(CONTENT_TYPE, "application/json")
                    .header(COOKIE, &cookie_b)
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(chk.status(), StatusCode::OK);

        // Switch example in session A.
        let sw = app
            .clone()
            .oneshot(
                Request::post("/demo/api/open-example")
                    .header(CONTENT_TYPE, "application/json")
                    .header(COOKIE, &cookie_a)
                    .body(Body::from(r#"{"id":"blink"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(sw.status(), StatusCode::OK);
        assert_eq!(body_json(sw).await["name"], "blink");

        // Build modules succeeds on blink example.
        let bld = app
            .clone()
            .oneshot(
                Request::post("/demo/api/cmd/build_modules")
                    .header(CONTENT_TYPE, "application/json")
                    .header(COOKIE, &cookie_a)
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(bld.status(), StatusCode::OK);
        assert!(body_json(bld).await["modules"].is_array());
    }

    #[tokio::test]
    async fn simulation_lifecycle_and_sandboxed_commands() {
        let (app, store) = build_router(&test_config());

        let start = app
            .clone()
            .oneshot(
                Request::post("/demo/api/cmd/sim_start")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(start.status(), StatusCode::OK);
        let cookie = extract_cookie(&start);
        assert_eq!(store.active_sims(), 1);
        let frame = body_json(start).await;
        assert!(frame["ports"].is_object());

        let stop = app
            .clone()
            .oneshot(
                Request::post("/demo/api/cmd/sim_stop")
                    .header(CONTENT_TYPE, "application/json")
                    .header(COOKIE, &cookie)
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(stop.status(), StatusCode::OK);
        assert_eq!(store.active_sims(), 0);

        // Hardware/disk commands are refused safely.
        for forbidden in ["upload", "flash_master", "save_project", "board_save"] {
            let r = app
                .clone()
                .oneshot(
                    Request::post(format!("/demo/api/cmd/{forbidden}"))
                        .header(CONTENT_TYPE, "application/json")
                        .header(COOKIE, &cookie)
                        .body(Body::from("{}"))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{forbidden}");
            assert!(body_json(r).await["error"].is_string());
        }
    }

    #[tokio::test]
    async fn web_designer_routes_use_session_state() {
        let (app, _) = build_router(&test_config());

        let designer = app
            .clone()
            .oneshot(Request::get("/designer").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(designer.status(), StatusCode::OK);

        let schema = app
            .oneshot(
                Request::post("/api/get_schema")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(schema.status(), StatusCode::OK);
        let j = body_json(schema).await;
        assert_eq!(j["ok"], true);
        assert!(j["result"]["logic"].is_object());
    }
}
