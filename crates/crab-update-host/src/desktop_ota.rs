//! Explicitly provisioned desktop transient OTA. No automatic enrollment.
use crate::{
    direct::{Identity, ServerTls},
    transient_authority::live::{LiveEvent, LiveOutcome},
    upload_route::{BootEvidence, ImageSizes},
};
use crab_update::{
    next_transaction::Offer,
    preflight::{Inventory, Rights},
    recovery::{Plan, Transaction},
    transient_probe::{self, Measurement},
};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey, signature::Signer};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    net::{SocketAddr, TcpListener},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
#[cfg(test)]
#[path = "desktop_ota_test_certs.rs"]
mod test_certs;

const RIGHTS: Rights = Rights {
    authenticated: true,
    core: true,
    components: true,
};
const MAIN_ID: &str = "crab-main";
const RECOVERY_ID: &str = "crab-recovery";
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

/// Authenticated stream retained after the board's signed measurement.
pub struct LogicStream(
    rustls::StreamOwned<rustls::ServerConnection, std::net::TcpStream>,
    Inventory,
    BootEvidence,
    // Keep an MQTT proxy alive for the life of this authenticated stream.
    #[allow(dead_code)] Option<crate::mqtt_relay::Relay>,
);
impl LogicStream {
    pub fn set_write_timeout(&self, timeout: Duration) -> io::Result<()> {
        self.0.sock.set_write_timeout(Some(timeout))
    }
    pub fn inventory(&self) -> &Inventory {
        &self.1
    }
    pub fn evidence(&self) -> BootEvidence {
        self.2
    }
}
impl io::Read for LogicStream {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.read(b)
    }
}
impl io::Write for LogicStream {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}
/// Wake the selected board and authenticate the exact completed successor
/// on the same TLS stream that will carry the existing logic login and upload.
pub fn open_logic_stream(
    path: &Path,
    selected_host: &str,
    board: &str,
    after: bool,
    cancel: &AtomicBool,
) -> Result<LogicStream, String> {
    open_logic(path, Some(selected_host), board, after, cancel, None).map_err(|e| e.to_string())
}
/// Select the already locally enrolled device by exact identity, not its
/// old private IP. Unknown boards discovered on an open broker cannot flash.
pub fn mqtt_profile(config_dir:Option<&Path>,board:&str)->Result<PathBuf,String>{
    if !valid_profile_name(board){return Err(invalid().to_string());}
    let path=config_dir.ok_or_else(invalid).map_err(|e|e.to_string())?.join("ota").join(board).join("ota.json");
    if configured_board_id(&path)?!=board{return Err(invalid().to_string());}
    Ok(path)
}
pub fn open_logic_mqtt(path:&Path,board:&str,broker:crate::mqtt_stream::Broker,after:bool,cancel:&AtomicBool)->Result<LogicStream,String>{
    open_logic(path,None,board,after,cancel,Some(broker)).map_err(|e|e.to_string())
}
pub fn configured_logic_target(path: &Path, selected_host: &str) -> Result<String, String> {
    let setup = Setup::load(path).map_err(|e| e.to_string())?;
    if setup.config.logic_host.as_deref() != Some(selected_host) {
        return Err(invalid().to_string());
    }
    Ok(setup.config.board_id)
}
fn open_logic(
    path: &Path,
    selected_host: Option<&str>,
    board: &str,
    after: bool,
    cancel: &AtomicBool,
    broker: Option<crate::mqtt_stream::Broker>,
) -> io::Result<LogicStream> {
    use std::io::Write;
    let setup = Setup::load(path)?;
    if setup.config.board_id != board
        || (broker.is_none() && setup.config.logic_host.as_deref() != selected_host) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let (tls, id) = setup.tls()?;
    let listener = if broker.is_some() {TcpListener::bind("127.0.0.1:0")?}else{TcpListener::bind(setup.config.listen)?};
    listener.set_nonblocking(true)?;
    let relay = if let Some(b)=broker{
        Some(start_mqtt_relay(&setup,path,b,listener.local_addr()?,None)?)
    }else{None};
    wait_poll_with_wake(&listener, &tls, &id, 3, cancel, if relay.is_some(){None}else{LanWake::open(&setup)})?;
    let start = Instant::now();
    let socket = loop {
        if cancel.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && start.elapsed() < PROBE_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(30))
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::ErrorKind::TimedOut.into());
            }
            Err(e) => return Err(e),
        }
    };
    socket.set_nonblocking(false)?;
    let (mut stream, pin) = tls.accept(socket, Duration::from_secs(15))?;
    if pin != id.certificate_sha256 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let (inventory, measurement) = logic_handshake(&mut stream, &setup.device_key, |m| {
        let inventory = verified_measurement(&setup, m, after)?;
        if inventory.transaction_active {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(inventory)
    })?;
    stream
        .sock
        .set_read_timeout(Some(Duration::from_millis(200)))?;
    stream
        .sock
        .set_write_timeout(Some(Duration::from_secs(120)))?;
    stream.flush()?;
    let evidence = BootEvidence {
        authenticated: true,
        transaction: Some(Transaction { generation: measurement.transaction_generation, id: measurement.transaction_id }),
        table_sha256: measurement.table_sha256,
        bootloader_sha256: measurement.bootloader_sha256,
        validated_rollback: measurement.validated_rollback,
        flash_encrypted: measurement.flash_encrypted,
    };
    Ok(LogicStream(stream, inventory, evidence, relay))
}

fn start_mqtt_relay(setup:&Setup,path:&Path,broker:crate::mqtt_stream::Broker,local:SocketAddr,session:Option<[u8;16]>)->io::Result<crate::mqtt_relay::Relay>{
    let authority=SigningKey::from_slice(&read(&setup.root.join("authority.key"),32)?).map_err(|_|invalid())?;
    if authority.verifying_key()==&setup.main_key||authority.verifying_key()==&setup.recovery_key||authority.verifying_key()==&setup.device_key{return Err(invalid());}
    let board=setup.config.board_id.clone();
    let hash=transient_probe::board_hash(&board);
    let path=path.to_owned();
    let time=move|nonce|sign_time(&path,hash,nonce).map_err(io::Error::other);
    match session {
        Some(id)=>crate::mqtt_relay::start_session(broker,board,authority,setup.device_key,local,id,time),
        None=>crate::mqtt_relay::start(broker,board,authority,setup.device_key,local,time)
    }
}
#[cfg(windows)]
fn durable_mqtt_session(setup:&Setup)->io::Result<[u8;16]>{
    use std::io::Write;
    let path=setup.package_root.join("mqtt-session.bin");
    match read(&path,16){
        Ok(bytes)=>{let id:[u8;16]=bytes.try_into().map_err(|_|invalid())?;
            if id==[0;16]{return Err(invalid());}Ok(id)}
        Err(e) if e.kind()==io::ErrorKind::NotFound=>{
            let mut id=[0;16];getrandom::getrandom(&mut id).map_err(|_|invalid())?;
            if id==[0;16]{return Err(invalid());}
            let mut f=fs::OpenOptions::new().create_new(true).write(true).open(path)?;
            f.write_all(&id)?;f.sync_all()?;Ok(id)
        }
        Err(e)=>Err(e)
    }
}

fn logic_handshake<T>(
    stream: &mut (impl io::Read + io::Write),
    key: &VerifyingKey,
    verify: impl FnOnce(&Measurement) -> io::Result<T>,
) -> io::Result<(T, Measurement)> {
    let mut selector = [0; 8];
    stream.read_exact(&mut selector)?;
    if &selector != b"TR4LSEL1" {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut challenge = [0; 32];
    getrandom::getrandom(&mut challenge).map_err(|_| invalid())?;
    transient_probe::send_challenge(stream, challenge)?;
    let mut proof = [0; transient_probe::RESPONSE_BYTES];
    stream.read_exact(&mut proof)?;
    let measurement = Measurement::verify(&proof, challenge, key)?;
    let value = verify(&measurement)?;
    Ok((value, measurement))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    /// Explicit local management interface and port enrolled on the device.
    listen: SocketAddr,
    board_id: String,
    #[serde(default)]
    logic_host: Option<String>,
    /// Operator explicitly attests the OS clock is synchronized and trusted.
    #[serde(default)]
    trust_os_clock: bool,
    #[serde(default)]
    time_floor_unix_seconds: Option<u64>,
}
struct Setup {
    root: PathBuf,
    package_root: PathBuf,
    config: Config,
    main_key: VerifyingKey,
    recovery_key: VerifyingKey,
    device_key: VerifyingKey,
    old: Plan,
    old_transaction: Transaction,
    inventory: Inventory,
    package: crate::transient_authority::live::LivePackage,
}

/// Local USB enrollment persists a profile per physical MAC. An IP address is
/// only a routing hint: open_logic still verifies the pinned board key, TLS
/// certificate, signed inventory and exact transaction. Never consult a project
/// path for credentials or discover a profile on a remote peer's instructions.
pub fn resolve_network_profile(
    config_dir: Option<&Path>,
    selected_host: &str,
    override_path: Option<PathBuf>,
) -> Result<Option<PathBuf>, String> {
    if let Some(path) = override_path {
        configured_logic_target(&path, selected_host)?;
        return Ok(Some(path));
    }
    let Some(dir) = config_dir else { return Ok(None); };
    let root = dir.join("ota");
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let mut found = None;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue; };
        if !valid_profile_name(name) { continue; }
        if !entry.file_type().map_err(|e| e.to_string())?.is_dir() { continue; }
        let path = entry.path().join("ota.json");
        // Only fully committed enrollment publishes ota.json.
        let raw = match read(&path, 4096) {
            Ok(raw) => raw,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.to_string()),
        };
        let config: Config = serde_json::from_slice(&raw).map_err(|_| invalid().to_string())?;
        if config.board_id != name { return Err(invalid().to_string()); }
        if config.logic_host.as_deref() == Some(selected_host) {
            if found.is_some() {
                return Err("Несколько OTA-профилей для одного адреса. Выберите плату заново.".into());
            }
            configured_logic_target(&path, selected_host)?;
            found = Some(path);
        }
    }
    Ok(found)
}

fn valid_profile_name(s: &str) -> bool {
    s.strip_prefix("c6-").is_some_and(|mac| {
        mac.len() == 12 && mac.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// Public board signing pins from successfully enrolled local profiles.
pub fn discovery_pins(config_dir:Option<&Path>)->Result<std::collections::BTreeMap<String,VerifyingKey>,String>{
    let mut pins=std::collections::BTreeMap::new();
    let Some(dir)=config_dir else{return Ok(pins)};
    let root=dir.join("ota");
    let entries=match fs::read_dir(root){Ok(e)=>e,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(pins),Err(e)=>return Err(e.to_string())};
    for entry in entries {
        let entry=entry.map_err(|e|e.to_string())?;
        let name=entry.file_name();let Some(name)=name.to_str() else{continue};
        if !valid_profile_name(name)||!entry.file_type().map_err(|e|e.to_string())?.is_dir(){continue;}
        let path=entry.path().join("ota.json");
        if !path.is_file(){continue;}
        let config:Config=serde_json::from_slice(&read(&path,4096).map_err(|e|e.to_string())?).map_err(|_|invalid().to_string())?;
        if config.board_id!=name{return Err(invalid().to_string());}
        pins.insert(name.to_owned(),public(&entry.path().join("device.pub")).map_err(|e|e.to_string())?);
    }
    Ok(pins)
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Некорректная конфигурация OTA")
}
fn read(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    if !fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take((max + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > max {
        return Err(invalid());
    }
    Ok(bytes)
}
fn public(path: &Path) -> io::Result<VerifyingKey> {
    let bytes = read(path, 65)?;
    if bytes.len() != 65 || bytes[0] != 4 {
        return Err(invalid());
    }
    VerifyingKey::from_sec1_bytes(&bytes).map_err(|_| invalid())
}
fn offer(path: &Path) -> io::Result<Offer> {
    let raw = read(path, 32768)?;
    let mut input = raw.as_slice();
    let offer = Offer::read_from(&mut input)?;
    if !input.is_empty() {
        return Err(invalid());
    }
    Ok(offer)
}
/// An active package selector is written only after the next offer has been
/// fully verified and synced. TLS keys and durable authority DB stay in the
/// original profile; no fork of transaction state and no release key needed.
fn package_root(root: &Path) -> io::Result<PathBuf> {
    let pointer = root.join("active-package.txt");
    match fs::symlink_metadata(&pointer) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(root.to_owned()),
        Err(e) => Err(e),
        Ok(_) => {
            let raw = read(&pointer, 96)?;
            let name = std::str::from_utf8(&raw).map_err(|_| invalid())?;
            if !name.starts_with("repeat-") || !name.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-' || matches!(b,b'r'|b'p'|b't')) {
                return Err(invalid());
            }
            let candidate = root.join(name);
            if !fs::symlink_metadata(&candidate)?.file_type().is_dir()
                || fs::canonicalize(&candidate)?.parent() != Some(fs::canonicalize(root)?.as_path()) { return Err(invalid()); }
            Ok(candidate)
        }
    }
}
impl Setup {
    fn load(path: &Path) -> io::Result<Self> {
        use crate::transient_authority::live::{ImageTrust, LivePackage};
        if !path.is_absolute() {
            return Err(invalid());
        }
        let root = path.parent().ok_or_else(invalid)?.to_owned();
        if !fs::symlink_metadata(&root)?.file_type().is_dir() {
            return Err(invalid());
        }
        let config: Config = serde_json::from_slice(&read(path, 4096)?).map_err(|_| invalid())?;
        if config.board_id.is_empty()
            || config.board_id.len() > 128
            || config.listen.port() == 0
            || config.listen.ip().is_unspecified()
        {
            return Err(invalid());
        }
        let main_key = public(&root.join("main.pub"))?;
        let recovery_key = public(&root.join("recovery.pub"))?;
        let device_key = public(&root.join("device.pub"))?;
        if main_key == recovery_key || main_key == device_key || recovery_key == device_key {
            return Err(invalid());
        }
        let package_root = package_root(&root)?;
        let old_offer = offer(&package_root.join("old-full-offer.bin"))?;
        let old = old_offer
            .authorize(&main_key, MAIN_ID, &recovery_key, RECOVERY_ID, RIGHTS)
            .map_err(|_| invalid())?;
        let next_offer = offer(&package_root.join("next-full-offer.bin"))?;
        let inventory = Inventory::decode(&next_offer.inventory).map_err(|_| invalid())?;
        let (manifest, _) = old.main_manifest();
        let manifest: crab_update::manifest::Manifest =
            serde_json::from_slice(manifest).map_err(|_| invalid())?;
        let core = manifest.core.ok_or_else(invalid)?;
        if old.board_id() != config.board_id
            || inventory.board_id != config.board_id
            || inventory.core_sha256 != old.main_image().sha256
            || inventory.sequence != old.sequence()
            || inventory.security_epoch != old.security_epoch()
            || inventory.core_version != core.version
            || inventory.core_build_id != core.build_id
            || inventory.core_abi != core.abi
            || inventory.service_abi != core.service_abi
            || inventory.chip != "esp32c6"
            || inventory.layout != "transient4-v1"
        {
            return Err(invalid());
        }
        let package = LivePackage::open(
            &package_root,
            &old,
            ImageTrust {
                main: &main_key,
                main_id: MAIN_ID,
                recovery: &recovery_key,
                recovery_id: RECOVERY_ID,
            },
            RIGHTS,
        )?;
        if inventory.transaction_active
            || inventory.transaction.is_some()
            || old_offer.transaction.generation.checked_add(1)
                != Some(package.transaction().generation)
            || old_offer.transaction.id == package.transaction().id
        {
            return Err(invalid());
        }
        Ok(Self {
            root,
            package_root,
            config,
            main_key,
            recovery_key,
            device_key,
            old,
            old_transaction: old_offer.transaction,
            inventory,
            package,
        })
    }
    fn tls(&self) -> io::Result<(ServerTls, Identity)> {
        let cert = |name: &str| read(&self.root.join(name), 16384);
        let client = cert("client.der")?;
        let tls = ServerTls::new(
            vec![cert("server.der")?.into()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(cert("server.pk8")?).into(),
            vec![cert("ca.der")?.into()],
        )?;
        let id = Identity {
            certificate_sha256: Sha256::digest(client).into(),
            board_id: self.config.board_id.clone(),
            maintenance: true,
            rights: RIGHTS,
        };
        Ok((tls, id))
    }
}

/// Validate the signed immutable package before exposing sizes to route selection.
pub fn package_sizes(config_path: &Path) -> Result<ImageSizes, String> {
    let setup = Setup::load(config_path).map_err(|e| e.to_string())?;
    Ok(ImageSizes {
        main: setup.package.plan().main_image().bytes,
        temporary: Some(setup.package.plan().recovery_image().bytes),
    })
}
/// The exact bundled pair must support recovering an MQTT transaction on
/// either next image; do not infer this from semantic version alone.
#[cfg(windows)]
pub fn bundled_mqtt_assets(assets_dir:&Path)->Result<bool,String>{
    let assets=crate::enrollment::Assets::load(assets_dir).map_err(|e|e.to_string())?;
    Ok(assets.main.windows(b"CRAB_MQTT_OTA_MAIN_V1".len()).any(|x|x==b"CRAB_MQTT_OTA_MAIN_V1")&&
        assets.recovery.windows(b"CRAB_MQTT_OTA_RECOVERY_V1".len()).any(|x|x==b"CRAB_MQTT_OTA_RECOVERY_V1"))
}
/// Local USB enrollment pins independent signing keys to this editor's
/// trusted release channel. Prepare a new offer from the bundled managed
/// image only after an authenticated Current measurement. Never downgrade;
/// equal-version changed bytes require explicit force and a higher sequence.
#[cfg(windows)]
pub fn prepare_bundled_release(
    config_path: &Path,
    assets_dir: &Path,
    observed: &Inventory,
    evidence: BootEvidence,
    force: bool,
) -> Result<bool, String> {
    use crate::{enrollment::{Assets,manifest},transient_authority::{windows_sqlite::WindowsStore,DurableStore,live::{ImageTrust,LivePackage}}};
    use crab_update::{next_transaction::CompactOffer,recovery::Phase};
    use std::{io::Write,os::windows::fs::OpenOptionsExt};
    let run=|| -> io::Result<bool> {
        // Explicit historical lab configs have no local enrolled release keys.
        let root=config_path.parent().ok_or_else(invalid)?;
        if !root.join("main.key").is_file() || !root.join("recovery.key").is_file() || !assets_dir.join("main.bin").is_file() {
            return Ok(false);
        }
        let assets=Assets::load(assets_dir)?;
        let version=semver::Version::parse(&assets.version).map_err(io::Error::other)?;
        let installed=semver::Version::parse(&observed.core_version).map_err(io::Error::other)?;
        let main_sha:[u8;32]=Sha256::digest(&assets.main).into();
        let same=main_sha==observed.core_sha256;
        if same { return Ok(false); }
        if version<installed || (version==installed && !force) { return Ok(false); }
        if !evidence.authenticated || !evidence.validated_rollback || evidence.flash_encrypted
            || observed.transaction_active || observed.transaction.is_some() {
            return Err(invalid());
        }
        let tx=evidence.transaction.ok_or_else(invalid)?;
        let _lock=fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
            .share_mode(0).open(root.join("force-package.lock"))?;
        let setup=Setup::load(config_path)?;
        if observed.board_id!=setup.config.board_id { return Err(invalid()); }
        let mut store=WindowsStore::open(&root.join("authority-db"))?;
        let state=store.load()?;
        let j=state.journal();
        if j.phase()!=Phase::Complete || j.tx()!=tx {return Err(invalid());}
        let (old,old_path)=if j.matches(&setup.old) && j.tx()==setup.old_transaction {
            (&setup.old,setup.package_root.join("old-full-offer.bin"))
        }else if j.matches(setup.package.plan()) && j.tx()==setup.package.transaction() {
            (setup.package.plan(),setup.package_root.join("next-full-offer.bin"))
        }else {return Err(invalid())};
        if old.main_image().sha256!=observed.core_sha256 || old.sequence()!=observed.sequence
            || old.security_epoch()!=observed.security_epoch {return Err(invalid());}
        if j.tx()==setup.old_transaction && setup.package.plan().main_image().sha256==main_sha
            && setup.package.plan().sequence()>old.sequence() {return Ok(true);}
        let mk=SigningKey::from_slice(&read(&root.join("main.key"),32)?).map_err(|_|invalid())?;
        let rk=SigningKey::from_slice(&read(&root.join("recovery.key"),32)?).map_err(|_|invalid())?;
        if mk.verifying_key()!=&setup.main_key || rk.verifying_key()!=&setup.recovery_key {return Err(invalid());}
        let seq=old.sequence().checked_add(1).ok_or_else(invalid)?;
        let mut mm=manifest(&assets.main,&assets.version,MAIN_ID,"main.bin");
        let mut rm=manifest(&assets.recovery,&assets.version,RECOVERY_ID,"recovery.bin");
        mm.sequence=seq;rm.sequence=seq;mm.security_epoch=old.security_epoch();rm.security_epoch=old.security_epoch();
        let m=serde_json::to_vec(&mm).map_err(io::Error::other)?;
        let r=serde_json::to_vec(&rm).map_err(io::Error::other)?;
        let ms:Signature=mk.sign(&m);let rs:Signature=rk.sign(&r);
        let mut id=[0;16];getrandom::getrandom(&mut id).map_err(|_|invalid())?;
        if id==[0;16] || id==tx.id{return Err(invalid());}
        let transaction=Transaction{generation:tx.generation.checked_add(1).ok_or_else(invalid)?,id};
        let full=Offer{transaction,inventory:serde_json::to_vec(observed).map_err(io::Error::other)?,
            main:m,main_signature:ms.to_bytes().into(),recovery:r,recovery_signature:rs.to_bytes().into()};
        let plan=full.authorize(&setup.main_key,MAIN_ID,&setup.recovery_key,RECOVERY_ID,RIGHTS).map_err(io::Error::other)?;
        plan.verify_images(assets.main.as_slice(),assets.recovery.as_slice()).map_err(io::Error::other)?;
        let compact=CompactOffer{transaction,packages:plan.sign_compact_pair(&mk,&rk).map_err(io::Error::other)?};
        let name=format!("repeat-{:016x}-{}",transaction.generation,id.iter().map(|b|format!("{b:02x}")).collect::<String>());
        let dir=root.join(&name);fs::create_dir(&dir)?;
        let put=|name:&str,bytes:&[u8]|->io::Result<()>{
            let mut f=fs::OpenOptions::new().write(true).create_new(true).open(dir.join(name))?;
            f.write_all(bytes)?;f.sync_all()
        };
        put("old-full-offer.bin",&read(&old_path,32768)?)?;
        let mut bytes=Vec::new();full.write_to(&mut bytes)?;put("next-full-offer.bin",&bytes)?;
        bytes.clear();compact.write_to(&mut bytes)?;put("next-compact-offer.bin",&bytes)?;
        put("target-b.bin",&assets.main)?;put("recovery-target.bin",&assets.recovery)?;
        LivePackage::open(&dir,old,ImageTrust{main:&setup.main_key,main_id:MAIN_ID,recovery:&setup.recovery_key,recovery_id:RECOVERY_ID},RIGHTS)?;
        let pointer=root.join(format!("{name}.pointer"));
        let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&pointer)?;
        f.write_all(name.as_bytes())?; f.sync_all()?;drop(f);
        fs::rename(pointer,root.join("active-package.txt"))?;
        Ok(true)
    };
    run().map_err(|e|e.to_string())
}

/// Force skips only the capability decision, never transaction freshness.
/// If the current signed release is already installed, prepare a NEW offer
/// with the same signed image descriptors, same release floor, and fresh
/// authority transaction generation/nonce. No vendor key is needed.
pub fn ensure_fresh_candidate(config_path: &Path, observed: &Inventory, evidence: BootEvidence) -> Result<(), String> {
    ensure_fresh_candidate_inner(config_path, observed, evidence).map_err(|e| e.to_string())
}
fn ensure_fresh_candidate_inner(config_path: &Path, observed: &Inventory, evidence: BootEvidence) -> io::Result<()> {
    if !evidence.authenticated { return Err(invalid()); }
    let observed_transaction = evidence.transaction.ok_or_else(invalid)?;
    let setup = Setup::load(config_path)?;
    if observed.board_id != setup.inventory.board_id || observed.transaction_active || observed.transaction.is_some() {
        return Err(io::Error::other("Плата не готова к новой транзакции OTA"));
    }
    let matches = |setup: &Setup| {
        let same_base = observed.core_sha256 == setup.inventory.core_sha256
            && observed.sequence == setup.inventory.sequence && observed.security_epoch == setup.inventory.security_epoch;
        let current = setup.package.plan();
        let same_current = observed.core_sha256 == current.main_image().sha256
            && observed.sequence == current.sequence() && observed.security_epoch == current.security_epoch();
        (same_base, same_current)
    };
    // The durable authority, not the hash, distinguishes identical-image
    // Pending/Complete transactions. On Windows this also prevents reusing
    // an already spent offer if old and new have identical release metadata.
    #[cfg(windows)]
    {
        use crate::transient_authority::{windows_sqlite::WindowsStore, DurableStore};
        use crab_update::recovery::Phase;
        use std::os::windows::fs::OpenOptionsExt;
        let _lock = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false)
            .share_mode(0).open(setup.root.join("force-package.lock"))?;
        let setup = Setup::load(config_path)?;
        let (same_base, same_current) = matches(&setup);
        let mut store = WindowsStore::open(&setup.root.join("authority-db"))?;
        let state = store.load()?;
        let j = state.journal();
        if j.phase() != Phase::Complete { return Err(io::Error::other("Сначала завершите текущую транзакцию OTA")); }
        if j.tx() == setup.old_transaction && j.tx() == observed_transaction && same_base && j.matches(&setup.old) { return Ok(()); }
        if j.tx() == setup.package.transaction() && j.tx() == observed_transaction && same_current && j.matches(setup.package.plan()) {
            return prepare_repeat(&setup, observed);
        }
    }
    #[cfg(not(windows))]
    {
        let (same_base, same_current) = matches(&setup);
        if same_base && setup.old_transaction == observed_transaction { return Ok(()) }
    }
    Err(io::Error::other("Для принудительного обновления нужен подписанный пакет, соответствующий подтверждённому ядру"))
}
#[cfg(windows)]
fn prepare_repeat(setup: &Setup, observed: &Inventory) -> io::Result<()> {
    use crate::transient_authority::live::{ImageTrust, LivePackage};
    use crab_update::next_transaction::CompactOffer;
    use std::io::Write;
    // Re-check that this is a confirmed, precisely identified signed release.
    let installed = setup.package.plan();
    let (main_json, _) = installed.main_manifest();
    let manifest: crab_update::manifest::Manifest = serde_json::from_slice(main_json).map_err(|_| invalid())?;
    let core = manifest.core.ok_or_else(invalid)?;
    if observed.board_id != setup.config.board_id || observed.core_sha256 != installed.main_image().sha256
        || observed.sequence != installed.sequence() || observed.security_epoch != installed.security_epoch()
        || observed.core_version != core.version || observed.core_build_id != core.build_id
        || observed.core_abi != core.abi || observed.service_abi != core.service_abi { return Err(invalid()); }
    let raw = read(&setup.package_root.join("next-full-offer.bin"), 32768)?;
    let mut full = Offer::read_from(&mut raw.as_slice())?;
    let pair = read(&setup.package_root.join("next-compact-offer.bin"), 416)?;
    let mut compact = CompactOffer::read_from(&mut pair.as_slice())?;
    let old = full.transaction;
    if old != setup.package.transaction() || compact.transaction != old { return Err(invalid()); }
    let mut id = [0;16];
    getrandom::getrandom(&mut id).map_err(|_| invalid())?;
    if id == [0;16] || id == old.id { return Err(invalid()); }
    full.transaction = Transaction { generation: old.generation.checked_add(1).ok_or_else(invalid)?, id };
    full.inventory = serde_json::to_vec(observed).map_err(io::Error::other)?;
    compact.transaction = full.transaction;
    let name = format!("repeat-{:016x}-{}", full.transaction.generation, id.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let dir = setup.root.join(&name);
    fs::create_dir(&dir)?;
    let put = |path: &Path, bytes: &[u8]| -> io::Result<()> {
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(path)?;
        f.write_all(bytes)?;
        f.sync_all()
    };
    put(&dir.join("old-full-offer.bin"), &raw)?;
    let mut next_bytes = Vec::new(); full.write_to(&mut next_bytes)?;
    let mut compact_bytes = Vec::new(); compact.write_to(&mut compact_bytes)?;
    put(&dir.join("next-full-offer.bin"), &next_bytes)?;
    put(&dir.join("next-compact-offer.bin"), &compact_bytes)?;
    for (name, max) in [("target-b.bin", installed.main_image().bytes as usize), ("recovery-target.bin", installed.recovery_image().bytes as usize)] {
        put(&dir.join(name), &read(&setup.package_root.join(name), max)?)?;
    }
    let verified = LivePackage::open(&dir, installed, ImageTrust { main: &setup.main_key, main_id: MAIN_ID,
        recovery: &setup.recovery_key, recovery_id: RECOVERY_ID }, RIGHTS)?;
    if verified.transaction() != full.transaction || verified.plan().main_image() != installed.main_image()
        || verified.plan().sequence() != installed.sequence() || verified.plan().security_epoch() != installed.security_epoch() { return Err(invalid()); }
    // Publish the new exact package atomically before any update command is
    // sent. A crash before this point leaves the prior active package intact.
    let temporary = setup.root.join(format!("{name}.pointer"));
    put(&temporary, name.as_bytes())?;
    fs::rename(&temporary, setup.root.join("active-package.txt"))?;
    Ok(())
}
/// Board identity from a fully validated local package configuration.
pub fn configured_board_id(config_path: &Path) -> Result<String, String> {
    Setup::load(config_path)
        .map(|s| s.config.board_id)
        .map_err(|e| e.to_string())
}

/// Sign one fresh USB time challenge with the separately enrolled time key.
/// The operator must explicitly trust the synchronized OS clock in the local
/// configuration. This function cannot establish clock synchronization itself.
pub fn sign_time(
    config_path: &Path,
    board_hash: [u8; 32],
    challenge: [u8; 32],
) -> Result<Vec<u8>, String> {
    sign_time_inner(config_path, board_hash, challenge).map_err(|e| e.to_string())
}
fn sign_time_inner(path: &Path, board_hash: [u8; 32], challenge: [u8; 32]) -> io::Result<Vec<u8>> {
    use crab_update::trusted_time::{MAX_UNIX_SECONDS, MIN_UNIX_SECONDS};
    let setup = Setup::load(path)?;
    let floor = setup.config.time_floor_unix_seconds.ok_or_else(invalid)?;
    if !setup.config.trust_os_clock
        || !(MIN_UNIX_SECONDS..MAX_UNIX_SECONDS).contains(&floor)
        || challenge == [0; 32]
        || board_hash != transient_probe::board_hash(&setup.config.board_id)
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let pin = public(&setup.root.join("time.pub"))?;
    let authority_bytes = read(&setup.root.join("authority.key"), 32)?;
    let authority = SigningKey::from_slice(&authority_bytes).map_err(|_| invalid())?;
    let key_bytes = read(&setup.root.join("time.key"), 32)?;
    let key = SigningKey::from_slice(&key_bytes).map_err(|_| invalid())?;
    if key.verifying_key() != &pin
        || pin == setup.main_key
        || pin == setup.recovery_key
        || pin == setup.device_key
        || &pin == authority.verifying_key()
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| invalid())?
        .as_secs();
    if !(floor..MAX_UNIX_SECONDS).contains(&seconds) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(signed_time(&key, board_hash, challenge, seconds))
}
fn signed_time(
    key: &SigningKey,
    board_hash: [u8; 32],
    challenge: [u8; 32],
    seconds: u64,
) -> Vec<u8> {
    let mut response =
        crab_update::trusted_time::TimeStatement::signing_bytes(board_hash, challenge, seconds)
            .to_vec();
    let sig: Signature = key.sign(&response);
    response.extend_from_slice(&sig.to_bytes());
    response
}

/// Wait for an explicitly triggered read-only board connection. No network
/// discovery or writes. A pinned mTLS leaf and fresh device signature are required.
pub fn probe_transient(config_path: &Path) -> Result<(Inventory, BootEvidence), String> {
    probe_transient_with_trigger(config_path, || Ok(()))
}
/// Invoke the local USB trigger only after the listener has bound successfully.
pub fn probe_transient_with_trigger(
    config_path: &Path,
    trigger: impl FnOnce() -> Result<(), String>,
) -> Result<(Inventory, BootEvidence), String> {
    probe(config_path, trigger, false, false).map_err(|e| e.to_string())
}
/// Reconnect confirmation requires the exact new image and completed transaction.
pub fn probe_transient_after_with_trigger(
    config_path: &Path,
    trigger: impl FnOnce() -> Result<(), String>,
) -> Result<(Inventory, BootEvidence), String> {
    probe(config_path, trigger, true, false).map_err(|e| e.to_string())
}
/// Request a probe on the next authenticated outbound poll. No inbound board
/// listener is required. This only wakes a read-only measurement.
pub fn probe_transient_remote(
    config_path: &Path,
    after: bool,
) -> Result<(Inventory, BootEvidence), String> {
    probe(config_path, || Ok(()), after, true).map_err(|e| e.to_string())
}
fn probe(
    path: &Path,
    trigger: impl FnOnce() -> Result<(), String>,
    after: bool,
    remote: bool,
) -> io::Result<(Inventory, BootEvidence)> {
    let setup = Setup::load(path)?;
    let (tls, id) = setup.tls()?;
    let listener = TcpListener::bind(setup.config.listen)?;
    listener.set_nonblocking(true)?;
    if remote {
        wait_poll_with_wake(&listener, &tls, &id, 1, &AtomicBool::new(false), LanWake::open(&setup))?;
    }
    trigger().map_err(io::Error::other)?;
    let start = Instant::now();
    let socket = loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && start.elapsed() < PROBE_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(30))
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                return Err(io::ErrorKind::TimedOut.into());
            }
            Err(e) => return Err(e),
        }
    };
    socket.set_nonblocking(false)?;
    let (mut stream, pin) = tls.accept(socket, Duration::from_secs(15))?;
    if pin != id.certificate_sha256 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut selector = [0; 8];
    stream.read_exact(&mut selector)?;
    if &selector != transient_probe::PROBE_SELECT {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut challenge = [0; 32];
    getrandom::getrandom(&mut challenge).map_err(|_| invalid())?;
    transient_probe::send_challenge(&mut stream, challenge)?;
    let mut proof = [0; transient_probe::RESPONSE_BYTES];
    stream.read_exact(&mut proof)?;
    let measurement = Measurement::verify(&proof, challenge, &setup.device_key)?;
    let inventory = verified_measurement(&setup, &measurement, after)?;
    let evidence = BootEvidence {
        authenticated: true,
        transaction: Some(Transaction { generation: measurement.transaction_generation, id: measurement.transaction_id }),
        table_sha256: measurement.table_sha256,
        bootloader_sha256: measurement.bootloader_sha256,
        validated_rollback: measurement.validated_rollback,
        flash_encrypted: measurement.flash_encrypted,
    };
    Ok((inventory, evidence))
}

/// Independent time authority for LAN recovery after restart. A configured
/// and explicitly trusted desktop clock is required, not the wake key.
struct WakeTimeSigner { key: SigningKey, floor: u64 }
impl WakeTimeSigner {
    fn open(setup: &Setup, wake: &VerifyingKey) -> Option<Self> {
        use crab_update::trusted_time::{MAX_UNIX_SECONDS, MIN_UNIX_SECONDS};
        let floor = setup.config.time_floor_unix_seconds?;
        if !setup.config.trust_os_clock || !(MIN_UNIX_SECONDS..MAX_UNIX_SECONDS).contains(&floor) { return None; }
        let pin = public(&setup.root.join("time.pub")).ok()?;
        let key = SigningKey::from_slice(&read(&setup.root.join("time.key"),32).ok()?).ok()?;
        if key.verifying_key()!=&pin || [&setup.main_key,&setup.recovery_key,&setup.device_key,wake].contains(&&pin) { return None; }
        Some(Self { key, floor })
    }
    fn sign(&self, board: [u8;32], nonce: [u8;32]) -> Option<Vec<u8>> {
        use crab_update::trusted_time::MAX_UNIX_SECONDS;
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        if nonce == [0;32] || !(self.floor..MAX_UNIX_SECONDS).contains(&seconds) { return None; }
        Some(signed_time(&self.key, board, nonce, seconds))
    }
}
/// The desktop initiates a bounded, authenticated LAN wake on the selected
/// address. Older boards and routed/NAT deployments can still poll normally.
struct LanWake {
    socket: std::net::UdpSocket,
    board: [u8; 32],
    key: SigningKey,
    time: Option<WakeTimeSigner>,
    next_send: Instant,
    awaiting: bool,
}
impl LanWake {
    fn open(setup: &Setup) -> Option<Self> {
        let target: SocketAddr = setup.config.logic_host.as_ref()?.parse().ok()?;
        let ip = match target.ip() { std::net::IpAddr::V4(ip) if ip.is_private() => ip, _ => return None };
        let local = match setup.config.listen.ip() { std::net::IpAddr::V4(ip) if ip.is_private() => ip, _ => return None };
        let raw = read(&setup.root.join("authority.key"), 32).ok()?;
        let key = SigningKey::from_slice(&raw).ok()?;
        if [ &setup.main_key, &setup.recovery_key, &setup.device_key ].contains(&key.verifying_key()) { return None; }
        let socket = std::net::UdpSocket::bind((local, 0)).ok()?;
        socket.connect((ip, transient_probe::WAKE_PORT)).ok()?;
        socket.set_nonblocking(true).ok()?;
        let time = WakeTimeSigner::open(setup, key.verifying_key());
        Some(Self { socket, board: transient_probe::board_hash(&setup.config.board_id), key, time,
            next_send: Instant::now(), awaiting: false })
    }
    fn tick(&mut self) {
        let now = Instant::now();
        if now >= self.next_send {
            self.next_send = now + Duration::from_secs(2);
            self.awaiting = self.socket.send(&transient_probe::wake_request(self.board)).is_ok();
        }
        if !self.awaiting { return; }
        let mut reply = [0; transient_probe::WAKE_CHALLENGE_BYTES + 1];
        let Ok(n) = self.socket.recv(&mut reply) else { return };
        if let Some(proof) = transient_probe::sign_wake(&reply[..n], self.board, &self.key) {
            self.awaiting = false;
            // New kernels can bootstrap time from the separate 144-byte
            // signed statement. Old kernels ignore the longer datagram and
            // still accept the original wake proof on an already valid clock.
            if let Some(time) = &self.time {
                if let Some(statement) = time.sign(self.board, reply[40..72].try_into().unwrap()) {
                    let mut combined = Vec::with_capacity(transient_probe::WAKE_WITH_TIME_BYTES);
                    combined.extend_from_slice(&proof);
                    combined.extend_from_slice(&statement);
                    let _ = self.socket.send(&combined);
                }
            }
            let _ = self.socket.send(&proof);
        }
    }
}
/// Consume one authenticated board poll and return an action only on that TLS
/// connection. Polling grants no flash authority. Subsequent sessions still
/// require the signed package and the durable authority protocol.
#[cfg(test)]
fn wait_poll(
    listener: &TcpListener,
    tls: &ServerTls,
    id: &Identity,
    action: u8,
    cancel: &AtomicBool,
) -> io::Result<()> {
    wait_poll_with_wake(listener, tls, id, action, cancel, None)
}
fn wait_poll_with_wake(
    listener: &TcpListener,
    tls: &ServerTls,
    id: &Identity,
    action: u8,
    cancel: &AtomicBool,
    mut wake: Option<LanWake>,
) -> io::Result<()> {
    use std::io::Write;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(180) && !cancel.load(Ordering::Acquire) {
        if let Some(wake) = &mut wake { wake.tick(); }
        let socket = match listener.accept() {
            Ok((socket, _)) => socket,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(30));
                continue;
            }
            Err(e) => return Err(e),
        };
        socket.set_nonblocking(false)?;
        let (mut stream, pin) = tls.accept(socket, Duration::from_secs(5))?;
        if pin != id.certificate_sha256 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut request = [0; 72];
        stream.read_exact(&mut request)?;
        if &request[..8] != transient_probe::POLL_MAGIC
            || request[8..40] != transient_probe::board_hash(&id.board_id)
            || request[40..] == [0; 32]
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        stream.write_all(transient_probe::ACTION_MAGIC)?;
        stream.write_all(&request[40..])?;
        stream.write_all(&[action])?;
        stream.flush()?;
        return Ok(());
    }
    Err(if cancel.load(Ordering::Acquire) {
        io::ErrorKind::Interrupted
    } else {
        io::ErrorKind::TimedOut
    }
    .into())
}
fn verified_measurement(setup: &Setup, m: &Measurement, after: bool) -> io::Result<Inventory> {
    let mut inv = setup.inventory.clone();
    if transient_probe::board_hash(&inv.board_id) != m.board_hash
        || !m.confirmed
        || crab_update::manifest::digest(
            "4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50fef229bf7c",
        )
        .ok()
            != Some(m.table_sha256)
        || crab_update::manifest::digest(
            "2666f6445da681c5ff8161e155fa6513157e1f17062eeb90bd29ed82848700d0",
        )
        .ok()
            != Some(m.bootloader_sha256)
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let next = setup.package.transaction();
    match classify(
        m,
        after,
        inv.core_sha256,
        setup.package.plan().main_image().sha256,
        setup.old_transaction,
        next,
    )? {
        ImageState::New => {
            let (raw, _) = setup.package.plan().main_manifest();
            let manifest: crab_update::manifest::Manifest =
                serde_json::from_slice(raw).map_err(|_| invalid())?;
            let core = manifest.core.ok_or_else(invalid)?;
            inv.core_sha256 = m.main_sha256;
            inv.core_version = core.version;
            inv.core_build_id = core.build_id;
            inv.core_abi = core.abi;
            inv.service_abi = core.service_abi;
            inv.sequence = setup.package.plan().sequence();
            inv.security_epoch = setup.package.plan().security_epoch();
        }
        ImageState::Old => {}
    }
    inv.transaction_active = m.transaction_active;
    Ok(inv)
}
#[derive(Debug, PartialEq)]
enum ImageState {
    Old,
    New,
}
fn classify(
    m: &Measurement,
    after: bool,
    old_hash: [u8; 32],
    new_hash: [u8; 32],
    old: Transaction,
    next: Transaction,
) -> io::Result<ImageState> {
    let tx = Transaction {
        generation: m.transaction_generation,
        id: m.transaction_id,
    };
    if !m.confirmed {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if m.main_sha256 == new_hash && tx == next && (!after || !m.transaction_active) {
        return Ok(ImageState::New);
    }
    if !after && m.main_sha256 == old_hash && ((tx == old && !m.transaction_active) || tx == next) {
        return Ok(ImageState::Old);
    }
    Err(io::ErrorKind::PermissionDenied.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::ClientTls;
    use std::io::Write;
    #[test]
    fn desktop_initiates_signed_wake_on_udp_without_controller_poll() {
        use std::net::UdpSocket;
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(server.local_addr().unwrap()).unwrap();
        socket.set_nonblocking(true).unwrap();
        let key = SigningKey::from_slice(&[7; 32]).unwrap();
        let mut wake = LanWake { socket, board: [1; 32], key: key.clone(), time: None, next_send: Instant::now(), awaiting: false };
        wake.tick();
        let mut buf = [0; transient_probe::WAKE_PROOF_BYTES + 1];
        let (n, from) = server.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], &transient_probe::wake_request([1; 32]));
        server.send_to(&transient_probe::wake_challenge([1; 32], [2; 32]), from).unwrap();
        let deadline = Instant::now() + Duration::from_secs(1);
        while wake.awaiting && Instant::now() < deadline {
            wake.tick(); std::thread::sleep(Duration::from_millis(5));
        }
        let (n, _) = server.recv_from(&mut buf).unwrap();
        assert!(transient_probe::verify_wake(&buf[..n], [1; 32], [2; 32], key.verifying_key()));
        assert!(!wake.awaiting);
    }

    #[test]
    fn lan_wake_carries_separate_fresh_time_proof_and_legacy_fallback() {
        use std::net::UdpSocket;
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(server.local_addr().unwrap()).unwrap();
        socket.set_nonblocking(true).unwrap();
        let key = SigningKey::from_slice(&[7;32]).unwrap();
        let clock = SigningKey::from_slice(&[8;32]).unwrap();
        let floor = crab_update::trusted_time::MIN_UNIX_SECONDS;
        let mut wake = LanWake { socket, board: [1;32], key: key.clone(), time: Some(WakeTimeSigner { key: clock.clone(), floor }), next_send: Instant::now(), awaiting: false };
        wake.tick(); let mut b=[0;transient_probe::WAKE_WITH_TIME_BYTES+1];
        let (n,from)=server.recv_from(&mut b).unwrap();
        assert_eq!(&b[..n],&transient_probe::wake_request([1;32]));
        server.send_to(&transient_probe::wake_challenge([1;32],[2;32]),from).unwrap();
        let until=Instant::now()+Duration::from_secs(1);
        while wake.awaiting && Instant::now()<until { wake.tick(); std::thread::sleep(Duration::from_millis(5)); }
        let (n,_)=server.recv_from(&mut b).unwrap();
        assert_eq!(n,transient_probe::WAKE_WITH_TIME_BYTES);
        assert!(transient_probe::verify_wake(&b[..transient_probe::WAKE_PROOF_BYTES],[1;32],[2;32],key.verifying_key()));
        let proof=&b[transient_probe::WAKE_PROOF_BYTES..n];
        use crab_update::trusted_time::TimeVerifier;
        assert!(TimeVerifier::new(clock.verifying_key(),[1;32],floor).verify(proof,[2;32],100).is_some());
        assert!(TimeVerifier::new(key.verifying_key(),[1;32],floor).verify(proof,[2;32],100).is_none());
        assert!(TimeVerifier::new(clock.verifying_key(),[1;32],floor).verify(proof,[3;32],100).is_none());
        assert!(TimeVerifier::new(clock.verifying_key(),[1;32],floor).verify(proof,[2;32],5001).is_none());
        let (n,_)=server.recv_from(&mut b).unwrap();
        assert_eq!(n,transient_probe::WAKE_PROOF_BYTES);
        assert!(transient_probe::verify_wake(&b[..n],[1;32],[2;32],key.verifying_key()));
    }

    #[test]
    fn logic_stream_authenticates_and_exchanges_on_same_tls_connection() {
        let test_certs::Credentials {
            ca,
            server_cert,
            server_key,
            client_cert,
            client_key,
        } = test_certs::generate();
        let server = ServerTls::new(
            vec![server_cert.into()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(server_key).into(),
            vec![ca.clone().into()],
        )
        .unwrap();
        let pin: [u8; 32] = Sha256::digest(&client_cert).into();
        let client = ClientTls::new(
            vec![ca.into()],
            vec![client_cert.into()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(client_key).into(),
        )
        .unwrap();
        let key = SigningKey::from_slice(&[12; 32]).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                for case in 0..4 {
                    let (socket, _) = listener.accept().unwrap();
                    let (mut stream, fingerprint) =
                        server.accept(socket, Duration::from_secs(5)).unwrap();
                    assert_eq!(fingerprint, pin);
                    let result = logic_handshake(&mut stream, key.verifying_key(), |m| {
                        classify(
                            m,
                            true,
                            [2; 32],
                            [5; 32],
                            Transaction {
                                generation: 3,
                                id: [3; 16],
                            },
                            Transaction {
                                generation: 4,
                                id: [4; 16],
                            },
                        )
                        .map(|_| ())
                    });
                    if case == 0 {
                        result.unwrap();
                        let mut ping = [0; 4];
                        stream.read_exact(&mut ping).unwrap();
                        assert_eq!(&ping, b"ping");
                        stream.write_all(b"pong").unwrap();
                        stream.flush().unwrap();
                    } else {
                        assert!(result.is_err());
                    }
                }
            });
            for case in 0..4 {
                let socket = std::net::TcpStream::connect(addr).unwrap();
                let mut stream = client
                    .connect(socket, "localhost", Duration::from_secs(5))
                    .unwrap();
                stream
                    .write_all(if case == 1 { b"BADSEL01" } else { b"TR4LSEL1" })
                    .unwrap();
                stream.flush().unwrap();
                if case == 1 {
                    continue;
                }
                let mut challenge = transient_probe::read_challenge(&mut stream).unwrap();
                if case == 2 {
                    challenge[0] ^= 1;
                }
                let m = Measurement {
                    board_hash: [1; 32],
                    main_sha256: if case == 3 { [2; 32] } else { [5; 32] },
                    table_sha256: [6; 32],
                    bootloader_sha256: [7; 32],
                    transaction_generation: 4,
                    transaction_id: [4; 16],
                    confirmed: true,
                    transaction_active: false,
                    validated_rollback: true,
                    flash_encrypted: false,
                };
                stream.write_all(&m.sign(challenge, &key)).unwrap();
                stream.flush().unwrap();
                if case == 0 {
                    stream.write_all(b"ping").unwrap();
                    stream.flush().unwrap();
                    let mut pong = [0; 4];
                    stream.read_exact(&mut pong).unwrap();
                    assert_eq!(&pong, b"pong");
                }
            }
            worker.join().unwrap();
        });
    }
    #[test]
    fn authenticated_poll_returns_only_requested_action() {
        let test_certs::Credentials {
            ca,
            server_cert,
            server_key,
            client_cert,
            client_key,
        } = test_certs::generate();
        let server = ServerTls::new(
            vec![server_cert.into()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(server_key).into(),
            vec![ca.clone().into()],
        )
        .unwrap();
        let id = Identity {
            certificate_sha256: Sha256::digest(&client_cert).into(),
            board_id: "test-board".into(),
            maintenance: true,
            rights: RIGHTS,
        };
        let client = ClientTls::new(
            vec![ca.into()],
            vec![client_cert.into()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(client_key).into(),
        )
        .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::scope(|scope| {
            let nonce = [9; 32];
            for action in [2, 3] {
                let (listener, server, id) = (&listener, &server, &id);
                let worker = scope.spawn(move || {
                    wait_poll(listener, server, id, action, &AtomicBool::new(false))
                });
                let socket = std::net::TcpStream::connect(addr).unwrap();
                let mut stream = client
                    .connect(socket, "localhost", Duration::from_secs(5))
                    .unwrap();
                stream.write_all(transient_probe::POLL_MAGIC).unwrap();
                stream
                    .write_all(&transient_probe::board_hash("test-board"))
                    .unwrap();
                stream.write_all(&nonce).unwrap();
                stream.flush().unwrap();
                let mut reply = [0; 41];
                stream.read_exact(&mut reply).unwrap();
                assert_eq!(&reply[..8], transient_probe::ACTION_MAGIC);
                assert_eq!(&reply[8..40], &nonce);
                assert_eq!(reply[40], action);
                worker.join().unwrap().unwrap();
            }
            let worker =
                scope.spawn(|| wait_poll(&listener, &server, &id, 1, &AtomicBool::new(false)));
            let socket = std::net::TcpStream::connect(addr).unwrap();
            let mut stream = client
                .connect(socket, "localhost", Duration::from_secs(5))
                .unwrap();
            stream.write_all(transient_probe::POLL_MAGIC).unwrap();
            stream
                .write_all(&transient_probe::board_hash("other-board"))
                .unwrap();
            stream.write_all(&nonce).unwrap();
            stream.flush().unwrap();
            assert_eq!(
                worker.join().unwrap().unwrap_err().kind(),
                io::ErrorKind::PermissionDenied
            );
        });
    }

    #[test]
    fn signed_time_is_accepted_only_for_the_fresh_board_challenge() {
        use crab_update::trusted_time::{MIN_UNIX_SECONDS, TimeVerifier};
        let key = SigningKey::from_slice(&[11; 32]).unwrap();
        let board = [1; 32];
        let challenge = [2; 32];
        let seconds = MIN_UNIX_SECONDS + 100;
        let response = signed_time(&key, board, challenge, seconds);
        let verify = TimeVerifier::new(key.verifying_key(), board, MIN_UNIX_SECONDS);
        assert_eq!(
            verify
                .verify(&response, challenge, 10)
                .unwrap()
                .unix_seconds(),
            seconds
        );
        assert!(verify.verify(&response, [3; 32], 10).is_none());
        assert!(
            TimeVerifier::new(key.verifying_key(), [4; 32], MIN_UNIX_SECONDS)
                .verify(&response, challenge, 10)
                .is_none()
        );
    }

    #[test]
    fn loopback_mtls_probe_binds_old_and_new_images() {
        // Synthetic test-only CA and leaf credentials, valid 2020–2049.
        let test_certs::Credentials {
            ca,
            server_cert,
            server_key,
            client_cert,
            client_key,
        } = test_certs::generate();
        let server = ServerTls::new(
            vec![server_cert.into()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(server_key).into(),
            vec![ca.clone().into()],
        )
        .unwrap();
        let client = ClientTls::new(
            vec![ca.into()],
            vec![client_cert.clone().into()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(client_key).into(),
        )
        .unwrap();
        let pin: [u8; 32] = Sha256::digest(client_cert).into();
        let key = SigningKey::from_slice(&[12; 32]).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let old = Transaction {
            generation: 3,
            id: [3; 16],
        };
        let next = Transaction {
            generation: 4,
            id: [4; 16],
        };
        std::thread::scope(|scope| {
            let server_thread = scope.spawn(|| {
                for expected in [ImageState::Old, ImageState::New] {
                    let (socket, _) = listener.accept().unwrap();
                    let (mut stream, fingerprint) =
                        server.accept(socket, Duration::from_secs(5)).unwrap();
                    assert_eq!(fingerprint, pin);
                    let mut selector = [0; 8];
                    stream.read_exact(&mut selector).unwrap();
                    assert_eq!(&selector, transient_probe::PROBE_SELECT);
                    let mut challenge = [0; 32];
                    getrandom::getrandom(&mut challenge).unwrap();
                    transient_probe::send_challenge(&mut stream, challenge).unwrap();
                    let mut response = [0; transient_probe::RESPONSE_BYTES];
                    stream.read_exact(&mut response).unwrap();
                    let measurement =
                        Measurement::verify(&response, challenge, key.verifying_key()).unwrap();
                    assert_eq!(
                        classify(&measurement, false, [2; 32], [5; 32], old, next).unwrap(),
                        expected
                    );
                    if expected == ImageState::Old {
                        assert!(classify(&measurement, true, [2; 32], [5; 32], old, next).is_err());
                    } else {
                        assert_eq!(
                            classify(&measurement, true, [2; 32], [5; 32], old, next).unwrap(),
                            ImageState::New
                        );
                    }
                }
            });
            for is_new in [false, true] {
                let socket = std::net::TcpStream::connect(addr).unwrap();
                let mut stream = client
                    .connect(socket, "localhost", Duration::from_secs(5))
                    .unwrap();
                stream.write_all(transient_probe::PROBE_SELECT).unwrap();
                stream.flush().unwrap();
                let challenge = transient_probe::read_challenge(&mut stream).unwrap();
                let measurement = Measurement {
                    board_hash: [1; 32],
                    main_sha256: if is_new { [5; 32] } else { [2; 32] },
                    table_sha256: [6; 32],
                    bootloader_sha256: [7; 32],
                    transaction_generation: if is_new { 4 } else { 3 },
                    transaction_id: if is_new { [4; 16] } else { [3; 16] },
                    confirmed: true,
                    transaction_active: false,
                    validated_rollback: true,
                    flash_encrypted: false,
                };
                stream
                    .write_all(&measurement.sign(challenge, &key))
                    .unwrap();
                stream.flush().unwrap();
            }
            server_thread.join().unwrap();
        });
    }
    #[test]
    fn reconnect_requires_new_image_exact_transaction_and_completion() {
        let old = Transaction {
            generation: 3,
            id: [3; 16],
        };
        let next = Transaction {
            generation: 4,
            id: [4; 16],
        };
        let mut m = Measurement {
            board_hash: [1; 32],
            main_sha256: [2; 32],
            table_sha256: [3; 32],
            bootloader_sha256: [4; 32],
            transaction_generation: 3,
            transaction_id: [3; 16],
            confirmed: true,
            transaction_active: false,
            validated_rollback: true,
            flash_encrypted: false,
        };
        let check = |m: &Measurement, after| classify(m, after, [2; 32], [5; 32], old, next);
        assert_eq!(check(&m, false).unwrap(), ImageState::Old);
        assert!(check(&m, true).is_err());
        m.transaction_generation = 4;
        m.transaction_id = [4; 16];
        m.transaction_active = true;
        assert_eq!(check(&m, false).unwrap(), ImageState::Old);
        assert!(check(&m, true).is_err());
        m.main_sha256 = [5; 32];
        assert!(check(&m, true).is_err());
        m.transaction_active = false;
        assert_eq!(check(&m, true).unwrap(), ImageState::New);
        m.transaction_id = [6; 16];
        assert!(check(&m, true).is_err());
        m.transaction_id = [4; 16];
        m.confirmed = false;
        assert!(check(&m, true).is_err());
    }
}

/// Serve the exact signed package with the existing durable Windows authority.
/// ReceiptSent means receipt sent. The caller must reconnect and verify runtime.
pub fn run_transient(
    config_path: &Path,
    expected_board_id: &str,
    on_event: impl Fn(LiveEvent) + Sync,
    cancel: &AtomicBool,
) -> Result<LiveOutcome, String> {
    run_transient_with_trigger(config_path, expected_board_id, on_event, cancel, || Ok(()))
}
pub fn run_transient_with_trigger(
    config_path: &Path,
    expected_board_id: &str,
    on_event: impl Fn(LiveEvent) + Sync,
    cancel: &AtomicBool,
    trigger: impl FnOnce() -> Result<(), String>,
) -> Result<LiveOutcome, String> {
    run(
        config_path,
        expected_board_id,
        on_event,
        cancel,
        trigger,
        RunMode::Usb,
        None,
    )
    .map_err(|e| e.to_string())
}
/// Wake the enrolled board through its next authenticated outbound poll.
pub fn run_transient_remote(
    config_path: &Path,
    expected_board_id: &str,
    on_event: impl Fn(LiveEvent) + Sync,
    cancel: &AtomicBool,
) -> Result<LiveOutcome, String> {
    run(
        config_path,
        expected_board_id,
        on_event,
        cancel,
        || Ok(()),
        RunMode::Remote,
        None,
    )
    .map_err(|e| e.to_string())
}
/// Resume only the exact already-durable transaction; never admit a new one.
/// Complete is allowed because the device may have lost the final receipt.
pub fn run_existing_transient(
    config_path: &Path,
    expected_board_id: &str,
    on_event: impl Fn(LiveEvent) + Sync,
    cancel: &AtomicBool,
) -> Result<LiveOutcome, String> {
    run(
        config_path,
        expected_board_id,
        on_event,
        cancel,
        || Ok(()),
        RunMode::Resume,
        None,
    )
    .map_err(|e| e.to_string())
}
pub fn run_transient_mqtt(
    config_path:&Path,board:&str,broker:crate::mqtt_stream::Broker,
    on_event:impl Fn(LiveEvent)+Sync,cancel:&AtomicBool,
)->Result<LiveOutcome,String>{
    run(config_path,board,on_event,cancel,||Ok(()),RunMode::Remote,Some(broker)).map_err(|e|e.to_string())
}
#[derive(Clone, Copy, PartialEq)]
enum RunMode {
    Usb,
    Remote,
    Resume,
}
#[cfg(windows)]
fn run(
    path: &Path,
    board: &str,
    events: impl Fn(LiveEvent) + Sync,
    cancel: &AtomicBool,
    trigger: impl FnOnce() -> Result<(), String>,
    mode: RunMode,
    broker: Option<crate::mqtt_stream::Broker>,
) -> io::Result<LiveOutcome> {
    use crate::transient_authority::{
        Authority, DurableStore,
        archive::ArchiveStore,
        live::{run_live_listener, run_live_listener_resume},
        windows_sqlite::WindowsStore,
    };
    let setup = Setup::load(path)?;
    if setup.config.board_id != board || cancel.load(Ordering::Acquire) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    // Never admit a remote MQTT transition that stages an old Recovery or
    // old target main unable to reconnect. Setup has independently verified
    // these exact image digests/signatures against the authorized package.
    if broker.is_some(){
        let plan=setup.package.plan();
        for (name,size,marker) in [("target-b.bin",plan.main_image().bytes,b"CRAB_MQTT_OTA_MAIN_V1".as_slice()),("recovery-target.bin",plan.recovery_image().bytes,b"CRAB_MQTT_OTA_RECOVERY_V1".as_slice())]{
            let image=read(&setup.package_root.join(name),size as usize)?;
            if !image.windows(marker.len()).any(|x|x==marker){return Err(io::Error::other("Подписанный пакет не поддерживает восстановление через MQTT; требуется новое ядро и Recovery."));}
        }
    }
    let (tls, id) = setup.tls()?;
    let authority_bytes = read(&setup.root.join("authority.key"), 32)?;
    if authority_bytes.len() != 32 {
        return Err(invalid());
    }
    let authority = SigningKey::from_slice(&authority_bytes).map_err(|_| invalid())?;
    if authority.verifying_key() == &setup.main_key
        || authority.verifying_key() == &setup.recovery_key
        || authority.verifying_key() == &setup.device_key
    {
        return Err(invalid());
    }
    let db = setup.root.join("authority-db");
    // Verify existing storage before exposing a listener. Never provision here.
    let mut store = WindowsStore::open(&db)?;
    let active = {
        let state=store.load()?;
        state.journal().tx()==setup.package.transaction() && state.journal().matches(setup.package.plan())
    };
    let resume_only=mode==RunMode::Resume || (broker.is_some() && active);
    if resume_only {
        let state = store.load()?;
        let journal = state.journal();
        if journal.tx() != setup.package.transaction() || !journal.matches(setup.package.plan()) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    drop(store);
    ArchiveStore::open_windows(&db)?;
    let listener=if broker.is_some(){TcpListener::bind("127.0.0.1:0")?}else{TcpListener::bind(setup.config.listen)?};
    let relay=if let Some(b)=broker{
        Some(start_mqtt_relay(&setup,path,b,listener.local_addr()?,Some(durable_mqtt_session(&setup)?))?)
    }else{None};
    events(LiveEvent::WaitingForBoard);
    if mode==RunMode::Remote && !resume_only{
        listener.set_nonblocking(true)?;
        wait_poll_with_wake(&listener,&tls,&id,2,cancel,if relay.is_some(){None}else{LanWake::open(&setup)})?;
    }
    trigger().map_err(io::Error::other)?;
    events(LiveEvent::Negotiating);
    let open = || {
        Ok((
            Authority::new(
                WindowsStore::open(&db)?,
                authority.clone(),
                setup.device_key,
            ),
            ArchiveStore::open_windows(&db)?,
        ))
    };
    if resume_only {
        run_live_listener_resume(
            &listener,
            &tls,
            &id,
            &setup.old,
            &setup.package,
            open,
            Duration::from_secs(if relay.is_some(){900}else{420}),
            cancel,
            events,
        )
    } else {
        run_live_listener(
            &listener,
            &tls,
            &id,
            &setup.old,
            &setup.package,
            open,
            Duration::from_secs(if relay.is_some(){900}else{420}),
            cancel,
            events,
        )
    }
}
#[cfg(not(windows))]
fn run(
    _: &Path,
    _: &str,
    _: impl Fn(LiveEvent) + Sync,
    _: &AtomicBool,
    _: impl FnOnce() -> Result<(), String>,
    _: RunMode,
    _: Option<crate::mqtt_stream::Broker>,
) -> io::Result<LiveOutcome> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Защищённое хранилище OTA доступно только в Windows",
    ))
}
