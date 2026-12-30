//! Host TLS adapters. Keys and trust anchors are supplied by the caller.
use crab_update::direct::{client_handshake, server_handshake};
fn invalid() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "Некорректный прямой канал обновления",
    )
}
use crab_update::engine::{Engine, Flash, Grant, ReceiverPolicy, State};
use crab_update::manifest::{verify_payload, VerifiedManifest};
use crab_update::preflight::{self, Rights, VerifiedPlan};
use crab_update::transport::{self, Frame};
use p256::ecdsa::VerifyingKey;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection, StreamOwned,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{self, Cursor, Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn tls_error(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, error.to_string())
}

fn roots(certs: Vec<CertificateDer<'static>>) -> io::Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    for cert in certs {
        roots.add(cert).map_err(tls_error)?;
    }
    if roots.is_empty() {
        return Err(invalid());
    }
    Ok(roots)
}

pub struct ServerTls(Arc<ServerConfig>);
pub struct ClientTls(Arc<ClientConfig>);

impl ServerTls {
    /// Require a client certificate chaining to the supplied management CA.
    pub fn new(
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
        client_ca: Vec<CertificateDer<'static>>,
    ) -> io::Result<Self> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
            Arc::new(roots(client_ca)?),
            provider.clone(),
        )
        .build()
        .map_err(tls_error)?;
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(tls_error)?
            .with_client_cert_verifier(verifier)
            .with_single_cert(chain, key)
            .map_err(tls_error)?;
        // Do not allow replayable TLS 1.3 early data.
        config.max_early_data_size = 0;
        Ok(Self(Arc::new(config)))
    }

    /// Complete mTLS before exposing any application bytes. Callers must
    /// additionally authorize the verified leaf for the specific board.
    pub(crate) fn accept(
        &self,
        mut socket: TcpStream,
        timeout: Duration,
    ) -> io::Result<(StreamOwned<ServerConnection, TcpStream>, [u8; 32])> {
        set_timeout(&socket, timeout)?;
        let mut connection = ServerConnection::new(self.0.clone()).map_err(tls_error)?;
        let start = Instant::now();
        while connection.is_handshaking() {
            set_timeout(
                &socket,
                timeout
                    .checked_sub(start.elapsed())
                    .filter(|t| !t.is_zero())
                    .ok_or(io::ErrorKind::TimedOut)?,
            )?;
            connection.complete_io(&mut socket)?;
        }
        let leaf = connection
            .peer_certificates()
            .and_then(|certs| certs.first())
            .ok_or_else(|| tls_error("missing client certificate"))?;
        let fingerprint = Sha256::digest(leaf.as_ref()).into();
        set_timeout(&socket, timeout)?;
        Ok((StreamOwned::new(connection, socket), fingerprint))
    }
}

impl ClientTls {
    /// Server hostname is checked by rustls when connecting.
    pub fn new(
        server_ca: Vec<CertificateDer<'static>>,
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> io::Result<Self> {
        let config =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_safe_default_protocol_versions()
                .map_err(tls_error)?
                .with_root_certificates(roots(server_ca)?)
                .with_client_auth_cert(chain, key)
                .map_err(tls_error)?;
        Ok(Self(Arc::new(config)))
    }

    pub fn connect(
        &self,
        socket: TcpStream,
        server_name: &str,
        timeout: Duration,
    ) -> io::Result<StreamOwned<ClientConnection, TcpStream>> {
        set_timeout(&socket, timeout)?;
        let name = ServerName::try_from(server_name.to_owned()).map_err(tls_error)?;
        let mut connection = ClientConnection::new(self.0.clone(), name).map_err(tls_error)?;
        let mut socket = socket;
        while connection.is_handshaking() {
            connection.complete_io(&mut socket)?;
        }
        Ok(StreamOwned::new(connection, socket))
    }
}

fn set_timeout(socket: &TcpStream, timeout: Duration) -> io::Result<()> {
    socket.set_read_timeout(Some(timeout))?;
    socket.set_write_timeout(Some(timeout))
}

#[derive(Clone)]
pub struct Identity {
    /// SHA-256 of the verified leaf certificate DER.
    pub certificate_sha256: [u8; 32],
    pub board_id: String,
    pub maintenance: bool,
    pub rights: Rights,
}

/// Keep one issuer for the lifetime of the engine, shared across transports.
#[derive(Default)]
pub struct SessionIssuer(AtomicU64);

impl SessionIssuer {
    pub fn issue(&self) -> io::Result<u64> {
        self.0
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_add(1))
            .map(|n| n + 1)
            .map_err(|_| invalid())
    }
}

/// Serve one verified TLS connection. The health callback must perform the
/// device's real local health procedure. No success is inferred from commit.
#[allow(clippy::too_many_arguments)]
pub fn serve<F: Flash>(
    socket: TcpStream,
    tls: &ServerTls,
    identities: &[Identity],
    issuer: &SessionIssuer,
    engine: &mut Engine<F>,
    policy: ReceiverPolicy<'_>,
    timeout: Duration,
    mut health: impl FnMut(&mut Engine<F>),
) -> io::Result<()> {
    let (mut stream, fingerprint) = tls.accept(socket, timeout)?;
    let identity = identities
        .iter()
        .find(|i| i.certificate_sha256 == fingerprint && i.board_id == policy.inventory.board_id)
        .filter(|i| i.rights.authenticated && i.maintenance)
        .ok_or_else(|| tls_error("Нет прав обновления платы"))?;
    let mut nonce = [0; 32];
    getrandom::getrandom(&mut nonce).map_err(|e| io::Error::other(e.to_string()))?;
    let session = issuer.issue()?;
    server_handshake(&mut stream, nonce, session, policy.inventory)?;
    let grant = Grant {
        board_id: &identity.board_id,
        session,
        maintenance: identity.maintenance,
        rights: identity.rights,
    };
    let start = Instant::now();
    let result = (|| loop {
        let request = transport::read_frame(&mut stream)?;
        let commit = matches!(request, Frame::Commit { .. });
        let now = start.elapsed().as_millis().min(u64::MAX as u128) as u64;
        let reply = transport::dispatch(request, engine, policy, grant, now);
        stream.write_all(&transport::encode(&reply)?)?;
        stream.flush()?;
        if commit && engine.state() == State::PendingHealth {
            health(engine);
        }
    })();
    if matches!(engine.state(), State::Receiving | State::Verified) {
        let _ = engine.abort(session);
    }
    result
}

fn exchange(stream: &mut (impl Read + Write), frame: &Frame) -> io::Result<Frame> {
    stream.write_all(&transport::encode(frame)?)?;
    stream.flush()?;
    match transport::read_frame(stream)? {
        Frame::Error { code } => Err(io::Error::other(format!("Ошибка обновления {code}"))),
        reply => Ok(reply),
    }
}

/// Verify the signed manifest and plan against inventory before sending Begin.
pub fn plan(
    inventory: &crab_update::preflight::Inventory,
    manifest: &[u8],
    signature: &[u8],
    key_id: &str,
    key: &VerifyingKey,
    rights: Rights,
    selected: &[&str],
) -> io::Result<VerifiedPlan> {
    let verified = VerifiedManifest::verify(manifest, signature, key_id, key).map_err(tls_error)?;
    let result = if selected.is_empty() {
        preflight::preflight(verified, inventory, rights)
    } else {
        preflight::preflight_selected(verified, inventory, rights, selected)
    };
    result.map_err(tls_error)
}

/// Send a verified plan. Payloads are checked locally before any write.
/// A timeout or lost connection after commit leaves the result unknown.
pub fn send(
    stream: &mut (impl Read + Write),
    session: u64,
    plan: &VerifiedPlan,
    selected: &[&str],
    payloads: &BTreeMap<String, Vec<u8>>,
    health_timeout: Duration,
) -> io::Result<()> {
    stage_and_commit(stream, session, plan, selected, payloads)?;
    let start = Instant::now();
    loop {
        match exchange(stream, &Frame::Status { session })? {
            Frame::Progress {
                session: s, state, ..
            } if s == session && state == State::Success as u8 => return Ok(()),
            Frame::Progress {
                session: s, state, ..
            } if s == session && state == State::PendingHealth as u8 => {}
            _ => return Err(invalid()),
        }
        if start.elapsed() >= health_timeout {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

// Returns after Commit was written. A lost response is ambiguous and can
// only be resolved by a fresh authenticated inventory.
fn stage_and_commit(
    stream: &mut (impl Read + Write),
    session: u64,
    plan: &VerifiedPlan,
    selected: &[&str],
    payloads: &BTreeMap<String, Vec<u8>>,
) -> io::Result<()> {
    if session == 0
        || plan.actions().is_empty()
        || !selected
            .iter()
            .copied()
            .eq(plan.requested().iter().map(String::as_str))
    {
        return Err(invalid());
    }
    for action in plan.actions() {
        let data = payloads.get(&action.id).ok_or_else(invalid)?;
        verify_payload(Cursor::new(data), action.size, &action.sha256).map_err(tls_error)?;
    }
    let begin = Frame::Begin {
        manifest: plan.signed_bytes().to_vec(),
        signature: plan.signature().to_vec(),
        selected: plan.requested().to_vec(),
    };
    let chunk = match exchange(stream, &begin)? {
        Frame::Ready { session: s, chunk }
            if s == session && chunk > 0 && chunk as usize <= transport::MAX_DATA =>
        {
            chunk as usize
        }
        _ => return Err(invalid()),
    };
    for (index, action) in plan.actions().iter().enumerate() {
        let data = &payloads[&action.id];
        let mut offset = 0u32;
        for part in data.chunks(chunk) {
            offset = transport::send_chunk(stream, session, &action.id, offset, part, 0)?;
        }
        match exchange(stream, &Frame::Status { session })? {
            Frame::Progress {
                session: s,
                state,
                index: i,
                offset: o,
            } if s == session
                && state == State::Receiving as u8
                && i as usize == index
                && o == action.size => {}
            _ => return Err(invalid()),
        }
        match exchange(stream, &Frame::Verify { session })? {
            Frame::Progress {
                session: s,
                index: i,
                ..
            } if s == session && i as usize == index + 1 => {}
            _ => return Err(invalid()),
        }
    }
    stream.write_all(&transport::encode(&Frame::Commit { session })?)?;
    stream.flush()?;
    match transport::read_frame(stream) {
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::ConnectionAborted
                    | io::ErrorKind::BrokenPipe
                    | io::ErrorKind::TimedOut
            ) =>
        {
            Ok(())
        }
        Err(e) => Err(e),
        Ok(Frame::Error { code }) => Err(io::Error::other(format!("Ошибка обновления {code}"))),
        Ok(Frame::Progress {
            session: s, state, ..
        }) if s == session && state == State::PendingHealth as u8 => Ok(()),
        _ => Err(invalid()),
    }
}

/// Authenticate and obtain the device's current inventory.
pub fn inventory(
    stream: &mut (impl Read + Write),
) -> io::Result<(u64, crab_update::preflight::Inventory)> {
    client_handshake(stream)
}

/// A reboot can destroy the original connection. Only a fresh authenticated
/// inventory matching the requested board and every planned image confirms it.
pub fn confirmed(plan: &VerifiedPlan, inv: &crab_update::preflight::Inventory) -> bool {
    let manifest = plan.manifest();
    if inv.board_id != plan.board_id()
        || inv.chip != manifest.chip
        || inv.cpu != manifest.cpu
        || inv.layout != manifest.layout
        || inv.profile_id != manifest.profile_id
        || inv.runtime != manifest.runtime
        || inv.flash_bytes < manifest.flash_min_bytes
        || !inv.update_v1
        || inv.transaction_active
        || inv.ota_state != preflight::OtaState::Valid
        || !matches!(inv.running_slot, preflight::Slot::A | preflight::Slot::B)
        || inv.sequence != plan.manifest().sequence
        || inv.security_epoch != plan.manifest().security_epoch
    {
        return false;
    }
    plan.actions().iter().all(|action| match action.kind {
        preflight::ActionKind::Core => {
            let Some(core) = plan.manifest().core.as_ref() else {
                return false;
            };
            inv.core_sha256 == action.sha256
                && inv.core_version == core.version
                && inv.core_build_id == core.build_id
                && inv.core_abi == core.abi
                && inv.service_abi == core.service_abi
        }
        preflight::ActionKind::Component => inv.components.iter().any(|c| {
            c.id == action.id
                && c.sha256 == action.sha256
                && plan
                    .manifest()
                    .components
                    .iter()
                    .any(|m| m.id == c.id && m.version == c.version && m.build_id == c.build_id)
        }),
    })
}

/// Send over an established verified connection, then reconnect after a
/// possible reboot. The same TLS trust and hostname are checked on every
/// attempt. The caller supplies the endpoint used for the original connection.
#[allow(clippy::too_many_arguments)]
pub fn send_with_reconnect(
    mut stream: StreamOwned<ClientConnection, TcpStream>,
    tls: &ClientTls,
    address: std::net::SocketAddr,
    server_name: &str,
    plan: &VerifiedPlan,
    session: u64,
    selected: &[&str],
    payloads: &BTreeMap<String, Vec<u8>>,
    timeout: Duration,
) -> io::Result<()> {
    stage_and_commit(&mut stream, session, plan, selected, payloads)?;
    drop(stream);
    let start = Instant::now();
    while start.elapsed() < timeout {
        let attempt = (|| {
            let socket = TcpStream::connect_timeout(&address, Duration::from_secs(3).min(timeout))?;
            let mut channel =
                tls.connect(socket, server_name, Duration::from_secs(5).min(timeout))?;
            let (_, inv) = client_handshake(&mut channel)?;
            if inv.board_id != plan.board_id() {
                return Err(tls_error("Другая плата"));
            }
            Ok(confirmed(plan, &inv))
        })();
        match attempt {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Err(e),
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_millis(200).min(timeout));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "Здоровье обновления не подтверждено",
    ))
}
