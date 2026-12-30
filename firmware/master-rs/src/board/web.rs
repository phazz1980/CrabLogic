//! The web page of the device (`net` ops 17–24, `crab_master_rs::web` tested on the PC): an
//! ESP-IDF HTTP server on port 80 serves the page of the editor and its `/ui/...` calls; the layout
//! and the saved network form live in NVS (namespace `crab_web`), as in the C++ master.

use crab_kernel::host::Mem;
use crab_master_rs::web::{EventCache, NetSaved, Request, SystemInfo, WebState, NET_FIELDS};
use esp_idf_svc::handle::RawHandle;
use esp_idf_svc::http::server::{Configuration, EspHttpServer};
use esp_idf_svc::http::Method;
use esp_idf_svc::io::Write;
use esp_idf_svc::sys;
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use super::spin::{Guard, Spin};
use std::time::{Duration, Instant};

const PAGE_GZ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/device_page.html.gz"));
const TICK: Duration = Duration::from_millis(100);
/// The server is started again this often while it cannot be (no network yet).
const RETRY: Duration = Duration::from_secs(2);

struct State {
    web: WebState,
    /// The server runs until reset once started (it is not `Send`, so it is not kept here).
    server: bool,
    last_try: Option<Instant>,
    save_retry: Option<Instant>,
}

/// Shared by the step (widget values) and the threads `web` and the HTTP server. A "ceiling" lock
/// (`board/spin.rs`): the threads hold it only for work in memory, never for flash or the network
/// (`specs/safety-audit`), so the step waits at most for that short section.
static STATE: Spin<Option<State>> = Spin::new(None);

#[cfg(feature = "transient4-storage")]
static MAINTENANCE: crab_master_rs::maintenance::Gate = crab_master_rs::maintenance::Gate::new();
#[cfg(feature = "transient4-storage")]
pub(super) fn begin_freeze() {
    MAINTENANCE.close();
}
#[cfg(feature = "transient4-storage")]
pub(super) fn finish_freeze(timeout: Duration) -> bool {
    let start = Instant::now();
    while !MAINTENANCE.drained() {
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // No HTTP/WS/MQTT state mutation or background save can enter now.
    // Finish the newest pending writes rather than abandoning them.
    let (layout, net) = {
        let mut state = lock();
        let Some(s) = state.as_mut() else {
            return true;
        };
        (s.web.pending_layout(), s.web.take_net_save())
    };
    let layout_ok = layout.is_none_or(|(bytes, hash)| {
        let saved = save_layout(&bytes, hash)
            && load_layout().is_some_and(|(b, h)| b == *bytes && h == hash);
        if let Some(s) = lock().as_mut() {
            s.web.mark_saved(saved.then_some(hash));
        }
        saved
    });
    let net_ok = net.is_none_or(|saved| {
        let ok = save_net(&saved) && load_net().as_ref() == Some(&saved);
        if !ok {
            if let Some(s) = lock().as_mut() {
                s.web.retry_net_save();
            }
        }
        ok
    });
    layout_ok && net_ok
}

/// Taken by the step.
fn lock_scan() -> Guard<'static, Option<State>> {
    STATE.lock_scan()
}

/// Taken by the background threads.
fn lock() -> Guard<'static, Option<State>> {
    STATE.lock_ceiling()
}

/// Milliseconds since boot (the page only compares them).
fn now_ms() -> u32 {
    uptime_ms() as u32
}

fn uptime_ms() -> u64 {
    // SAFETY: no arguments, no state.
    (unsafe { sys::esp_timer_get_time() } / 1000) as u64
}

/// `net` ops 17–24 of modules.
pub fn call(op: i32, a: i32, b: i32, c: i32, d: i32, mem: &mut Mem<'_>) -> i32 {
    #[cfg(feature = "transient4-storage")]
    if MAINTENANCE.closed() {
        return 0;
    }
    if lock_scan().is_none() {
        // The first call of a module: the saved layout is read from NVS outside the lock.
        let mut web = WebState::new_gzip(PAGE_GZ);
        if let Some((bytes, hash)) = load_layout() {
            web.restore_layout(&bytes, hash);
        }
        if let Some(saved) = load_net() {
            web.restore_net(saved);
        }
        *lock_scan() = Some(State {
            web,
            server: false,
            last_try: None,
            save_retry: None,
        });
        start_task();
    }
    match lock_scan().as_mut() {
        Some(state) => state.web.net_op(op, a, b, c, d, mem, now_ms()),
        None => 0,
    }
}

fn start_task() {
    let spawned = super::spawn_background(b"web\0", 6144, || loop {
        tick();
        std::thread::sleep(TICK);
    });
    if !spawned {
        super::notes::push("web", "задача страницы не запущена".into());
    }
}

fn tick() {
    #[cfg(feature = "transient4-storage")]
    let Some(_admission) = MAINTENANCE.enter() else {
        return;
    };
    // Only memory work under the lock; NVS writes and the server start come after it.
    let (layout, net, start) = {
        let mut guard = lock();
        let Some(s) = guard.as_mut() else { return };
        s.web.tick(now_ms());
        let layout = if s.save_retry.is_none_or(|t| t.elapsed() >= RETRY) {
            s.web.pending_layout()
        } else {
            None
        };
        let net = if s.save_retry.is_none_or(|t| t.elapsed() >= RETRY) {
            s.web.take_net_save()
        } else {
            None
        };
        // Wi-Fi scan is not in the Rust master yet: the page shows an empty list.
        let _ = s.web.scan_wanted();
        let start = !s.server
            && s.web.complete()
            && (super::net::link_ready() || super::eth::ready())
            && s.last_try.is_none_or(|t| t.elapsed() >= RETRY);
        if start {
            s.last_try = Some(Instant::now());
        }
        (layout, net, start)
    };
    if let Some((bytes, hash)) = layout {
        let saved = save_layout(&bytes, hash);
        if let Some(s) = lock().as_mut() {
            s.save_retry = (!saved).then(Instant::now);
            s.web.mark_saved(saved.then_some(hash));
        }
    }
    if let Some(saved) = net {
        if !save_net(&saved) {
            if let Some(s) = lock().as_mut() {
                s.save_retry = Some(Instant::now());
                s.web.retry_net_save();
            }
        }
    }
    if start {
        if let Some(server) = start_server() {
            core::mem::forget(server);
            if let Some(s) = lock().as_mut() {
                s.server = true;
            }
            super::notes::push("web", "страница устройства на порту 80".into());
        }
    }
}

fn start_server() -> Option<EspHttpServer<'static>> {
    let config = Configuration {
        uri_match_wildcard: true,
        stack_size: 6144,
        max_open_sockets: HTTP_SOCKETS,
        lru_purge_enable: true,
        ..Default::default()
    };
    let mut server = match EspHttpServer::new(&config) {
        Ok(s) => s,
        Err(e) => {
            super::notes::push("web", format!("сервер не запущен: {e}"));
            return None;
        }
    };
    // This exact path must be registered before the generic wildcard handler.
    let uri = sys::httpd_uri_t {
        uri: c"/ui/events".as_ptr(),
        method: sys::http_method_HTTP_GET as _,
        handler: Some(events_request),
        ..Default::default()
    };
    // SAFETY: URI and handler are static; ESP-IDF copies the registration.
    if unsafe { sys::httpd_register_uri_handler(server.handle(), &uri) } != sys::ESP_OK {
        super::notes::push("web", "SSE setup failed; using polling".into());
    }
    // WebSocket: the page's first choice; SSE and polling stay as the fallback.
    let ws_uri = sys::httpd_uri_t {
        uri: c"/ui/ws".as_ptr(),
        method: sys::http_method_HTTP_GET as _,
        handler: Some(ws_request),
        is_websocket: true,
        ..Default::default()
    };
    // SAFETY: as above.
    if unsafe { sys::httpd_register_uri_handler(server.handle(), &ws_uri) } != sys::ESP_OK {
        super::notes::push("web", "WebSocket setup failed; using SSE".into());
    }
    for method in [Method::Get, Method::Post] {
        let registered = server.fn_handler("/*", method, move |req| {
            let uri = req.uri().to_owned();
            // The body is never read: the page routes on the query only.
            let name = if method == Method::Post {
                "POST"
            } else {
                "GET"
            };
            let mut request = Request::from_uri(name, &uri);
            request.own_page = req.header("X-Crab") == Some("1");
            request.host = req.header("Host").unwrap_or_default().to_owned();
            let info = request_info(&request.path);
            #[cfg(feature = "transient4-storage")]
            let admission = match MAINTENANCE.enter() {
                Some(a) => a,
                None => {
                    req.into_response(503, Some("Maintenance"), &[])?;
                    return Ok(());
                }
            };
            let (response, model) = {
                let mut guard = lock();
                match guard.as_mut() {
                    Some(s) => (s.web.handle(&request, &info), s.web.model()),
                    None => return Ok::<(), esp_idf_svc::io::EspIOError>(()),
                }
            };
            #[cfg(feature = "transient4-storage")]
            drop(admission);
            // The gzip trailer is the CRC32 and length of the uncompressed page.
            // Only the static, credential-free HTML may be revalidated.
            let etag = if method == Method::Get && response.content_encoding == Some("gzip") {
                let trailer = &PAGE_GZ[PAGE_GZ.len() - 8..];
                Some(format!(
                    "\"{:016x}\"",
                    u64::from_le_bytes(trailer.try_into().unwrap())
                ))
            } else {
                None
            };
            let mut headers = vec![
                ("Content-Type", response.content_type),
                (
                    "Cache-Control",
                    if etag.is_some() {
                        "private, no-cache"
                    } else {
                        "no-store"
                    },
                ),
                ("Access-Control-Allow-Origin", "*"),
            ];
            let model = model.to_string();
            if let Some(tag) = etag.as_deref() {
                headers.push(("ETag", tag));
                if req.header("If-None-Match") == Some(tag) {
                    req.into_response(304, Some("Not Modified"), &headers)?;
                    return Ok(());
                }
            } else if request.path.starts_with("/ui/") {
                headers.push(("X-Crab-Model", model.as_str()));
            }
            if let Some(enc) = response.content_encoding {
                headers.push(("Content-Encoding", enc));
            }
            let mut out = req.into_response(response.status, None, &headers)?;
            out.write_all(&response.body)?;
            Ok(())
        });
        if let Err(e) = registered {
            super::notes::push("web", format!("обработчик не зарегистрирован: {e}"));
            return None;
        }
    }
    let hd = server.handle() as usize;
    if std::thread::Builder::new()
        .name("crab-ws".into())
        .stack_size(4096)
        .spawn(move || ws_clock(hd))
        .is_err()
    {
        super::notes::push(
            "web",
            "WebSocket worker unavailable; using SSE or polling".into(),
        );
    } else {
        WS_READY.store(true, Ordering::Release);
    }
    Some(server)
}

// A stream uses one socket and a separate worker; commands and the fallback poll
// continue to run on the HTTP server's own task.
static EVENTS_BUSY: AtomicBool = AtomicBool::new(false);
const EVENT_TICK: Duration = Duration::from_millis(75);
const EVENT_PING: Duration = Duration::from_secs(2);
const EVENT_LEASE: Duration = Duration::from_secs(120);

unsafe fn event_reply(req: *mut sys::httpd_req_t, status: &core::ffi::CStr) -> sys::esp_err_t {
    sys::httpd_resp_set_status(req, status.as_ptr());
    sys::httpd_resp_send(req, core::ptr::null(), 0)
}

unsafe fn event_header(req: *mut sys::httpd_req_t, name: &core::ffi::CStr) -> Option<String> {
    let mut buf = [0u8; 128];
    if sys::httpd_req_get_hdr_value_str(req, name.as_ptr(), buf.as_mut_ptr().cast(), buf.len())
        != sys::ESP_OK
    {
        return None;
    }
    core::ffi::CStr::from_bytes_until_nul(&buf)
        .ok()?
        .to_str()
        .ok()
        .map(str::to_owned)
}

unsafe extern "C" fn events_request(raw: *mut sys::httpd_req_t) -> sys::esp_err_t {
    // ESP-IDF owns the request on this task until an asynchronous copy succeeds.
    let uri = std::ffi::CStr::from_ptr((*raw).uri.as_ptr()).to_string_lossy();
    let mut request = Request::from_uri("GET", &uri);
    request.own_page = event_header(raw, c"X-Crab").as_deref() == Some("1");
    request.host = event_header(raw, c"Host").unwrap_or_default();
    let allowed = lock()
        .as_mut()
        .is_some_and(|s| s.web.open_events(&request, uptime_ms()));
    if !allowed {
        return event_reply(raw, c"403 Forbidden");
    }
    if EVENTS_BUSY.swap(true, Ordering::AcqRel) {
        return event_reply(raw, c"503 Service Unavailable");
    }
    let mut copy = core::ptr::null_mut();
    if sys::httpd_req_async_handler_begin(raw, &mut copy) != sys::ESP_OK {
        EVENTS_BUSY.store(false, Ordering::Release);
        return event_reply(raw, c"503 Service Unavailable");
    }
    let addr = copy as usize;
    if std::thread::Builder::new()
        .name("crab-sse".into())
        .stack_size(6144)
        .spawn(move || serve_events(addr, request))
        .is_err()
    {
        let _ = event_reply(copy, c"503 Service Unavailable");
        sys::httpd_req_async_handler_complete(copy);
        EVENTS_BUSY.store(false, Ordering::Release);
    }
    sys::ESP_OK
}

fn serve_events(addr: usize, request: Request) {
    // SAFETY: this worker is the sole owner of the async copy, and completes it once.
    let req = addr as *mut sys::httpd_req_t;
    unsafe {
        sys::httpd_resp_set_type(req, c"text/event-stream".as_ptr());
        sys::httpd_resp_set_hdr(req, c"Cache-Control".as_ptr(), c"no-store".as_ptr());
        sys::httpd_resp_set_hdr(req, c"Connection".as_ptr(), c"close".as_ptr());
    }
    let send = |b: &[u8]| unsafe {
        sys::httpd_resp_send_chunk(req, b.as_ptr().cast(), b.len() as _) == sys::ESP_OK
    };
    let start = Instant::now();
    let mut last = start;
    let mut cache = EventCache::default();
    if send(b": connected\n\n") {
        while start.elapsed() < EVENT_LEASE {
            let delta = {
                let mut guard = lock();
                match guard.as_mut() {
                    Some(s) if s.web.events_still_allowed(&request) => {
                        s.web.events_delta(&mut cache)
                    }
                    _ => break,
                }
            };
            if let Some(delta) = delta {
                let mut bytes = b"data: ".to_vec();
                bytes.extend_from_slice(&delta);
                bytes.extend_from_slice(b"\n\n");
                if !send(&bytes) {
                    break;
                }
                last = Instant::now();
            } else if last.elapsed() >= EVENT_PING {
                if !send(b": ping\n\n") {
                    break;
                }
                last = Instant::now();
            }
            std::thread::sleep(EVENT_TICK);
        }
    }
    unsafe {
        let _ = sys::httpd_resp_send_chunk(req, core::ptr::null(), 0);
        sys::httpd_req_async_handler_complete(req);
    }
    EVENTS_BUSY.store(false, Ordering::Release);
}

// ---- WebSocket (`/ui/ws`) ----
// Each upgraded socket owns its request, cadence and delta cache. Only HTTPD's
// task accesses session data, including when sending periodic updates.
const HTTP_SOCKETS: usize = 8;
const WS_LIMIT: u32 = 4;
const WS_MAX_MESSAGE: usize = 512;
const WS_PING: Duration = Duration::from_secs(5);
static WS_READY: AtomicBool = AtomicBool::new(false);
static WS_COUNT: AtomicU32 = AtomicU32::new(0);
static WS_DUE: AtomicU32 = AtomicU32::new(0);
static WS_QUEUED: AtomicBool = AtomicBool::new(false);

struct WsSession {
    seq: u32,
    request: Request,
    cache: EventCache,
    interval: Duration,
    next: Instant,
    last: Instant,
}

unsafe extern "C" fn ws_free(ctx: *mut core::ffi::c_void) {
    // SAFETY: HTTPD calls this once for the box installed during the handshake.
    drop(Box::from_raw(ctx.cast::<WsSession>()));
    WS_COUNT.fetch_sub(1, Ordering::Relaxed);
}

fn ws_send(hd: usize, fd: i32, kind: sys::httpd_ws_type_t, bytes: &[u8]) -> bool {
    // SAFETY: a plain C struct; the payload outlives the call, which copies it into the socket.
    unsafe {
        let mut frame: sys::httpd_ws_frame_t = core::mem::zeroed();
        frame.final_ = true;
        frame.type_ = kind;
        frame.payload = bytes.as_ptr() as *mut u8;
        frame.len = bytes.len();
        sys::httpd_ws_send_frame_async(hd as sys::httpd_handle_t, fd, &mut frame) == sys::ESP_OK
    }
}

// HTTPD treats even a partial positive send as success. Terminate that stream
// instead of letting the next frame be consumed as the missing payload.
unsafe extern "C" fn ws_send_now(
    _hd: sys::httpd_handle_t,
    fd: i32,
    buf: *const core::ffi::c_char,
    len: usize,
    flags: i32,
) -> i32 {
    let n = sys::lwip_send(fd, buf.cast(), len, flags | sys::MSG_DONTWAIT as i32);
    if n < 0 || n as usize != len {
        -1
    } else {
        n as i32
    }
}

unsafe extern "C" fn ws_request(raw: *mut sys::httpd_req_t) -> sys::esp_err_t {
    let hd = (*raw).handle as usize;
    let fd = sys::httpd_req_to_sockfd(raw);
    if (*raw).method == sys::http_method_HTTP_GET as i32 {
        if !WS_READY.load(Ordering::Acquire) {
            return sys::ESP_FAIL;
        }
        if sys::httpd_sess_set_send_override((*raw).handle, fd, Some(ws_send_now)) != sys::ESP_OK {
            return sys::ESP_FAIL;
        }
        // the handshake
        let uri = std::ffi::CStr::from_ptr((*raw).uri.as_ptr()).to_string_lossy();
        let mut request = Request::from_uri("GET", &uri);
        request.host = event_header(raw, c"Host").unwrap_or_default();
        let origin = event_header(raw, c"Origin").unwrap_or_default();
        let allowed = lock()
            .as_mut()
            .is_some_and(|s| s.web.open_ws(&request, &origin, uptime_ms()));
        if !allowed {
            return sys::ESP_FAIL;
        }
        // Send small state deltas immediately, without waiting for the previous ACK.
        let enabled: core::ffi::c_int = 1;
        // SAFETY: fd is the live handshake socket; lwIP copies the integer during this call.
        if sys::lwip_setsockopt(
            fd,
            sys::IPPROTO_TCP as _,
            sys::TCP_NODELAY as _,
            core::ptr::addr_of!(enabled).cast(),
            core::mem::size_of_val(&enabled) as _,
        ) != 0
        {
            super::notes::push("web", "TCP_NODELAY failed".into());
        }
        if WS_COUNT.load(Ordering::Relaxed) >= WS_LIMIT || !(*raw).sess_ctx.is_null() {
            return sys::ESP_FAIL;
        }
        let now = Instant::now();
        WS_DUE.store(now_ms(), Ordering::Release);
        let session = Box::new(WsSession {
            seq: 0,
            interval: Duration::from_millis(request.ws_interval_ms()),
            request,
            cache: EventCache::default(),
            next: now,
            last: now,
        });
        WS_COUNT.fetch_add(1, Ordering::Relaxed);
        (*raw).sess_ctx = Box::into_raw(session).cast();
        (*raw).free_ctx = Some(ws_free);
        return sys::ESP_OK;
    }
    // a message
    let mut frame: sys::httpd_ws_frame_t = core::mem::zeroed();
    if sys::httpd_ws_recv_frame(raw, &mut frame, 0) != sys::ESP_OK || frame.len > WS_MAX_MESSAGE {
        return sys::ESP_FAIL;
    }
    let mut buf = vec![0u8; frame.len];
    if frame.len > 0 {
        frame.payload = buf.as_mut_ptr();
        if sys::httpd_ws_recv_frame(raw, &mut frame, frame.len) != sys::ESP_OK {
            return sys::ESP_FAIL;
        }
    }
    if frame.type_ != sys::httpd_ws_type_t_HTTPD_WS_TYPE_TEXT {
        return sys::ESP_OK;
    }
    let Ok(text) = core::str::from_utf8(&buf) else {
        return sys::ESP_FAIL;
    };
    // SAFETY: only this handler installs the context of an upgraded connection.
    let Some(session) = (*raw).sess_ctx.cast::<WsSession>().as_ref() else {
        return sys::ESP_FAIL;
    };
    let info = request_info(
        text.split_whitespace()
            .nth(1)
            .unwrap_or("")
            .split('?')
            .next()
            .unwrap_or(""),
    );
    #[cfg(feature = "transient4-storage")]
    let Some(admission) = MAINTENANCE.enter() else {
        return sys::ESP_FAIL;
    };
    let reply = lock()
        .as_mut()
        .map(|s| s.web.ws_message(&session.request, text, &info));
    #[cfg(feature = "transient4-storage")]
    drop(admission);
    match reply {
        Some(r) if !ws_send(hd, fd, sys::httpd_ws_type_t_HTTPD_WS_TYPE_TEXT, &r) => sys::ESP_FAIL,
        _ => sys::ESP_OK,
    }
}

// Schedule at most one pass. Never hold the board lock during network I/O.
fn ws_clock(hd: usize) {
    loop {
        if WS_COUNT.load(Ordering::Relaxed) == 0 {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        let wait = WS_DUE.load(Ordering::Acquire).wrapping_sub(now_ms()) as i32;
        if wait > 0 {
            std::thread::sleep(Duration::from_millis(wait.min(20) as u64));
            continue;
        }
        if !WS_QUEUED.swap(true, Ordering::AcqRel) {
            // SAFETY: the server is kept alive for the lifetime of the firmware.
            let handle = hd as sys::httpd_handle_t;
            if unsafe { sys::httpd_queue_work(handle, Some(ws_tick), handle) } != sys::ESP_OK {
                WS_QUEUED.store(false, Ordering::Release);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

unsafe extern "C" fn ws_tick(hd: *mut core::ffi::c_void) {
    let mut due = Instant::now() + Duration::from_secs(1);
    let mut sockets = [0; HTTP_SOCKETS];
    let mut count = sockets.len();
    if sys::httpd_get_client_list(hd, &mut count, sockets.as_mut_ptr()) == sys::ESP_OK {
        for &fd in &sockets[..count] {
            if sys::httpd_ws_get_fd_info(hd, fd)
                != sys::httpd_ws_client_info_t_HTTPD_WS_CLIENT_WEBSOCKET
            {
                continue;
            }
            // SAFETY: /ui/ws is the only WS handler. HTTPD serializes this work
            // with handshakes and teardown, even when a descriptor gets reused.
            let ctx = sys::httpd_sess_get_ctx(hd, fd);
            if let Some(client) = ctx.cast::<WsSession>().as_mut() {
                if !client.push(hd as usize, fd) {
                    sys::httpd_sess_trigger_close(hd, fd);
                } else {
                    due = due.min(client.next);
                }
            }
        }
    }
    WS_DUE.store(
        now_ms().wrapping_add(due.saturating_duration_since(Instant::now()).as_millis() as u32),
        Ordering::Release,
    );
    WS_QUEUED.store(false, Ordering::Release);
}

impl WsSession {
    fn push(&mut self, hd: usize, fd: i32) -> bool {
        let now = Instant::now();
        if now < self.next {
            return true;
        }
        self.next += self.interval;
        if self.next <= now {
            self.next = now + self.interval;
        }
        let event = {
            let mut guard = lock();
            match guard.as_mut() {
                Some(s) if s.web.events_still_allowed(&self.request) => {
                    s.web.events_delta(&mut self.cache)
                }
                _ => return false,
            }
        };
        let ok = if let Some(bytes) = event {
            self.seq = self.seq.wrapping_add(1);
            // SAFETY: ESP-IDF's monotonic timer has no preconditions.
            let tx = unsafe { sys::esp_timer_get_time() };
            let frame = WebState::ws_event(bytes, self.seq, tx);
            ws_send(hd, fd, sys::httpd_ws_type_t_HTTPD_WS_TYPE_TEXT, &frame)
        } else if self.last.elapsed() >= WS_PING {
            ws_send(hd, fd, sys::httpd_ws_type_t_HTTPD_WS_TYPE_PING, &[])
        } else {
            return true;
        };
        if ok {
            self.last = now;
            // SAFETY: the session is still owned by the current HTTPD task.
            unsafe { sys::httpd_sess_update_lru_counter(hd as sys::httpd_handle_t, fd) };
        }
        ok
    }
}

/// Base MQTT topic for FlprogWebUI Client (`None` when MQTT is not enabled in the project).
pub(super) fn mqtt_base() -> Option<String> {
    lock()
        .as_ref()
        .and_then(|s| s.web.mqtt_base().map(str::to_owned))
}

/// Processes an incoming `<base>/sync` or `<base>/set` MQTT message and returns
/// `(topic, payload, retain)` responses to enqueue.
pub(super) fn mqtt_on_message(topic: &str, payload: &[u8]) -> Vec<(String, Vec<u8>, bool)> {
    #[cfg(feature = "transient4-storage")]
    let Some(_admission) = MAINTENANCE.enter() else {
        return Vec::new();
    };
    let now = now_ms();
    match lock().as_mut() {
        Some(s) => s.web.mqtt_on_message(topic, payload, now),
        None => Vec::new(),
    }
}

pub(super) fn mqtt_wait_ms() -> Option<u32> {
    lock().as_ref().and_then(|s| s.web.mqtt_wait_ms(now_ms()))
}

pub(super) fn mqtt_resync() {
    #[cfg(feature = "transient4-storage")]
    let Some(_admission) = MAINTENANCE.enter() else {
        return;
    };
    if let Some(s) = lock().as_mut() {
        s.web.mqtt_resync();
    }
}

/// Changed values for an active FlprogWebUI MQTT client.
pub(super) fn mqtt_poll() -> Option<(String, Vec<u8>)> {
    #[cfg(feature = "transient4-storage")]
    let _admission = MAINTENANCE.enter()?;
    let now = now_ms();
    lock().as_mut().and_then(|s| s.web.mqtt_poll(now))
}

fn request_info(path: &str) -> SystemInfo {
    if path != "/ui/info" {
        return SystemInfo {
            uptime_s: (unsafe { sys::esp_timer_get_time() } / 1_000_000) as u32,
            ..Default::default()
        };
    }
    let ip = super::net::wifi_ip().to_le_bytes();
    let mut mac = [0u8; 6];
    let mut ap: sys::wifi_ap_record_t = Default::default();
    // SAFETY: plain out-parameters; the Wi-Fi call fails harmlessly while not connected.
    let (rssi, heap_free, heap_total, flash_size, uptime_us) = unsafe {
        sys::esp_read_mac(mac.as_mut_ptr(), sys::esp_mac_type_t_ESP_MAC_WIFI_STA);
        let rssi = if sys::esp_wifi_sta_get_ap_info(&mut ap) == 0 {
            i32::from(ap.rssi)
        } else {
            0
        };
        let mut flash = 0u32;
        sys::esp_flash_get_size(core::ptr::null_mut(), &mut flash);
        (
            rssi,
            sys::esp_get_free_heap_size(),
            sys::heap_caps_get_total_size(sys::MALLOC_CAP_DEFAULT) as u32,
            flash,
            sys::esp_timer_get_time(),
        )
    };
    // The running image never changes before reboot. Read its headers only once.
    static APP_USAGE: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    let &(app_size, app_free) = APP_USAGE.get_or_init(|| {
        // SAFETY: the partition is static, and ESP-IDF writes metadata to a local C struct.
        unsafe {
            let p = sys::esp_ota_get_running_partition();
            if p.is_null() {
                return (0, 0);
            }
            let part = sys::esp_partition_pos_t {
                offset: (*p).address,
                size: (*p).size,
            };
            let mut metadata: sys::esp_image_metadata_t = std::mem::zeroed();
            if sys::esp_image_get_metadata(&part, &mut metadata) != 0
                || metadata.image_len == 0
                || metadata.image_len > part.size
            {
                return (0, 0);
            }
            (metadata.image_len, part.size - metadata.image_len)
        }
    });
    SystemInfo {
        ip: format!("{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]),
        mac: mac
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":"),
        rssi,
        uptime_s: (uptime_us / 1_000_000) as u32,
        chip: if cfg!(chip = "esp32c3") {
            "ESP32-C3".into()
        } else if cfg!(chip = "esp32c6") {
            "ESP32-C6".into()
        } else if cfg!(chip = "esp32s3") {
            "ESP32-S3".into()
        } else {
            "ESP32".into()
        },
        cpu_mhz: if cfg!(any(chip = "esp32c3", chip = "esp32c6")) {
            160
        } else {
            240
        },
        heap_free,
        heap_total,
        flash_size,
        app_size,
        app_free,
        build: format!("crab-master-rs {}", env!("CARGO_PKG_VERSION")),
        scan: String::new(),
    }
}

// ---- NVS: namespace crab_web ----

fn nvs() -> Option<sys::nvs_handle_t> {
    static HANDLE: Mutex<Option<sys::nvs_handle_t>> = Mutex::new(None);
    let mut h = HANDLE.lock().unwrap_or_else(|e| e.into_inner());
    if h.is_none() {
        let mut handle: sys::nvs_handle_t = 0;
        // SAFETY: NVS is initialised by the master at start (`retain`/`net`); a fixed namespace.
        let ok = unsafe {
            sys::nvs_flash_init();
            sys::nvs_open(
                c"crab_web".as_ptr(),
                sys::nvs_open_mode_t_NVS_READWRITE,
                &mut handle,
            ) == 0
        };
        if ok {
            *h = Some(handle);
        }
    }
    *h
}

fn get_blob(key: &str) -> Option<Vec<u8>> {
    let h = nvs()?;
    let key = CString::new(key).ok()?;
    let mut len = 0usize;
    // SAFETY: size query, then a read into a buffer of that size.
    unsafe {
        if sys::nvs_get_blob(h, key.as_ptr(), core::ptr::null_mut(), &mut len) != 0 {
            return None;
        }
        let max = match key.as_c_str().to_bytes() {
            b"lhash" => 4,
            b"layout" => crab_master_rs::web::MAX_LAYOUT,
            b"net" => 4 + NET_FIELDS * 256,
            _ => return None,
        };
        if len == 0 || len > max {
            return None;
        }
        let mut buf = vec![0u8; len];
        if sys::nvs_get_blob(h, key.as_ptr(), buf.as_mut_ptr().cast(), &mut len) != 0 {
            return None;
        }
        buf.truncate(len);
        Some(buf)
    }
}

fn set_blob(key: &str, bytes: &[u8]) -> bool {
    let (Some(h), Ok(key)) = (nvs(), CString::new(key)) else {
        return false;
    };
    // SAFETY: an open handle; the bytes are copied by NVS.
    unsafe {
        sys::nvs_set_blob(h, key.as_ptr(), bytes.as_ptr().cast(), bytes.len()) == sys::ESP_OK
            && sys::nvs_commit(h) == sys::ESP_OK
    }
}

fn load_layout() -> Option<(Vec<u8>, u32)> {
    let hash = get_blob("lhash")?;
    let hash = u32::from_le_bytes(hash.get(..4)?.try_into().ok()?);
    Some((get_blob("layout")?, hash))
}

fn save_layout(bytes: &[u8], hash: u32) -> bool {
    set_blob("layout", bytes) && set_blob("lhash", &hash.to_le_bytes())
}

/// The form as `sig` (4 bytes) then the fields, each a length byte and its bytes.
fn load_net() -> Option<NetSaved> {
    let bytes = get_blob("net")?;
    let sig = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    let mut fields: [String; NET_FIELDS] = Default::default();
    let mut at = 4;
    for field in &mut fields {
        let len = usize::from(*bytes.get(at)?);
        *field = String::from_utf8_lossy(bytes.get(at + 1..at + 1 + len)?).into_owned();
        at += 1 + len;
    }
    Some(NetSaved { sig, fields })
}

fn save_net(saved: &NetSaved) -> bool {
    let mut bytes = saved.sig.to_le_bytes().to_vec();
    for field in &saved.fields {
        let f = &field.as_bytes()[..field.len().min(255)];
        bytes.push(f.len() as u8);
        bytes.extend_from_slice(f);
    }
    set_blob("net", &bytes)
}
