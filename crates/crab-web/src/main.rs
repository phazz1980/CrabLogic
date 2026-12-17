//! `crablogic-web` — the web constructors of the ESP32: the web page designer and the display screens designer.
//!
//! Routes: `GET /` and `/designer` (web page designer), `GET /screens[?display=<id>]` (display screens and menu),
//! `GET /common.js` and `/common.css` (shared by both pages), `GET /dispfont.js` (board font), `GET /ui_page.html` (the device page for the preview),
//! `POST /api/<command>` (the command set of the AI chat and the MCP server), `GET /ws` (WebSocket: the same commands
//! as `{"id", "cmd", "args"}` messages; the pages use it and fall back to `POST` when it is not available).
//! A tiny local HTTP server (std only): it serves the page and forwards `POST /api/<command>` to the same command set
//! that the AI chat and the MCP server use, so every edit is validated and saved
//! to the project file exactly as there.
//!
//! Usage: `crablogic-web <project> [--library <dir>] [--port <n>]`; open
//! `http://127.0.0.1:<port>/` (default 8080). Listens on the loopback only.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crab_ai::folder::FolderContext;
use crab_web::asset;
mod ws;
use serde_json::{json, Value};

const DEFAULT_PORT: u16 = 8080;
/// Largest request body accepted (commands are small JSON objects).
const MAX_BODY: usize = 1 << 20;
/// How long a connection may stay silent before its request is given up.
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// The page pings the server every few seconds; with no request for this long the
/// server exits, so it never outlives the browser tab (or the editor that started it).
const IDLE_LIMIT: Duration = Duration::from_secs(300);

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("crablogic-web: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let mut project: Option<PathBuf> = None;
    let mut library: Option<PathBuf> = std::env::var_os("CRAB_LIBRARY").map(PathBuf::from);
    let mut port = DEFAULT_PORT;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--library" => library = Some(args.next().ok_or("после --library нужна папка")?.into()),
            "--port" => {
                port = args
                    .next()
                    .and_then(|p| p.parse().ok())
                    .ok_or("после --port нужен номер порта")?
            }
            _ => project = Some(a.into()),
        }
    }
    let project =
        project.ok_or("использование: crablogic-web <проект.crab> [--library папка] [--port N]")?;
    let library = library
        .or_else(|| find_library(&project))
        .ok_or("не найдена папка библиотеки блоков library/; укажите --library")?;
    let mut ctx = FolderContext::open(&project, &library)?;

    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("не удалось занять порт {port}: {e}"))?;
    println!(
        "Конструктор веб-интерфейса: http://127.0.0.1:{port}/  (проект {})",
        project.display()
    );
    let started = Instant::now();
    let last_seen = std::sync::Arc::new(AtomicU64::new(0));
    let watch = last_seen.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(10));
        let idle = started
            .elapsed()
            .saturating_sub(Duration::from_secs(watch.load(Ordering::Relaxed)));
        if idle > IDLE_LIMIT {
            println!("crablogic-web: нет запросов {} с, выход.", idle.as_secs());
            std::process::exit(0);
        }
    });
    // A browser opens idle sockets ahead of a request (typing an address, preconnect): each
    // connection is read on its own thread, so a silent one never holds the others back.
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (tx, last_seen) = (tx.clone(), last_seen.clone());
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
                match read_request(&stream) {
                    Ok(req) => {
                        last_seen.store(started.elapsed().as_secs(), Ordering::Relaxed);
                        if req.path == "/ws" && !req.ws_key.is_empty() {
                            // the whole WebSocket session lives on this connection's thread
                            let seen =
                                || last_seen.store(started.elapsed().as_secs(), Ordering::Relaxed);
                            if let Err(e) = ws_session(stream, &req, port, &tx, &seen) {
                                eprintln!("crablogic-web: websocket: {e}");
                            }
                            return;
                        }
                        let _ = tx.send(Job::Http(stream, req));
                    }
                    // A socket that never said anything: not worth a message.
                    Err(e) => eprintln!("crablogic-web: {e}"),
                }
            });
        }
    });
    // One user: requests are served one at a time, edits never race.
    for job in rx {
        match job {
            Job::Http(stream, req) => {
                if let Err(e) = serve(stream, req, &mut ctx, port) {
                    eprintln!("crablogic-web: {e}");
                }
            }
            Job::Call { cmd, args, reply } => {
                let _ = reply.send(call_command(&mut ctx, &cmd, &args));
            }
        }
    }
    Ok(())
}

/// Work for the single thread that owns the project.
enum Job {
    Http(TcpStream, Request),
    /// A command that came over a WebSocket; the answer goes back through `reply`.
    Call {
        cmd: String,
        args: Value,
        reply: std::sync::mpsc::Sender<Value>,
    },
}

/// Runs a command of the shared set: `{"ok": true, "result": ..}` or `{"ok": false, "error": ..}`.
fn call_command(ctx: &mut FolderContext, cmd: &str, args: &Value) -> Value {
    match ctx.refresh().and_then(|()| crab_ai::call(ctx, cmd, args)) {
        Ok(v) => json!({"ok": true, "result": v}),
        Err(e) => json!({"ok": false, "error": e}),
    }
}

/// Is this `Origin` one of the loopback pages of this server (a foreign page must not open the socket)?
fn local_origin(origin: &str, port: u16) -> bool {
    [
        format!("http://127.0.0.1:{port}"),
        format!("http://localhost:{port}"),
    ]
    .iter()
    .any(|o| o == origin)
}

/// A WebSocket session: each text message is `{"id", "cmd", "args"}`, the answer is
/// `{"id", "ok", "result" | "error"}`.
fn ws_session(
    mut stream: TcpStream,
    req: &Request,
    port: u16,
    jobs: &std::sync::mpsc::Sender<Job>,
    seen: &dyn Fn(),
) -> Result<(), String> {
    let host_ok = [format!("127.0.0.1:{port}"), format!("localhost:{port}")].contains(&req.host);
    if !host_ok || !local_origin(&req.origin, port) {
        respond(&mut stream, "403 Forbidden", "text/plain", b"forbidden");
        return Ok(());
    }
    stream
        .write_all(ws::handshake_response(&req.ws_key).as_bytes())
        .map_err(|e| e.to_string())?;
    // a session may stay silent: the page pings, and a closed tab ends the read with an error
    let _ = stream.set_read_timeout(None);
    let mut reader = stream.try_clone().map_err(|e| e.to_string())?;
    loop {
        let msg = match ws::read_message(&mut reader, MAX_BODY) {
            Ok(m) => m,
            Err(_) => return Ok(()),
        };
        seen();
        let text = match msg {
            ws::Message::Text(t) => t,
            ws::Message::Ping(p) => {
                ws::write_frame(&mut stream, ws::OP_PONG, &p).map_err(|e| e.to_string())?;
                continue;
            }
            ws::Message::Close => {
                let _ = ws::write_frame(&mut stream, ws::OP_CLOSE, &[]);
                return Ok(());
            }
        };
        let mut answer = match serde_json::from_str::<Value>(&text) {
            Ok(m) => match m.get("cmd").and_then(Value::as_str) {
                Some(cmd) => {
                    let (reply, answer) = std::sync::mpsc::channel();
                    let job = Job::Call {
                        cmd: cmd.to_owned(),
                        args: m.get("args").cloned().unwrap_or_else(|| json!({})),
                        reply,
                    };
                    jobs.send(job).map_err(|e| e.to_string())?;
                    let mut a = answer.recv().map_err(|e| e.to_string())?;
                    a["id"] = m.get("id").cloned().unwrap_or(Value::Null);
                    a
                }
                None => json!({"id": m.get("id"), "ok": false, "error": "нет поля cmd"}),
            },
            Err(e) => json!({"ok": false, "error": format!("плохой JSON: {e}")}),
        };
        if answer.get("id").is_none() {
            answer["id"] = Value::Null;
        }
        ws::write_frame(&mut stream, ws::OP_TEXT, answer.to_string().as_bytes())
            .map_err(|e| e.to_string())?;
    }
}

struct Request {
    method: String,
    path: String,
    host: String,
    content_type: String,
    /// `Sec-WebSocket-Key` of an upgrade request (empty otherwise).
    ws_key: String,
    origin: String,
    body: Vec<u8>,
}

fn read_request(stream: &TcpStream) -> Result<Request, String> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    let mut parts = line.split_whitespace();
    let method = parts.next().ok_or("пустой запрос")?.to_owned();
    let path = parts.next().ok_or("нет пути")?.to_owned();
    let (mut host, mut content_type, mut length) = (String::new(), String::new(), 0usize);
    let (mut ws_key, mut origin) = (String::new(), String::new());
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).map_err(|e| e.to_string())?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let v = v.trim();
            match k.to_ascii_lowercase().as_str() {
                "host" => host = v.to_owned(),
                "sec-websocket-key" => ws_key = v.to_owned(),
                "origin" => origin = v.to_owned(),
                "content-type" => content_type = v.to_ascii_lowercase(),
                "content-length" => length = v.parse().map_err(|_| "плохой Content-Length")?,
                _ => {}
            }
        }
    }
    if length > MAX_BODY {
        return Err("слишком большой запрос".into());
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok(Request {
        method,
        path,
        host,
        content_type,
        ws_key,
        origin,
        body,
    })
}

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

#[cfg(test)]
fn handle(stream: TcpStream, ctx: &mut FolderContext, port: u16) -> Result<(), String> {
    let req = read_request(&stream)?;
    serve(stream, req, ctx, port)
}

fn serve(
    mut stream: TcpStream,
    req: Request,
    ctx: &mut FolderContext,
    port: u16,
) -> Result<(), String> {
    // Only the loopback names: a foreign page cannot reach the editor via DNS rebinding.
    let local = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !local.contains(&req.host) {
        respond(&mut stream, "403 Forbidden", "text/plain", b"forbidden");
        return Ok(());
    }
    // the query string (`?display=lcd`) is read by the page itself, not by the router
    let path = req.path.split(['?', '#']).next().unwrap_or("");
    if req.method == "GET" {
        match asset(path) {
            Some((content_type, body)) => respond(&mut stream, "200 OK", content_type, &body),
            None => respond(&mut stream, "404 Not Found", "text/plain", b"not found"),
        }
        return Ok(());
    }
    match (req.method.as_str(), path) {
        ("POST", path) if path.starts_with("/api/") => {
            // A plain cross-site form cannot send JSON, so this blocks forged posts.
            if !req.content_type.starts_with("application/json") {
                respond(
                    &mut stream,
                    "415 Unsupported Media Type",
                    "text/plain",
                    b"json only",
                );
                return Ok(());
            }
            let args: Value = if req.body.is_empty() {
                json!({})
            } else {
                serde_json::from_slice(&req.body).map_err(|e| format!("плохой JSON: {e}"))?
            };
            let answer = call_command(ctx, &path["/api/".len()..], &args);
            respond(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                answer.to_string().as_bytes(),
            );
        }
        _ => respond(&mut stream, "404 Not Found", "text/plain", b"not found"),
    }
    Ok(())
}

/// `library/` in the project folder or its parents, then next to the executable.
fn find_library(project: &Path) -> Option<PathBuf> {
    let starts = [
        std::path::absolute(project).ok(),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf)),
    ];
    starts
        .into_iter()
        .flatten()
        .flat_map(|s| s.ancestors().map(|a| a.join("library")).collect::<Vec<_>>())
        .find(|d| d.is_dir())
}

#[cfg(test)]
mod tests {

    #[test]
    fn preview_page_is_the_one_from_the_block_code() {
        let page = crab_blocks::device_page();
        assert!(page.starts_with("<!DOCTYPE html>"));
        assert!(page.contains("/ui/layout") && page.contains("/ui/state"));
        assert!(page.contains("CL.Panel"));
    }
}

#[cfg(test)]
mod designer_tests {
    use super::*;
    use crab_web::{COMMON_JS, DESIGNER, DISPFONT_JS, SCREENS};

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let target = to.join(e.file_name());
            if e.path().is_dir() {
                copy_dir(&e.path(), &target);
            } else {
                std::fs::copy(e.path(), target).unwrap();
            }
        }
    }

    /// The commands the designer page sends for displays and menus: widgets and items
    /// land in `web.toml`, the menu variable is created with `retain`, all survive a reopen.
    #[test]
    fn display_commands_of_the_designer_are_saved() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let dir = std::env::temp_dir().join(format!("crab-web-disp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(&root.join("examples/blink"), &dir);
        let mut ctx = FolderContext::open(&dir, &root.join("library")).unwrap();
        let mut call = |name: &str, args: Value| {
            crab_ai::call(&mut ctx, name, &args).unwrap_or_else(|e| panic!("{name}: {e}"))
        };
        call("add_block", json!({"type": "oled", "id": "scr"}));
        call(
            "add_block",
            json!({"type": "disp_value", "id": "value", "params":
                {"display": "scr", "screen": 2, "x": 4, "y": 8, "w": 48, "h": 8}}),
        );
        call(
            "add_block",
            json!({"type": "menu", "id": "menu", "params": {"display": "scr"}}),
        );
        call(
            "add_block",
            json!({"type": "menu_item", "id": "sub", "params":
                {"menu": "menu", "parent": "", "order": 0, "kind": "submenu", "caption": "Настройки"}}),
        );
        call(
            "add_block",
            json!({"type": "menu_item", "id": "sp", "params":
                {"menu": "menu", "parent": "sub", "order": 0, "kind": "number", "caption": "Уставка"}}),
        );
        call(
            "set_variable",
            json!({"name": "sp_val", "type": "float", "retain": true}),
        );
        call(
            "set_params",
            json!({"id": "sp", "params": {"var": "sp_val"}}),
        );
        call(
            "set_params",
            json!({"id": "sp", "params": {"order": 3, "parent": ""}}),
        );

        let schema = call("get_schema", json!({}));
        let blocks = schema["logic"]["block"].as_array().unwrap();
        let find = |id: &str| blocks.iter().find(|b| b["id"] == id).unwrap().clone();
        assert_eq!(find("value")["x"], 4);
        assert_eq!(find("value")["screen"], 2);
        assert_eq!(find("sp")["var"], "sp_val");
        assert_eq!(find("sp")["order"], 3);
        let var = schema["logic"]["var"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["name"] == "sp_val")
            .unwrap();
        assert_eq!(var["retain"], true);

        // A folder project is saved as `<folder>/<name>.crab`; the screen blocks live in its `web.toml`.
        let archive = dir.join(format!(
            "{}.crab",
            dir.file_name().unwrap().to_string_lossy()
        ));
        let again = FolderContext::open(&archive, &root.join("library")).unwrap();
        let p = crab_ai::Context::project(&again);
        assert!(p.logic.block("sp").is_some() && p.logic.block("value").is_some());
        assert!(p.logic.var("sp_val").is_some_and(|v| v.retain));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn screens_page_exposes_the_font_hook_and_menu_tab() {
        assert!(SCREENS.contains("window.crabFont") && SCREENS.contains("/dispfont.js"));
        assert!(DISPFONT_JS.contains("window.crabFont = "));
        // the menu preview mirrors the driver layout and honours the menu params
        assert!(SCREENS.contains("function menuPreview(") && SCREENS.contains("\"hints\""));
        // ids of new blocks are chosen from a fresh schema (a stale poll once produced duplicates)
        assert!(SCREENS.contains("await freshSchema();") && COMMON_JS.contains("seen !== epoch"));
        assert!(SCREENS.contains("renderMenu") && SCREENS.contains("disp_bar"));
        // the drag keeps the pointer origin apart from the widget x/y
        assert!(!SCREENS.contains("x: ev.clientX, ...wrect"));
    }

    /// The icon names of the preview follow the choices of `disp_icon` (the order of the board
    /// font, as `ICONS` of the generator).
    #[test]
    fn icon_preview_names_follow_the_block_choices() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let toml = std::fs::read_to_string(root.join("library/disp_icon/block.toml")).unwrap();
        let names: Vec<String> = toml
            .lines()
            .filter_map(|l| l.trim().strip_prefix("value = \""))
            .map(|v| format!("\"{}\"", v.trim_end_matches('"')))
            .collect();
        assert_eq!(names.len(), 8);
        let list = format!("const ICON_NAMES = [{}];", names.join(", "));
        assert!(SCREENS.contains(&list), "{list}");
    }

    #[test]
    fn pages_are_split_and_share_common_files() {
        // the web designer knows nothing about displays; the screens page nothing about web widgets
        assert!(
            !DESIGNER.contains("disp_")
                && !DESIGNER.contains("addDisp")
                && !DESIGNER.contains("menu_item")
        );
        assert!(!SCREENS.contains("web_ui") && !SCREENS.contains("addWidget"));
        assert!(SCREENS.contains("/common.js") && SCREENS.contains("/common.css"));
        assert!(
            DESIGNER.contains("src/core.js")
                && DESIGNER.contains("src/editor.js")
                && DESIGNER.contains("src/crab-bridge.js")
        );
        // shared display logic lives only in common.js
        for f in [
            "async function api(",
            "function paramField(",
            "function startPolling(",
        ] {
            assert!(COMMON_JS.contains(f) && !DESIGNER.contains(f) && !SCREENS.contains(f));
        }
    }

    /// Sends one GET to a running `handle` loop and returns (status line, content type, body).
    fn get(path: &str) -> (String, String, String) {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("crab-web-get-{}", std::process::id()));
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let _ = std::fs::remove_dir_all(&dir);
        copy_dir(&root.join("examples/blink"), &dir);
        let mut ctx = FolderContext::open(&dir, &root.join("library")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut client = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            client,
            "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let (server, _) = listener.accept().unwrap();
        handle(server, &mut ctx, port).unwrap();
        let mut text = String::new();
        client.read_to_string(&mut text).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        let ctype = head
            .lines()
            .find_map(|l| l.strip_prefix("Content-Type: "))
            .unwrap_or("")
            .to_owned();
        (
            head.lines().next().unwrap().to_owned(),
            ctype,
            body.to_owned(),
        )
    }

    #[test]
    fn routes_serve_both_pages_and_the_shared_files() {
        let (status, ctype, body) = get("/screens");
        assert!(status.contains("200") && ctype.starts_with("text/html"));
        assert!(
            body.contains("Экраны дисплеев"),
            "{}",
            &body[..body.len().min(300)]
        );
        assert!(!body.contains("{{VERSION}}"));
        // the query string does not change the route
        let (status, _, body) = get("/screens?display=lcd");
        assert!(status.contains("200") && body.contains("Экраны дисплеев"));
        let (status, ctype, body) = get("/common.js");
        assert!(status.contains("200") && ctype.starts_with("application/javascript"));
        assert!(body.contains("function api("));
        let (status, ctype, _) = get("/common.css");
        assert!(status.contains("200") && ctype.starts_with("text/css"));
        let (status, ctype, body) = get("/dispfont.js");
        assert!(status.contains("200") && ctype.starts_with("application/javascript"));
        assert!(body.contains("window.crabFont"));
        let (_, _, body) = get("/designer");
        assert!(body.contains("CrabLogic Widgets") && !body.contains("Экраны дисплеев — "));
        for (path, ctype) in [
            ("/view.html", "text/html"),
            ("/src/core.js", "application/javascript"),
            ("/src/editor.js", "application/javascript"),
            ("/src/crab-bridge.js", "application/javascript"),
            ("/src/core.css", "text/css"),
            ("/src/editor.css", "text/css"),
        ] {
            let (status, got, b) = get(path);
            assert!(
                status.contains("200") && got.starts_with(ctype) && !b.is_empty(),
                "{path}"
            );
        }
        assert!(get("/nope").0.contains("404"));
    }
}
