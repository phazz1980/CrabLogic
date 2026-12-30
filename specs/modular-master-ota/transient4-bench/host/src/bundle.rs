use crate::wire::invalid;
use crab_update::{
    manifest::{Core, Manifest, MAX_MANIFEST},
    preflight::{Inventory, OtaState, Rights, Slot},
    recovery::{
        Backup, Evidence, Journal, Layout, Plan, Proof, SignedPackage, Transaction, LAYOUT,
        RECOVERY_BYTES,
    },
    recovery_journal::{Anchor, DeviceStorage, RecordSlot, Store, RECORD_BYTES},
};
use crab_update_host::transient_authority::{
    file::{Durability, FileStore},
    State,
};
use p256::ecdsa::{signature::Signer, Signature, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    net::SocketAddrV4,
    path::Path,
};
pub const MAIN_BYTES: u32 = 0x260000;
const BACKUP_MAX: usize = 4 * 1024 * 1024;
const MAIN_ID: &str = "lab-main";
const REC_ID: &str = "lab-recovery";
pub fn hash(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|n| format!("{n:02x}")).collect()
}
pub fn rights() -> Rights {
    Rights {
        authenticated: true,
        core: true,
        components: true,
    }
}
fn layout() -> Layout {
    Layout {
        main_offset: 0x10000,
        main_bytes: MAIN_BYTES,
        recovery_offset: 0x270000,
        recovery_bytes: RECOVERY_BYTES,
    }
}
fn read(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    if !fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(invalid("nonregular bundle file"));
    }
    let mut b = Vec::new();
    fs::File::open(path)?
        .take((max + 1) as u64)
        .read_to_end(&mut b)?;
    if b.len() > max {
        return Err(invalid("bundle file too large"));
    }
    Ok(b)
}
fn write(root: &Path, name: &str, b: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut f = options.open(root.join(name))?;
    f.write_all(b)?;
    f.sync_all()
}
fn new_key() -> io::Result<SigningKey> {
    loop {
        let mut b = [0; 32];
        getrandom::getrandom(&mut b).map_err(|_| io::Error::other("OS random failed"))?;
        if let Ok(k) = SigningKey::from_bytes((&b).into()) {
            return Ok(k);
        }
    }
}
fn pub_bytes(k: &SigningKey) -> [u8; 65] {
    k.verifying_key()
        .to_encoded_point(false)
        .as_bytes()
        .try_into()
        .unwrap()
}
fn read_key(path: &Path) -> io::Result<SigningKey> {
    let b = read(path, 32)?;
    SigningKey::from_slice(&b).map_err(|_| invalid("wrong signing key"))
}
fn read_pub(path: &Path) -> io::Result<VerifyingKey> {
    let b = read(path, 65)?;
    if b.len() != 65 || b[0] != 4 {
        return Err(invalid("wrong public key"));
    }
    VerifyingKey::from_sec1_bytes(&b).map_err(|_| invalid("invalid public key"))
}
fn valid_board(s: &str) -> bool {
    let Some(mac) = s.strip_prefix("c6-") else {
        return false;
    };
    mac.len() == 12
        && mac
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}
fn endpoint_ok(a: SocketAddrV4) -> bool {
    !a.ip().is_unspecified() && !a.ip().is_multicast() && !a.ip().is_broadcast() && a.port() != 0
}
fn inventory(board: &str, base_hash: [u8; 32]) -> Inventory {
    Inventory {
        board_id: board.into(),
        update_v1: true,
        chip: "esp32c6".into(),
        cpu: "rv32imc".into(),
        layout: LAYOUT.into(),
        profile_id: "full".into(),
        runtime: "idf53".into(),
        flash_bytes: 4 << 20,
        core_version: "0.0.1".into(),
        core_build_id: "lab-base".into(),
        core_sha256: base_hash,
        core_abi: 1,
        service_abi: 1,
        security_epoch: 1,
        sequence: 1,
        core_slot_bytes: RECOVERY_BYTES,
        core_rollback_available: false,
        component_staging_bytes: 0,
        rollback_reserve_bytes: 0,
        allowed_capabilities: vec![],
        transport: "direct".into(),
        metadata_required_bytes: 256,
        metadata_free_bytes: 4096,
        components: vec![],
        previous_core: None,
        previous_components: vec![],
        running_slot: Slot::A,
        ota_state: OtaState::Valid,
        transaction: None,
        transaction_active: false,
    }
}
fn manifest(image: &[u8], id: &str, version: &str, file: &str) -> Manifest {
    Manifest {
        schema: 1,
        release: "transient4-lab".into(),
        sequence: 2,
        security_epoch: 2,
        chip: "esp32c6".into(),
        cpu: "rv32imc".into(),
        layout: LAYOUT.into(),
        flash_min_bytes: 4 << 20,
        profile_id: "full".into(),
        runtime: "idf53".into(),
        signing_key_id: id.into(),
        core: Some(Core {
            version: version.into(),
            build_id: id.into(),
            abi: 1,
            service_abi: 1,
            size: image.len() as u32,
            sha256: hex(&hash(image)),
            file: file.into(),
        }),
        components: vec![],
    }
}
fn plan(
    inv: &Inventory,
    m: &[u8],
    ms: &[u8],
    mk: &VerifyingKey,
    r: &[u8],
    rs: &[u8],
    rk: &VerifyingKey,
) -> io::Result<Plan> {
    Plan::authorize(
        inv,
        rights(),
        layout(),
        SignedPackage {
            manifest: m,
            signature: ms,
            key_id: MAIN_ID,
            key: mk,
        },
        SignedPackage {
            manifest: r,
            signature: rs,
            key_id: REC_ID,
            key: rk,
        },
    )
    .map_err(io::Error::other)
}

struct Nor {
    records: [[u8; RECORD_BYTES]; 2],
    anchor: Anchor,
}
fn ix(slot: RecordSlot) -> usize {
    match slot {
        RecordSlot::A => 0,
        RecordSlot::B => 1,
    }
}
impl DeviceStorage for Nor {
    type Error = io::Error;
    fn read(&mut self, s: RecordSlot, o: usize, b: &mut [u8]) -> io::Result<()> {
        b.copy_from_slice(
            self.records[ix(s)]
                .get(o..o + b.len())
                .ok_or_else(|| invalid("NOR read bounds"))?,
        );
        Ok(())
    }
    fn erase(&mut self, s: RecordSlot) -> io::Result<()> {
        self.records[ix(s)].fill(255);
        Ok(())
    }
    fn program(&mut self, s: RecordSlot, o: usize, b: &[u8]) -> io::Result<()> {
        for (old, new) in self.records[ix(s)]
            .get_mut(o..o + b.len())
            .ok_or_else(|| invalid("NOR write bounds"))?
            .iter_mut()
            .zip(b)
        {
            if *old & *new != *new {
                return Err(invalid("NOR needs erase"));
            }
            *old = *new;
        }
        Ok(())
    }
    fn anchor(&mut self) -> io::Result<Anchor> {
        Ok(self.anchor)
    }
    fn compare_anchor(&mut self, expected: Anchor, next: Anchor) -> io::Result<bool> {
        if self.anchor != expected {
            return Ok(false);
        }
        self.anchor = next;
        Ok(true)
    }
}
fn anchor_bytes(a: Anchor) -> [u8; 56] {
    let mut b = [0; 56];
    b[..4].copy_from_slice(b"CTA1");
    if let Anchor::Committed {
        slot,
        generation,
        revision,
        sha256,
    } = a
    {
        b[4] = ix(slot) as u8 + 1;
        b[8..16].copy_from_slice(&generation.to_le_bytes());
        b[16..20].copy_from_slice(&revision.to_le_bytes());
        b[20..52].copy_from_slice(&sha256);
    }
    let crc = crc32fast::hash(&b[..52]);
    b[52..].copy_from_slice(&crc.to_le_bytes());
    b
}
// ESP-IDF v5.3.3 esp_ota_select_entry_t (32 bytes). Its crc is
// esp_rom_crc32_le(UINT32_MAX, ota_seq, 4), same as SDK otatool.py
// binascii.crc32(struct.pack("<I", seq), 0xffffffff).
fn ota_entry(seq: u32, state: u32) -> [u8; 32] {
    let mut b = [0xff; 32];
    b[..4].copy_from_slice(&seq.to_le_bytes());
    b[24..28].copy_from_slice(&state.to_le_bytes());
    let mut crc = crc32fast::Hasher::new_with_initial(u32::MAX);
    crc.update(&seq.to_le_bytes());
    b[28..32].copy_from_slice(&crc.finalize().to_le_bytes());
    b
}
fn ota_recovery_new() -> [u8; 8192] {
    let mut b = [0xff; 8192];
    // After confirmed A bootstrap (first boot from erased otadata), retain
    // A seq1 VALID as fallback and add B seq2 NEW for SDK trial confirmation.
    b[..32].copy_from_slice(&ota_entry(1, 2));
    b[4096..4128].copy_from_slice(&ota_entry(2, 0));
    b
}
fn ready(p: &Plan, backup: Backup, boot: u64, seed_ready: bool) -> io::Result<(Nor, Journal)> {
    let mut id = [0; 16];
    getrandom::getrandom(&mut id).map_err(|_| io::Error::other("OS random failed"))?;
    let tx = Transaction { generation: 2, id };
    let mut store = Store::new(Nor {
        records: [[255; RECORD_BYTES]; 2],
        anchor: Anchor::Empty,
    });
    let mut j = store.begin(p, tx, backup).map_err(io::Error::other)?;
    let transitions = [
        Evidence::BackupDurable(backup),
        Evidence::RecoveryOwned,
        Evidence::RecoveryReadback(p.recovery_image()),
        Evidence::RecoveryBoot {
            image: p.recovery_image(),
            boot_id: boot,
            confirmed: true,
        },
    ];
    for value in transitions
        .into_iter()
        .take(if seed_ready { transitions.len() } else { 0 })
    {
        j = store
            .advance(
                &j,
                p,
                Proof {
                    tx,
                    revision: j.revision(),
                    value,
                },
            )
            .map_err(io::Error::other)?;
    }
    if store.load().map_err(io::Error::other)? != Some(j.clone()) {
        return Err(invalid("journal readback mismatch"));
    }
    Ok((store.into_inner(), j))
}
fn padded(b: &mut [u8], s: &str) -> io::Result<()> {
    if s.is_empty() || s.len() >= b.len() || !s.is_ascii() {
        return Err(invalid("string field"));
    }
    b[..s.len()].copy_from_slice(s.as_bytes());
    Ok(())
}
fn seed(
    inv: &Inventory,
    p: &Plan,
    keys: [[u8; 65]; 4],
    endpoint: SocketAddrV4,
    boot: u64,
) -> io::Result<[u8; 544]> {
    let mut b = [0; 544];
    b[..8].copy_from_slice(b"TR4LABS1");
    padded(&mut b[8..73], &inv.board_id)?;
    padded(&mut b[73..138], &inv.core_version)?;
    b[138..170].copy_from_slice(&inv.core_sha256);
    b[170..178].copy_from_slice(&inv.sequence.to_le_bytes());
    b[178..182].copy_from_slice(&inv.security_epoch.to_le_bytes());
    for (chunk, key) in b[182..442].as_chunks_mut::<65>().0.iter_mut().zip(keys) {
        chunk.copy_from_slice(&key);
    }
    padded(&mut b[442..458], &endpoint.ip().to_string())?;
    b[458..460].copy_from_slice(&endpoint.port().to_le_bytes());
    b[460..464].copy_from_slice(&p.recovery_image().bytes.to_le_bytes());
    b[464..496].copy_from_slice(&p.recovery_image().sha256);
    b[496..500].copy_from_slice(&p.main_image().bytes.to_le_bytes());
    b[500..532].copy_from_slice(&p.main_image().sha256);
    b[532..540].copy_from_slice(&boot.to_le_bytes());
    let crc = crc32fast::hash(&b[..540]);
    b[540..].copy_from_slice(&crc.to_le_bytes());
    Ok(b)
}
pub struct Inputs<'a> {
    pub board: &'a str,
    pub base: &'a [u8],
    pub main: &'a [u8],
    pub recovery: &'a [u8],
    pub backup: &'a [u8],
    pub endpoint: SocketAddrV4,
    pub boot: u64,
}
/// Synthetic bench initialization only; cannot establish real physical boot
/// confirmation. Actual signed live device evidence is mandatory to use it.
pub fn provision(root: &Path, i: Inputs<'_>, seed_ready: bool) -> io::Result<()> {
    if !valid_board(i.board)
        || !endpoint_ok(i.endpoint)
        || i.boot == 0
        || i.boot == u64::MAX
        || i.base.is_empty()
        || i.base.len() > MAIN_BYTES as usize
        || i.main.is_empty()
        || i.main.len() > MAIN_BYTES as usize
        || i.main.len() & 15 != 0
        || i.recovery.is_empty()
        || i.recovery.len() > RECOVERY_BYTES as usize
        || i.backup.len() > BACKUP_MAX
        || hash(i.base) == hash(i.main)
        || hash(i.recovery) == hash(i.main)
        || hash(i.recovery) == hash(i.base)
    {
        return Err(invalid("bad explicit lab provisioning inputs"));
    }
    let inv = inventory(i.board, hash(i.base));
    let mk = new_key()?;
    let rk = new_key()?;
    let ak = new_key()?;
    let dk = new_key()?;
    let pubkeys = [
        pub_bytes(&ak),
        pub_bytes(&mk),
        pub_bytes(&rk),
        pub_bytes(&dk),
    ];
    for j in 0..4 {
        for k in 0..j {
            if pubkeys[j] == pubkeys[k] {
                return Err(invalid("lab key collision"));
            }
        }
    }
    let m = serde_json::to_vec(&manifest(i.main, MAIN_ID, "0.0.2", "main.bin"))
        .map_err(io::Error::other)?;
    let r = serde_json::to_vec(&manifest(i.recovery, REC_ID, "0.0.2", "recovery.bin"))
        .map_err(io::Error::other)?;
    let ms: Signature = mk.sign(&m);
    let rs: Signature = rk.sign(&r);
    let p = plan(
        &inv,
        &m,
        &ms.to_bytes(),
        mk.verifying_key(),
        &r,
        &rs.to_bytes(),
        rk.verifying_key(),
    )?;
    p.verify_images(i.main, i.recovery)
        .map_err(io::Error::other)?;
    let backup = Backup {
        bytes: i.backup.len() as u32,
        sha256: hash(i.backup),
    };
    backup.verify(i.backup).map_err(io::Error::other)?;
    let (nor, j) = ready(&p, backup, i.boot, seed_ready)?;
    let state = State::provision(
        &p,
        j.clone(),
        nor.anchor,
        j.tx().generation,
        ak.verifying_key(),
        hash(&pubkeys[3]),
    )?;
    let s = seed(&inv, &p, pubkeys, i.endpoint, i.boot)?;
    #[allow(unused_mut)]
    let mut options = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        options.mode(0o700);
    }
    options.create(root)?; // No fallback or overwrite. Explicit local protected parent.
    for (name, bytes) in [
        ("main.bin", i.main),
        ("recovery.bin", i.recovery),
        ("backup.bin", i.backup),
        ("main.json", m.as_slice()),
        ("recovery.json", r.as_slice()),
        ("main.sig", ms.to_bytes().as_slice()),
        ("recovery.sig", rs.to_bytes().as_slice()),
        ("main.pub", &pubkeys[1]),
        ("recovery.pub", &pubkeys[2]),
        ("authority.pub", &pubkeys[0]),
        ("device.pub", &pubkeys[3]),
        ("authority.key", ak.to_bytes().as_slice()),
        ("device.key", dk.to_bytes().as_slice()),
        ("journal.a", &nor.records[0]),
        ("journal.b", &nor.records[1]),
        ("anchor.bin", &anchor_bytes(nor.anchor)),
        ("binding.bin", &p.binding()),
        ("seed.bin", &s),
        ("boot.bin", &i.boot.to_le_bytes()),
        ("otadata-empty.bin", &[0xff; 8192]),
        ("otadata-recovery-new.bin", &ota_recovery_new()),
    ] {
        write(root, name, bytes)?;
    }
    write(
        root,
        "inventory.json",
        &serde_json::to_vec(&inv).map_err(io::Error::other)?,
    )?;
    write(
        root,
        "journal.json",
        &serde_json::to_vec(&j).map_err(io::Error::other)?,
    )?;
    // Dedicated ota_anchor NVS ONLY, never default NVS. Relative filenames
    // resolved from this private bundle directory by SDK generator.
    write(root,"nvs-anchor.csv",format!("key,type,encoding,value\ntr4lab,namespace,,\nseed,file,binary,seed.bin\ndevice,file,binary,device.key\nboot,data,u64,{}\nt4anchor,namespace,,\nanchor,file,binary,anchor.bin\n",i.boot).as_bytes())?;
    drop(FileStore::provision(
        &root.join("state"),
        &state,
        Durability::LabProcessCrash,
    )?);
    println!("lab bundle initialized phase={:?} generation={} revision={} board={} main_bytes={} main_sha={} recovery_bytes={} recovery_sha={}",j.phase(),j.tx().generation,j.revision(),inv.board_id,i.main.len(),hex(&p.main_image().sha256),i.recovery.len(),hex(&p.recovery_image().sha256));
    Ok(())
}
/// Disposable offline mount fixture only. Never grants production OTA
/// authority or asserts that a real update has completed.
pub fn autonomous_key(root: &Path) -> io::Result<()> {
    fs::create_dir(root)?;
    let key = new_key()?;
    write(root, "lab.key", key.to_bytes().as_slice())?;
    write(root, "lab.pub", &pub_bytes(&key))
}
/// Explicit disposable control lab. Device private key is distinct from
/// authority and release roles, never included in the repository.
pub fn control_key(root: &Path) -> io::Result<()> {
    autonomous_key(root)?;
    let device = new_key()?;
    write(root, "device.key", device.to_bytes().as_slice())?;
    write(root, "device.pub", &pub_bytes(&device))?;
    for name in ["next-main", "next-recovery"] {
        let k = new_key()?;
        write(root, &format!("{name}.key"), k.to_bytes().as_slice())?;
        write(root, &format!("{name}.pub"), &pub_bytes(&k))?;
    }
    write(root, "control-lab", b"synthetic-only")
}
pub fn autonomous_fixture(root: &Path, i: Inputs<'_>) -> io::Result<()> {
    use crab_update::local_completion::{payload, LocalCheckpoint, LocalRecord};
    if !valid_board(i.board)
        || i.main.is_empty()
        || i.main.len() > MAIN_BYTES as usize
        || i.main.len() & 15 != 0
        || i.recovery.is_empty()
        || i.recovery.len() > RECOVERY_BYTES as usize
        || i.boot == 0
        || i.boot == u64::MAX
        || i.backup.is_empty()
        || i.backup.len() > BACKUP_MAX
        || hash(i.base) == hash(i.main)
        || hash(i.recovery) == hash(i.main)
    {
        return Err(invalid("bad synthetic autonomous inputs"));
    }
    let ak = read_key(&root.join("lab.key"))?;
    if ak.verifying_key() != &read_pub(&root.join("lab.pub"))? {
        return Err(invalid("lab public key differs"));
    }
    let mk = new_key()?;
    let rk = new_key()?;
    let inv = inventory(i.board, hash(i.base));
    let old_version = if root.join("production-provider-lab").is_file() {
        "2.5.11"
    } else {
        "0.0.2"
    };
    let m = serde_json::to_vec(&manifest(i.main, MAIN_ID, old_version, "main.bin"))
        .map_err(io::Error::other)?;
    let r = serde_json::to_vec(&manifest(i.recovery, REC_ID, old_version, "recovery.bin"))
        .map_err(io::Error::other)?;
    let ms: Signature = mk.sign(&m);
    let rs: Signature = rk.sign(&r);
    let p = plan(
        &inv,
        &m,
        &ms.to_bytes(),
        mk.verifying_key(),
        &r,
        &rs.to_bytes(),
        rk.verifying_key(),
    )?;
    p.verify_images(i.main, i.recovery)
        .map_err(io::Error::other)?;
    let backup = Backup {
        bytes: i.backup.len() as u32,
        sha256: hash(i.backup),
    };
    let (nor, mut j) = ready(&p, backup, i.boot, true)?;
    let mut store = Store::new(nor);
    let boot = i.boot + 1;
    for value in [
        Evidence::MainWriteIntent {
            image: p.recovery_image(),
            boot_id: i.boot,
            running: Slot::B,
            selected: Slot::B,
            confirmed: true,
        },
        Evidence::MainReadback(p.main_image()),
        Evidence::MainTrialIntent,
        Evidence::MainBoot {
            image: p.main_image(),
            boot_id: boot,
            confirmed: true,
        },
        Evidence::HandoffDurable {
            main: p.main_image(),
            backup,
            boot_id: boot,
            running: Slot::A,
            selected: Slot::A,
            confirmed: true,
            sequence: p.sequence(),
            security_epoch: p.security_epoch(),
        },
        Evidence::RestoreOwnership,
        Evidence::RestoreReadback(backup),
    ] {
        j = store
            .advance(
                &j,
                &p,
                Proof {
                    tx: j.tx(),
                    revision: j.revision(),
                    value,
                },
            )
            .map_err(io::Error::other)?;
    }
    let nor = store.into_inner();
    let mut nonce = [0u8; 32];
    getrandom::getrandom(&mut nonce).map_err(|_| io::Error::other("OS random failed"))?;
    let payload = payload(&p, &j, nor.anchor, boot, nonce).map_err(io::Error::other)?;
    let sig: Signature = ak.sign(&payload);
    let mut receipt = [0u8; crab_update::local_completion::RECEIPT_BYTES];
    receipt[..payload.len()].copy_from_slice(&payload);
    receipt[payload.len()..].copy_from_slice(&sig.to_bytes());
    let local = LocalRecord {
        checkpoint: LocalCheckpoint {
            anchor: nor.anchor,
            receipt_sha256: hash(&receipt),
            boot_floor: boot,
        },
        receipt,
    };
    if root.join("control-lab").is_file() {
        #[cfg(windows)]
        {
            let device = read_pub(&root.join("device.pub"))?;
            let state = State::provision(
                &p,
                j.clone(),
                nor.anchor,
                j.tx().generation,
                ak.verifying_key(),
                hash(device.to_encoded_point(false).as_bytes()),
            )?;
            crab_update_host::transient_authority::windows_sqlite::WindowsStore::provision(
                &root.join("authority-db"),
                &state,
            )?;
            for (name, data) in [
                (
                    "inventory.json",
                    serde_json::to_vec(&inv).map_err(io::Error::other)?,
                ),
                ("main.json", m.clone()),
                ("recovery.json", r.clone()),
                ("main.sig", ms.to_bytes().to_vec()),
                ("recovery.sig", rs.to_bytes().to_vec()),
                ("main.pub", pub_bytes(&mk).to_vec()),
                ("recovery.pub", pub_bytes(&rk).to_vec()),
            ] {
                write(root, name, &data)?;
            }
        }
        #[cfg(not(windows))]
        return Err(invalid("control lab Windows backend required"));
    }
    let encoded = local.encode().map_err(io::Error::other)?;
    write(root, "journal.a", &nor.records[0])?;
    write(root, "journal.b", &nor.records[1])?;
    write(root, "anchor.bin", &anchor_bytes(nor.anchor))?;
    write(root, "local_cp.bin", &encoded)?;
    write(
        root,
        "journal.json",
        &serde_json::to_vec(&j).map_err(io::Error::other)?,
    )?;
    write(root,"nvs-anchor.csv",b"key,type,encoding,value\nt4anchor,namespace,,\nanchor,file,binary,anchor.bin\nlocal_cp,file,binary,local_cp.bin\n")?;
    let mut ota = [0xff; 8192];
    ota[..32].copy_from_slice(&ota_entry(3, 2));
    write(root, "otadata-main-valid.bin", &ota)?;
    println!(
        "explicit synthetic Complete fixture generation={} revision={} floor={} image_sha={}",
        j.tx().generation,
        j.revision(),
        boot,
        hex(&p.main_image().sha256)
    );
    Ok(())
}

pub struct Bundle {
    pub plan: Plan,
    pub main: Vec<u8>,
    pub recovery: Vec<u8>,
    pub backup: Vec<u8>,
    pub authority: SigningKey,
    pub device: VerifyingKey,
    pub endpoint: SocketAddrV4,
}
impl Bundle {
    pub fn load(root: &Path) -> io::Result<Self> {
        let inv: Inventory = serde_json::from_slice(&read(&root.join("inventory.json"), 32768)?)
            .map_err(io::Error::other)?;
        if !valid_board(&inv.board_id) {
            return Err(invalid("invalid board"));
        }
        let m = read(&root.join("main.json"), MAX_MANIFEST)?;
        let r = read(&root.join("recovery.json"), MAX_MANIFEST)?;
        let ms = read(&root.join("main.sig"), 64)?;
        let rs = read(&root.join("recovery.sig"), 64)?;
        let mk = read_pub(&root.join("main.pub"))?;
        let rk = read_pub(&root.join("recovery.pub"))?;
        let p = plan(&inv, &m, &ms, &mk, &r, &rs, &rk)?;
        let authority = read_key(&root.join("authority.key"))?;
        let ap = read_pub(&root.join("authority.pub"))?;
        let device = read_pub(&root.join("device.pub"))?;
        if authority.verifying_key() != &ap
            || p.is_image_key(&ap)
            || p.is_image_key(&device)
            || ap == device
        {
            return Err(invalid("lab key roles"));
        }
        let main = read(&root.join("main.bin"), MAIN_BYTES as usize)?;
        let recovery = read(&root.join("recovery.bin"), RECOVERY_BYTES as usize)?;
        let backup = read(&root.join("backup.bin"), BACKUP_MAX)?;
        p.verify_images(main.as_slice(), recovery.as_slice())
            .map_err(io::Error::other)?;
        let s = read(&root.join("seed.bin"), 544)?;
        if s.len() != 544
            || &s[..8] != b"TR4LABS1"
            || crc32fast::hash(&s[..540]).to_le_bytes() != s[540..]
        {
            return Err(invalid("lab seed integrity"));
        }
        let ip_end = s[442..458]
            .iter()
            .position(|v| *v == 0)
            .ok_or_else(|| invalid("seed endpoint"))?;
        let ip = std::str::from_utf8(&s[442..442 + ip_end])
            .map_err(io::Error::other)?
            .parse()
            .map_err(|_| invalid("seed IPv4"))?;
        let endpoint = SocketAddrV4::new(ip, u16::from_le_bytes(s[458..460].try_into().unwrap()));
        let boot = u64::from_le_bytes(s[532..540].try_into().unwrap());
        let keys =
            [ap, mk, rk, device].map(|k| k.to_encoded_point(false).as_bytes().try_into().unwrap());
        if !endpoint_ok(endpoint) || seed(&inv, &p, keys, endpoint, boot)?.as_slice() != s {
            return Err(invalid("seed not exact lab plan"));
        }
        Ok(Self {
            plan: p,
            main,
            recovery,
            backup,
            authority,
            device,
            endpoint,
        })
    }
}
pub fn read_inputs(
    base: &Path,
    main: &Path,
    recovery: &Path,
    backup: &Path,
) -> io::Result<[Vec<u8>; 4]> {
    let b = read(base, MAIN_BYTES as usize)?;
    let m = read(main, MAIN_BYTES as usize)?;
    let r = read(recovery, RECOVERY_BYTES as usize)?;
    let x = read(backup, BACKUP_MAX)?;
    // CLI actual ESP app inputs; test-only synthetic data uses internal API.
    if [&b, &m, &r].iter().any(|a| a.first() != Some(&0xe9)) {
        return Err(invalid("ESP app image magic missing"));
    }
    Ok([b, m, r, x])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_stock_ota_select_entries() {
        // Reference values obtained with SDK v5.3.3 otatool.py formula,
        // binascii.crc32(struct.pack("<I", seq), 0xffffffff).
        let b = ota_recovery_new();
        assert_eq!(&b[..4], &1u32.to_le_bytes());
        assert_eq!(&b[24..28], &2u32.to_le_bytes());
        assert_eq!(&b[28..32], &0x4743989au32.to_le_bytes());
        assert_eq!(&b[4096..4100], &2u32.to_le_bytes());
        assert_eq!(&b[4120..4124], &0u32.to_le_bytes());
        assert_eq!(&b[4124..4128], &0x55f63774u32.to_le_bytes());
        assert!(b[32..4096].iter().all(|n| *n == 255) && b[4128..8192].iter().all(|n| *n == 255));
        let seq = u32::from_le_bytes(b[4096..4100].try_into().unwrap());
        assert_eq!((seq - 1) % 2, 1); // highest valid seq selects ota_1
    }
}

#[cfg(windows)]
pub fn control_service(root: &Path, addr: SocketAddrV4) -> io::Result<()> {
    use crab_update_host::{
        direct::{Identity, ServerTls},
        transient_authority::{
            control::Session, windows_sqlite::WindowsStore, Authority, DurableStore,
        },
    };
    use std::{
        net::TcpListener,
        time::{Duration, Instant},
    };
    if !root.join("control-lab").is_file() || !addr.ip().is_private() || addr.port() == 0 {
        return Err(invalid("synthetic private control lab only"));
    }
    let inv: Inventory = serde_json::from_slice(&read(&root.join("inventory.json"), 32768)?)
        .map_err(io::Error::other)?;
    let m = read(&root.join("main.json"), MAX_MANIFEST)?;
    let r = read(&root.join("recovery.json"), MAX_MANIFEST)?;
    let p = plan(
        &inv,
        &m,
        &read(&root.join("main.sig"), 64)?,
        &read_pub(&root.join("main.pub"))?,
        &r,
        &read(&root.join("recovery.sig"), 64)?,
        &read_pub(&root.join("recovery.pub"))?,
    )?;
    let mut store = WindowsStore::open(&root.join("authority-db"))?;
    let initial = store.load()?;
    let ak = read_key(&root.join("lab.key"))?;
    let dk = read_pub(&root.join("device.pub"))?;
    let mut authority = Authority::new(store, ak, dk);
    let read_cert = |name: &str| read(&root.join("certs").join(name), 16384);
    let tls = ServerTls::new(
        vec![read_cert("server.der")?.into()],
        rustls::pki_types::PrivatePkcs8KeyDer::from(read_cert("server.pk8")?).into(),
        vec![read_cert("ca.der")?.into()],
    )?;
    let id = Identity {
        certificate_sha256: hash(&read_cert("client.der")?),
        board_id: p.board_id().into(),
        maintenance: true,
        rights: rights(),
    };
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    if root.join("live-route-lab").is_file() {
        // Explicit new fixture uses the same reusable routed service intended
        // for the editor. It never uses the fixture backup as host input.
        match (
            root.join("next-full-offer.bin").is_file(),
            root.join("next-compact-offer.bin").is_file(),
        ) {
            (false, false) => live_lab_package(root, &inv, &p, initial.journal())?,
            (true, true) => {} // resume the immutable exact offers, never regenerate
            _ => return Err(invalid("incomplete durable offer pair")),
        }
        return serve_live_lab(root, &listener, &tls, &id, &p);
    }
    write(root, "control-ready", b"ready")?;
    let start = Instant::now();
    let accept = || -> io::Result<std::net::TcpStream> {
        let socket = loop {
            match listener.accept() {
                Ok((s, _)) => break s,
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        && start.elapsed() < Duration::from_secs(300) =>
                {
                    std::thread::sleep(Duration::from_millis(100))
                }
                Err(e) => return Err(e),
            }
        };
        socket.set_nonblocking(false)?;
        Ok(socket)
    };
    let socket = accept()?;
    let mut session = Session::accept(socket, &tls, &id, &p, Duration::from_secs(30))?;
    let request = session.request();
    let receipt = authority.issue_local_completion(&p, request, &mut session)?;
    session.finish(&receipt)?;
    write(root, "control-receipt.bin", &receipt)?;
    write(
        root,
        "control-passed",
        b"authenticated actual board Current, durable nonce, signed local receipt",
    )?;
    println!(
        "TR4_CONTROL_HOST_OK boot={} revision={}",
        request.boot_id,
        initial.journal().revision()
    );
    let expected_final = if root.join("next-lab").is_file() {
        use crab_update::{
            control::Operation,
            next_transaction::{NextIntent, Offer},
        };
        use crab_update_host::transient_authority::archive::ArchiveStore;
        let current_manifest: Manifest = serde_json::from_slice(&m).map_err(io::Error::other)?;
        let core = current_manifest
            .core
            .ok_or_else(|| invalid("missing current core"))?;
        let mut next_inv = inv.clone();
        next_inv.core_version = core.version;
        next_inv.core_build_id = core.build_id;
        next_inv.core_sha256 = p.main_image().sha256;
        next_inv.core_abi = core.abi;
        next_inv.service_abi = core.service_abi;
        next_inv.sequence = p.sequence();
        next_inv.security_epoch = p.security_epoch();
        let main = read(&root.join("target-b.bin"), MAIN_BYTES as usize)?;
        let recovery = read(&root.join("recovery-target.bin"), RECOVERY_BYTES as usize)?;
        let mut nm = manifest(&main, MAIN_ID, "0.0.3", "main.bin");
        let mut nr = manifest(&recovery, REC_ID, "0.0.3", "recovery.bin");
        nm.core
            .as_mut()
            .ok_or_else(|| invalid("missing next main core"))?
            .build_id = "lab-main-next".into();
        nr.core
            .as_mut()
            .ok_or_else(|| invalid("missing next recovery core"))?
            .build_id = "lab-recovery-next".into();
        for mm in [&mut nm, &mut nr] {
            mm.sequence = p.sequence() + 1;
            mm.security_epoch = p.security_epoch() + 1;
        }
        let nm = serde_json::to_vec(&nm).map_err(io::Error::other)?;
        let nr = serde_json::to_vec(&nr).map_err(io::Error::other)?;
        let mk = read_key(&root.join("next-main.key"))?;
        let rk = read_key(&root.join("next-recovery.key"))?;
        let ms: Signature = mk.sign(&nm);
        let rs: Signature = rk.sign(&nr);
        let mut id_bytes = [0; 16];
        getrandom::getrandom(&mut id_bytes).map_err(|_| invalid("random transaction"))?;
        let offer = Offer {
            transaction: Transaction {
                generation: initial.journal().tx().generation + 1,
                id: id_bytes,
            },
            inventory: serde_json::to_vec(&next_inv).map_err(io::Error::other)?,
            main: nm,
            main_signature: ms.to_bytes().into(),
            recovery: nr,
            recovery_signature: rs.to_bytes().into(),
        };
        let next = offer
            .authorize(
                mk.verifying_key(),
                MAIN_ID,
                rk.verifying_key(),
                REC_ID,
                rights(),
            )
            .map_err(io::Error::other)?;
        next.verify_images(main.as_slice(), recovery.as_slice())
            .map_err(io::Error::other)?;
        let backup = read(&root.join("backup.crbs"), BACKUP_MAX)?;
        let backup = Backup {
            bytes: backup.len() as u32,
            sha256: hash(&backup),
        };
        let (intent, j) = NextIntent::prepare(
            initial.journal(),
            initial.anchor(),
            p.board_id(),
            p.main_image(),
            p.sequence(),
            p.security_epoch(),
            &next,
            offer.transaction,
            backup,
        )
        .map_err(io::Error::other)?;
        // Save the exact independently signed full package pair before any
        // host CAS. A resumed service must not invent a fresh generation,
        // re-sign manifests or accept a substituted image. Readback required.
        let mut full_wire = Vec::new();
        offer.write_to(&mut full_wire)?;
        write(root, "next-full-offer.bin", &full_wire)?;
        if read(&root.join("next-full-offer.bin"), 32768)? != full_wire {
            return Err(invalid("durable offer readback mismatch"));
        }
        let mut encoded = Vec::new();
        let mut sess = Session::accept(accept()?, &tls, &id, &p, Duration::from_secs(30))?;
        if root.join("compact-plan-lab").is_file() {
            // Lab only: production descriptors are pre-signed offline.
            let compact = crab_update::next_transaction::CompactOffer {
                transaction: offer.transaction,
                packages: next.sign_compact_pair(&mk, &rk).map_err(io::Error::other)?,
            };
            let checked = compact
                .authorize(
                    p.board_id(),
                    p.main_image(),
                    p.sequence(),
                    p.security_epoch(),
                    mk.verifying_key(),
                    rk.verifying_key(),
                    rights(),
                )
                .map_err(io::Error::other)?;
            if checked.binding() != next.binding() {
                return Err(invalid("compact/full plan mismatch"));
            }
            compact.write_to(&mut encoded)?;
            sess.send_compact_offer(&compact)?;
        } else {
            offer.write_to(&mut encoded)?;
            sess.send_offer(&offer)?;
        }
        write(root, "next-plan.bin", &encoded)?;
        let req = sess.request();
        let proposed = sess.read_next_proposal(offer.transaction)?;
        // Unlike production, the synthetic test independently knows the
        // expected archive. Authority still derives and verifies the exact
        // intent from the signed plans and challenge before committing.
        if proposed != intent {
            return Err(invalid("fixture live backup differs"));
        }
        let ack = authority.begin_next_signed(&p, &next, req, proposed, &mut sess)?;
        sess.finish(&ack)?;
        println!("TR4_NEXT_HOST_PREPARED generation={}", j.tx().generation);
        let archives = ArchiveStore::open_windows(&root.join("authority-db"))?;
        let mut sess = Session::accept(accept()?, &tls, &id, &next, Duration::from_secs(30))?;
        let req = sess.request();
        if req.op != Operation::Current {
            return Err(invalid("expected fresh snapshot Current"));
        }
        let grant = authority.issue_protected(&next, req, &mut sess, &archives)?;
        sess.finish(&grant)?;
        let sess = Session::accept(accept()?, &tls, &id, &next, Duration::from_secs(30))?;
        authority.serve_archive_session(&next, sess, &archives)?;
        println!("TR4_NEXT_HOST_ARCHIVE bytes={}", backup.bytes);
        let mut sess = Session::accept(accept()?, &tls, &id, &next, Duration::from_secs(30))?;
        let req = sess.request();
        if req.op != Operation::BackupDurable {
            return Err(invalid("expected backup durable"));
        }
        let ack = authority.advance_protected_signed(&next, req, &mut sess, &archives)?;
        sess.finish(&ack)?;
        let expected = j
            .next(
                &next,
                Proof {
                    tx: j.tx(),
                    revision: j.revision(),
                    value: Evidence::BackupDurable(backup),
                },
            )
            .map_err(io::Error::other)?;
        write(
            root,
            "next-expected.json",
            &serde_json::to_vec(&expected).map_err(io::Error::other)?,
        )?;
        println!(
            "TR4_NEXT_HOST_DURABLE generation={} rev={}",
            expected.tx().generation,
            expected.revision()
        );
        if root.join("handoff-lab").is_file() {
            write(root, "handoff-ready", b"actual backup durable")?;
            handoff_service(root, &listener, &tls, &id, &next, &main, &recovery)?
        } else {
            expected
        }
    } else {
        initial.journal().clone()
    };
    drop(authority);
    let mut reopen = WindowsStore::open(&root.join("authority-db"))?;
    let final_state = reopen.load()?;
    if final_state.journal() != &expected_final || final_state == initial {
        return Err(invalid("control state not durably advanced"));
    }
    if root.join("next-lab").is_file() {
        write(
            root,
            "next-passed",
            b"physical prepared+snapshot archive+durable commit",
        )?;
        write(root, "next-anchor.bin", &anchor_bytes(final_state.anchor()))?;
    }
    Ok(())
}

/// Restart only the existing protected transaction. No generation creation,
/// no unsigned fallback, no package signing. This lab entry point reopens
/// the same SQLite authority + immutable signed offer after a process cut.
#[cfg(windows)]
pub fn control_resume(root: &Path, addr: SocketAddrV4) -> io::Result<()> {
    use crab_update::next_transaction::Offer;
    use crab_update_host::{
        direct::{Identity, ServerTls},
        transient_authority::{windows_sqlite::WindowsStore, DurableStore},
    };
    use std::net::TcpListener;
    if !root.join("control-lab").is_file()
        || !root.join("handoff-lab").is_file()
        || !addr.ip().is_private()
        || addr.port() == 0
    {
        return Err(invalid("synthetic private resume only"));
    }
    let raw = read(&root.join("next-full-offer.bin"), 32768)?;
    let mut input = raw.as_slice();
    let offer = Offer::read_from(&mut input)?;
    if !input.is_empty() {
        return Err(invalid("trailing signed offer bytes"));
    }
    let mk = read_pub(&root.join("next-main.pub"))?;
    let rk = read_pub(&root.join("next-recovery.pub"))?;
    let p = offer
        .authorize(&mk, MAIN_ID, &rk, REC_ID, rights())
        .map_err(io::Error::other)?;
    let main = read(&root.join("target-b.bin"), MAIN_BYTES as usize)?;
    let recovery = read(&root.join("recovery-target.bin"), RECOVERY_BYTES as usize)?;
    p.verify_images(main.as_slice(), recovery.as_slice())
        .map_err(io::Error::other)?;
    let mut store = WindowsStore::open(&root.join("authority-db"))?;
    let state = store.load()?;
    if state.journal().tx() != offer.transaction
        || !state.journal().matches(&p)
        || matches!(
            state.journal().phase(),
            crab_update::recovery::Phase::Prepared | crab_update::recovery::Phase::Aborted
        )
    {
        return Err(invalid(
            "resume requires exact durable backup or later phase",
        ));
    }
    drop(store);
    let read_cert = |name: &str| read(&root.join("certs").join(name), 16384);
    let tls = ServerTls::new(
        vec![read_cert("server.der")?.into()],
        rustls::pki_types::PrivatePkcs8KeyDer::from(read_cert("server.pk8")?).into(),
        vec![read_cert("ca.der")?.into()],
    )?;
    let id = Identity {
        certificate_sha256: hash(&read_cert("client.der")?),
        board_id: p.board_id().into(),
        maintenance: true,
        rights: rights(),
    };
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    println!(
        "TR4_RESUME_HOST_READY generation={} revision={}",
        state.journal().tx().generation,
        state.journal().revision()
    );
    handoff_service(root, &listener, &tls, &id, &p, &main, &recovery)?;
    Ok(())
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn handoff_service(
    root: &Path,
    listener: &std::net::TcpListener,
    tls: &crab_update_host::direct::ServerTls,
    id: &crab_update_host::direct::Identity,
    plan: &Plan,
    main: &[u8],
    recovery: &[u8],
) -> io::Result<Journal> {
    use crab_update::control::Purpose;
    use crab_update_host::transient_authority::{
        archive::ArchiveStore, control::Session, windows_sqlite::WindowsStore, Authority,
        DurableStore,
    };
    use std::{
        sync::atomic::{AtomicBool, AtomicUsize, Ordering},
        time::{Duration, Instant},
    };
    let completed = AtomicBool::new(false);
    let active = AtomicUsize::new(0);
    let start = Instant::now();
    std::thread::scope(|scope| -> io::Result<()> {
        while !completed.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(420) {
            if active.load(Ordering::Acquire) >= 5 {
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            let socket = match listener.accept() {
                Ok((s, _)) => s,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(30));
                    continue;
                }
                Err(e) => return Err(e),
            };
            socket.set_nonblocking(false)?;
            active.fetch_add(1, Ordering::AcqRel);
            let active = &active;
            let completed = &completed;
            scope.spawn(move || {
                let result = (|| -> io::Result<()> {
                    let store = WindowsStore::open(&root.join("authority-db"))?;
                    let mut a = Authority::new(
                        store,
                        read_key(&root.join("lab.key"))?,
                        read_pub(&root.join("device.pub"))?,
                    );
                    let archives = ArchiveStore::open_windows(&root.join("authority-db"))?;
                    let mut session =
                        Session::accept_routed(socket, tls, id, plan, Duration::from_secs(120))?;
                    let req = session.request();
                    let purpose = session.purpose().ok_or_else(|| invalid("missing route"))?;
                    match purpose {
                        Purpose::Grant => {
                            let grant = a.issue_protected(plan, req, &mut session, &archives)?;
                            session.finish(&grant)?;
                        }
                        Purpose::Advance => {
                            let ack =
                                a.advance_protected_signed(plan, req, &mut session, &archives)?;
                            session.finish(&ack)?;
                            let mut reread = WindowsStore::open(&root.join("authority-db"))?;
                            let now = reread.load()?;
                            println!(
                                "TR4_HANDOFF_HOST_COMMIT phase={:?} revision={}",
                                now.journal().phase(),
                                now.journal().revision()
                            );
                            // Explicit synthetic fault injection only: close
                            // the process after ACK delivery and durable CAS.
                            // The supervisor restarts via control-resume,
                            // using the exact saved signed Offer and DB.
                            if now.journal().phase() == crab_update::recovery::Phase::Handoff
                                && root.join("host-cut-lab").is_file()
                                && !root.join("host-cut-fired").exists()
                            {
                                write(
                                    root,
                                    "host-cut-fired",
                                    b"durable Handoff ACK sent; intentional process exit",
                                )?;
                                std::process::exit(86);
                            }
                        }
                        Purpose::RecoveryImage => {
                            a.serve_recovery_image_session(
                                plan, session, &archives, main, recovery,
                            )?;
                            println!("TR4_HANDOFF_HOST_REC_STREAM bytes={}", recovery.len());
                        }
                        Purpose::MainImage => {
                            let sent = a.serve_main_image_session(
                                plan, session, &archives, main, recovery,
                            )?;
                            println!(
                                "TR4_HANDOFF_HOST_MAIN_STREAM rev={} bytes={}",
                                sent.input_revision,
                                main.len()
                            );
                        }
                        Purpose::Archive => {
                            a.serve_archive_session(plan, session, &archives)?;
                            println!(
                                "TR4_HANDOFF_HOST_ARCHIVE rev={}",
                                match req.anchor {
                                    Anchor::Committed { revision, .. } => revision,
                                    _ => 0,
                                }
                            );
                        }
                        Purpose::Completion => {
                            let receipt = a.issue_local_completion(plan, req, &mut session)?;
                            session.finish(&receipt)?;
                            // A retry can issue a different fresh receipt after a
                            // lost close/ACK. Preserve every signed receipt rather
                            // than overwrite or let the old file block recovery.
                            let receipt_name =
                                format!("handoff-receipt-{}.bin", hex(&hash(&receipt)));
                            write(root, &receipt_name, &receipt)?;
                            if !root.join("handoff-receipt.bin").exists() {
                                write(root, "handoff-receipt.bin", &receipt)?;
                            }
                            completed.store(true, Ordering::Release);
                            println!("TR4_HANDOFF_HOST_COMPLETE boot={}", req.boot_id);
                        }
                        Purpose::Next => return Err(invalid("no nested transaction")),
                    }
                    Ok(())
                })();
                if let Err(e) = result {
                    eprintln!("TR4_HANDOFF_SESSION_DENIED {e}");
                }
                active.fetch_sub(1, Ordering::AcqRel);
            });
        }
        Ok(())
    })?;
    if !completed.load(Ordering::Acquire) {
        return Err(invalid("handoff lab suspended before Complete receipt"));
    }
    let mut store = WindowsStore::open(&root.join("authority-db"))?;
    let state = store.load()?;
    if state.journal().phase() != crab_update::recovery::Phase::Complete {
        return Err(invalid("handoff did not reach Complete"));
    }
    for (name, bytes) in [
        (
            "handoff-complete",
            b"authority Complete and fresh receipt sent".to_vec(),
        ),
        ("handoff-anchor.bin", anchor_bytes(state.anchor()).to_vec()),
        (
            "handoff-expected.json",
            serde_json::to_vec(state.journal()).map_err(io::Error::other)?,
        ),
    ] {
        if root.join(name).exists() {
            if read(&root.join(name), 32768)? != bytes {
                return Err(invalid("final resume evidence differs"));
            }
        } else {
            write(root, name, &bytes)?;
        }
    }
    Ok(state.journal().clone())
}

#[cfg(windows)]
fn live_lab_package(root: &Path, inv: &Inventory, old: &Plan, journal: &Journal) -> io::Result<()> {
    use crab_update::next_transaction::{CompactOffer, Offer};
    let (old_json, _) = old.main_manifest();
    let old_manifest: Manifest = serde_json::from_slice(old_json).map_err(io::Error::other)?;
    let core = old_manifest
        .core
        .ok_or_else(|| invalid("missing current core"))?;
    let mut next_inv = inv.clone();
    next_inv.core_version = core.version;
    next_inv.core_build_id = core.build_id;
    next_inv.core_sha256 = old.main_image().sha256;
    next_inv.core_abi = core.abi;
    next_inv.service_abi = core.service_abi;
    next_inv.sequence = old.sequence();
    next_inv.security_epoch = old.security_epoch();
    let main = read(&root.join("target-b.bin"), MAIN_BYTES as usize)?;
    let recovery = read(&root.join("recovery-target.bin"), RECOVERY_BYTES as usize)?;
    let (main_id, rec_id, next_version) = if root.join("production-provider-lab").is_file() {
        ("crab-main", "crab-recovery", "2.5.11")
    } else {
        (MAIN_ID, REC_ID, "0.0.3")
    };
    let mut nm = manifest(&main, main_id, next_version, "main.bin");
    let mut nr = manifest(&recovery, rec_id, next_version, "recovery.bin");
    nm.core
        .as_mut()
        .ok_or_else(|| invalid("missing next main core"))?
        .build_id = "lab-main-next".into();
    nr.core
        .as_mut()
        .ok_or_else(|| invalid("missing next recovery core"))?
        .build_id = "lab-recovery-next".into();
    for m in [&mut nm, &mut nr] {
        m.sequence = old.sequence() + 1;
        m.security_epoch = old.security_epoch() + 1;
    }
    let nm = serde_json::to_vec(&nm).map_err(io::Error::other)?;
    let nr = serde_json::to_vec(&nr).map_err(io::Error::other)?;
    let mk = read_key(&root.join("next-main.key"))?;
    let rk = read_key(&root.join("next-recovery.key"))?;
    let ms: Signature = mk.sign(&nm);
    let rs: Signature = rk.sign(&nr);
    let mut id = [0; 16];
    getrandom::getrandom(&mut id).map_err(|_| invalid("random transaction"))?;
    let offer = Offer {
        transaction: Transaction {
            generation: journal.tx().generation + 1,
            id,
        },
        inventory: serde_json::to_vec(&next_inv).map_err(io::Error::other)?,
        main: nm,
        main_signature: ms.to_bytes().into(),
        recovery: nr,
        recovery_signature: rs.to_bytes().into(),
    };
    let plan = offer
        .authorize(
            mk.verifying_key(),
            main_id,
            rk.verifying_key(),
            rec_id,
            rights(),
        )
        .map_err(io::Error::other)?;
    plan.verify_images(main.as_slice(), recovery.as_slice())
        .map_err(io::Error::other)?;
    let compact = CompactOffer {
        transaction: offer.transaction,
        packages: plan.sign_compact_pair(&mk, &rk).map_err(io::Error::other)?,
    };
    let mut f = Vec::new();
    offer.write_to(&mut f)?;
    write(root, "next-full-offer.bin", &f)?;
    let mut b = Vec::new();
    compact.write_to(&mut b)?;
    write(root, "next-compact-offer.bin", &b)?;
    if read(&root.join("next-full-offer.bin"), 32768)? != f
        || read(&root.join("next-compact-offer.bin"), 416)? != b
    {
        return Err(invalid("signed package readback differs"));
    }
    Ok(())
}
/// Prepare a new offer against a copied, completed synthetic test authority.
/// The caller must supply a separate private folder; this never enrolls or
/// changes the actual board, creates authority state, or starts a listener.
#[cfg(windows)]
pub fn prepare_successor(root: &Path) -> io::Result<()> {
    use crab_update::next_transaction::Offer;
    use crab_update_host::transient_authority::{windows_sqlite::WindowsStore, DurableStore};
    if !root.join("production-provider-lab").is_file() || !root.join("successor-copy-lab").is_file()
        || root.join("next-full-offer.bin").exists() || root.join("next-compact-offer.bin").exists() {
        return Err(invalid("requires separate explicit synthetic successor copy"));
    }
    let raw = read(&root.join("old-full-offer.bin"), 32768)?;
    let mut bytes = raw.as_slice();
    let old_offer = Offer::read_from(&mut bytes)?;
    if !bytes.is_empty() { return Err(invalid("trailing offer bytes")); }
    let mk = read_pub(&root.join("main.pub"))?;
    let rk = read_pub(&root.join("recovery.pub"))?;
    if read_key(&root.join("next-main.key"))?.verifying_key() != &mk
        || read_key(&root.join("next-recovery.key"))?.verifying_key() != &rk {
        return Err(invalid("successor keys do not match enrolled roles"));
    }
    let old = old_offer.authorize(&mk, "crab-main", &rk, "crab-recovery", rights()).map_err(io::Error::other)?;
    let current_recovery = root.join("current-recovery.bin");
    let current_recovery = if current_recovery.is_file() { current_recovery } else { root.join("recovery-target.bin") };
    old.verify_images(&read(&root.join("current-main.bin"), MAIN_BYTES as usize)?[..],
        &read(&current_recovery, RECOVERY_BYTES as usize)?[..]).map_err(io::Error::other)?;
    let state = WindowsStore::open(&root.join("authority-db"))?.load()?;
    let journal = state.journal();
    if journal.phase() != crab_update::recovery::Phase::Complete || journal.tx() != old_offer.transaction
        || !journal.matches(&old) {
        return Err(invalid("authority does not confirm the current image and transaction"));
    }
    let inv = Inventory::decode(&old_offer.inventory).map_err(io::Error::other)?;
    live_lab_package(root, &inv, &old, journal)?;
    crab_update_host::desktop_ota::package_sizes(&root.join("ota.json")).map_err(io::Error::other)?;
    println!("verified synthetic successor generation {}", journal.tx().generation + 1);
    Ok(())
}
#[cfg(windows)]
fn serve_live_lab(
    root: &Path,
    listener: &std::net::TcpListener,
    tls: &crab_update_host::direct::ServerTls,
    id: &crab_update_host::direct::Identity,
    old: &Plan,
) -> io::Result<()> {
    use crab_update_host::transient_authority::{
        archive::ArchiveStore,
        live::{run_live_listener, ImageTrust, LiveEvent, LiveOutcome, LivePackage},
        windows_sqlite::WindowsStore,
        Authority, DurableStore,
    };
    use std::{sync::atomic::AtomicBool, time::Duration};
    let mk = read_pub(&root.join("next-main.pub"))?;
    let rk = read_pub(&root.join("next-recovery.pub"))?;
    let (main_id, rec_id) = if root.join("production-provider-lab").is_file() {
        ("crab-main", "crab-recovery")
    } else {
        (MAIN_ID, REC_ID)
    };
    let package = LivePackage::open(
        root,
        old,
        ImageTrust {
            main: &mk,
            main_id,
            recovery: &rk,
            recovery_id: rec_id,
        },
        rights(),
    )?;
    let ready = b"live routed service ready; no fixture backup input";
    if root.join("control-ready").exists() {
        if read(&root.join("control-ready"), 128)? != ready {
            return Err(invalid("old readiness marker differs"));
        }
    } else {
        write(root, "control-ready", ready)?;
    }
    let cancel = AtomicBool::new(false);
    let outcome = run_live_listener(
        listener,
        tls,
        id,
        old,
        &package,
        || {
            let store = WindowsStore::open(&root.join("authority-db"))?;
            let authority = Authority::new(
                store,
                read_key(&root.join("lab.key"))?,
                read_pub(&root.join("device.pub"))?,
            );
            let archives = ArchiveStore::open_windows(&root.join("authority-db"))?;
            Ok((authority, archives))
        },
        Duration::from_secs(420),
        &cancel,
        |event| match event {
            LiveEvent::DurableProgress(p) => println!(
                "TR4_LIVE_HOST phase={:?} rev={} generation={} route={:?}",
                p.phase, p.revision, p.transaction.generation, p.purpose
            ),
            LiveEvent::WaitingForBoard | LiveEvent::Negotiating | LiveEvent::ImageSent { .. } => {}
            LiveEvent::SessionDenied(k) => eprintln!("TR4_LIVE_SESSION_DENIED {k:?}"),
        },
    )?;
    if outcome != LiveOutcome::ReceiptSent {
        return Err(invalid("live routed lab did not reach final receipt"));
    }
    let mut store = WindowsStore::open(&root.join("authority-db"))?;
    let final_state = store.load()?;
    if final_state.journal().phase() != crab_update::recovery::Phase::Complete
        || final_state.journal().tx() != package.transaction()
    {
        return Err(invalid("live final state mismatches"));
    }
    write(root, "handoff-complete", b"live final receipt sent")?;
    write(
        root,
        "handoff-anchor.bin",
        &anchor_bytes(final_state.anchor()),
    )?;
    write(
        root,
        "handoff-expected.json",
        &serde_json::to_vec(final_state.journal()).map_err(io::Error::other)?,
    )?;
    Ok(())
}

/// Test enrollment only: real production setup must use the user's chosen
/// persistent device identity and independent public release pins. Never
/// print or copy the credentials beyond this explicit private fixture.
pub fn provision_blob_lab(root: &Path, bootloader: &Path) -> io::Result<()> {
    use crab_update::provision::Provision;
    if !root.join("normal-runtime-lab").is_file() || !root.join("provisioned-runtime-lab").is_file()
    {
        return Err(invalid("explicit provisioned runtime lab only"));
    }
    let boot = read(bootloader, 0x8000)?;
    let expected = crab_update::manifest::digest(
        "2666f6445da681c5ff8161e155fa6513157e1f17062eeb90bd29ed82848700d0",
    )
    .map_err(io::Error::other)?;
    if boot.len() != 22368 || hash(&boot) != expected {
        return Err(invalid("wrong enrolled bootloader"));
    }
    let public = |name: &str| -> io::Result<[u8; 65]> {
        let key = read_pub(&root.join(name))?;
        key.to_encoded_point(false)
            .as_bytes()
            .try_into()
            .map_err(|_| invalid("invalid pinned key"))
    };
    let cert = |name: &str| read(&root.join("certs").join(name), 4096);
    let host = String::from_utf8(read(&root.join("host.txt"), 127)?)
        .map_err(io::Error::other)?
        .trim()
        .to_owned();
    let p = Provision {
        board_mac: {
            let id = std::env::var("CRAB_LAB_BOARD_MAC").map_err(|_| invalid("set explicit lab board MAC (12 hex digits)"))?;
            if id.len() != 12 || !id.bytes().all(|c| c.is_ascii_hexdigit()) { return Err(invalid("invalid lab board MAC")); }
            let mut mac = [0u8; 6];
            for i in 0..6 { mac[i] = u8::from_str_radix(&id[i*2..i*2+2],16).map_err(|_| invalid("invalid lab board MAC"))?; }
            mac
        },
        port: 4042,
        bootloader_bytes: boot.len() as u32,
        bootloader_sha256: expected,
        authority: public("lab.pub")?,
        release: public("next-main.pub")?,
        recovery: public("next-recovery.pub")?,
        device_signing: read_key(&root.join("device.key"))?.to_bytes().into(),
        host,
        server_name: "localhost".into(),
        ca_pem: cert("ca.pem")?,
        client_cert_pem: cert("client.pem")?,
        client_key_pem: cert("client.key")?,
    };
    let mut blob = p.encode()?;
    write(root, "provision.bin", &blob)?;
    let mut reread = read(&root.join("provision.bin"), 8192)?;
    let verified = Provision::decode(&reread, p.board_mac)?;
    let mut encoded = verified.encode()?;
    let exact = encoded == blob;
    encoded.fill(0);
    blob.fill(0);
    reread.fill(0);
    if !exact {
        return Err(invalid("provisioning readback differs"));
    }
    println!("synthetic enrollment blob verified");
    Ok(())
}
