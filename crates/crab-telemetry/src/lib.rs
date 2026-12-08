//! Opt-in anonymous statistics. Nothing is sent unless consent is `Yes`.
//! Events carry only numbers, flags and short identifiers, never user strings.

use serde::{Deserialize, Serialize};
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const SCHEMA: u32 = 1;
pub const QUEUE_MAX: usize = 50;
const SETTINGS_FILE: &str = "telemetry.toml";
const QUEUE_FILE: &str = "telemetry-queue.json";
const PING_FILE: &str = "telemetry-ping.txt";
const DAY_SECS: u64 = 86_400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Consent {
    #[default]
    Unknown,
    Yes,
    No,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub consent: Consent,
    #[serde(default)]
    pub install_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    Install {
        version: String,
        os: String,
        os_version: String,
        arch: String,
        lang: String,
    },
    Ping {
        version: String,
        os: String,
    },
    Board {
        chip: String,
        #[serde(rename = "module")]
        board: String,
        master_version: String,
    },
    Features {
        sheets: u32,
        blocks_bucket: u32,
        families: Vec<String>,
        debug: bool,
        panel: bool,
        ai: bool,
        #[serde(rename = "simulator")]
        sim: bool,
        ota: bool,
    },
    Error {
        code: String,
        version: String,
    },
}

/// Keeps only `a-z0-9_.-` (lowercased), at most 40 chars; empty result becomes "unknown".
pub fn clean(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .filter(|c| matches!(c, 'a'..='z' | '0'..='9' | '_' | '.' | '-'))
        .take(40)
        .collect();
    if out.is_empty() {
        "unknown".into()
    } else {
        out
    }
}

impl Event {
    /// Returns the event with every string sanitized by `clean`.
    pub fn sanitized(self) -> Event {
        match self {
            Event::Install {
                version,
                os,
                os_version,
                arch,
                lang,
            } => Event::Install {
                version: clean(&version),
                os: clean(&os),
                os_version: clean(&os_version),
                arch: clean(&arch),
                lang: clean(&lang),
            },
            Event::Ping { version, os } => Event::Ping {
                version: clean(&version),
                os: clean(&os),
            },
            Event::Board {
                chip,
                board,
                master_version,
            } => Event::Board {
                chip: clean(&chip),
                board: clean(&board),
                master_version: clean(&master_version),
            },
            Event::Features {
                sheets,
                blocks_bucket,
                families,
                debug,
                panel,
                ai,
                sim,
                ota,
            } => Event::Features {
                sheets,
                blocks_bucket,
                families: families.iter().take(32).map(|f| clean(f)).collect(),
                debug,
                panel,
                ai,
                sim,
                ota,
            },
            Event::Error { code, version } => Event::Error {
                code: clean(&code),
                version: clean(&version),
            },
        }
    }
}

#[derive(Serialize)]
struct Payload<'a> {
    v: u32,
    install_id: &'a str,
    events: &'a [Event],
}

/// The exact JSON that is shown to the user and sent to the server.
pub fn payload(settings: &Settings, events: &[Event]) -> String {
    let p = Payload {
        v: SCHEMA,
        install_id: &settings.install_id,
        events,
    };
    serde_json::to_string(&p).unwrap_or_default()
}

fn new_install_id() -> String {
    // RandomState keys come from the OS RNG; two hashers give 128 bits.
    let mut id = String::with_capacity(32);
    for _ in 0..2 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        id.push_str(&format!("{:016x}", h.finish()));
    }
    id
}

/// Missing or broken file gives default settings (consent unknown).
pub fn load_settings(dir: &Path) -> Settings {
    std::fs::read_to_string(dir.join(SETTINGS_FILE))
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default()
}

/// Saves settings; creates `install_id` on first save.
pub fn save_settings(dir: &Path, settings: &Settings) -> std::io::Result<Settings> {
    let mut s = settings.clone();
    if s.install_id.is_empty() {
        s.install_id = new_install_id();
    }
    std::fs::create_dir_all(dir)?;
    let text = toml::to_string(&s).map_err(std::io::Error::other)?;
    std::fs::write(dir.join(SETTINGS_FILE), text)?;
    Ok(s)
}

pub fn load_queue(dir: &Path) -> Vec<Event> {
    std::fs::read_to_string(dir.join(QUEUE_FILE))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_queue(dir: &Path, q: &[Event]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    crab_core::fsutil::write_atomic(
        &dir.join(QUEUE_FILE),
        serde_json::to_string(q)
            .map_err(std::io::Error::other)?
            .as_bytes(),
    )
}

/// Serializes read-modify-write of the queue file between threads.
static QUEUE_LOCK: Mutex<()> = Mutex::new(());
/// Held while a send is running; a second flush just leaves its events queued.
static FLUSH_LOCK: Mutex<Option<Instant>> = Mutex::new(None);
/// Minimum pause after a failed send.
const RETRY_SECS: u64 = 600;

/// Appends a sanitized event; the oldest ones are dropped beyond `QUEUE_MAX`.
/// Does nothing unless consent is `Yes` (nothing is stored without consent either).
pub fn enqueue(dir: &Path, event: Event) {
    if load_settings(dir).consent != Consent::Yes {
        return;
    }
    let _g = QUEUE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut q = load_queue(dir);
    q.push(event.sanitized());
    if q.len() > QUEUE_MAX {
        q.drain(..q.len() - QUEUE_MAX);
    }
    let _ = save_queue(dir, &q);
}

/// Sends the queue with one POST (5 s timeout). No network call without consent.
/// The queue is cleared on success and kept on failure. Returns true if something was sent.
pub fn flush(dir: &Path, url: &str) -> bool {
    // try_lock: another flush is sending right now, our events wait for the next one.
    let Ok(mut last_fail) = FLUSH_LOCK.try_lock() else {
        return false;
    };
    if last_fail.is_some_and(|t| t.elapsed() < Duration::from_secs(RETRY_SECS)) {
        return false;
    }
    let settings = load_settings(dir);
    if settings.consent != Consent::Yes || settings.install_id.is_empty() {
        return false;
    }
    let q = load_queue(dir);
    if q.is_empty() {
        return false;
    }
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(5))
        .build();
    let ok = agent
        .post(url)
        .set("Content-Type", "application/json")
        .send_string(&payload(&settings, &q))
        .is_ok();
    if ok {
        *last_fail = None;
        // Drop only what was sent; events enqueued during the send stay.
        let _g = QUEUE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut rest = load_queue(dir);
        rest.drain(..q.len().min(rest.len()));
        let _ = save_queue(dir, &rest);
    } else {
        *last_fail = Some(Instant::now());
    }
    ok
}

/// True at most once per day; records `now_secs` when it returns true.
pub fn ping_due(dir: &Path, now_secs: u64) -> bool {
    due(dir, PING_FILE, now_secs)
}

/// Same daily limit for the `features` event, with its own mark.
pub fn feature_due(dir: &Path, now_secs: u64) -> bool {
    due(dir, "telemetry-features.txt", now_secs)
}

fn due(dir: &Path, file: &str, now_secs: u64) -> bool {
    let last: u64 = std::fs::read_to_string(dir.join(file))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    if last != 0 && now_secs >= last && now_secs - last < DAY_SECS {
        return false;
    }
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join(file), now_secs.to_string());
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("crab-telemetry-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn ping() -> Event {
        Event::Ping {
            version: "2.6.0".into(),
            os: "windows".into(),
        }
    }

    fn consent(dir: &Path, c: Consent) -> Settings {
        save_settings(
            dir,
            &Settings {
                consent: c,
                install_id: String::new(),
            },
        )
        .unwrap()
    }

    #[test]
    fn no_network_without_consent() {
        let dir = tmp("noconsent");
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.set_nonblocking(true).unwrap();
        let url = format!("http://{}/v1/events", l.local_addr().unwrap());
        // Queue is filled by hand to prove flush itself refuses to send.
        consent(&dir, Consent::No);
        save_queue(&dir, &[ping()]).unwrap();
        assert!(!flush(&dir, &url));
        assert!(l.accept().is_err(), "unexpected connection");
        assert_eq!(load_queue(&dir).len(), 1);
        // enqueue stores nothing without consent
        let d2 = tmp("noconsent2");
        enqueue(&d2, ping());
        assert!(load_queue(&d2).is_empty());
    }

    #[test]
    fn queue_capped_and_cleared_on_success() {
        let dir = tmp("queue");
        consent(&dir, Consent::Yes);
        for i in 0..60 {
            enqueue(
                &dir,
                Event::Error {
                    code: format!("e{i}"),
                    version: "1".into(),
                },
            );
        }
        let q = load_queue(&dir);
        assert_eq!(q.len(), QUEUE_MAX);
        assert_eq!(
            q[0],
            Event::Error {
                code: "e10".into(),
                version: "1".into()
            }
        );

        // failure keeps the queue (nothing listens on the port)
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/events", l.local_addr().unwrap());
        // accepts once and closes at once; the port stays ours until then
        std::thread::spawn(move || {
            let _ = l.accept();
        });
        assert!(!flush(&dir, &url));
        assert_eq!(load_queue(&dir).len(), QUEUE_MAX);
        // the retry pause after a failure blocks the next send until reset
        assert!(!flush(&dir, &url));
        *FLUSH_LOCK.lock().unwrap() = None;

        // success clears it
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/events", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut s, _) = l.accept().unwrap();
            // Read the whole request, or the unread body makes Windows reset the socket.
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            let (mut head, mut len) = (None, 0);
            loop {
                let n = s.read(&mut buf).unwrap();
                req.extend_from_slice(&buf[..n]);
                if head.is_none() {
                    if let Some(i) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                        let h = String::from_utf8_lossy(&req[..i]).to_lowercase();
                        len = h
                            .split("content-length:")
                            .nth(1)
                            .and_then(|v| v.lines().next()?.trim().parse().ok())
                            .unwrap_or(0);
                        head = Some(i + 4);
                    }
                }
                if n == 0 || head.is_some_and(|h| req.len() >= h + len) {
                    break;
                }
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
        });
        assert!(flush(&dir, &url));
        h.join().unwrap();
        assert!(load_queue(&dir).is_empty());
    }

    #[test]
    fn json_is_stable() {
        let s = Settings {
            consent: Consent::Yes,
            install_id: "abc".into(),
        };
        assert_eq!(
            payload(&s, &[ping()]),
            r#"{"v":1,"install_id":"abc","events":[{"type":"ping","version":"2.6.0","os":"windows"}]}"#
        );
    }

    #[test]
    fn invalid_strings_are_cleaned() {
        assert_eq!(clean("Hello World/../Привет!"), "helloworld..");
        assert_eq!(clean("Привет"), "unknown");
        assert_eq!(clean(&"a".repeat(100)).len(), 40);
        let e = Event::Error {
            code: "E 1;DROP".into(),
            version: "2.6.0".into(),
        }
        .sanitized();
        assert_eq!(
            e,
            Event::Error {
                code: "e1drop".into(),
                version: "2.6.0".into()
            }
        );
    }

    #[test]
    fn install_id_persists() {
        let dir = tmp("id");
        let a = consent(&dir, Consent::Yes);
        assert_eq!(a.install_id.len(), 32);
        let b = save_settings(&dir, &load_settings(&dir)).unwrap();
        assert_eq!(a.install_id, b.install_id);
        assert_eq!(load_settings(&dir), a);
    }

    #[test]
    fn ping_once_a_day() {
        let dir = tmp("ping");
        assert!(ping_due(&dir, 1_000_000));
        assert!(!ping_due(&dir, 1_000_100));
        assert!(ping_due(&dir, 1_000_000 + DAY_SECS));
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;

    // Field names must match server/telemetry-worker (validate.ts, dashboard queries).
    #[test]
    fn wire_names_match_worker() {
        let b = serde_json::to_value(Event::Board {
            chip: "esp32".into(),
            board: "devkit".into(),
            master_version: "1".into(),
        })
        .unwrap();
        assert_eq!(b["type"], "board");
        assert_eq!(b["module"], "devkit");
        let f = serde_json::to_value(Event::Features {
            sheets: 1,
            blocks_bucket: 1,
            families: vec![],
            debug: false,
            panel: false,
            ai: false,
            sim: true,
            ota: false,
        })
        .unwrap();
        assert_eq!(f["simulator"], true);
    }
}

#[cfg(test)]
mod privacy_tests {
    use super::*;

    // Whatever a caller passes, a sanitized event carries only short identifier strings.
    #[test]
    fn sanitized_strings_are_identifiers() {
        let e = Event::Features {
            sheets: 2,
            blocks_bucket: 10,
            families: vec![r"Мой блок C:\secret\pass word".into(), "ds18b20".into()],
            debug: true,
            panel: false,
            ai: false,
            sim: false,
            ota: false,
        }
        .sanitized();
        let v = serde_json::to_value(&e).unwrap();
        for f in v["families"].as_array().unwrap() {
            let s = f.as_str().unwrap();
            assert!(
                s.len() <= 40
                    && s.chars()
                        .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_' | '.' | '-'))
            );
        }
    }
}
