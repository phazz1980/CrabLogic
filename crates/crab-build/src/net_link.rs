//! Talking to the master over the network (`specs/ota`): the same line protocol as over USB, behind
//! a TCP port (4040) with a challenge-response login. The key is `SHA-256("crablogic" || password)`;
//! the board sends `auth <nonce hex>`, the client answers `auth <HMAC-SHA256(key, nonce) hex>`.
//! The key itself is written to the board only over USB (`netkey`).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use crab_debug::net::{self as debug_net, to_hex, LoginError};
pub use crab_debug::net::{auth_answer, net_key, with_port, DEFAULT_PORT};

use crate::mcu_module::{read_line, ModuleUploadError};

/// Same short read timeout as the serial port has: the readers retry it until their own limit.
const READ_TIMEOUT: Duration = Duration::from_millis(200);

/// Anything the upload code can talk to: a serial port or a TCP stream.
pub trait Link: Read + Write {}
impl<T: Read + Write + ?Sized> Link for T {}

#[derive(Debug, thiserror::Error)]
pub enum NetLinkError {
    #[error("у проекта нет пароля: заливка по сети требует пароль ([project] password)")]
    NoPassword,
    #[error("плата {host} не отвечает: {reason}")]
    Connect { host: String, reason: String },
    #[error("к плате уже подключён другой клиент")]
    Busy,
    #[error("плата занята: с ней работают по USB")]
    BusyUsb,
    #[error(
        "неверный пароль для заливки по сети (или ключ на плате не записан — \
         запишите его по USB: crablogic netkey)"
    )]
    BadPassword,
    #[error("плата ответила не по протоколу: {0}")]
    Protocol(String),
    #[error("мастер на плате не поддерживает заливку по сети — перезалейте мастер")]
    Unsupported,
    #[error("ошибка связи с платой: {0}")]
    Link(String),
}

impl From<ModuleUploadError> for NetLinkError {
    fn from(e: ModuleUploadError) -> Self {
        NetLinkError::Link(e.to_string())
    }
}

impl From<std::io::Error> for NetLinkError {
    fn from(e: std::io::Error) -> Self {
        NetLinkError::Link(e.to_string())
    }
}

/// Where the board is: a serial port or a network address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardLink {
    Serial(String),
    Tcp(String),
}

impl BoardLink {
    /// `COM3` and `/dev/ttyUSB0` are serial ports; `192.168.1.5`, `host:4040`, `tcp:host` are
    /// network addresses.
    pub fn parse(text: &str) -> BoardLink {
        let text = text.trim();
        if let Some(addr) = text.strip_prefix("tcp:") {
            return BoardLink::Tcp(addr.trim().to_owned());
        }
        if looks_like_address(text) {
            BoardLink::Tcp(text.to_owned())
        } else {
            BoardLink::Serial(text.to_owned())
        }
    }
}

/// A `tcp:` prefix, or a dot in the name (an IP address or a host name) and no path separators.
pub fn looks_like_address(text: &str) -> bool {
    let text = text.trim();
    text.starts_with("tcp:") || (text.contains('.') && !text.contains(['/', '\\']))
}

fn from_login(e: LoginError) -> NetLinkError {
    match e {
        LoginError::NoPassword => NetLinkError::NoPassword,
        LoginError::Connect { host, reason } => NetLinkError::Connect { host, reason },
        LoginError::Busy => NetLinkError::Busy,
        LoginError::BusyUsb => NetLinkError::BusyUsb,
        LoginError::BadPassword => NetLinkError::BadPassword,
        LoginError::Protocol(p) => NetLinkError::Protocol(p),
        LoginError::Io(reason) => NetLinkError::Link(reason),
    }
}

/// Connects to the master at `host` and logs in with the project password. The stream behaves like
/// the serial port: reads time out after 200 ms (`WouldBlock` or `TimedOut`, both retried by the
/// upload code).
pub fn connect(host: &str, password: &str) -> Result<TcpStream, NetLinkError> {
    debug_net::connect(host, password, READ_TIMEOUT).map_err(from_login)
}

/// Authenticate the existing HMAC protocol inside an already authenticated
/// transport. Open-network responses are never accepted on this path.
pub fn login_protected<P: Read + Write>(port: &mut P, password: &str) -> Result<(), NetLinkError> {
    if password.is_empty() {
        return Err(NetLinkError::NoPassword);
    }
    let line = read_line(port)?;
    let nonce = line
        .strip_prefix("auth ")
        .and_then(debug_net::from_hex)
        .filter(|nonce| nonce.len() == 16)
        .ok_or_else(|| NetLinkError::Protocol("нет HMAC-запроса платы".into()))?;
    let answer = auth_answer(&net_key(password), &nonce);
    port.write_all(format!("auth {}\n", to_hex(&answer)).as_bytes())?;
    port.flush()?;
    match read_line(port)?.as_str() {
        "ok" => Ok(()),
        "err auth" => Err(NetLinkError::BadPassword),
        line => Err(NetLinkError::Protocol(line.to_owned())),
    }
}

/// Writes the network key of `password` to the board over USB (`netkey <hex>`), or removes it
/// (`None`: `netkey -`).
pub fn set_net_key<P: Read + Write>(
    port: &mut P,
    password: Option<&str>,
) -> Result<(), NetLinkError> {
    let command = match password {
        Some("") => return Err(NetLinkError::NoPassword),
        Some(p) => format!("netkey {}\n", to_hex(&net_key(p))),
        None => "netkey -\n".to_owned(),
    };
    port.write_all(command.as_bytes())?;
    port.flush()?;
    wait_ok(port, "netkey")
}

/// Opens (`true`) or closes (`false`) network logins without a key (`netopen 1|0`). A key on the
/// board decides first, so the flag matters only without one.
pub fn set_net_open<P: Read + Write>(port: &mut P, open: bool) -> Result<(), NetLinkError> {
    let command: &[u8] = if open { b"netopen 1\n" } else { b"netopen 0\n" };
    port.write_all(command)?;
    port.flush()?;
    wait_ok(port, "netopen")
}

/// The answer to `netopen`/`netkey` after [`set_net_open`] or [`set_net_key`]: a board without the
/// command answers `err`, which means old firmware.
fn wait_ok<P: Read + Write>(port: &mut P, command: &str) -> Result<(), NetLinkError> {
    // The board may print log lines before it answers.
    for _ in 0..16 {
        let line = read_line(port)?;
        if line == "ok" {
            return Ok(());
        }
        if line.starts_with("err") {
            return Err(NetLinkError::Unsupported);
        }
    }
    Err(NetLinkError::Protocol(format!("нет ответа на {command}")))
}

/// What network access the board was left with by [`ensure_net_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetKeyState {
    /// The key of the password is on the board: network logins need it.
    KeyWritten,
    /// No key and open mode: network logins need no password.
    OpenSet,
    /// No key and closed: the board refuses network logins.
    Closed,
}

/// Makes the board match the project: the key of a non-empty `password`; without a password the
/// network is open (`open_network`) or closed, and any old key is removed.
pub fn ensure_net_key<P: Read + Write>(
    port: &mut P,
    password: &str,
    open_network: bool,
) -> Result<NetKeyState, NetLinkError> {
    if !password.is_empty() {
        set_net_key(port, Some(password))?;
        return Ok(NetKeyState::KeyWritten);
    }
    set_net_key(port, None)?;
    set_net_open(port, open_network)?;
    Ok(if open_network {
        NetKeyState::OpenSet
    } else {
        NetKeyState::Closed
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use crate::mcu_module::upload_module;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    const NONCE: [u8; 16] = *b"0123456789abcdef";

    #[test]
    fn protected_login_requires_hmac_challenge() {
        struct Fake {
            input: std::io::Cursor<Vec<u8>>,
            output: Vec<u8>,
        }
        impl Read for Fake {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                self.input.read(b)
            }
        }
        impl Write for Fake {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                self.output.write(b)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut open = Fake {
            input: std::io::Cursor::new(b"ok\n".to_vec()),
            output: vec![],
        };
        assert!(login_protected(&mut open, "secret").is_err());
        assert!(open.output.is_empty());
        let mut keyed = Fake {
            input: std::io::Cursor::new(format!("auth {}\nok\n", to_hex(&NONCE)).into_bytes()),
            output: vec![],
        };
        login_protected(&mut keyed, "secret").unwrap();
        assert_eq!(
            keyed.output,
            format!(
                "auth {}\n",
                to_hex(&auth_answer(&net_key("secret"), &NONCE))
            )
            .as_bytes()
        );
    }

    /// A fake master: sends the challenge, checks the answer against `password`, then runs `after`.
    fn fake_master(
        password: &'static str,
        after: impl FnOnce(TcpStream) + Send + 'static,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            write!(s, "auth {}\r\n", to_hex(&NONCE)).unwrap();
            let mut line = String::new();
            BufReader::new(s.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            let want = format!("auth {}", to_hex(&auth_answer(&net_key(password), &NONCE)));
            if line.trim() == want {
                s.write_all(b"ok\r\n").unwrap();
                after(s);
            } else {
                s.write_all(b"err auth\r\n").unwrap();
            }
        });
        addr
    }

    #[test]
    fn key_is_sha256_of_prefix_and_password() {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(b"crablogicsecret");
        let want: [u8; 32] = h.finalize().into();
        assert_eq!(net_key("secret"), want);
        assert_ne!(net_key("a"), net_key("b"));
    }

    #[test]
    fn auth_answer_is_hmac_of_the_nonce() {
        let key = net_key("secret");
        let a = auth_answer(&key, &NONCE);
        assert_eq!(a, auth_answer(&key, &NONCE));
        assert_ne!(a, auth_answer(&key, b"fedcba9876543210"));
        assert_ne!(a, auth_answer(&net_key("other"), &NONCE));
    }

    #[test]
    fn link_parsing() {
        assert_eq!(BoardLink::parse("COM3"), BoardLink::Serial("COM3".into()));
        assert_eq!(
            BoardLink::parse("192.168.1.5"),
            BoardLink::Tcp("192.168.1.5".into())
        );
        assert_eq!(
            BoardLink::parse("tcp:board"),
            BoardLink::Tcp("board".into())
        );
        assert_eq!(
            BoardLink::parse("/dev/ttyUSB0"),
            BoardLink::Serial("/dev/ttyUSB0".into())
        );
    }

    #[test]
    fn handshake_succeeds() {
        let addr = fake_master("secret", |_| {});
        assert!(connect(&addr, "secret").is_ok());
    }

    #[test]
    fn wrong_password_is_reported() {
        let addr = fake_master("secret", |_| {});
        assert!(matches!(
            connect(&addr, "wrong"),
            Err(NetLinkError::BadPassword)
        ));
    }

    #[test]
    fn busy_board_is_reported() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            s.write_all(b"err busy\r\n").unwrap();
        });
        assert!(matches!(connect(&addr, "x"), Err(NetLinkError::Busy)));
    }

    #[test]
    fn empty_password_and_dead_host() {
        // The password is asked only when the board asks for it: a dead host is a connect error.
        assert!(matches!(
            connect("127.0.0.1:1", ""),
            Err(NetLinkError::Connect { .. })
        ));
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = free.local_addr().unwrap().to_string();
        drop(free);
        let e = connect(&addr, "x").unwrap_err();
        assert!(e.to_string().starts_with("плата "), "{e}");
    }

    #[test]
    fn module_goes_up_over_tcp() {
        // An empty module with a `crab.mem` section.
        const WASM: &[u8] = b"\0asm\x01\0\0\0\0\x0d\x08crab.mem\0\x10\0\0";
        let addr = fake_master("secret", |mut s| {
            // Header line, then the master takes 8 bytes at a time and acks each chunk.
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let mut header = String::new();
            reader.read_line(&mut header).unwrap();
            assert!(header.starts_with("put m1 "), "{header}");
            s.write_all(b"ready 8\r\n").unwrap();
            let mut got = 0;
            let total = WASM.len();
            while got < total {
                let n = (total - got).min(8);
                let mut buf = vec![0u8; n];
                reader.read_exact(&mut buf).unwrap();
                got += n;
                write!(s, "ack {got}\r\n").unwrap();
            }
            s.write_all(b"swap_us=5\r\nok\r\n").unwrap();
        });
        let mut stream = connect(&addr, "secret").unwrap();
        let done = upload_module(&mut stream, "m1", WASM, &[]).unwrap();
        assert_eq!(done.swap_us, Some(5));
    }

    struct Fake {
        out: std::collections::VecDeque<u8>,
        written: Vec<u8>,
        reply: &'static str,
    }

    impl Fake {
        fn new(reply: &'static str) -> Self {
            Fake {
                out: Default::default(),
                written: Vec::new(),
                reply,
            }
        }
    }

    impl Read for Fake {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.out.pop_front() {
                Some(b) => {
                    buf[0] = b;
                    Ok(1)
                }
                None => Err(std::io::ErrorKind::TimedOut.into()),
            }
        }
    }

    impl Write for Fake {
        fn write(&mut self, d: &[u8]) -> std::io::Result<usize> {
            self.written.extend_from_slice(d);
            self.out.extend(self.reply.bytes());
            Ok(d.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn netkey_command_waits_for_ok() {
        let mut ok = Fake::new("ok\r\n");
        set_net_key(&mut ok, Some("secret")).unwrap();
        assert_eq!(
            String::from_utf8(ok.written).unwrap(),
            format!("netkey {}\n", to_hex(&net_key("secret")))
        );
        let mut rm = Fake::new("ok\r\n");
        set_net_key(&mut rm, None).unwrap();
        assert_eq!(rm.written, b"netkey -\n");
        let mut old = Fake::new("err unknown command\r\n");
        assert!(matches!(
            set_net_key(&mut old, Some("x")),
            Err(NetLinkError::Unsupported)
        ));
        assert!(matches!(
            set_net_key(&mut Fake::new("ok\n"), Some("")),
            Err(NetLinkError::NoPassword)
        ));
    }

    #[test]
    fn netopen_command_waits_for_ok() {
        let mut on = Fake::new("ok\r\n");
        set_net_open(&mut on, true).unwrap();
        assert_eq!(on.written, b"netopen 1\n");
        let mut off = Fake::new("ok\r\n");
        set_net_open(&mut off, false).unwrap();
        assert_eq!(off.written, b"netopen 0\n");
        let mut old = Fake::new("err unknown command\r\n");
        assert!(matches!(
            set_net_open(&mut old, true),
            Err(NetLinkError::Unsupported)
        ));
    }

    #[test]
    fn ensure_net_key_follows_the_project() {
        let mut keyed = Fake::new("ok\r\n");
        assert_eq!(
            ensure_net_key(&mut keyed, "secret", false).unwrap(),
            NetKeyState::KeyWritten
        );
        assert_eq!(
            String::from_utf8(keyed.written).unwrap(),
            format!("netkey {}\n", to_hex(&net_key("secret")))
        );

        let mut open = Fake::new("ok\r\n");
        assert_eq!(
            ensure_net_key(&mut open, "", true).unwrap(),
            NetKeyState::OpenSet
        );
        assert_eq!(open.written, b"netkey -\nnetopen 1\n");

        let mut closed = Fake::new("ok\r\n");
        assert_eq!(
            ensure_net_key(&mut closed, "", false).unwrap(),
            NetKeyState::Closed
        );
        assert_eq!(closed.written, b"netkey -\nnetopen 0\n");
    }
}
