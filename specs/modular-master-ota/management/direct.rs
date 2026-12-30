use super::{hex, invalid, Runtime};
use crab_update::{direct, engine::State, transport};
use esp_idf_svc::sys as s;
use sha2::{Digest, Sha256};
use std::ffi::{c_int, c_void, CString};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::ptr;
use std::time::Duration;

// The SDK owns the TLS implementation. Contexts stay on the heap to keep the
// management task stack bounded. All peer verification is mandatory.
struct Tls {
    ssl: Box<s::mbedtls_ssl_context>,
    config: Box<s::mbedtls_ssl_config>,
    ca: Box<s::mbedtls_x509_crt>,
    cert: Box<s::mbedtls_x509_crt>,
    key: Box<s::mbedtls_pk_context>,
    socket: Box<TcpStream>,
    rng: super::rng::Drbg,
}

unsafe extern "C" fn receive(ctx: *mut c_void, out: *mut u8, len: usize) -> c_int {
    let socket = unsafe { &mut *ctx.cast::<TcpStream>() };
    let buf = unsafe { std::slice::from_raw_parts_mut(out, len.min(c_int::MAX as usize)) };
    match socket.read(buf) { Ok(n) => n as c_int, Err(_) => -1 }
}
unsafe extern "C" fn transmit(ctx: *mut c_void, data: *const u8, len: usize) -> c_int {
    let socket = unsafe { &mut *ctx.cast::<TcpStream>() };
    let buf = unsafe { std::slice::from_raw_parts(data, len.min(c_int::MAX as usize)) };
    match socket.write(buf) { Ok(n) => n as c_int, Err(_) => -1 }
}
fn check(code: c_int) -> io::Result<()> {
    if code == 0 { Ok(()) } else { Err(io::Error::new(io::ErrorKind::PermissionDenied, "TLS")) }
}
impl Tls {
    fn accept(socket: TcpStream, rt: &Runtime, expected: &[u8]) -> io::Result<Self> {
        socket.set_read_timeout(Some(Duration::from_secs(10)))?;
        socket.set_write_timeout(Some(Duration::from_secs(10)))?;
        let ca = CString::new(rt.config.direct_ca.as_str()).map_err(|_| invalid())?;
        let cert = CString::new(rt.config.direct_cert.as_str()).map_err(|_| invalid())?;
        let key = CString::new(rt.config.direct_key.as_str()).map_err(|_| invalid())?;
        let rng = super::rng::Drbg::new(rt)?;
        let mut t = Self {
            ssl: Box::default(), config: Box::default(), ca: Box::default(),
            cert: Box::default(), key: Box::default(), socket: Box::new(socket), rng,
        };
        let rng_ctx = t.rng.context();
        unsafe {
            s::mbedtls_ssl_init(&mut *t.ssl);
            s::mbedtls_ssl_config_init(&mut *t.config);
            s::mbedtls_x509_crt_init(&mut *t.ca);
            s::mbedtls_x509_crt_init(&mut *t.cert);
            s::mbedtls_pk_init(&mut *t.key);
        }
        unsafe {
            check(s::mbedtls_x509_crt_parse(&mut *t.ca, ca.as_ptr().cast(), ca.as_bytes_with_nul().len()))?;
            check(s::mbedtls_x509_crt_parse(&mut *t.cert, cert.as_ptr().cast(), cert.as_bytes_with_nul().len()))?;
            check(s::mbedtls_pk_parse_key(&mut *t.key, key.as_ptr().cast(), key.as_bytes_with_nul().len(), ptr::null(), 0, Some(s::mbedtls_ctr_drbg_random), rng_ctx))?;
            check(s::mbedtls_ssl_config_defaults(&mut *t.config, 1, 0, 0))?;
            s::mbedtls_ssl_conf_authmode(&mut *t.config, 2);
            s::mbedtls_ssl_conf_ca_chain(&mut *t.config, &mut *t.ca, ptr::null_mut());
            s::mbedtls_ssl_conf_rng(&mut *t.config, Some(s::mbedtls_ctr_drbg_random), rng_ctx);
            check(s::mbedtls_ssl_conf_own_cert(&mut *t.config, &mut *t.cert, &mut *t.key))?;
            check(s::mbedtls_ssl_setup(&mut *t.ssl, &*t.config))?;
            s::mbedtls_ssl_set_bio(&mut *t.ssl, (&mut *t.socket as *mut TcpStream).cast(), Some(transmit), Some(receive), None);
            check(s::mbedtls_ssl_handshake(&mut *t.ssl))?;
            if s::mbedtls_ssl_get_verify_result(&*t.ssl) != 0 { return Err(invalid()); }
            let peer = s::mbedtls_ssl_get_peer_cert(&*t.ssl);
            if peer.is_null() { return Err(invalid()); }
            let raw = &(*peer).raw;
            if raw.p.is_null() || raw.len == 0 || raw.len > 16384 { return Err(invalid()); }
            let hash = Sha256::digest(std::slice::from_raw_parts(raw.p, raw.len));
            if expected.len() != 32 || hash.as_slice() != expected { return Err(invalid()); }
        }
        Ok(t)
    }
}
impl Drop for Tls {
    fn drop(&mut self) {
        unsafe {
            s::mbedtls_ssl_free(&mut *self.ssl);
            s::mbedtls_ssl_config_free(&mut *self.config);
            s::mbedtls_x509_crt_free(&mut *self.ca);
            s::mbedtls_x509_crt_free(&mut *self.cert);
            s::mbedtls_pk_free(&mut *self.key);
        }
    }
}
impl Read for Tls {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = unsafe { s::mbedtls_ssl_read(&mut *self.ssl, out.as_mut_ptr(), out.len()) };
        if n < 0 { Err(io::Error::other("TLS read")) } else { Ok(n as usize) }
    }
}
impl Write for Tls {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let n = unsafe { s::mbedtls_ssl_write(&mut *self.ssl, data.as_ptr(), data.len()) };
        if n < 0 { Err(io::Error::other("TLS write")) } else { Ok(n as usize) }
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

fn connection(socket: TcpStream, rt: &Runtime, peer: &[u8]) -> io::Result<()> {
    let mut tls = Tls::accept(socket, rt, peer)?;
    let session = rt.session()?;
    let mut nonce = [0u8; 32];
    tls.rng.fill(&mut nonce)?;
    if nonce == [0; 32] { return Err(invalid()); }
    direct::server_handshake(&mut tls, nonce, session, &rt.inventory)?;
    let result = (|| loop {
        let frame = transport::read_frame(&mut tls)?;
        let mut engine = rt.engine.lock().map_err(|_| invalid())?;
        let reply = transport::dispatch(frame, &mut engine, rt.policy(), rt.grant(session, true), rt.now());
        drop(engine);
        tls.write_all(&transport::encode(&reply)?)?;
        tls.flush()?;
    })();
    if let Ok(mut engine) = rt.engine.lock() {
        if matches!(engine.state(), State::Receiving | State::Verified) {
            let _ = engine.abort(session);
        }
    }
    result
}

pub fn spawn(rt: &'static Runtime) -> io::Result<()> {
    let peer = hex(&rt.config.direct_peer_sha256)?;
    if peer.len() != 32 { return Err(invalid()); }
    std::thread::Builder::new().name("crab-direct-ota".into()).stack_size(16384).spawn(move || {
        let mut listener = None;
        for attempt in 1..=5 {
            match TcpListener::bind(("0.0.0.0", rt.config.direct_port)) {
                Ok(value) => { listener = Some(value); break; }
                Err(_) => {
                    eprintln!("management TLS: порт недоступен, попытка {attempt}/5");
                    if attempt < 5 { std::thread::sleep(Duration::from_secs(1 << (attempt - 1))); }
                }
            }
        }
        let Some(listener) = listener else {
            eprintln!("management TLS: запуск прекращён, доступно локальное восстановление USB");
            return;
        };
        let mut errors = 0;
        loop {
            match listener.accept() {
                Ok((socket, _)) => {
                    errors = 0;
                    if connection(socket, rt, &peer).is_err() {
                        eprintln!("management TLS: сеанс отклонён или прерван");
                    }
                }
                Err(_) => {
                    errors += 1;
                    if errors >= 5 {
                        eprintln!("management TLS: ошибка приёма, доступно локальное восстановление USB");
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1 << (errors - 1)));
                }
            }
        }
    })?;
    Ok(())
}
