//! Feature-only actual ESP-IDF mutually authenticated management stream.
//! No credentials embedded, no plaintext fallback. The test adapter uses
//! the same transport with its explicitly synthetic clock and identity;
//! production connection requires an already configured network/time.
use crate::board::net;
use crab_update::{archive_wire::ArchiveStream, provision::Provision};
use esp_idf_svc::sys as s;
use std::{
    ffi::{CStr, CString},
    io::{self, Read, Write},
    ptr,
    time::{Duration, Instant},
};
#[optimize(size)]
fn denied() -> io::Error {
    io::Error::other("OTA TLS refused")
}
pub struct Endpoint<'a> {
    pub host: &'a CStr,
    pub server_name: &'a CStr,
    pub port: u16,
    pub ca: &'a CStr,
    pub certificate: &'a CStr,
    pub private_key: &'a CStr,
}

/// Owns the SDK TLS context, no raw context escapes. Using the SDK's
/// underlying MbedTLS read is intentional: esp_tls_conn_read maps both
/// raw transport EOF and authenticated close_notify to zero.
pub struct SdkTls {
    tls: *mut s::esp_tls_t,
    ssl: *mut s::mbedtls_ssl_context,
    start: Instant,
    sent_close: bool,
    recv_close: bool,
    failed: bool,
    _material: Option<OwnedEndpoint>,
    _mqtt: Option<MqttProxy>,
}
impl SdkTls {
    /// Only the dedicated logic bridge uses nonblocking mode. All TLS
    /// authentication has already completed before changing the socket.
    #[optimize(size)]
    pub(crate) fn nonblocking(&mut self) -> io::Result<()> {
        let mut fd = -1;
        if unsafe { s::esp_tls_get_conn_sockfd(self.tls, &mut fd) } != s::ESP_OK || fd < 0 {
            return Err(denied());
        }
        let flags = unsafe { s::lwip_fcntl(fd, s::F_GETFL as i32, 0) };
        if flags < 0 || unsafe { s::lwip_fcntl(fd, s::F_SETFL as i32, flags | s::O_NONBLOCK as i32) } < 0 {
            return Err(denied());
        }
        Ok(())
    }
    #[optimize(size)]
    pub(crate) fn connect(e: &Endpoint<'_>) -> io::Result<Self> {
        if e.host.to_bytes().is_empty()
            || e.host.to_bytes().len() > 63
            || e.server_name.to_bytes().is_empty()
            || e.server_name.to_bytes().len() > 63
            || e.port == 0
            || [e.ca, e.certificate, e.private_key]
                .iter()
                .any(|c| c.to_bytes().is_empty() || c.to_bytes().len() > 16384)
        {
            return Err(denied());
        }
        let cfg = s::esp_tls_cfg_t {
            __bindgen_anon_1: s::esp_tls_cfg__bindgen_ty_1 {
                cacert_buf: e.ca.as_ptr().cast(),
            },
            __bindgen_anon_2: s::esp_tls_cfg__bindgen_ty_2 {
                cacert_bytes: e.ca.to_bytes_with_nul().len() as u32,
            },
            __bindgen_anon_3: s::esp_tls_cfg__bindgen_ty_3 {
                clientcert_buf: e.certificate.as_ptr().cast(),
            },
            __bindgen_anon_4: s::esp_tls_cfg__bindgen_ty_4 {
                clientcert_bytes: e.certificate.to_bytes_with_nul().len() as u32,
            },
            __bindgen_anon_5: s::esp_tls_cfg__bindgen_ty_5 {
                clientkey_buf: e.private_key.as_ptr().cast(),
            },
            __bindgen_anon_6: s::esp_tls_cfg__bindgen_ty_6 {
                clientkey_bytes: e.private_key.to_bytes_with_nul().len() as u32,
            },
            timeout_ms: 5_000,
            common_name: e.server_name.as_ptr(),
            skip_common_name: false,
            use_global_ca_store: false,
            is_plain_tcp: false,
            non_block: false,
            ..Default::default()
        };
        let tls = unsafe { s::esp_tls_init() };
        if tls.is_null() {
            return Err(denied());
        }
        let mut this = Self {
            tls,
            ssl: ptr::null_mut(),
            start: Instant::now(),
            sent_close: false,
            recv_close: false,
            failed: false,
            _material: None,
            _mqtt: None,
        };
        if unsafe {
            s::esp_tls_conn_new_sync(
                e.host.as_ptr(),
                e.host.to_bytes().len() as i32,
                e.port.into(),
                &cfg,
                tls,
            )
        } != 1
        {
            return Err(denied());
        }
        this.ssl = unsafe { s::esp_tls_get_ssl_context(tls) }.cast();
        if this.ssl.is_null() || unsafe { s::mbedtls_ssl_get_verify_result(this.ssl) } != 0 {
            return Err(denied());
        }
        Ok(this)
    }
    #[optimize(size)]
    fn check(&self) -> io::Result<()> {
        // SDK enforces a 5-second socket timeout per blocking operation.
        // Also refuse to begin more operations after the whole transfer
        // deadline (one in-progress socket call may finish up to 5s later).
        let budget=if self._mqtt.is_some(){600}else{120};
        if self.failed || self.start.elapsed() >= Duration::from_secs(budget) {
            return Err(denied());
        }
        Ok(())
    }
}
impl Drop for SdkTls {
    #[optimize(size)]
    fn drop(&mut self) {
        unsafe { s::esp_tls_conn_destroy(self.tls) };
    }
}
impl Read for SdkTls {
    #[optimize(size)]
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        if b.is_empty() || self.recv_close {
            return Ok(0);
        }
        let n = unsafe { s::mbedtls_ssl_read(self.ssl, b.as_mut_ptr(), b.len().min(1024)) };
        if n == s::MBEDTLS_ERR_SSL_WANT_READ {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        if n == s::MBEDTLS_ERR_SSL_PEER_CLOSE_NOTIFY {
            self.recv_close = true;
            return Ok(0);
        }
        if n <= 0 || n as usize > b.len() {
            self.failed = true;
            return Err(denied());
        }
        Ok(n as usize)
    }
}
impl Write for SdkTls {
    #[optimize(size)]
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.check()?;
        if self.sent_close || self.recv_close {
            return Err(denied());
        }
        if b.is_empty() {
            return Ok(0);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        let n = loop {
            let n = unsafe { s::mbedtls_ssl_write(self.ssl, b.as_ptr(), b.len().min(1024)) };
            if n != s::MBEDTLS_ERR_SSL_WANT_WRITE || Instant::now() >= deadline {
                break n;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        if n <= 0 || n as usize > b.len() {
            self.failed = true;
            return Err(denied());
        }
        Ok(n as usize)
    }
    #[optimize(size)]
    fn flush(&mut self) -> io::Result<()> {
        self.check()
    }
}
impl ArchiveStream for SdkTls {
    #[optimize(size)]
    fn finish_write(&mut self) -> io::Result<()> {
        self.check()?;
        if self.sent_close || unsafe { s::mbedtls_ssl_close_notify(self.ssl) } != 0 {
            self.failed = true;
            return Err(denied());
        }
        self.sent_close = true;
        Ok(())
    }
}

struct OwnedEndpoint {
    host: CString,
    server_name: CString,
    port: u16,
    ca: CString,
    certificate: CString,
    private_key: Option<CString>,
}
impl Drop for OwnedEndpoint {
    #[optimize(size)]
    fn drop(&mut self) {
        if let Some(key) = self.private_key.take() {
            let mut b = key.into_bytes_with_nul();
            b.fill(0);
        }
    }
}
impl OwnedEndpoint {
    #[optimize(size)]
    fn endpoint(&self) -> io::Result<Endpoint<'_>> {
        Ok(Endpoint {
            host: self.host.as_c_str(),
            server_name: self.server_name.as_c_str(),
            port: self.port,
            ca: self.ca.as_c_str(),
            certificate: self.certificate.as_c_str(),
            private_key: self.private_key.as_ref().ok_or_else(denied)?.as_c_str(),
        })
    }
}
impl SdkTls {
    /// Real configured management link only. Do not start Wi-Fi, set the
    /// clock from untrusted wire data, disable certificate validation, or
    /// fall back to TCP. The provider sets up the link and trusted clock
    /// using the user's existing explicit network configuration.
    #[allow(dead_code)]
    #[optimize(size)]
    pub(crate) fn connect_provisioned(p: &Provision) -> io::Result<Self> {
        if !net::link_ready() || super::ota_boot::clock_ms().is_none() {
            return Err(denied());
        }
        Self::connect_enrolled(p)
    }
    /// Used only by the actual pending-boot network owner after checking
    /// its saved config, current live IP and retained RTC clock floor.
    #[optimize(size)]
    pub(super) fn connect_enrolled(p: &Provision) -> io::Result<Self> {
        p.validate()?;
        let c = |b: &[u8]| CString::new(b).map_err(|_| denied());
        let proxy=MqttProxy::open_active(p)?;
        let owned = OwnedEndpoint {
            host: if proxy.is_some(){c(b"127.0.0.1")?}else{c(p.host.as_bytes())?},
            server_name: c(p.server_name.as_bytes())?,
            port: proxy.as_ref().map_or(p.port,|x|x.port),
            ca: c(&p.ca_pem)?,
            certificate: c(&p.client_cert_pem)?,
            private_key: Some(c(&p.client_key_pem)?),
        };
        let mut connection = Self::connect(&owned.endpoint()?)?;
        connection._material = Some(owned);
        connection._mqtt = proxy;
        Ok(connection)
    }
}

// A thread-owned route scope means normal LAN requests cannot inherit the
// MQTT route of another active worker. Pending boot initializes its own guard
// from the signed durable record before opening any authenticated streams.
struct ActiveMqtt{session:[u8;16],config:crab_master_rs::recovery_config::Config}
std::thread_local!{static ACTIVE_MQTT:std::cell::RefCell<Option<ActiveMqtt>>=const{std::cell::RefCell::new(None)};}
pub(super) struct MqttRouteGuard(std::marker::PhantomData<std::rc::Rc<()>>);
impl MqttRouteGuard{
    #[optimize(size)]
    pub(super) fn enter(session:[u8;16],config:crab_master_rs::recovery_config::Config)->io::Result<Self>{
        if session==[0;16]||!config.mqtt_complete||config.mqtt_port==0||config.broker.is_empty(){return Err(denied());}
        ACTIVE_MQTT.with(|slot|{let mut x=slot.borrow_mut();if x.is_some(){return Err(denied());}*x=Some(ActiveMqtt{session,config});Ok(Self(std::marker::PhantomData))})
    }
    pub(super) fn session()->Option<[u8;16]>{ACTIVE_MQTT.with(|slot|slot.borrow().as_ref().map(|x|x.session))}    #[optimize(size)]
    pub(super) fn cold_time(p:&Provision)->io::Result<([u8;144],[u8;32],u64)>{
        ACTIVE_MQTT.with(|slot|{
            let x=slot.borrow();let x=x.as_ref().ok_or_else(denied)?;let cfg=&x.config;
            let c=|s:&str|CString::new(s).map_err(|_|denied());
            let broker=c(&cfg.broker)?;let user=c(&cfg.user)?;let password=c(&cfg.mqtt_password)?;let board=c(&p.board_id())?;
            let settings=ProxyConfig{broker:broker.as_ptr(),user:user.as_ptr(),password:password.as_ptr(),board:board.as_ptr(),port:cfg.mqtt_port,keepalive:cfg.mqtt_keep_alive.clamp(5,600) as u16,session:x.session,purpose:1,key_ctx:ptr::null_mut(),sign:proxy_sign};
            let mut nonce=[0u8;32];unsafe{s::esp_fill_random(nonce.as_mut_ptr().cast(),nonce.len())};if nonce==[0;32]{return Err(denied());}
            let board=crab_update::transient_probe::board_hash(&p.board_id());let mut proof=[0;144];let mut elapsed=0;
            if !unsafe{crmt_time_request(&settings,board.as_ptr(),nonce.as_ptr(),proof.as_mut_ptr(),&mut elapsed)}{return Err(denied());}
            Ok((proof,nonce,elapsed))
        })
    }
}
impl Drop for MqttRouteGuard{fn drop(&mut self){ACTIVE_MQTT.with(|slot|{slot.borrow_mut().take();});}}
#[repr(C)]
struct ProxyConfig{
    broker:*const std::ffi::c_char,user:*const std::ffi::c_char,password:*const std::ffi::c_char,board:*const std::ffi::c_char,
    port:u16,keepalive:u16,session:[u8;16],purpose:u8,
    key_ctx:*mut std::ffi::c_void,sign:unsafe extern "C" fn(*mut std::ffi::c_void,*const u8,*mut u8)->bool,
}
extern "C"{
    fn crmt_proxy_open(config:*const ProxyConfig,port:*mut u16)->*mut std::ffi::c_void;
    fn crmt_proxy_stop(proxy:*mut std::ffi::c_void);
    fn crmt_time_request(config:*const ProxyConfig,board:*const u8,nonce:*const u8,proof:*mut u8,elapsed:*mut u64)->bool;
}
unsafe extern "C" fn proxy_sign(ctx:*mut std::ffi::c_void,digest:*const u8,out:*mut u8)->bool{
    if ctx.is_null()||digest.is_null()||out.is_null(){return false;}
    let key=unsafe{&*(ctx.cast::<crab_update::control::DeviceSigningKey>())};
    let digest=unsafe{&*(digest.cast::<[u8;32]>())};
    let Ok(sig)=crab_update::mqtt_stream::sign_open_digest(key,digest) else{return false;};
    unsafe{ptr::copy_nonoverlapping(sig.as_ptr(),out,64)};true
}
struct MqttProxy{raw:*mut std::ffi::c_void,port:u16}
impl MqttProxy{
    #[optimize(size)]
    fn open_active(p:&Provision)->io::Result<Option<Self>>{
        ACTIVE_MQTT.with(|slot|{
            let x=slot.borrow();let Some(x)=x.as_ref() else{return Ok(None)};
            let cfg=&x.config;
            let c=|s:&str|CString::new(s).map_err(|_|denied());
            let broker=c(&cfg.broker)?;let user=c(&cfg.user)?;let password=c(&cfg.mqtt_password)?;let board=c(&p.board_id())?;
            let mut key=crab_update::control::DeviceSigningKey::from_slice(&p.device_signing).map_err(|_|denied())?;
            let settings=ProxyConfig{broker:broker.as_ptr(),user:user.as_ptr(),password:password.as_ptr(),board:board.as_ptr(),
                port:cfg.mqtt_port,keepalive:cfg.mqtt_keep_alive.clamp(5,600) as u16,session:x.session,purpose:1,key_ctx:(&mut key as *mut crab_update::control::DeviceSigningKey).cast(),sign:proxy_sign};
            let mut port=0;let raw=unsafe{crmt_proxy_open(&settings,&mut port)};
            if raw.is_null(){return Err(denied());}
            let proxy=Self{raw,port};if port==0{return Err(denied());}Ok(Some(proxy))
        })
    }
}
impl Drop for MqttProxy{fn drop(&mut self){unsafe{crmt_proxy_stop(self.raw)}}}
