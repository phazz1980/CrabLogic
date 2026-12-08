//! MCP over HTTP on localhost, served by the editor: `POST /mcp` with one JSON-RPC
//! message, the response is the JSON-RPC answer (or `202` for notifications).
//! Every request must carry the token as `Authorization: Bearer <token>`.
//! The server works on the project the editor has open (shared with the editor).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::{handle, Server};

/// Port of the editor's MCP server; fixed so the client config does not change.
pub const PORT: u16 = 47821;
const MAX_BODY: usize = 4 << 20;
/// Request line and headers together, read before the token is checked.
const MAX_HEAD: u64 = 64 << 10;
const MAX_HEADERS: usize = 100;
const TOKEN_FILE: &str = "mcp_token.txt";

/// Project the editor has open, updated by the editor, read by the server.
pub type SharedProject = Arc<Mutex<Option<PathBuf>>>;

pub struct HttpServer {
    pub addr: SocketAddr,
    pub token: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl HttpServer {
    /// Starts listening on `127.0.0.1:`[`PORT`] in a background thread.
    pub fn start(library: Option<PathBuf>, project: SharedProject) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let token = token();
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (stop, token) = (stop.clone(), token.clone());
            std::thread::spawn(move || serve(listener, library, project, &token, &stop))
        };
        Ok(Self {
            addr,
            token,
            stop,
            thread: Some(thread),
        })
    }

    /// Address for the client config.
    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.addr)
    }

    /// Entry for `.mcp.json` (`mcpServers.crablogic`).
    pub fn config_snippet(&self) -> String {
        format!(
            "{{\n  \"mcpServers\": {{\n    \"crablogic\": {{\n      \"type\": \"http\",\n      \"url\": \"{}\",\n      \"headers\": {{ \"Authorization\": \"Bearer {}\" }}\n    }}\n  }}\n}}",
            self.url(),
            self.token
        )
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Token kept in the settings folder so the client config survives restarts.
fn token() -> String {
    let file = crab_core::local::config_dir().map(|d| d.join(TOKEN_FILE));
    if let Some(t) = file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .map(|t| t.trim().to_string())
        .filter(|t| t.len() >= 32)
    {
        return t;
    }
    let t = random_token();
    if let Some(f) = file {
        let _ = std::fs::create_dir_all(f.parent().unwrap_or(&f));
        let _ = std::fs::write(f, &t);
    }
    t
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).expect("no random source in the OS");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn serve(
    listener: TcpListener,
    library: Option<PathBuf>,
    project: SharedProject,
    token: &str,
    stop: &AtomicBool,
) {
    let mut server = Server::new(library, false);
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let wanted = project.lock().ok().and_then(|p| p.clone());
                server.set_project(wanted.as_deref());
                let _ = connection(stream, &mut server, token);
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

struct Request {
    method: String,
    target: String,
    auth: Option<String>,
    body: Vec<u8>,
}

/// One line of the request head; `None` when the head went over [`MAX_HEAD`].
fn head_line(
    reader: &mut impl BufRead,
    left: &mut u64,
    line: &mut String,
) -> io::Result<Option<usize>> {
    line.clear();
    let n = reader.take(*left).read_line(line)?;
    *left -= n as u64;
    Ok((line.ends_with('\n') || *left > 0).then_some(n))
}

/// The request, or the status to refuse it with when its head is too large.
fn read_request(stream: &TcpStream) -> io::Result<Result<Request, &'static str>> {
    const TOO_LARGE: &str = "431 Request Header Fields Too Large";
    let mut reader = BufReader::new(stream);
    let mut left = MAX_HEAD;
    let mut line = String::new();
    if head_line(&mut reader, &mut left, &mut line)?.is_none() {
        return Ok(Err(TOO_LARGE));
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let (mut auth, mut length) = (None, 0usize);
    let mut ended = false;
    for _ in 0..=MAX_HEADERS {
        match head_line(&mut reader, &mut left, &mut line)? {
            None => return Ok(Err(TOO_LARGE)),
            Some(n) if n == 0 || line.trim().is_empty() => {
                ended = true;
                break;
            }
            Some(_) => {}
        }
        if let Some((name, value)) = line.split_once(':') {
            let value = value.trim();
            match name.trim().to_ascii_lowercase().as_str() {
                "authorization" => auth = Some(value.to_string()),
                "content-length" => length = value.parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    if !ended {
        return Ok(Err(TOO_LARGE));
    }
    if length > MAX_BODY {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "body too large"));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    Ok(Ok(Request {
        method,
        target,
        auth,
        body,
    }))
}

/// Constant time, so the answer time tells nothing about the token.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn authorized(req: &Request, token: &str) -> bool {
    req.auth
        .as_deref()
        .and_then(|a| a.strip_prefix("Bearer "))
        .is_some_and(|t| same(t.as_bytes(), token.as_bytes()))
}

fn connection(mut stream: TcpStream, server: &mut Server, token: &str) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let req = match read_request(&stream)? {
        Ok(req) => req,
        Err(status) => {
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )?;
            return stream.flush();
        }
    };
    let path = req.target.split('?').next().unwrap_or("");
    let (status, body) = if !authorized(&req, token) {
        ("401 Unauthorized", String::new())
    } else if path != "/mcp" {
        ("404 Not Found", String::new())
    } else if req.method != "POST" {
        ("405 Method Not Allowed", String::new())
    } else {
        match String::from_utf8(req.body) {
            Ok(text) => match handle(server, &text) {
                Some(answer) => ("200 OK", answer.to_string()),
                None => ("202 Accepted", String::new()),
            },
            Err(_) => ("400 Bad Request", String::new()),
        }
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(addr: SocketAddr, auth: Option<&str>, body: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        let auth = auth.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n"));
        write!(
            s,
            "POST /mcp HTTP/1.1\r\nHost: x\r\n{auth}Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    fn raw(addr: SocketAddr, request: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        let _ = s.write_all(request.as_bytes());
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    }

    #[test]
    fn tokens_are_compared_whole() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"ab"));
    }

    #[test]
    fn token_required_and_project_followed() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let shared: SharedProject = Arc::new(Mutex::new(Some(root.join("examples/pump"))));
        let http = HttpServer::start(Some(root.join("library")), shared.clone()).unwrap();
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert!(post(http.addr, None, ping).starts_with("HTTP/1.1 401"));
        assert!(post(http.addr, Some("wrong"), ping).starts_with("HTTP/1.1 401"));
        assert!(post(http.addr, Some(&http.token), ping).starts_with("HTTP/1.1 200"));
        let note = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        assert!(post(http.addr, Some(&http.token), note).starts_with("HTTP/1.1 202"));

        let check = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"check","arguments":{}}}"#;
        assert!(post(http.addr, Some(&http.token), check).contains("\\\"order\\\""));
        let query = format!(
            "POST /mcp?token={} HTTP/1.1\r\nContent-Length: {}\r\n\r\n{ping}",
            http.token,
            ping.len()
        );
        assert!(raw(http.addr, &query).starts_with("HTTP/1.1 401"));
        let huge = format!("POST /mcp HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(70_000));
        assert!(raw(http.addr, &huge).starts_with("HTTP/1.1 431"));
        let many = format!("POST /mcp HTTP/1.1\r\n{}\r\n", "X: 1\r\n".repeat(150));
        assert!(raw(http.addr, &many).starts_with("HTTP/1.1 431"));

        *shared.lock().unwrap() = None;
        assert!(post(http.addr, Some(&http.token), check).contains("\"isError\":true"));
    }
}
