//! The web page of the board: widget registry, layout, password, charts and the network form.
//!
//! Pure logic of the C++ master's `CRAB_WEB` part (ops 17..24 of the `net` import and the HTTP
//! routes of the page). The board glue only forwards HTTP requests to [`WebState::handle`], calls
//! [`WebState::net_op`] from the `net` import and [`WebState::tick`] from its loop, and keeps
//! what must survive a reset (layout, saved network form) in flash.

use alloc::borrow::ToOwned;
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use crab_kernel::host::Mem;

/// Widgets of the page (the master's table has 32 rows).
pub const MAX_WIDGETS: usize = 32;
/// Text of a widget, bytes.
pub const MAX_TEXT: usize = 128;
/// Layout JSON, bytes (exclusive).
pub const MAX_LAYOUT: usize = 32768;
/// Fields of the network form: ssid, password, dhcp, ip, gateway, subnet, ap ssid, ap password,
/// mode, ap delay.
pub const NET_FIELDS: usize = 10;
/// Query keys of the network form, in the order of the fields.
const NET_KEYS: [&str; NET_FIELDS] = ["s", "p", "d", "i", "g", "m", "a", "b", "o", "w"];

pub const KIND_NUMBER: u8 = 0;
pub const KIND_TEXT: u8 = 1;
pub const KIND_TEXT_INPUT: u8 = 2;
pub const KIND_SECRET: u8 = 3;
pub const KIND_CHART: u8 = 4;

/// One widget of the page.
#[derive(Debug, Clone, Default)]
struct Widget {
    kind: u8,
    rw: bool,
    locked: bool,
    dec: u8,
    lo: f32,
    hi: f32,
    value: f32,
    /// Text kinds: up to 128 bytes.
    text: Vec<u8>,
    /// Chart: ring buffer of `hist.len()` points.
    hist: Vec<f32>,
    hpos: usize,
    hfill: usize,
    hlast: u32,
    /// Chart sampling period, ms.
    hperiod: u32,
}

impl Widget {
    fn has_text(&self) -> bool {
        matches!(self.kind, KIND_TEXT | KIND_TEXT_INPUT | KIND_SECRET)
    }
}

/// A request of the page, decoded by the board glue.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    /// Query arguments, percent-decoded.
    pub query: Vec<(String, String)>,
    /// The request carries `X-Crab: 1`, which only the board's own page sends: another site
    /// cannot add the header without a CORS preflight, which the server does not answer.
    pub own_page: bool,
    /// The `Host` header (DNS rebinding: a foreign name that points at the board is refused).
    pub host: String,
}

/// The `Host` is an IPv4 address or a `.local` name (port ignored).
fn host_ok(host: &str) -> bool {
    let name = host.rsplit_once(':').map_or(host, |(n, _)| n);
    name.parse::<core::net::Ipv4Addr>().is_ok() || name.to_ascii_lowercase().ends_with(".local")
}

impl Request {
    /// A GET request from the board's own page; handy for the glue and tests.
    pub fn get(path: &str, query: &[(&str, &str)]) -> Self {
        Self {
            own_page: true,
            method: "GET".to_string(),
            path: path.to_string(),
            query: query
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            host: "192.168.0.5".to_string(),
        }
    }

    /// A request from the method and the URI as the server gives it (`/ui/set?i=1&v=a%20b`).
    pub fn from_uri(method: &str, uri: &str) -> Self {
        let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
        Self {
            method: method.to_string(),
            path: path.to_string(),
            query: query
                .split('&')
                .filter(|p| !p.is_empty())
                .map(|p| {
                    let (k, v) = p.split_once('=').unwrap_or((p, ""));
                    (percent_decode(k), percent_decode(v))
                })
                .collect(),
            own_page: false,
            host: String::new(),
        }
    }

    pub fn ws_interval_ms(&self) -> u64 {
        self.arg("wsMs")
            .and_then(|s| s.parse().ok())
            .filter(|ms| (10..=1000).contains(ms))
            .unwrap_or(20)
    }

    fn arg(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// Appends `text` as a JSON string literal.
fn json_string(text: &str, out: &mut Vec<u8>) {
    out.push(b'"');
    for c in text.chars() {
        match c {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            c if (c as u32) < 0x20 => {
                out.extend_from_slice(format!("\\u{:04x}", c as u32).as_bytes())
            }
            c => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out.push(b'"');
}

/// `%XX` and `+` of a query part; bad escapes stay as they are, invalid UTF-8 is replaced.
pub fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => match (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                (Some(h), Some(l)) => {
                    out.push(h << 4 | l);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// An answer to give back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub content_encoding: Option<&'static str>,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    Static(&'static [u8]),
    Layout(Arc<Vec<u8>>),
    Owned(Vec<u8>),
}

impl core::ops::Deref for Body {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Static(b) => b,
            Self::Layout(b) => b,
            Self::Owned(b) => b,
        }
    }
}

impl Response {
    fn new(status: u16, content_type: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            content_type,
            content_encoding: None,
            body: Body::Owned(body.into()),
        }
    }

    /// The body as text (for tests and logs).
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Technical data for the «Система» page, collected by the board glue.
#[derive(Debug, Clone, Default)]
pub struct SystemInfo {
    pub ip: String,
    pub mac: String,
    pub rssi: i32,
    pub uptime_s: u32,
    pub chip: String,
    pub cpu_mhz: u32,
    pub heap_free: u32,
    pub heap_total: u32,
    pub flash_size: u32,
    pub app_size: u32,
    pub app_free: u32,
    pub build: String,
    /// Wi-Fi scan for `/ui/scan`: "?" while it runs, else one `ssid<TAB>rssi` per line (at most
    /// 1800 bytes). The glue starts the scan when it sees [`WebState::scan_wanted`].
    pub scan: String,
}

/// The saved values of the network form, to keep in flash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetSaved {
    /// Hash of the defaults the module gave; saved values are dropped when it changes.
    pub sig: u32,
    pub fields: [String; NET_FIELDS],
}

/// FNV-1a, as the C++ master hashes the layout.
pub fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h = 2166136261u32;
    for &b in bytes {
        h = (h ^ u32::from(b)).wrapping_mul(16777619);
    }
    h
}

fn fnv_fields(fields: &[String]) -> u32 {
    let mut h = 2166136261u32;
    for f in fields {
        for &b in f.as_bytes() {
            h = (h ^ u32::from(b)).wrapping_mul(16777619);
        }
        h = (h ^ 0xFF).wrapping_mul(16777619);
    }
    h
}

/// Arduino `String::toInt`: leading number, 0 if none.
fn to_int(s: &str) -> i32 {
    let s = s.trim_start();
    let b = s.as_bytes();
    let mut end = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
    }
    s[..end]
        .parse::<i64>()
        .unwrap_or(0)
        .clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// Arduino `String::toFloat`: leading number, 0 if none.
fn to_float(s: &str) -> f32 {
    let s = s.trim_start();
    let b = s.as_bytes();
    let digits = |mut i: usize| {
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        i
    };
    let mut end = usize::from(matches!(b.first(), Some(b'+' | b'-')));
    end = digits(end);
    if b.get(end) == Some(&b'.') {
        end = digits(end + 1);
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let mut e = end + 1;
        if matches!(b.get(e), Some(b'+' | b'-')) {
            e += 1;
        }
        let after = digits(e);
        if after > e {
            end = after;
        }
    }
    s[..end].parse::<f32>().unwrap_or(0.0)
}

/// Cuts a text at its first NUL and at `MAX_TEXT` bytes.
fn clip_text(bytes: &[u8]) -> Vec<u8> {
    let n = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let bounded = &bytes[..n.min(MAX_TEXT)];
    let len = core::str::from_utf8(bounded)
        .err()
        .map_or(bounded.len(), |e| e.valid_up_to());
    bounded[..len].to_vec()
}

#[derive(Default)]
struct EventSlot {
    revision: u64,
    last: Option<(u8, u8, u32, Vec<u8>)>,
    json: Vec<u8>,
}

/// Last values sent to one browser. Secret widget text is never copied into this cache.
#[derive(Default)]
pub struct EventCache(Vec<u64>, Option<u64>);

// Independent bounded streams. A client reads by cursor, never drains the shared ring.
// Only explicitly subscribed chart/logger rows are recorded; leases expire after 3 seconds.
const TREND_CAP: usize = 512;
const LOG_CAP: usize = 64;
const STREAM_LEASE_MS: u32 = 3000;

struct StreamRing<T> {
    data: VecDeque<T>,
    next: u64,
    cap: usize,
}
impl<T> StreamRing<T> {
    fn new(cap: usize) -> Self {
        Self {
            data: VecDeque::new(),
            next: 1,
            cap,
        }
    }
    fn push(&mut self, item: T) {
        if self.data.len() == self.cap {
            self.data.pop_front();
        }
        self.data.push_back(item);
        self.next += 1;
    }
    fn reserve(&mut self) -> bool {
        self.data.capacity() >= self.cap
            || self
                .data
                .try_reserve_exact(self.cap - self.data.len())
                .is_ok()
    }
    fn batch(&self, cursor: u64, limit: usize) -> (u64, u64, bool, usize, usize) {
        let first = self.next - self.data.len() as u64;
        let reset = cursor > self.next;
        let start = if cursor == 0 || reset {
            first
        } else {
            cursor.max(first)
        };
        let lost = if cursor == 0 || reset {
            0
        } else {
            first.saturating_sub(cursor)
        };
        let offset = (start - first) as usize;
        let count = limit.min(self.data.len() - offset);
        (start + count as u64, lost, reset, offset, count)
    }
}
struct TrendPoint {
    row: u8,
    ms: u32,
    value: f32,
}
struct LogPoint {
    row: u8,
    ms: u32,
    len: u8,
    text: [u8; MAX_TEXT],
}
struct WebStream {
    trends: StreamRing<TrendPoint>,
    logs: StreamRing<LogPoint>,
    trend_lease: [Option<u32>; MAX_WIDGETS],
    log_lease: [Option<u32>; MAX_WIDGETS],
    last_trend: [Option<(u32, u32)>; MAX_WIDGETS],
    now: u32,
}
impl WebStream {
    fn new() -> Self {
        Self {
            trends: StreamRing::new(TREND_CAP),
            logs: StreamRing::new(LOG_CAP),
            trend_lease: [None; MAX_WIDGETS],
            log_lease: [None; MAX_WIDGETS],
            last_trend: [None; MAX_WIDGETS],
            now: 0,
        }
    }
    fn active(lease: Option<u32>, now: u32) -> bool {
        lease.is_some_and(|at| now.wrapping_sub(at) <= STREAM_LEASE_MS)
    }
    fn clear(&mut self) {
        self.trends.data.clear();
        self.logs.data.clear();
        self.trend_lease.fill(None);
        self.log_lease.fill(None);
        self.last_trend.fill(None);
    }
    fn number(&mut self, row: usize, value: f32) {
        if !Self::active(self.trend_lease[row], self.now) {
            return;
        }
        if self.last_trend[row]
            .is_some_and(|(ms, bits)| bits == value.to_bits() && self.now.wrapping_sub(ms) < 200)
        {
            return;
        }
        self.last_trend[row] = Some((self.now, value.to_bits()));
        self.trends.push(TrendPoint {
            row: row as u8,
            ms: self.now,
            value,
        });
    }
    fn message(&mut self, row: usize, text: &[u8]) {
        if !Self::active(self.log_lease[row], self.now) || text.is_empty() {
            return;
        }
        let mut bytes = [0; MAX_TEXT];
        bytes[..text.len()].copy_from_slice(text);
        self.logs.push(LogPoint {
            row: row as u8,
            ms: self.now,
            len: text.len() as u8,
            text: bytes,
        });
    }
}

/// The whole state of the page.
pub struct WebState {
    page: &'static [u8],
    page_gzip: bool,
    widgets: Vec<Widget>,
    web_stream: WebStream,
    events: Vec<EventSlot>,
    layout: Arc<Vec<u8>>,
    layout_hash: u32,
    table_hash: Option<u32>,
    saved_hash: Option<u32>,
    password: String,
    mask: i32,
    system: bool,
    complete: bool,
    // network form
    net_on: bool,
    net_item: Option<usize>,
    net_fields: [String; NET_FIELDS],
    net_default_sig: u32,
    net_restored: Option<NetSaved>,
    net_changed: bool,
    net_dirty: bool,
    scan_wanted: bool,
    /// Wrong passwords in a row (the page is on the network: no guessing without limit).
    limiter: crate::netauth::Limiter,
    // FlprogWebUI Client MQTT bridge (active only when MQTT is enabled in the project).
    tag_names: Vec<String>,
    mqtt_base: String,
    mqtt_active: bool,
    mqtt_active_ms: u32,
    mqtt_last_state_ms: u32,
    mqtt_cache: EventCache,
}

impl WebState {
    /// `page` is the HTML of the page (`crab_blocks::device_page()`).
    pub fn new(page: &'static str) -> Self {
        Self::from_bytes(page.as_bytes(), false)
    }

    /// `page_gz` is the gzip-compressed HTML page (`device_page.html.gz`).
    pub fn new_gzip(page_gz: &'static [u8]) -> Self {
        Self::from_bytes(page_gz, true)
    }

    fn from_bytes(page: &'static [u8], page_gzip: bool) -> Self {
        Self {
            page,
            page_gzip,
            widgets: Vec::new(),
            web_stream: WebStream::new(),
            events: Vec::new(),
            layout: Arc::default(),
            layout_hash: 0,
            table_hash: None,
            saved_hash: None,
            password: String::new(),
            mask: 1,
            system: false,
            complete: false,
            net_on: false,
            net_item: None,
            net_fields: Default::default(),
            net_default_sig: 0,
            net_restored: None,
            net_changed: false,
            net_dirty: false,
            scan_wanted: false,
            limiter: Default::default(),
            tag_names: Vec::new(),
            mqtt_base: String::new(),
            mqtt_active: false,
            mqtt_active_ms: 0,
            mqtt_last_state_ms: 0,
            mqtt_cache: EventCache::default(),
        }
    }

    // ---- what the board glue reads ----

    /// The module sent everything (op 17, code 63): the server may start.
    pub fn complete(&self) -> bool {
        self.complete
    }

    /// Interfaces to serve on: bit 1 Wi-Fi, bit 2 Ethernet.
    pub fn interfaces(&self) -> i32 {
        self.mask
    }

    /// The «Система» page (and `/ui/info`) is on.
    pub fn system_page(&self) -> bool {
        self.system
    }

    /// The network form is on (`/ui/net` and `/ui/scan` exist).
    pub fn net_form(&self) -> bool {
        self.net_on
    }

    /// The layout and its hash, to store in flash; `None` when there is no layout.
    pub fn layout_for_save(&self) -> Option<(&[u8], u32)> {
        (!self.layout.is_empty()).then(|| (self.layout.as_slice(), self.layout_hash))
    }

    pub fn model(&self) -> u64 {
        (u64::from(self.layout_hash) << 32) | u64::from(self.table_hash.unwrap_or_default())
    }

    pub fn pending_layout(&self) -> Option<(Arc<Vec<u8>>, u32)> {
        (self.complete && !self.layout.is_empty() && self.saved_hash != Some(self.layout_hash))
            .then(|| (self.layout.clone(), self.layout_hash))
    }

    pub fn mark_saved(&mut self, hash: Option<u32>) {
        self.saved_hash = hash;
    }

    /// Restores the layout kept in flash at start. Refused when the length or the hash do not
    /// fit, or when the module already gave a layout.
    pub fn restore_layout(&mut self, bytes: &[u8], hash: u32) -> bool {
        if !self.layout.is_empty()
            || bytes.is_empty()
            || bytes.len() >= MAX_LAYOUT
            || fnv1a(bytes) != hash
        {
            return false;
        }
        self.layout = Arc::new(bytes.to_vec());
        self.layout_hash = hash;
        self.mark_saved(Some(hash));
        true
    }

    /// Restores the saved network form at start (before the module sends its defaults).
    pub fn restore_net(&mut self, saved: NetSaved) {
        self.net_restored = Some(saved);
    }

    /// The network form values to store, once after each change (`None` if nothing changed).
    pub fn take_net_save(&mut self) -> Option<NetSaved> {
        if !self.net_dirty {
            return None;
        }
        self.net_dirty = false;
        Some(NetSaved {
            sig: self.net_default_sig,
            fields: self.net_fields.clone(),
        })
    }

    /// Requeue the latest settings after a failed flash commit. Do not
    /// overwrite a newer form that arrived while an earlier write ran.
    pub fn retry_net_save(&mut self) {
        self.net_dirty = true;
    }

    /// Values of the network form: ssid, password, dhcp, ip, gateway, subnet, ap ssid, ap
    /// password, mode, ap delay.
    pub fn net_fields(&self) -> &[String; NET_FIELDS] {
        &self.net_fields
    }

    /// The page changed a field since the module last asked (op 23, code 10).
    pub fn net_changed(&self) -> bool {
        self.net_changed
    }

    /// DHCP chosen on the page.
    pub fn net_dhcp(&self) -> bool {
        self.net_fields[2] != "0"
    }

    /// Radio mode on the page: 0 client, 1 access point, 2 both, 3 client, then the point only
    /// without a connection.
    pub fn net_mode(&self) -> i32 {
        to_int(&self.net_fields[8])
    }

    /// Changes with the fields that need the radio or the address to be set again (not the mode
    /// and the delay), like the C++ `wnSign`.
    pub fn net_signature(&self) -> u32 {
        fnv_fields(&self.net_fields[..8])
    }

    /// The page asked for a Wi-Fi scan since the last call (the flag is cleared).
    pub fn scan_wanted(&mut self) -> bool {
        core::mem::take(&mut self.scan_wanted)
    }

    // ---- ops of the `net` import ----

    /// Ops 17, 19..24 of `net(op, a, b, c, d)`; other ops return 0 (they are not the page's).
    #[allow(clippy::too_many_arguments)]
    pub fn net_op(
        &mut self,
        op: i32,
        a: i32,
        b: i32,
        c: i32,
        d: i32,
        mem: &mut Mem,
        now_ms: u32,
    ) -> i32 {
        self.web_stream.now = now_ms;
        let count = self.widgets.len();
        let idx = usize::try_from(a).ok().filter(|&i| i < count);
        match op {
            17 => {
                self.setup(a, b, c, d, mem);
            }
            19 => {
                if let Some(i) = idx {
                    let value = f32::from_bits(b as u32);
                    self.widgets[i].value = value;
                    if self.complete && self.widgets[i].kind == KIND_CHART {
                        self.web_stream.number(i, value);
                    }
                }
            }
            20 => {
                if let Some(i) = idx.filter(|&i| self.widgets[i].has_text()) {
                    if c >= 0 {
                        if let Some(t) = mem.read(b, c, MAX_TEXT) {
                            let text = clip_text(&t);
                            if self.complete && self.widgets[i].text != text {
                                self.web_stream.message(i, &text);
                            }
                            self.widgets[i].text = text;
                        }
                    }
                }
            }
            21 => {
                if let Some(i) = idx {
                    return self.widgets[i].value.to_bits() as i32;
                }
            }
            22 => {
                if let Some(i) = idx.filter(|&i| self.widgets[i].has_text()) {
                    if b >= 0 && c > 0 {
                        let k = self.widgets[i].text.len().min(c as usize - 1);
                        let mut out = self.widgets[i].text[..k].to_vec();
                        out.push(0);
                        if mem.write(b, &out) {
                            return k as i32;
                        }
                    }
                }
            }
            24 => {
                if let Some(i) = idx {
                    self.widgets[i].locked = b == 0;
                }
            }
            23 => return self.net_form_op(a, b, c, mem),
            _ => {}
        }
        0
    }

    fn setup(&mut self, a: i32, b: i32, c: i32, d: i32, mem: &mut Mem) {
        match a {
            1 if c > 0 && (c as usize) < MAX_LAYOUT => {
                if let Some(t) = mem.read(b, c, MAX_LAYOUT).filter(|t| t.len() == c as usize) {
                    self.complete = false;
                    self.web_stream.clear();
                    if self.layout.as_slice() != t {
                        self.widgets.clear();
                    }
                    self.layout_hash = fnv1a(&t);
                    self.layout = Arc::new(t);
                    self.table_hash = None;
                }
            }
            2 if c > 0 && c as usize <= MAX_WIDGETS => {
                let want = c as usize * 16;
                if let Some(t) = mem.read(b, want as i32, want).filter(|t| t.len() == want) {
                    self.complete = false;
                    self.web_stream.clear();
                    self.table_hash = Some(fnv1a(&t));
                    self.load_table(&t);
                }
            }
            3 => {
                self.mask = b & 3;
                self.system = b & 4 != 0;
            }
            4 if c >= 0 => {
                if let Some(t) = mem.read(b, c, usize::MAX) {
                    let t = &t[..t.len().min(64)];
                    let n = t.iter().position(|&x| x == 0).unwrap_or(t.len());
                    self.password = String::from_utf8_lossy(&t[..n]).into_owned();
                }
            }
            5 if c > 0 && c < 700 => {
                if let Some(t) = mem.read(b, c, 700) {
                    self.load_net_defaults(&String::from_utf8_lossy(&t), d);
                }
            }
            6 if c > 0 && c <= 128 => {
                if let Some(t) = mem.read(b, c, 128) {
                    self.mqtt_base = String::from_utf8_lossy(&t).trim_matches('/').to_owned();
                }
            }
            7 if c > 0 && c < 2048 => {
                if let Some(t) = mem.read(b, c, 2048) {
                    self.tag_names = String::from_utf8_lossy(&t)
                        .split('\n')
                        .map(str::to_owned)
                        .collect();
                }
            }
            63 => {
                if self.table_hash.is_none() {
                    self.widgets.clear();
                }
                self.complete = true;
            }
            _ => {}
        }
    }

    /// The widget table, 16 bytes each: kind, rw, dec, reserved, lo, hi, initial (f32 LE).
    fn load_table(&mut self, t: &[u8]) {
        let mut old = core::mem::take(&mut self.widgets);
        for (i, row) in t.chunks_exact(16).enumerate() {
            let f =
                |at: usize| f32::from_le_bytes([row[at], row[at + 1], row[at + 2], row[at + 3]]);
            let mut w = Widget {
                kind: row[0],
                rw: row[1] != 0,
                dec: row[2],
                lo: f(4),
                hi: f(8),
                value: f(12),
                ..Widget::default()
            };
            if w.kind == KIND_CHART {
                let n = usize::from(row[3].clamp(10, 120));
                // The history survives a module reload of the same size.
                match old.get_mut(i).filter(|o| o.hist.len() == n) {
                    Some(o) => {
                        w.hist = core::mem::take(&mut o.hist);
                        w.hpos = o.hpos;
                        w.hfill = o.hfill;
                        w.hlast = o.hlast;
                    }
                    None => w.hist = vec![0.0; n],
                }
                let period = if w.value < 1.0 { 1 } else { w.value as u32 };
                w.hperiod = period.saturating_mul(1000);
                w.value = 0.0;
            }
            self.widgets.push(w);
        }
    }

    /// Ten lines of defaults; saved page values replace them unless the defaults changed.
    fn load_net_defaults(&mut self, text: &str, item: i32) {
        let mut init: [String; NET_FIELDS] = Default::default();
        let mut k = 0;
        let mut cur = String::new();
        for ch in text.chars() {
            if k >= NET_FIELDS {
                break;
            }
            if ch == '\n' {
                init[k] = core::mem::take(&mut cur);
                k += 1;
            } else {
                cur.push(ch);
            }
        }
        if k < NET_FIELDS {
            init[k] = cur;
        }
        let sig = fnv_fields(&init);
        self.net_default_sig = sig;
        self.net_fields = match self.net_restored.take() {
            Some(s) if s.sig == sig => s.fields,
            Some(_) => {
                // The defaults changed (another module): the saved values go.
                self.net_dirty = true;
                init
            }
            None => init,
        };
        self.net_item = usize::try_from(item).ok();
        self.net_on = true;
        self.net_show();
    }

    /// The form text the page shows; passwords are never sent back.
    fn net_show(&mut self) {
        let Some(i) = self.net_item.filter(|&i| i < self.widgets.len()) else {
            return;
        };
        let f = &self.net_fields;
        let t = alloc::format!(
            "{}\n\n{}\n{}\n{}\n{}\n{}\n\n{}\n{}",
            f[0],
            f[2],
            f[3],
            f[4],
            f[5],
            f[6],
            f[8],
            f[9]
        );
        self.widgets[i].text = clip_text(t.as_bytes());
    }

    fn net_form_op(&mut self, a: i32, b: i32, c: i32, mem: &mut Mem) -> i32 {
        match a {
            10 => i32::from(core::mem::take(&mut self.net_changed)),
            11 => i32::from(self.net_dhcp()),
            12 => self.net_mode(),
            0..=9 if b >= 0 && c > 0 => {
                let f = self.net_fields[a as usize].as_bytes();
                let k = f.len().min(c as usize - 1);
                let mut out = f[..k].to_vec();
                out.push(0);
                if mem.write(b, &out) {
                    k as i32
                } else {
                    0
                }
            }
            _ => 0,
        }
    }
}

fn extract_json_field(json: &str, key: &str) -> Option<String> {
    let pat = alloc::format!("\"{key}\"");
    let k = json.find(&pat)?;
    let rest = &json[k + pat.len()..];
    let colon = rest.find(':')?;
    let val = rest[colon + 1..].trim_start();
    if let Some(after_q) = val.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = after_q.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(esc) = chars.next() {
                    out.push(esc);
                }
            } else if c == '"' {
                return Some(out);
            } else {
                out.push(c);
            }
        }
        return Some(out);
    }
    let end = val
        .find([',', '}', ' ', '\t', '\r', '\n'])
        .unwrap_or(val.len());
    Some(val[..end].to_owned())
}

const JSON: &str = "application/json";
const PLAIN: &str = "text/plain";
const HTML: &str = "text/html; charset=utf-8";

/// Escapes a text for a JSON string the way the C++ `webEsc` does (newline, quote, backslash;
/// other control bytes are dropped).
fn json_esc(out: &mut Vec<u8>, s: &[u8]) {
    for &b in s {
        match b {
            b'\n' => out.extend_from_slice(b"\\n"),
            b'"' | b'\\' => out.extend_from_slice(&[b'\\', b]),
            b if b >= 32 => out.push(b),
            _ => {}
        }
    }
}

/// A float with `dec` digits; NaN and infinity become 0 so the JSON stays valid.
fn fmt_num(v: f32, dec: usize) -> String {
    let v = if v.is_finite() { v } else { 0.0 };
    alloc::format!("{v:.dec$}")
}

fn pw_ok(p: &str) -> bool {
    if p.is_empty() {
        return true;
    }
    if p.bytes().any(|b| !(32..=126).contains(&b)) {
        return false;
    }
    match p.len() {
        8..=63 => true,
        64 => p.bytes().all(|b| b.is_ascii_hexdigit()),
        _ => false,
    }
}

fn ssid_ok(s: &str) -> bool {
    s.len() <= 32 && s.bytes().all(|b| b >= 32)
}

impl WebState {
    /// Charts store a point of the shown value once per period. Call it often (each loop).
    pub fn tick(&mut self, now_ms: u32) {
        self.web_stream.now = now_ms;
        for w in &mut self.widgets {
            let n = w.hist.len();
            if n == 0 || (w.hfill > 0 && now_ms.wrapping_sub(w.hlast) < w.hperiod) {
                continue;
            }
            w.hlast = now_ms;
            w.hist[w.hpos] = if w.value.is_finite() { w.value } else { 0.0 };
            w.hpos = (w.hpos + 1) % n;
            w.hfill = (w.hfill + 1).min(n);
        }
    }

    /// Without a password widgets can be controlled, while network settings (`/ui/net`) still need one.
    fn allowed(&mut self, req: &Request, now_ms: u64) -> bool {
        if self.password.is_empty() {
            return req.path != "/ui/net";
        }
        if !self.limiter.allows(now_ms) {
            return false;
        }
        let Some(k) = req.arg("k") else { return false };
        if crate::netauth::same(k.as_bytes(), self.password.as_bytes()) {
            self.limiter.succeeded();
            true
        } else {
            self.limiter.failed(now_ms);
            false
        }
    }

    /// Answers a request of the page. The page itself and `/ping` are public; `/config`, `/state`
    /// and `/set` support external FlprogWebUI clients; `/ui/*` also require the `X-Crab` header.
    pub fn handle(&mut self, req: &Request, sys: &SystemInfo) -> Response {
        if req.path == "/" {
            return self.page_response();
        }
        if req.path == "/ping" {
            if self.layout.is_empty() {
                return Response::new(503, PLAIN, "not ready");
            }
            return Response::new(200, PLAIN, "ESP32-WEBUI");
        }
        let client_api = matches!(req.path.as_str(), "/config" | "/state" | "/set");
        let known = client_api
            || match req.path.as_str() {
                "/ui/layout" | "/ui/state" | "/ui/set" | "/ui/hist" | "/ui/stream" => true,
                "/ui/info" => self.system,
                "/ui/net" | "/ui/scan" => self.net_on,
                _ => false,
            };
        if !known {
            return Response::new(404, PLAIN, "not found");
        }
        if !client_api && !req.own_page {
            return Response::new(403, PLAIN, "foreign");
        }
        if !host_ok(&req.host) {
            return Response::new(403, PLAIN, "host");
        }
        if !self.allowed(req, u64::from(sys.uptime_s) * 1000) {
            return Response::new(403, PLAIN, "auth");
        }
        match req.path.as_str() {
            "/ui/layout" | "/config" => {
                if self.layout.is_empty() {
                    Response::new(200, JSON, "{\"i\":[]}")
                } else {
                    Response {
                        status: 200,
                        content_type: JSON,
                        content_encoding: None,
                        body: Body::Layout(self.layout.clone()),
                    }
                }
            }
            "/ui/state" => self.state_json(),
            "/state" => Response::new(200, JSON, self.state_obj_json()),
            "/ui/set" => self.set(req),
            "/set" => {
                if let (Some(var), Some(val)) = (req.arg("var"), req.arg("value")) {
                    self.apply_var(var, val);
                }
                Response::new(200, PLAIN, "ok")
            }
            "/ui/hist" => self.hist_json(req),
            "/ui/stream" => self.stream_json(req),
            "/ui/net" => self.net_set(req),
            "/ui/scan" => {
                self.scan_wanted = true;
                Response::new(200, PLAIN, sys.scan.clone())
            }
            _ => Response::new(200, JSON, Self::info_json(sys)),
        }
    }

    /// Base MQTT topic for FlprogWebUI Client (`None` when MQTT is not enabled in the project).
    pub fn mqtt_base(&self) -> Option<&str> {
        (!self.mqtt_base.is_empty() && self.complete).then_some(self.mqtt_base.as_str())
    }

    /// Handles an incoming MQTT message on `<base>/sync` or `<base>/set` and returns
    /// `(topic, payload, retain)` publications to enqueue.
    pub fn mqtt_on_message(
        &mut self,
        topic: &str,
        payload: &[u8],
        now_ms: u32,
    ) -> Vec<(String, Vec<u8>, bool)> {
        if self.mqtt_base.is_empty() || !self.complete {
            return Vec::new();
        }
        let mut out = Vec::new();
        let msg = core::str::from_utf8(payload).unwrap_or("").trim();
        if topic.ends_with("/sync") {
            if msg == "off" {
                self.mqtt_active = false;
            } else if msg == "keep" && self.mqtt_wait_ms(now_ms).is_some() {
                self.mqtt_active = true;
                self.mqtt_active_ms = now_ms;
            } else {
                self.mqtt_active = true;
                self.mqtt_active_ms = now_ms;
                let cfg = if self.layout.is_empty() {
                    b"{\"i\":[]}".to_vec()
                } else {
                    self.layout.as_ref().clone()
                };
                out.push((alloc::format!("{}/config", self.mqtt_base), cfg, true));
                self.mqtt_cache = EventCache::default();
                let st = self.mqtt_delta().unwrap_or_else(|| b"{}".to_vec());
                self.mqtt_last_state_ms = now_ms;
                out.push((alloc::format!("{}/state", self.mqtt_base), st, false));
            }
            return out;
        }
        if topic.ends_with("/set") {
            let (var, val) = if msg.starts_with('{') {
                (
                    extract_json_field(msg, "var").unwrap_or_default(),
                    extract_json_field(msg, "value").unwrap_or_default(),
                )
            } else if let Some((a, b)) = msg.split_once('=') {
                (a.trim().to_owned(), b.trim().to_owned())
            } else {
                (String::new(), String::new())
            };
            if !var.is_empty() {
                self.apply_var(&var, &val);
                self.mqtt_active = true;
                self.mqtt_active_ms = now_ms;
                // Acknowledge even a repeated or clamped write without delaying other tags.
                if let Some(i) = self.var_index(&var) {
                    if let Some(rev) = self.mqtt_cache.0.get_mut(i) {
                        *rev = 0;
                    }
                    if let Some(st) = self.mqtt_delta() {
                        out.push((alloc::format!("{}/state", self.mqtt_base), st, false));
                    }
                }
            }
        }
        out
    }

    /// Remaining time until the next sample, or no fast wakeup for an idle page.
    pub fn mqtt_wait_ms(&self, now_ms: u32) -> Option<u32> {
        (self.mqtt_active
            && self.complete
            && !self.mqtt_base.is_empty()
            && now_ms.wrapping_sub(self.mqtt_active_ms) < 15_000)
            .then(|| 50u32.saturating_sub(now_ms.wrapping_sub(self.mqtt_last_state_ms)))
    }

    pub fn mqtt_resync(&mut self) {
        self.mqtt_cache = EventCache::default();
    }

    fn mqtt_delta(&mut self) -> Option<Vec<u8>> {
        let mut cache = core::mem::take(&mut self.mqtt_cache);
        let data = self.values_delta(&mut cache, true);
        self.mqtt_cache = cache;
        data
    }

    pub fn mqtt_poll(&mut self, now_ms: u32) -> Option<(String, Vec<u8>)> {
        if self.mqtt_wait_ms(now_ms) != Some(0) {
            if now_ms.wrapping_sub(self.mqtt_active_ms) >= 15_000 {
                self.mqtt_active = false;
            }
            return None;
        }
        self.mqtt_last_state_ms = now_ms;
        self.mqtt_delta()
            .map(|st| (alloc::format!("{}/state", self.mqtt_base), st))
    }

    fn state_obj_json(&self) -> Vec<u8> {
        let mut o = vec![b'{'];
        for (i, w) in self.widgets.iter().enumerate() {
            if i > 0 {
                o.push(b',');
            }
            Self::tag_key(&self.tag_names, i, &mut o);
            Self::encode_widget(w, &mut o);
        }
        o.push(b'}');
        o
    }

    fn tag_key(names: &[String], i: usize, out: &mut Vec<u8>) {
        out.push(b'"');
        if let Some(name) = names.get(i).filter(|s| !s.is_empty()) {
            json_esc(out, name.as_bytes());
        } else {
            out.extend_from_slice(alloc::format!("w{i}").as_bytes());
        }
        out.extend_from_slice(b"\":");
    }

    fn var_index(&self, var: &str) -> Option<usize> {
        self.tag_names
            .iter()
            .position(|t| t == var)
            .or_else(|| var.strip_prefix('w').and_then(|n| n.parse::<usize>().ok()))
    }

    fn apply_var(&mut self, var: &str, val: &str) {
        let Some(w) = self
            .var_index(var)
            .and_then(|i| self.widgets.get_mut(i))
            .filter(|w| w.rw && !w.locked)
        else {
            return;
        };
        if w.kind >= KIND_TEXT_INPUT && w.kind != KIND_CHART {
            let t: Vec<u8> = val
                .bytes()
                .map(|b| if b == b'\n' || b == b'\r' { b' ' } else { b })
                .collect();
            w.text = clip_text(&t);
        } else if w.kind == KIND_NUMBER {
            let mut f = if val.eq_ignore_ascii_case("true") {
                1.0
            } else if val.eq_ignore_ascii_case("false") {
                0.0
            } else {
                to_float(val)
            };
            if w.hi > w.lo {
                f = f.clamp(w.lo, w.hi);
            }
            w.value = f;
        }
    }

    fn page_response(&self) -> Response {
        if self.layout.len() < 12 {
            return Response::new(
                200,
                HTML,
                "<!DOCTYPE html><meta charset=\"utf-8\"><title>CRAB</title><p>Страница не загружена",
            );
        }
        let mut resp = Response::new(200, HTML, Vec::new());
        resp.body = Body::Static(self.page);
        if self.page_gzip {
            resp.content_encoding = Some("gzip");
        }
        resp
    }

    /// SSE uses the same origin and password policy as the rest of the built-in UI.
    pub fn open_events(&mut self, req: &Request, now_ms: u64) -> bool {
        req.own_page && host_ok(&req.host) && self.allowed(req, now_ms)
    }

    /// WebSocket (`/ui/ws`): same password and host policy as the stream, and the `Origin` of
    /// the page must be the board itself (a socket is not covered by CORS).
    pub fn open_ws(&mut self, req: &Request, origin: &str, now_ms: u64) -> bool {
        let same_site = origin
            .split_once("://")
            .is_some_and(|(_, h)| h.eq_ignore_ascii_case(&req.host));
        same_site && host_ok(&req.host) && self.allowed(req, now_ms)
    }

    /// Answers one text message of an open socket: `<id> <uri>` (`/ui/...` of the page, the
    /// password of the opening request is added). The answer is
    /// `{"id":<id>,"s":<status>,"b":"<body>"}`.
    pub fn ws_message(&mut self, opened: &Request, text: &str, sys: &SystemInfo) -> Vec<u8> {
        let (id, uri) = text.split_once(' ').unwrap_or((text, ""));
        let id: u32 = id.parse().unwrap_or(0);
        let mut req = Request::from_uri("GET", uri);
        req.own_page = true;
        req.host = opened.host.clone();
        if req.arg("k").is_none() {
            if let Some(k) = opened.arg("k") {
                req.query.push(("k".into(), k.to_owned()));
            }
        }
        let r = if !req.path.starts_with("/ui/") || req.path == "/ui/events" || req.path == "/ui/ws"
        {
            Response::new(404, PLAIN, "not found")
        } else {
            self.handle(&req, sys)
        };
        let mut out = format!("{{\"id\":{id},\"s\":{},\"b\":", r.status).into_bytes();
        json_string(&r.text(), &mut out);
        out.push(b'}');
        out
    }

    /// Per-connection sequence and monotonic send time in microseconds since boot.
    pub fn ws_event(mut out: Vec<u8>, seq: u32, tx_us: i64) -> Vec<u8> {
        let prefix = br#"{"ev":"#;
        let n = out.len();
        out.reserve(64);
        out.resize(n + prefix.len(), 0);
        out.copy_within(..n, prefix.len());
        out[..prefix.len()].copy_from_slice(prefix);
        let tail = format!(r#","seq":{seq},"tx_us":{tx_us}}}"#);
        out.extend_from_slice(tail.as_bytes());
        out
    }

    /// Stop an existing stream if the password changes. Unlike a login attempt this
    /// does not reset the rate limiter or count against other clients.
    pub fn events_still_allowed(&self, req: &Request) -> bool {
        crate::netauth::same(
            req.arg("k").unwrap_or_default().as_bytes(),
            self.password.as_bytes(),
        ) || self.password.is_empty()
    }

    /// Encodes only changed widget values. An empty cache gives the initial snapshot.
    pub fn events_delta(&mut self, previous: &mut EventCache) -> Option<Vec<u8>> {
        self.values_delta(previous, false)
    }

    fn values_delta(&mut self, previous: &mut EventCache, named: bool) -> Option<Vec<u8>> {
        if !self.complete {
            return None;
        }
        let changed = previous.1 != Some(self.model());
        if changed {
            previous.0.clear();
            previous.1 = Some(self.model());
        }
        if previous.0.len() != self.widgets.len() {
            previous.0.clear();
            previous.0.resize(self.widgets.len(), 0);
        }
        let mut json = Vec::new();
        self.events
            .resize_with(self.widgets.len(), EventSlot::default);
        for (i, (w, last)) in self.widgets.iter().zip(&mut self.events).enumerate() {
            let numeric = matches!(w.kind, KIND_NUMBER | KIND_CHART);
            let bits = if numeric { w.value.to_bits() } else { 0 };
            let txt = if numeric || w.kind == KIND_SECRET {
                &[][..]
            } else {
                w.text.as_slice()
            };
            if !last
                .last
                .as_ref()
                .is_some_and(|(k, d, b, t)| *k == w.kind && *d == w.dec && *b == bits && t == txt)
            {
                last.last = Some((w.kind, w.dec, bits, txt.to_vec()));
                let mut value = Vec::new();
                Self::encode_widget(w, &mut value);
                if value != last.json {
                    last.json = value;
                    last.revision = last.revision.wrapping_add(1).max(1);
                }
            }
            if previous.0[i] == last.revision {
                continue;
            }
            previous.0[i] = last.revision;
            json.push(if json.is_empty() { b'{' } else { b',' });
            if named {
                Self::tag_key(&self.tag_names, i, &mut json);
            } else {
                json.extend_from_slice(alloc::format!("\"{i}\":").as_bytes());
            }
            json.extend_from_slice(&last.json);
        }
        if named {
            if json.is_empty() {
                return None;
            }
            json.push(b'}');
            return Some(json);
        }
        if json.is_empty() && !changed {
            return None;
        }
        json.push(if json.is_empty() { b'{' } else { b',' });
        json.extend_from_slice(format!(r#""_model":"{}""#, self.model()).as_bytes());
        json.push(b'}');
        Some(json)
    }

    fn encode_widget(w: &Widget, out: &mut Vec<u8>) {
        if w.kind == KIND_NUMBER || w.kind == KIND_CHART {
            out.extend_from_slice(fmt_num(w.value, usize::from(w.dec)).as_bytes());
        } else {
            out.push(b'"');
            if w.kind != KIND_SECRET {
                json_esc(out, &w.text);
            }
            out.push(b'"');
        }
    }

    fn state_json(&self) -> Response {
        let mut o = vec![b'['];
        for (i, w) in self.widgets.iter().enumerate() {
            if i > 0 {
                o.push(b',');
            }
            Self::encode_widget(w, &mut o);
        }
        o.push(b']');
        Response::new(200, JSON, o)
    }

    fn set(&mut self, req: &Request) -> Response {
        if !self.complete || req.arg("model").and_then(|v| v.parse().ok()) != Some(self.model()) {
            return Response::new(409, PLAIN, "stale model");
        }
        if let (Some(i), Some(v)) = (req.arg("i"), req.arg("v")) {
            let Ok(i) = i.parse::<i32>() else {
                return Response::new(400, PLAIN, "index");
            };
            if let Some(w) = usize::try_from(i)
                .ok()
                .and_then(|i| self.widgets.get_mut(i))
                .filter(|w| w.rw && !w.locked)
            {
                if w.kind >= KIND_TEXT_INPUT && w.kind != KIND_CHART {
                    if v.len() > MAX_TEXT || v.contains('\0') {
                        return Response::new(400, PLAIN, "invalid text");
                    }
                    let t: Vec<u8> = v
                        .bytes()
                        .map(|b| if b == b'\n' || b == b'\r' { b' ' } else { b })
                        .collect();
                    w.text = clip_text(&t);
                } else if w.kind == KIND_NUMBER {
                    let mut f = to_float(v);
                    if w.hi > w.lo {
                        f = f.clamp(w.lo, w.hi);
                    }
                    w.value = f;
                }
            }
        }
        Response::new(200, PLAIN, "ok")
    }

    fn stream_json(&mut self, req: &Request) -> Response {
        if !self.complete {
            return Response::new(503, PLAIN, "not ready");
        }
        let arg = |key| {
            req.arg(key)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0)
        };
        let (tm, lm) = (arg("tm") as u32, arg("lm") as u32);
        let stream = &mut self.web_stream;
        if (tm != 0 && !stream.trends.reserve()) || (lm != 0 && !stream.logs.reserve()) {
            return Response::new(503, PLAIN, "stream memory");
        }
        for (i, w) in self.widgets.iter().enumerate() {
            if tm & (1u32 << i) != 0 && w.kind == KIND_CHART {
                if !WebStream::active(stream.trend_lease[i], stream.now) {
                    stream.last_trend[i] = None;
                }
                stream.trend_lease[i] = Some(stream.now);
            }
            if lm & (1u32 << i) != 0 && w.kind == KIND_TEXT {
                stream.log_lease[i] = Some(stream.now);
            }
        }
        let (tn, tl, tr, to, tc) = stream.trends.batch(arg("t"), 128);
        let (ln, ll, lr, lo, lc) = stream.logs.batch(arg("l"), 24);
        let mut out = format!(
            r#"{{"now":{},"t":{},"tlost":{},"treset":{},"l":{},"llost":{},"lreset":{},"more":{},"trend":["#,
            stream.now, tn, tl, tr, ln, ll, lr, tn < stream.trends.next || ln < stream.logs.next
        ).into_bytes();
        for (k, sample) in stream.trends.data.iter().skip(to).take(tc).enumerate() {
            if k > 0 {
                out.push(b',');
            }
            let value = if sample.value.is_finite() {
                sample.value.to_string()
            } else {
                "null".to_owned()
            };
            out.extend_from_slice(format!("[{},{},{}]", sample.row, sample.ms, value).as_bytes());
        }
        out.extend_from_slice(br#"],"log":["#);
        for (k, sample) in stream.logs.data.iter().skip(lo).take(lc).enumerate() {
            if k > 0 {
                out.push(b',');
            }
            out.extend_from_slice(format!("[{},{},", sample.row, sample.ms).as_bytes());
            json_string(
                &String::from_utf8_lossy(&sample.text[..sample.len as usize]),
                &mut out,
            );
            out.push(b']');
        }
        out.extend_from_slice(b"]}");
        Response::new(200, JSON, out)
    }

    fn hist_json(&self, req: &Request) -> Response {
        let mut o = vec![b'['];
        let i = to_int(req.arg("i").unwrap_or(""));
        if let Some(w) = usize::try_from(i)
            .ok()
            .and_then(|i| self.widgets.get(i))
            .filter(|w| !w.hist.is_empty())
        {
            let n = w.hist.len();
            let start = (w.hpos + n - w.hfill) % n;
            for k in 0..w.hfill {
                if k > 0 {
                    o.push(b',');
                }
                o.extend_from_slice(fmt_num(w.hist[(start + k) % n], 2).as_bytes());
            }
        }
        o.push(b']');
        Response::new(200, JSON, o)
    }

    fn net_set(&mut self, req: &Request) -> Response {
        let mut nf: [String; NET_FIELDS] = Default::default();
        for (k, key) in NET_KEYS.iter().enumerate() {
            nf[k] = req.arg(key).unwrap_or("").replace(['\n', '\r'], " ");
        }
        // An empty password keeps the saved one.
        for k in [1, 7] {
            if nf[k].is_empty() {
                nf[k] = self.net_fields[k].clone();
            }
        }
        if !self.net_on || !pw_ok(&nf[1]) || !pw_ok(&nf[7]) || !ssid_ok(&nf[0]) || !ssid_ok(&nf[6])
        {
            return Response::new(400, PLAIN, "bad");
        }
        for (k, new) in nf.iter_mut().enumerate() {
            if *new != self.net_fields[k] {
                self.net_fields[k] = core::mem::take(new);
                self.net_changed = true;
                self.net_dirty = true;
            }
        }
        self.net_show();
        Response::new(200, PLAIN, "ok")
    }

    fn info_json(s: &SystemInfo) -> String {
        let mut o = String::from("{\"ip\":\"");
        let esc = |t: &str| {
            let mut v = Vec::new();
            json_esc(&mut v, t.as_bytes());
            String::from_utf8_lossy(&v).into_owned()
        };
        o += &alloc::format!(
            "{}\",\"mac\":\"{}\",\"rssi\":{},\"up\":{},\"chip\":\"{}\",\"cpu\":{},\"heap\":{},\"heapAll\":{},\"flash\":{},\"sketch\":{},\"free\":{},\"build\":\"{}\"}}",
            esc(&s.ip),
            esc(&s.mac),
            s.rssi,
            s.uptime_s,
            esc(&s.chip),
            s.cpu_mhz,
            s.heap_free,
            s.heap_total,
            s.flash_size,
            s.app_size,
            s.app_free,
            esc(&s.build)
        );
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ws_interval_bounds() {
        assert_eq!(Request::from_uri("GET", "/ui/ws").ws_interval_ms(), 20);
        for (value, expected) in [
            ("10", 10),
            ("33", 33),
            ("1000", 1000),
            ("9", 20),
            ("1001", 20),
            ("bad", 20),
        ] {
            assert_eq!(
                Request::get("/ui/ws", &[("wsMs", value)]).ws_interval_ms(),
                expected
            );
        }
    }

    fn row(kind: u8, rw: u8, dec: u8, points: u8, lo: f32, hi: f32, init: f32) -> Vec<u8> {
        let mut r = vec![kind, rw, dec, points];
        for x in [lo, hi, init] {
            r.extend_from_slice(&x.to_le_bytes());
        }
        r
    }

    /// Widgets: 0 number rw 0..10, 1 text shown, 2 text input, 3 secret, 4 chart (10 points, 1 s).
    fn board(password: &str, net: bool) -> WebState {
        let mut ram = vec![0u8; 2048];
        let table = [
            row(0, 1, 1, 0, 0.0, 10.0, 2.5),
            row(1, 0, 0, 0, 0.0, 0.0, 0.0),
            row(2, 1, 0, 0, 0.0, 0.0, 0.0),
            row(3, 1, 0, 0, 0.0, 0.0, 0.0),
            row(4, 0, 1, 10, 0.0, 0.0, 1.0),
            row(1, 1, 0, 0, 0.0, 0.0, 0.0),
        ]
        .concat();
        ram[0..table.len()].copy_from_slice(&table);
        let layout = b"{\"t\":\"x\",\"p\":\"a\",\"y\":1,\"i\":[]}";
        ram[200..200 + layout.len()].copy_from_slice(layout);
        ram[300..300 + password.len()].copy_from_slice(password.as_bytes());
        let defaults = b"home\nsecret12\n1\n\n\n\n\n\n0\n30";
        ram[400..400 + defaults.len()].copy_from_slice(defaults);
        let mut w = WebState::new("<html>PAGE</html>");
        let mut mem = Mem::new(Some(&mut ram));
        w.net_op(17, 1, 200, layout.len() as i32, 0, &mut mem, 0);
        w.net_op(17, 2, 0, 6, 0, &mut mem, 0);
        w.net_op(17, 3, 7, 0, 0, &mut mem, 0);
        w.net_op(17, 4, 300, password.len() as i32, 0, &mut mem, 0);
        if net {
            w.net_op(17, 5, 400, defaults.len() as i32, 5, &mut mem, 0);
        }
        w.net_op(17, 63, 0, 0, 0, &mut mem, 0);
        w
    }

    /// A request of the page; a board with the password "tw" gets it added.
    fn get(w: &mut WebState, path: &str, q: &[(&str, &str)]) -> Response {
        let mut q = q.to_vec();
        let model = w.model().to_string();
        if path == "/ui/set" {
            q.push(("model", &model));
        }
        if w.password == "tw" && !q.iter().any(|(k, _)| *k == "k") {
            q.push(("k", "tw"));
        }
        w.handle(&Request::get(path, &q), &SystemInfo::default())
    }

    #[test]
    fn stale_model_and_persistence() {
        let mut w = board("", false);
        let old = w.model();
        let (_, hash) = w.pending_layout().unwrap();
        assert!(w.pending_layout().is_some());
        w.mark_saved(Some(hash));
        assert!(w.pending_layout().is_none());
        w.mark_saved(None);
        assert!(w.pending_layout().is_some());
        let mut cache = EventCache::default();
        w.events_delta(&mut cache).unwrap();
        let mut table = [0u8; 16];
        table[1] = 1;
        w.net_op(17, 2, 0, 1, 0, &mut Mem::new(Some(&mut table)), 0);
        assert!(w.events_delta(&mut cache).is_none());
        w.net_op(17, 63, 0, 0, 0, &mut Mem::new(None), 0);
        assert!(w.events_delta(&mut cache).is_some());
        for suffix in [String::new(), format!("&model={old}")] {
            let mut req = Request::from_uri("GET", &format!("/ui/set?i=0&v=1{suffix}"));
            req.own_page = true;
            req.host = "board.local".into();
            assert_eq!(w.handle(&req, &SystemInfo::default()).status, 409);
            assert_eq!(w.widgets[0].value, 0.0);
        }
        assert_eq!(
            clip_text(format!("{}я", "a".repeat(127)).as_bytes()).len(),
            127
        );
        assert!(matches!(w.page_response().body, Body::Static(_)));
    }

    #[test]
    fn requests_from_another_site_are_refused() {
        let mut w = board("tw", false);
        let set = Request::from_uri("GET", "/ui/set?i=0&v=1");
        let r = w.handle(&set, &SystemInfo::default());
        assert_eq!((r.status, r.text().as_str()), (403, "foreign"));
        assert_eq!(
            get(&mut w, "/ui/set", &[("i", "0"), ("v", "1")]).status,
            200
        );
        let page = Request::from_uri("GET", "/");
        assert_eq!(w.handle(&page, &SystemInfo::default()).status, 200);
    }

    #[test]
    fn events_check_origin_and_password_and_never_send_secrets() {
        let mut w = board("tw", false);
        let valid = Request::get("/ui/events", &[("k", "tw")]);
        assert!(w.open_events(&valid, 0));
        let mut foreign = valid.clone();
        foreign.host = "example.org".into();
        assert!(!w.open_events(&foreign, 0));
        foreign = valid.clone();
        foreign.own_page = false;
        assert!(!w.open_events(&foreign, 0));
        assert!(!w.open_events(&Request::get("/ui/events", &[("k", "bad")]), 0));
        let mut state = EventCache::default();
        assert!(w.events_delta(&mut state).is_some());
        assert_eq!(w.events_delta(&mut state), None);
        w.widgets[0].value = 5.5;
        let secret = w
            .widgets
            .iter_mut()
            .find(|x| x.kind == KIND_SECRET)
            .unwrap();
        secret.text = b"not published".to_vec();
        assert_eq!(
            w.events_delta(&mut state).unwrap(),
            format!(r#"{{"0":5.5,"_model":"{}"}}"#, w.model()).as_bytes()
        );
        assert_eq!(w.events_delta(&mut state), None);
        w.password = "new".into();
        assert!(!w.events_still_allowed(&valid));
    }

    #[test]
    fn websocket_checks_origin_and_password_and_answers_ui_calls() {
        let mut w = board("tw", false);
        let open = Request::get("/ui/ws", &[("k", "tw")]);
        assert!(w.open_ws(&open, "http://192.168.0.5", 0));
        assert!(!w.open_ws(&open, "http://example.org", 0));
        assert!(!w.open_ws(&open, "", 0));
        assert!(!w.open_ws(
            &Request::get("/ui/ws", &[("k", "bad")]),
            "http://192.168.0.5",
            0
        ));
        let sys = SystemInfo::default();
        let a = String::from_utf8(w.ws_message(
            &open,
            &format!("7 /ui/set?i=0&v=1&model={}", w.model()),
            &sys,
        ))
        .unwrap();
        assert!(a.starts_with(r#"{"id":7,"s":200,"b":"#), "{a}");
        let a = String::from_utf8(w.ws_message(&open, "8 /ui/state", &sys)).unwrap();
        assert!(
            a.starts_with(r#"{"id":8,"s":200,"b":"["#) && a.contains(r#"\"\""#),
            "{a}"
        );
        // only the page calls, never the external client API or the stream itself
        for bad in ["9 /state", "9 /ui/events", "9 /ui/ws", "9 "] {
            let a = String::from_utf8(w.ws_message(&open, bad, &sys)).unwrap();
            assert!(a.contains(r#""s":404"#), "{bad}: {a}");
        }
        // the password of the opening request is used; a changed password stops the calls
        w.password = "new".into();
        let a = String::from_utf8(w.ws_message(&open, "1 /ui/state", &sys)).unwrap();
        assert!(a.contains(r#""s":403"#), "{a}");
        let mut cache = EventCache::default();
        let delta = w.events_delta(&mut cache).unwrap();
        let mut second = EventCache::default();
        assert_eq!(w.events_delta(&mut second).unwrap(), delta);
        let first = String::from_utf8(WebState::ws_event(delta, 7, 5_000_000_001)).unwrap();
        assert!(
            first.starts_with(r#"{"ev":{"#) && first.ends_with(r#"},"seq":7,"tx_us":5000000001}"#),
            "{first}"
        );
        assert!(w.events_delta(&mut cache).is_none());
        let mut out = Vec::new();
        json_string("a\"b\\c\n\u{1}я", &mut out);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\"a\\\"b\\\\c\\n\\u0001я\""
        );
    }

    #[test]
    fn page_is_public_and_state_needs_password() {
        let mut w = board("pw", false);
        assert!(w.complete());
        assert_eq!(w.interfaces(), 3);
        assert!(w.system_page());
        assert_eq!(get(&mut w, "/", &[]).text(), "<html>PAGE</html>");
        let r = get(&mut w, "/ui/state", &[]);
        assert_eq!((r.status, r.text().as_str()), (403, "auth"));
        assert_eq!(get(&mut w, "/ui/state", &[("k", "bad")]).status, 403);
        assert_eq!(
            get(&mut w, "/ui/set", &[("i", "0"), ("v", "1")]).status,
            403
        );
        assert_eq!(get(&mut w, "/ui/layout", &[("k", "pw")]).status, 200);
        let r = get(&mut w, "/ui/state", &[("k", "pw")]);
        assert_eq!(r.text(), "[2.5,\"\",\"\",\"\",0.0,\"\"]");
        assert_eq!(get(&mut w, "/nope", &[]).status, 404);
        assert_eq!(get(&mut w, "/ui/net", &[("k", "pw")]).status, 404);
    }

    #[test]
    fn empty_password_allows_widget_writes_but_not_net() {
        let mut w = board("", true);
        assert_eq!(get(&mut w, "/ui/state", &[]).status, 200);
        assert_eq!(get(&mut w, "/ui/layout", &[]).status, 200);
        assert_eq!(get(&mut w, "/ui/info", &[]).status, 200);
        let r = get(&mut w, "/ui/set", &[("i", "0"), ("v", "1")]);
        assert_eq!((r.status, r.text().as_str()), (200, "ok"));
        assert_eq!(get(&mut w, "/ui/net", &[("n", "0")]).status, 403);
    }

    #[test]
    fn foreign_host_is_refused() {
        let mut w = board("pw", false);
        for (host, status) in [
            ("192.168.4.1:80", 200),
            ("crab.local", 200),
            ("Crab.LOCAL:80", 200),
            ("evil.example.com", 403),
            ("evil.example.com:80", 403),
            ("", 403),
        ] {
            let mut req = Request::get("/ui/state", &[("k", "pw")]);
            req.host = host.to_string();
            let r = w.handle(&req, &SystemInfo::default());
            assert_eq!(r.status, status, "{host}");
        }
    }

    #[test]
    fn wrong_passwords_lock_the_page() {
        let mut w = board("pw", false);
        for _ in 0..crate::netauth::MAX_FAILURES {
            assert_eq!(get(&mut w, "/ui/state", &[("k", "bad")]).status, 403);
        }
        // locked: even the right password is refused, until the lock is over
        assert_eq!(get(&mut w, "/ui/state", &[("k", "pw")]).status, 403);
        let later = SystemInfo {
            uptime_s: 24 * 3600,
            ..Default::default()
        };
        let r = w.handle(&Request::get("/ui/state", &[("k", "pw")]), &later);
        assert_eq!(r.status, 200);
    }

    #[test]
    fn no_password_and_missing_layout() {
        let mut w = WebState::new("PAGE");
        assert!(get(&mut w, "/", &[])
            .text()
            .contains("Страница не загружена"));
        assert_eq!(get(&mut w, "/ui/layout", &[]).text(), "{\"i\":[]}");
        assert_eq!(get(&mut w, "/ui/state", &[]).text(), "[]");
    }

    #[test]
    fn show_and_read_values() {
        let mut w = board("tw", false);
        let mut ram = vec![0u8; 64];
        ram[0..5].copy_from_slice(b"hello");
        let mut mem = Mem::new(Some(&mut ram));
        w.net_op(19, 0, 3.25f32.to_bits() as i32, 0, 0, &mut mem, 0);
        w.net_op(20, 1, 0, 5, 0, &mut mem, 0);
        assert_eq!(
            get(&mut w, "/ui/state", &[]).text(),
            "[3.2,\"hello\",\"\",\"\",0.0,\"\"]"
        );
        // page writes: number is clamped, text has no line breaks, locked widgets refuse
        get(&mut w, "/ui/set", &[("i", "0"), ("v", "99")]);
        get(&mut w, "/ui/set", &[("i", "2"), ("v", "a\nb")]);
        get(&mut w, "/ui/set", &[("i", "3"), ("v", "topsecret")]);
        get(&mut w, "/ui/set", &[("i", "1"), ("v", "no")]);
        assert_eq!(
            f32::from_bits(w.net_op(21, 0, 0, 0, 0, &mut mem, 0) as u32),
            10.0
        );
        assert_eq!(w.net_op(22, 2, 10, 32, 0, &mut mem, 0), 3);
        assert_eq!(&mem.bytes().unwrap()[10..14], b"a b\0");
        assert_eq!(w.net_op(22, 3, 20, 5, 0, &mut mem, 0), 4);
        assert_eq!(&mem.bytes().unwrap()[20..25], b"tops\0");
        assert_eq!(w.net_op(22, 1, 30, 8, 0, &mut mem, 0), 5);
        let s = get(&mut w, "/ui/state", &[]).text();
        assert!(s.contains("\"a b\"") && s.contains("\"\",0.0"));
        w.net_op(24, 2, 0, 0, 0, &mut mem, 0);
        get(&mut w, "/ui/set", &[("i", "2"), ("v", "x")]);
        assert_eq!(w.net_op(22, 2, 10, 32, 0, &mut mem, 0), 3);
    }

    #[test]
    fn escapes_text() {
        let mut w = board("tw", false);
        let mut ram = *b"a\"b\\c\nd";
        let mut mem = Mem::new(Some(&mut ram));
        w.net_op(20, 1, 0, 7, 0, &mut mem, 0);
        assert!(get(&mut w, "/ui/state", &[])
            .text()
            .contains("\"a\\\"b\\\\c\\nd\""));
    }

    #[test]
    fn stream_triangle_and_log_batches_keep_every_change() {
        let mut w = board("", false);
        let mut ram = *b"AB";
        let mut mem = Mem::new(Some(&mut ram));
        let q = [("tm", "16"), ("lm", "2"), ("t", "1"), ("l", "1")];
        assert_eq!(get(&mut w, "/ui/stream", &q).status, 200);
        for ms in 0..1000u32 {
            let step = ms / 20;
            let v = if step % 20 < 10 {
                step % 10
            } else {
                10 - step % 10
            };
            w.net_op(19, 4, (v as f32).to_bits() as i32, 0, 0, &mut mem, ms);
        }
        w.net_op(20, 1, 0, 1, 0, &mut mem, 1000);
        w.net_op(20, 1, 1, 1, 0, &mut mem, 1001);
        w.net_op(20, 1, 1, 1, 0, &mut mem, 1002);
        w.net_op(20, 1, 0, 0, 0, &mut mem, 1003);
        w.net_op(20, 1, 1, 1, 0, &mut mem, 1004);
        assert_eq!(w.web_stream.trends.data.len(), 50);
        assert_eq!(w.web_stream.logs.data.len(), 3);
        let reply = get(&mut w, "/ui/stream", &q).text();
        assert!(reply.contains(r#"[4,20,1],[4,40,2]"#));
        assert!(reply.contains(r#"[1,1000,"A"],[1,1001,"B"],[1,1004,"B"]"#));
        assert_eq!(reply, get(&mut w, "/ui/stream", &q).text());
        let next = get(
            &mut w,
            "/ui/stream",
            &[("tm", "16"), ("lm", "2"), ("t", "51"), ("l", "4")],
        )
        .text();
        assert!(next.contains(r#""trend":[],"log":[]"#));
    }

    #[test]
    fn stream_ring_reports_overflow_and_batches_without_draining() {
        let mut ring = StreamRing::new(4);
        assert!(ring.reserve());
        for n in 0..7 {
            ring.push(n);
        }
        assert_eq!(ring.batch(1, 2), (6, 3, false, 0, 2));
        assert_eq!(ring.batch(6, 2), (8, 0, false, 2, 2));
        assert_eq!(ring.batch(100, 2), (6, 0, true, 0, 2));
    }

    #[test]
    fn stream_captures_only_leased_widgets() {
        let mut w = board("", false);
        let mut ram = [0u8; 1];
        let mut mem = Mem::new(Some(&mut ram));
        w.net_op(19, 4, 1f32.to_bits() as i32, 0, 0, &mut mem, 0);
        assert!(w.web_stream.trends.data.is_empty());
        get(&mut w, "/ui/stream", &[("tm", "16")]);
        w.net_op(19, 4, 2f32.to_bits() as i32, 0, 0, &mut mem, 1);
        w.net_op(19, 4, 3f32.to_bits() as i32, 0, 0, &mut mem, 3001);
        assert_eq!(w.web_stream.trends.data.len(), 1);
        assert_eq!(w.web_stream.logs.data.capacity(), 0);
    }

    #[test]
    fn chart_sampling_and_history() {
        let mut w = board("tw", false);
        let mut ram = vec![0u8; 8];
        let mut mem = Mem::new(Some(&mut ram));
        let hist = |w: &mut WebState| get(w, "/ui/hist", &[("i", "4")]).text();
        assert_eq!(hist(&mut w), "[]");
        for s in 0..13u32 {
            w.net_op(19, 4, (s as f32).to_bits() as i32, 0, 0, &mut mem, 0);
            w.tick(s * 1000);
            w.tick(s * 1000 + 400); // the same period: no second point
            if s == 2 {
                assert_eq!(hist(&mut w), "[0.00,1.00,2.00]");
            }
        }
        // 10 points kept, oldest first
        assert_eq!(
            hist(&mut w),
            "[3.00,4.00,5.00,6.00,7.00,8.00,9.00,10.00,11.00,12.00]"
        );
        assert_eq!(get(&mut w, "/ui/hist", &[("i", "0")]).text(), "[]");
        assert_eq!(get(&mut w, "/ui/hist", &[]).text(), "[]");
        // a module reload of the same size keeps the history
        let table = [[0u8; 64].to_vec(), row(4, 0, 1, 10, 0.0, 0.0, 1.0)].concat();
        let mut ram2 = vec![0u8; 80];
        ram2.copy_from_slice(&table);
        let mut m2 = Mem::new(Some(&mut ram2));
        w.net_op(17, 2, 0, 5, 0, &mut m2, 0);
        assert!(hist(&mut w).ends_with("12.00]"));
    }

    #[test]
    fn layout_persistence() {
        let mut w = board("tw", false);
        let (bytes, hash) = w.layout_for_save().unwrap();
        let (bytes, hash) = (bytes.to_vec(), hash);
        let mut fresh = WebState::new("P");
        assert!(!fresh.restore_layout(&bytes, hash ^ 1));
        assert!(fresh.restore_layout(&bytes, hash));
        assert!(!fresh.restore_layout(&bytes, hash));
        assert_eq!(get(&mut fresh, "/ui/layout", &[]).body.as_ref(), bytes);
        assert_eq!(get(&mut w, "/ui/layout", &[]).body.as_ref(), bytes);
    }

    #[test]
    fn system_info() {
        let mut w = board("", false);
        let sys = SystemInfo {
            ip: "1.2.3.4".into(),
            chip: "ESP32".into(),
            uptime_s: 5,
            ..SystemInfo::default()
        };
        let r = w.handle(&Request::get("/ui/info", &[]), &sys).text();
        assert!(r.starts_with(
            "{\"ip\":\"1.2.3.4\",\"mac\":\"\",\"rssi\":0,\"up\":5,\"chip\":\"ESP32\""
        ));
        assert!(r.contains("\"heapAll\":0") && r.ends_with("\"build\":\"\"}"));
    }

    #[test]
    fn network_form_round_trip() {
        let mut w = board("tw", true);
        assert!(w.net_form());
        // text the page sees: no passwords
        let s = get(&mut w, "/ui/state", &[]).text();
        assert!(s.contains("\"home\\n\\n1\\n\\n\\n\\n\\n\\n0\\n30\""), "{s}");
        let ok = [
            ("s", "net2"),
            ("p", ""),
            ("d", "0"),
            ("i", "10.0.0.5"),
            ("g", "10.0.0.1"),
            ("m", "255.0.0.0"),
            ("a", "ap"),
            ("b", "12345678"),
            ("o", "3"),
            ("w", "20"),
        ];
        assert_eq!(get(&mut w, "/ui/net", &[("p", "short")]).status, 400);
        assert_eq!(
            get(&mut w, "/ui/net", &[("s", &"x".repeat(33))]).status,
            400
        );
        // empty password keeps the saved one
        let sig = w.net_signature();
        let r = get(&mut w, "/ui/net", &ok);
        assert_eq!(r.text(), "ok");
        assert_ne!(sig, w.net_signature());
        assert_eq!(w.net_fields()[1], "secret12");
        assert_eq!(w.net_fields()[7], "12345678");
        assert!(!w.net_dhcp());
        assert_eq!(w.net_mode(), 3);
        // module side (op 23)
        let mut ram = vec![0u8; 64];
        let mut mem = Mem::new(Some(&mut ram));
        assert_eq!(w.net_op(23, 0, 0, 16, 0, &mut mem, 0), 4);
        assert_eq!(&mem.bytes().unwrap()[0..5], b"net2\0");
        assert_eq!(w.net_op(23, 3, 8, 4, 0, &mut mem, 0), 3);
        assert_eq!(&mem.bytes().unwrap()[8..12], b"10.\0");
        assert_eq!(
            (
                w.net_op(23, 11, 0, 0, 0, &mut mem, 0),
                w.net_op(23, 12, 0, 0, 0, &mut mem, 0)
            ),
            (0, 3)
        );
        assert_eq!(w.net_op(23, 10, 0, 0, 0, &mut mem, 0), 1);
        assert_eq!(w.net_op(23, 10, 0, 0, 0, &mut mem, 0), 0);
        // an unchanged save does not flag again
        get(&mut w, "/ui/net", &ok);
        assert_eq!(w.net_op(23, 10, 0, 0, 0, &mut mem, 0), 0);
        // persistence: same defaults keep the saved values, other defaults drop them
        let saved = w.take_net_save().unwrap();
        assert!(w.take_net_save().is_none());
        // A failed persistence attempt requeues the newest form, not the
        // previous snapshot that may have raced with an accepted edit.
        assert_eq!(get(&mut w, "/ui/net", &[("s", "newest")]).status, 200);
        w.retry_net_save();
        let newest = w.take_net_save().unwrap();
        assert_eq!(newest.fields[0], "newest");
        assert!(w.take_net_save().is_none());
        let mut again = board("tw", false);
        let n = 25;
        again.restore_net(saved.clone());
        let mut ram = *b"home\nsecret12\n1\n\n\n\n\n\n0\n30";
        let mut mem = Mem::new(Some(&mut ram));
        again.net_op(2, 0, 0, 0, 0, &mut mem, 0);
        again.net_op(17, 5, 0, n, 5, &mut mem, 0);
        assert_eq!(again.net_fields(), &saved.fields);
        let mut other = board("tw", false);
        other.restore_net(saved);
        let mut ram = *b"other\nsecret12\n1\n\n\n\n\n\n0\n30";
        let mut mem = Mem::new(Some(&mut ram));
        other.net_op(17, 5, 0, 26, 5, &mut mem, 0);
        assert_eq!(other.net_fields()[0], "other");
        assert!(other.take_net_save().is_some());
    }

    #[test]
    fn scan_route() {
        let mut w = board("", true);
        let sys = SystemInfo {
            scan: "?".into(),
            ..SystemInfo::default()
        };
        assert_eq!(w.handle(&Request::get("/ui/scan", &[]), &sys).text(), "?");
        assert!(w.scan_wanted());
        assert!(!w.scan_wanted());
    }

    #[test]
    fn setup_table_and_show_number() {
        let mut ram = vec![0u8; 256];
        let table = [
            row(0, 1, 1, 0, 0.0, 10.0, 2.5),
            row(1, 0, 0, 0, 0.0, 0.0, 0.0),
        ]
        .concat();
        ram[64..64 + 32].copy_from_slice(&table);
        let mut w = WebState::new("<html>");
        let mut mem = Mem::new(Some(&mut ram));
        w.net_op(17, 2, 64, 2, 0, &mut mem, 0);
        assert_eq!(
            f32::from_bits(w.net_op(21, 0, 0, 0, 0, &mut mem, 0) as u32),
            2.5
        );
        w.net_op(19, 0, 7.0f32.to_bits() as i32, 0, 0, &mut mem, 0);
        assert_eq!(
            f32::from_bits(w.net_op(21, 0, 0, 0, 0, &mut mem, 0) as u32),
            7.0
        );
    }

    #[test]
    fn uri_query_is_decoded() {
        let r = Request::from_uri("GET", "/ui/set?i=3&v=a%20b+c%D0%96&k=");
        assert_eq!(r.path, "/ui/set");
        assert_eq!(r.arg("i"), Some("3"));
        assert_eq!(r.arg("v"), Some("a b cЖ"));
        assert_eq!(r.arg("k"), Some(""));
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(Request::from_uri("GET", "/").query.len(), 0);
    }

    #[test]
    fn flprog_webui_http_ping_config_state_and_set() {
        let mut w = WebState::new("<html>");
        let mut ram = vec![0u8; 512];
        let layout = br#"{"version":1,"title":"Test"}"#;
        ram[0..layout.len()].copy_from_slice(layout);
        let tbl = row(0, 1, 1, 0, 0.0, 100.0, 42.0);
        ram[128..144].copy_from_slice(&tbl);
        let tags = b"temp_sp";
        ram[256..256 + tags.len()].copy_from_slice(tags);
        let mut mem = Mem::new(Some(&mut ram));
        w.net_op(17, 1, 0, layout.len() as i32, 0, &mut mem, 0);
        w.net_op(17, 2, 128, 1, 0, &mut mem, 0);
        w.net_op(17, 7, 256, tags.len() as i32, 0, &mut mem, 0);
        w.net_op(17, 63, 0, 0, 0, &mut mem, 0);

        let sys = SystemInfo::default();
        let req = |uri: &str| {
            let mut r = Request::from_uri("GET", uri);
            r.host = "192.168.1.10".into();
            r
        };
        assert_eq!(
            w.handle(&Request::from_uri("GET", "/ping"), &sys).text(),
            "ESP32-WEBUI"
        );
        assert_eq!(
            w.handle(&req("/config"), &sys).text(),
            r#"{"version":1,"title":"Test"}"#
        );
        assert_eq!(w.handle(&req("/state"), &sys).text(), r#"{"temp_sp":42.0}"#);
        assert_eq!(
            w.handle(&req("/set?var=temp_sp&value=55"), &sys).text(),
            "ok"
        );
        assert_eq!(w.handle(&req("/state"), &sys).text(), r#"{"temp_sp":55.0}"#);
    }

    #[test]
    fn mqtt_batches_named_deltas_and_keeps_browser_revisions_independent() {
        let mut w = WebState::new("<html>");
        w.complete = true;
        w.mqtt_base = "panel".into();
        w.widgets = vec![
            Widget {
                rw: true,
                ..Default::default()
            },
            Widget {
                kind: KIND_TEXT,
                text: b"ok".to_vec(),
                ..Default::default()
            },
            Widget {
                kind: KIND_SECRET,
                text: b"hidden".to_vec(),
                ..Default::default()
            },
        ];
        w.tag_names = vec!["pump".into(), "msg".into()];
        let mut ws = EventCache::default();
        let start = u32::MAX - 25;
        let sync = w.mqtt_on_message("panel/sync", b"all", start);
        assert_eq!(sync[1].1, br#"{"pump":0,"msg":"ok","w2":""}"#);
        assert!(w.events_delta(&mut ws).is_some());
        w.widgets[0].value = 1.0;
        assert_eq!(w.mqtt_wait_ms(23), Some(1));
        assert!(w.mqtt_poll(23).is_none());
        w.widgets[0].value = 2.0;
        assert_eq!(w.mqtt_poll(24).unwrap().1, br#"{"pump":2}"#);
        assert!(w.events_delta(&mut ws).is_some());
        w.widgets[2].text = b"changed".to_vec();
        assert!(w.mqtt_poll(74).is_none());
        w.widgets[1].text = b"new".to_vec();
        assert!(w.events_delta(&mut ws).is_some());
        assert_eq!(w.mqtt_poll(124).unwrap().1, br#"{"msg":"new"}"#);
        for now in [125, 126] {
            let ack = w.mqtt_on_message("panel/set", b"pump=3", now);
            assert_eq!(ack[0].1, br#"{"pump":3}"#);
        }
        assert!(w.mqtt_poll(174).is_none());
        w.mqtt_resync();
        assert_eq!(w.mqtt_poll(224).unwrap().1, w.state_obj_json());
        w.mqtt_on_message("panel/sync", b"off", 240);
        assert_eq!(w.mqtt_wait_ms(300), None);
        let sync = w.mqtt_on_message("panel/sync", b"keep", 310);
        assert_eq!(sync[1].1, w.state_obj_json());
        assert!(w.mqtt_poll(15_310).is_none());
        assert_eq!(w.mqtt_wait_ms(15_310), None);
    }

    #[test]
    fn flprog_webui_mqtt_sync_set_and_timeout() {
        let mut w = WebState::new("<html>");
        let mut ram = vec![0u8; 512];
        let layout = br#"{"version":1,"title":"MQTT"}"#;
        ram[0..layout.len()].copy_from_slice(layout);
        let tbl = row(0, 1, 0, 0, 0.0, 1.0, 0.0);
        ram[128..144].copy_from_slice(&tbl);
        let tags = b"pump";
        ram[256..256 + tags.len()].copy_from_slice(tags);
        let base = b"flprog/webui/esp1";
        ram[300..300 + base.len()].copy_from_slice(base);
        let mut mem = Mem::new(Some(&mut ram));
        w.net_op(17, 1, 0, layout.len() as i32, 0, &mut mem, 0);
        w.net_op(17, 2, 128, 1, 0, &mut mem, 0);
        w.net_op(17, 7, 256, tags.len() as i32, 0, &mut mem, 0);
        w.net_op(17, 63, 0, 0, 0, &mut mem, 0);
        assert_eq!(w.mqtt_base(), None);

        w.net_op(17, 6, 300, base.len() as i32, 0, &mut mem, 0);
        assert_eq!(w.mqtt_base(), Some("flprog/webui/esp1"));

        let pubs = w.mqtt_on_message("flprog/webui/esp1/sync", b"all", 1000);
        assert_eq!(pubs.len(), 2);
        assert_eq!(pubs[0].0, "flprog/webui/esp1/config");
        assert!(pubs[0].2);
        assert_eq!(pubs[1].0, "flprog/webui/esp1/state");
        assert_eq!(pubs[1].1, br#"{"pump":0}"#);

        let pubs = w.mqtt_on_message(
            "flprog/webui/esp1/set",
            br#"{"var":"pump","value":"1"}"#,
            1200,
        );
        assert_eq!(pubs.len(), 1);
        assert_eq!(pubs[0].1, br#"{"pump":1}"#);

        // Inactive after 15s without sync/set
        assert!(w.mqtt_poll(16_300).is_none());
    }
}
