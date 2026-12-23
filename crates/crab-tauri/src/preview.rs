//! The web page of the project in an outside browser: a small HTTP server on 127.0.0.1 that serves
//! project pages. Only the USB viewer can write to the debug session, never to the project.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::debug::web_panel;
use tauri::{AppHandle, Manager};

use crab_app::scheme::{route, Reply};
use crab_app::state::AppState;

/// Commands a viewer may run: they read the project and never change it.
const READ_ONLY: [&str; 2] = ["/api/get_schema", "/api/list_block_types"];
/// Request head and body limits: the pages send small JSON.
const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 64 * 1024;

static PORT: OnceLock<u16> = OnceLock::new();

/// Address of the page view, starting the server on the first call.
pub fn url(app: &AppHandle) -> Result<String, String> {
    let access = web_panel::open(app)?;
    let port = match PORT.get() {
        Some(p) => *p,
        None => {
            let listener = TcpListener::bind(("127.0.0.1", 0))
                .map_err(|e| format!("не удалось открыть порт просмотра: {e}"))?;
            let port = listener.local_addr().map_err(|e| e.to_string())?.port();
            let app = app.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let app = app.clone();
                    std::thread::spawn(move || {
                        let state = app.state::<Mutex<AppState>>();
                        let _ = serve(stream, port, &state, &app);
                    });
                }
            });
            *PORT.get_or_init(|| port)
        }
    };
    let page = match access {
        Some(key) => format!("usb.html?source=crab&adapter=usb#{key}"),
        None => "view.html?source=crab&adapter=sim".to_owned(),
    };
    Ok(format!("http://127.0.0.1:{port}/{page}"))
}

/// Answers one request and closes the connection.
fn serve(
    stream: TcpStream,
    port: u16,
    state: &Mutex<AppState>,
    app: &AppHandle,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut head = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if head.iter().map(String::len).sum::<usize>() + line.len() > MAX_HEAD {
            return answer(stream, &text(413, "too large"));
        }
        head.push(line);
    }
    let reply = match head
        .first()
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
    {
        Some(parts) if parts.len() >= 2 => {
            let header = |name: &str| {
                head.iter().skip(1).find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case(name)
                        .then(|| v.trim().to_owned())
                })
            };
            let len: usize = header("content-length")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            if len > MAX_BODY {
                return answer(stream, &text(413, "too large"));
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body)?;
            let host = header("host").unwrap_or_default();
            if parts[0] == "POST" && matches!(parts[1], "/api/usb/values" | "/api/usb/write") {
                let key = header("x-crab-preview").unwrap_or_default();
                if !usb_allowed(port, &host, header("origin").as_deref(), &key) {
                    return answer(stream, &text(403, "forbidden"));
                }
                let write = if parts[1] == "/api/usb/write" {
                    match serde_json::from_slice(&body) {
                        Ok(w) => Some(w),
                        Err(_) => return answer(stream, &text(400, "bad request")),
                    }
                } else {
                    None
                };
                let reply = match web_panel::request(app, &key, write) {
                    Ok(data) => Reply {
                        status: 200,
                        content_type: "application/json".into(),
                        body: data.to_string().into_bytes(),
                        changed: false,
                    },
                    Err(message) => text(403, &message),
                };
                return answer(stream, &reply);
            }
            check(parts[0], parts[1], &host, port).unwrap_or_else(|| {
                if parts[1] == "/usb.html?source=crab&adapter=usb" {
                    return usb_page();
                }
                route(
                    state,
                    parts[0],
                    parts[1],
                    &header("content-type").unwrap_or_default(),
                    &body,
                )
            })
        }
        _ => text(400, "bad request"),
    };
    answer(stream, &reply)
}

fn usb_allowed(port: u16, host: &str, origin: Option<&str>, key: &str) -> bool {
    host == format!("127.0.0.1:{port}")
        && origin == Some(format!("http://{host}").as_str())
        && !key.is_empty()
}

fn usb_page() -> Reply {
    // Reuse the viewer's schema migration and layout. Never fall back to
    // synthetic values if the bundled dashboard changes its startup code.
    let Some((before, _)) = crab_web::VIEW_HTML.split_once("var A = CL.adapters[type]") else {
        return text(500, "Несовместимая версия веб-панели");
    };
    let js = include_str!("preview_usb.js");
    let html = format!("{before}\n{js}\nwindow.startUsbPreview(panel, model, bar);\n}}\n}})();\n</script></body></html>");
    Reply {
        status: 200,
        content_type: "text/html; charset=utf-8".into(),
        body: html.into_bytes(),
        changed: false,
    }
}

/// Refuses what a viewer may not do: another host name (a page of another site that renamed
/// itself to 127.0.0.1) and every command that is not a read.
fn check(method: &str, path: &str, host: &str, port: u16) -> Option<Reply> {
    let own = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    if !own.iter().any(|h| h == host) {
        return Some(text(403, "foreign host"));
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    match method {
        "GET" => None,
        "POST" if READ_ONLY.contains(&path) => None,
        _ => Some(text(403, "view only")),
    }
}

fn text(status: u16, body: &str) -> Reply {
    Reply::text(status, body)
}

fn answer(mut stream: TcpStream, reply: &Reply) -> std::io::Result<()> {
    let reason = tauri::http::StatusCode::from_u16(reply.status)
        .ok()
        .and_then(|s| s.canonical_reason())
        .unwrap_or("");
    write!(
        stream,
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n",
        reply.status,
        reason,
        reply.content_type,
        reply.body.len()
    )?;
    stream.write_all(&reply.body)?;
    stream.flush()
}

/// Opens the address in the system browser.
pub fn open(url: &str) -> Result<(), String> {
    // `explorer <url>` sometimes opens a folder on Windows 11; the URL handler always goes to the browser.
    #[cfg(windows)]
    let mut command = {
        let mut c = std::process::Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("не удалось открыть браузер: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_access_is_same_origin_only_and_does_not_run_simulation() {
        let host = "127.0.0.1:5000";
        assert!(usb_allowed(
            5000,
            host,
            Some("http://127.0.0.1:5000"),
            "key"
        ));
        assert!(!usb_allowed(5000, host, None, "key"));
        assert!(!usb_allowed(
            5000,
            host,
            Some("http://127.0.0.1:5001"),
            "key"
        ));
        assert!(!usb_allowed(5000, host, Some("http://127.0.0.1:5000"), ""));
        let page = usb_page();
        assert_eq!(page.status, 200);
        let html = String::from_utf8(page.body).unwrap();
        assert!(html.contains("window.startUsbPreview(panel, model, bar)"));
        assert!(!html.contains("adapter.connect()"));
    }

    #[test]
    fn a_viewer_reads_but_cannot_edit() {
        let ok = |m, p| check(m, p, "127.0.0.1:5000", 5000);
        assert_eq!(ok("GET", "/view.html?source=crab&adapter=sim"), None);
        assert_eq!(ok("GET", "/designer?view=1"), None);
        assert_eq!(ok("POST", "/api/get_schema"), None);
        assert!(ok("POST", "/api/set_params").is_some());
        assert!(ok("POST", "/api/batch").is_some());
        assert!(ok("PUT", "/api/get_schema").is_some());
        assert!(
            check("GET", "/designer", "evil.example:5000", 5000).is_some(),
            "a page of another site renamed to the local address is refused"
        );
    }
}
