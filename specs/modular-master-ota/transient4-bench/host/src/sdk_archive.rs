//! Explicit synthetic mTLS SDK bench; no real user input/attestation.
use crab_update::recovery_journal::{record_digest, Anchor, RecordSlot};
use crab_update::{
    preflight::{Inventory, OtaState, Rights, Slot},
    recovery::{
        Backup, Evidence, Journal, Layout, Plan, Proof, SignedPackage, Transaction, LAYOUT,
        RECOVERY_BYTES,
    },
};
use crab_update_host::transient_authority::*;
use p256::ecdsa::{signature::Signer, Signature, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};
use std::io;

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../transient4-receiver/fixtures-large/",
            $name
        ))
    };
}
const MAIN_MANIFEST: &[u8] = fixture!("main.json");
const REC_MANIFEST: &[u8] = fixture!("recovery.json");
const MS: &[u8] = fixture!("main.sig");
const RS: &[u8] = fixture!("recovery.sig");
fn hash(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}
fn rights() -> Rights {
    Rights {
        authenticated: true,
        core: true,
        components: true,
    }
}
fn layout() -> Layout {
    Layout {
        main_offset: 0x10000,
        main_bytes: 0x260000,
        recovery_offset: 0x270000,
        recovery_bytes: RECOVERY_BYTES,
    }
}
fn inventory(board: &str) -> Inventory {
    Inventory {
        board_id: board.into(),
        update_v1: true,
        chip: "esp32c6".into(),
        cpu: "rv32imc".into(),
        layout: LAYOUT.into(),
        profile_id: "full".into(),
        runtime: "idf53".into(),
        flash_bytes: 4 << 20,
        core_version: "1.0.0-rc.2+001".into(),
        core_build_id: "old".into(),
        core_sha256: *fixture!("base.fixture"),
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
fn authorize(
    board: &str,
    main_sig: &[u8],
    rec_sig: &[u8],
) -> Result<Plan, crab_update::recovery::Error> {
    let main_key = VerifyingKey::from_sec1_bytes(fixture!("main.pub")).unwrap();
    let rec_key = VerifyingKey::from_sec1_bytes(fixture!("recovery.pub")).unwrap();
    Plan::authorize(
        &inventory(board),
        rights(),
        layout(),
        SignedPackage {
            manifest: MAIN_MANIFEST,
            signature: main_sig,
            key_id: "release",
            key: &main_key,
        },
        SignedPackage {
            manifest: REC_MANIFEST,
            signature: rec_sig,
            key_id: "recovery",
            key: &rec_key,
        },
    )
}
fn plan() -> Plan {
    authorize("test-board", MS, RS).unwrap()
}
fn proof(j: &Journal, value: Evidence) -> Proof<Evidence> {
    Proof {
        tx: j.tx(),
        revision: j.revision(),
        value,
    }
}
fn authority_key() -> SigningKey {
    SigningKey::from_bytes((&[9; 32]).into()).unwrap()
}
fn device_key() -> SigningKey {
    SigningKey::from_bytes((&[10; 32]).into()).unwrap()
}
fn device_hash() -> [u8; 32] {
    hash(
        device_key()
            .verifying_key()
            .to_encoded_point(false)
            .as_bytes(),
    )
}
fn anchor(j: &Journal) -> Anchor {
    Anchor::Committed {
        slot: if j.revision().is_multiple_of(2) {
            RecordSlot::A
        } else {
            RecordSlot::B
        },
        generation: j.tx().generation,
        revision: j.revision(),
        sha256: record_digest(j).unwrap(),
    }
}
fn state(p: &Plan, j: Journal) -> State {
    State::provision(
        p,
        j.clone(),
        anchor(&j),
        2,
        authority_key().verifying_key(),
        device_hash(),
    )
    .unwrap()
}
fn req(p: &Plan, j: &Journal, op: Operation, nonce: u8) -> Request {
    Request {
        op,
        anchor: anchor(j),
        tx_id: j.tx().id,
        plan_binding: p.binding(),
        board_hash: hash(p.board_id().as_bytes()),
        boot_id: 43,
        nonce: [nonce; 32],
        journal_boot_id: j.boot_id(),
    }
}
struct Store(State);
impl Store {
    fn new(s: State) -> Self {
        Self(s)
    }
}
impl DurableStore for Store {
    fn load(&mut self) -> io::Result<State> {
        Ok(self.0.clone())
    }
    fn compare_exchange(&mut self, expected: &State, next: &State) -> io::Result<bool> {
        if self.0 != *expected {
            return Ok(false);
        }
        self.0 = next.clone();
        Ok(true)
    }
}
struct Device {
    report: AuthenticatedDevice,
    signer: SigningKey,
}
impl Device {
    fn new(p: &Plan, r: Request) -> Self {
        Self {
            report: AuthenticatedDevice {
                request: r,
                device_key_hash: device_hash(),
                signature: [0; 64],
                image: p.recovery_image(),
                running: Slot::B,
                selected: Slot::B,
                confirmed: true,
                maintenance: true,
                rights: rights(),
                prepared: None,
            },
            signer: device_key(),
        }
    }
}
impl AuthenticatedTransport for Device {
    fn authenticate(&mut self, _: &Request, c: [u8; 32]) -> io::Result<AuthenticatedDevice> {
        let mut a = self.report.clone();
        let sig: Signature = self.signer.sign(&a.signing_bytes(c)?);
        a.signature = sig.to_bytes().into();
        self.report.signature = a.signature;
        Ok(a)
    }
}
fn authority(s: State) -> Authority<Store> {
    Authority::new(
        Store::new(s),
        authority_key(),
        *device_key().verifying_key(),
    )
}
fn write_intent(p: &Plan, boot_id: u64) -> Evidence {
    Evidence::MainWriteIntent {
        image: p.recovery_image(),
        boot_id,
        running: Slot::B,
        selected: Slot::B,
        confirmed: true,
    }
}
pub fn run(root: &std::path::Path, addr: std::net::SocketAddrV4) -> io::Result<()> {
    use crab_update::recovery::Image;
    use crab_update_host::{
        direct::Identity,
        transient_authority::{archive::ArchiveStore, file::Durability},
    };
    use std::{
        fs,
        net::TcpListener,
        time::{Duration, Instant},
    };
    const DATA: &[u8] = fixture!("archive.crbs");
    if !root.is_dir() || !addr.ip().is_private() || addr.port() == 0 {
        return Err(io::Error::other("explicit private lab only"));
    }
    let certs = root.join("bench-certs");
    let read = |name: &str| -> Vec<u8> {
        let b = fs::read(certs.join(name)).unwrap();
        assert!(b.len() <= 16384);
        b
    };
    let tls = crab_update_host::direct::ServerTls::new(
        vec![read("server.der").into()],
        rustls::pki_types::PrivatePkcs8KeyDer::from(read("server.pk8")).into(),
        vec![read("ca.der").into()],
    )?;
    let archive_root = root.join("archives");
    let archives = ArchiveStore::open(&archive_root, Durability::LabProcessCrash)?;
    let p = plan();
    let identity = Identity {
        certificate_sha256: hash(&read("client.der")),
        board_id: p.board_id().into(),
        maintenance: true,
        rights: rights(),
    };
    let backup = Backup {
        bytes: DATA.len() as u32,
        sha256: hash(DATA),
    };
    let j = Journal::begin(
        &p,
        Transaction {
            generation: 2,
            id: [83; 16],
        },
        1,
        backup,
    )
    .unwrap();
    let mut restoring = j.clone();
    for e in [
        Evidence::BackupDurable(backup),
        Evidence::RecoveryOwned,
        Evidence::RecoveryReadback(p.recovery_image()),
        Evidence::RecoveryBoot {
            image: p.recovery_image(),
            boot_id: 42,
            confirmed: true,
        },
        write_intent(&p, 42),
        Evidence::MainReadback(p.main_image()),
        Evidence::MainTrialIntent,
        Evidence::MainBoot {
            image: p.main_image(),
            boot_id: 43,
            confirmed: true,
        },
        Evidence::HandoffDurable {
            main: p.main_image(),
            backup,
            boot_id: 43,
            running: Slot::A,
            selected: Slot::A,
            confirmed: true,
            sequence: p.sequence(),
            security_epoch: p.security_epoch(),
        },
        Evidence::RestoreOwnership,
    ] {
        restoring = restoring.next(&p, proof(&restoring, e)).unwrap();
    }
    let requests = [
        req(&p, &j, Operation::Current, 1),
        req(&p, &restoring, Operation::Current, 2),
        req(&p, &restoring, Operation::Current, 3),
    ];
    for (i, r) in requests.iter().enumerate() {
        assert_eq!(
            fs::read(root.join(format!("req{i}.bin"))).unwrap(),
            r.payload().unwrap()
        );
    }
    let listener = TcpListener::bind(addr).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(root.join("bench-ready"), "synthetic archive hardware bench").unwrap();
    let mut a = authority(state(&p, j.clone()));
    let start = Instant::now();
    for (i, r) in requests.into_iter().enumerate() {
        if i == 1 {
            a = authority(state(&p, restoring.clone()));
        }
        let (socket, _) = loop {
            match listener.accept() {
                Ok(pair) => break pair,
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        && start.elapsed() < Duration::from_secs(300) =>
                {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => panic!("lab accept {e}"),
            }
        };
        socket.set_nonblocking(false).unwrap();
        let mut d = Device::new(&p, r);
        d.report.running = Slot::A;
        d.report.selected = Slot::A;
        d.report.image = if i == 0 {
            Image {
                bytes: 4096,
                sha256: p.old_main_sha256(),
            }
        } else {
            p.main_image()
        };
        a.serve_archive(
            &p,
            r,
            &mut d,
            &archives,
            socket,
            &tls,
            &identity,
            Duration::from_secs(30),
        )
        .unwrap();
        println!("TR4_SDK_HOST SESSION={i} OK");
    }
    let file = fs::read_dir(&archive_root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|f| f.extension().is_some_and(|s| s == "crbs"))
        .unwrap();
    assert_eq!(fs::read(file).unwrap(), DATA);
    fs::write(
        root.join("passed"),
        "three mTLS sessions and exact saved CRBS",
    )
    .unwrap();
    Ok(())
}
