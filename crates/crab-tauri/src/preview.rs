//! The web page of the project in an outside browser: a small HTTP server on 127.0.0.1 that serves
//! the constructor pages and only the read commands they need, so nothing can edit the project.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tauri::{AppHandle, Manager, Runtime};

use crate::scheme::{route, Reply};
use crate::state::AppState;

/// Commands a viewer may run: they read the project and never change it.
const READ_ONLY: [&str; 2] = ["/api/get_schema", "/api/list_block_types"];
/// Request head and body limits: the pages send small JSON.
const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 64 * 1024;

static PORT: OnceLock<u16> = OnceLock::new();

/// Address of the page view, starting the server on the first call.
pub fn url<R: Runtime>(app: &AppHandle<R>) -> Result<String, String> {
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
                        let _ = serve(stream, port, &state);
                    });
                }
            });
            *PORT.get_or_init(|| port)
        }
    };
    Ok(format!("http://127.0.0.1:{port}/designer?view=1"))
}

/// Answers one request and closes the connection.
fn serve(stream: TcpStream, port: u16, state: &Mutex<AppState>) -> std::io::Result<()> {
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
            check(parts[0], parts[1], &host, port).unwrap_or_else(|| {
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
    Reply {
        status: tauri::http::StatusCode::from_u16(status)
            .unwrap_or(tauri::http::StatusCode::BAD_REQUEST),
        content_type: "text/plain; charset=utf-8".to_owned(),
        body: body.as_bytes().to_vec(),
        changed: false,
    }
}

fn answer(mut stream: TcpStream, reply: &Reply) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        reply.status.as_u16(),
        reply.status.canonical_reason().unwrap_or(""),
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
    fn a_viewer_reads_but_cannot_edit() {
        let ok = |m, p| check(m, p, "127.0.0.1:5000", 5000);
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
