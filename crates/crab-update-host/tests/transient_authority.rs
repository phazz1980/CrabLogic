use crab_update::recovery_journal::{record_digest, Anchor, RecordSlot};
use crab_update::{
    preflight::{Inventory, OtaState, Rights, Slot},
    recovery::{
        Backup, Evidence, Journal, Layout, Phase, Plan, Proof, SignedPackage, Transaction, LAYOUT,
        RECOVERY_BYTES,
    },
};
use crab_update_host::transient_authority::*;
use p256::ecdsa::{
    signature::{Signer, Verifier},
    Signature, SigningKey, VerifyingKey,
};
use sha2::{Digest, Sha256};
use std::io;

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../specs/modular-master-ota/transient4-receiver/fixtures-large/",
            $name
        ))
    };
}
const MAIN_MANIFEST: &[u8] = fixture!("main.json");
const REC_MANIFEST: &[u8] = fixture!("recovery.json");
const MS: &[u8] = fixture!("main.sig");
const RS: &[u8] = fixture!("recovery.sig");
const BACKUP: &[u8] = b"x";
fn hash(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}
fn backup() -> Backup {
    Backup {
        bytes: BACKUP.len() as u32,
        sha256: hash(BACKUP),
    }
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
fn ready(p: &Plan) -> Journal {
    let mut j = Journal::begin(
        p,
        Transaction {
            generation: 2,
            id: [1; 16],
        },
        1,
        backup(),
    )
    .unwrap();
    for e in [
        Evidence::BackupDurable(backup()),
        Evidence::RecoveryOwned,
        Evidence::RecoveryReadback(p.recovery_image()),
        Evidence::RecoveryBoot {
            image: p.recovery_image(),
            boot_id: 42,
            confirmed: true,
        },
    ] {
        j = j.next(p, proof(&j, e)).unwrap();
    }
    j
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
#[derive(Clone, Copy, PartialEq, Eq)]
enum Cut {
    None,
    Before,
    After,
    Conflict,
}
struct Store {
    bytes: Vec<u8>,
    cut: Cut,
}
impl Store {
    fn new(s: State) -> Self {
        Self {
            bytes: s.encode().unwrap(),
            cut: Cut::None,
        }
    }
}
impl DurableStore for Store {
    fn load(&mut self) -> io::Result<State> {
        State::decode(&self.bytes)
    }
    fn compare_exchange(&mut self, expected: &State, next: &State) -> io::Result<bool> {
        if self.load()? != *expected || self.cut == Cut::Conflict {
            return Ok(false);
        }
        if self.cut == Cut::Before {
            return Err(io::Error::other("before"));
        }
        self.bytes = next.encode()?;
        if self.cut == Cut::After {
            return Err(io::Error::other("after"));
        }
        Ok(true)
    }
}
struct Device {
    report: AuthenticatedDevice,
    signer: SigningKey,
    replay: Option<[u8; 64]>,
    wrong_challenge: bool,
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
            replay: None,
            wrong_challenge: false,
        }
    }
}
impl AuthenticatedTransport for Device {
    fn authenticate(&mut self, _: &Request, c: [u8; 32]) -> io::Result<AuthenticatedDevice> {
        let mut a = self.report.clone();
        let sig: Signature =
            self.signer
                .sign(&a.signing_bytes(if self.wrong_challenge { [0; 32] } else { c })?);
        a.signature = self.replay.unwrap_or(sig.to_bytes().into());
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
fn assert_signed(g: &[u8; GRANT_BYTES], r: Request) {
    assert_eq!(&g[..PAYLOAD_BYTES], &r.payload().unwrap());
    authority_key()
        .verifying_key()
        .verify(
            &g[..PAYLOAD_BYTES],
            &Signature::from_slice(&g[PAYLOAD_BYTES..]).unwrap(),
        )
        .unwrap();
}
fn issue_fixture(p: &Plan, j: &Journal, op: Operation) -> [u8; GRANT_BYTES] {
    let r = req(p, j, op, 0x55);
    let g = authority(state(p, j.clone()))
        .issue_lab(p, r, &mut Device::new(p, r))
        .unwrap();
    assert_signed(&g, r);
    g
}
fn prepared(p: &Plan, j: &Journal, r: Request, e: Evidence) -> Prepared {
    let next = j.next(p, proof(j, e)).unwrap();
    assert_eq!(r.anchor, anchor(j));
    Prepared {
        anchor: anchor(&next),
        proof: proof(j, e),
    }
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
#[test]
fn golden_grants_against_existing_c_journal_fixtures() {
    let p = plan();
    let ready = ready(&p);
    let writing = ready.next(&p, proof(&ready, write_intent(&p, 42))).unwrap();
    let staged = writing
        .next(&p, proof(&writing, Evidence::MainReadback(p.main_image())))
        .unwrap();
    let trial = staged
        .next(&p, proof(&staged, Evidence::MainTrialIntent))
        .unwrap();
    let cases = [
        ("current", &ready, Operation::Current),
        ("write", &ready, Operation::MainWrite),
        ("staged", &writing, Operation::MainStaged),
        ("trial", &staged, Operation::MainTrial),
        ("select", &trial, Operation::SelectMain),
    ];
    let fixture_names = ["ready", "ready", "writing", "main_staged", "trial"];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../specs/modular-master-ota/transient4-authority/fixtures");
    let out = std::env::var_os("TR4_GRANT_FIXTURES").map(std::path::PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).unwrap();
        std::fs::write(
            o.join("authority.pub"),
            authority_key()
                .verifying_key()
                .to_encoded_point(false)
                .as_bytes(),
        )
        .unwrap();
    }
    for ((name, j, op), f) in cases.into_iter().zip(fixture_names) {
        let g = issue_fixture(&p, j, op);
        let a = std::fs::read(root.join(format!("{f}.anchor"))).unwrap();
        assert_eq!(g[9], a[4]);
        assert_eq!(&g[16..28], &a[8..20]);
        assert_eq!(&g[44..76], &a[20..52]);
        assert_eq!(
            &g[76..108],
            &std::fs::read(root.join("binding.fixture")).unwrap()
        );
        if let Some(o) = &out {
            std::fs::write(o.join(format!("{name}.grant")), g).unwrap();
        }
    }
    let g = issue_fixture(&p, &ready, Operation::MainWrite);
    for (name, offset) in [
        ("wrong_op", 8),
        ("slot", 9),
        ("reserved", 10),
        ("generation", 16),
        ("revision", 24),
        ("tx", 28),
        ("anchor", 44),
        ("binding", 76),
        ("board", 108),
        ("boot", 140),
        ("nonce", 148),
        ("journal_boot", 180),
    ] {
        let mut bad = g;
        bad[offset] ^= 0x80;
        let sig: Signature = authority_key().sign(&bad[..PAYLOAD_BYTES]);
        bad[PAYLOAD_BYTES..].copy_from_slice(&sig.to_bytes());
        if let Some(o) = &out {
            std::fs::write(o.join(format!("{name}.grant")), bad).unwrap();
        }
    }
}
#[test]
fn durable_nonce_and_lost_grant_faults() {
    let p = plan();
    let j = ready(&p);
    let r = req(&p, &j, Operation::MainWrite, 1);
    for cut in [Cut::Before, Cut::After, Cut::Conflict] {
        let mut a = authority(state(&p, j.clone()));
        let mut s = a.into_inner();
        s.cut = cut;
        a = Authority::new(s, authority_key(), *device_key().verifying_key());
        assert!(a.issue_lab(&p, r, &mut Device::new(&p, r)).is_err());
        let mut s = a.into_inner();
        s.cut = Cut::None;
        let mut a = Authority::new(s, authority_key(), *device_key().verifying_key());
        assert_eq!(
            a.issue_lab(&p, r, &mut Device::new(&p, r)).is_ok(),
            cut != Cut::After
        );
        let new = req(&p, &j, Operation::MainWrite, 2);
        assert!(a.issue_lab(&p, new, &mut Device::new(&p, new)).is_ok());
        assert!(a.issue_lab(&p, new, &mut Device::new(&p, new)).is_err());
    }
}
#[test]
fn stale_and_wrong_request_or_attestation_denied() {
    let p = plan();
    let j = ready(&p);
    let r = req(&p, &j, Operation::MainWrite, 1);
    let mut a = authority(state(&p, j.clone()));
    let mut variants = vec![];
    let mut x = r;
    x.op = Operation::SelectMain;
    variants.push(x);
    let mut x = r;
    x.board_hash = [3; 32];
    variants.push(x);
    let mut x = r;
    x.plan_binding = [3; 32];
    variants.push(x);
    let mut x = r;
    x.tx_id = [3; 16];
    variants.push(x);
    let mut x = r;
    x.boot_id = 41;
    variants.push(x);
    let mut x = r;
    x.journal_boot_id = 41;
    variants.push(x);
    let mut x = r;
    x.nonce = [0; 32];
    variants.push(x);
    for (generation, revision, slot, digest) in [
        (1, 4, RecordSlot::A, record_digest(&j).unwrap()),
        (3, 4, RecordSlot::A, record_digest(&j).unwrap()),
        (2, 3, RecordSlot::A, record_digest(&j).unwrap()),
        (2, 4, RecordSlot::B, record_digest(&j).unwrap()),
        (2, 4, RecordSlot::A, [4; 32]),
    ] {
        let mut x = r;
        x.anchor = Anchor::Committed {
            generation,
            revision,
            slot,
            sha256: digest,
        };
        variants.push(x);
    }
    for x in variants {
        assert!(a.issue_lab(&p, x, &mut Device::new(&p, x)).is_err());
    }
    for mutate in 0..10 {
        let mut d = Device::new(&p, r);
        match mutate {
            0 => d.report.running = Slot::A,
            1 => d.report.selected = Slot::A,
            2 => d.report.confirmed = false,
            3 => d.report.maintenance = false,
            4 => d.report.rights.core = false,
            5 => d.report.device_key_hash = [3; 32],
            6 => d.signer = authority_key(),
            7 => d.report.request.nonce = [2; 32],
            8 => d.wrong_challenge = true,
            _ => d.report.image = p.main_image(),
        }
        assert!(a.issue_lab(&p, r, &mut d).is_err());
    }
    let mut d = Device::new(&p, r);
    assert!(a.issue_lab(&p, r, &mut d).is_ok());
    let mut old = req(&p, &j, Operation::Current, 2);
    old.boot_id = 42;
    assert!(a.issue_lab(&p, old, &mut Device::new(&p, old)).is_err());
    let fresh = req(&p, &j, Operation::Current, 3);
    let mut replay = Device::new(&p, fresh);
    replay.replay = Some(d.report.signature);
    assert!(a.issue_lab(&p, fresh, &mut replay).is_err());
    let mut s = a.into_inner();
    s.bytes[50] ^= 1;
    let mut a = Authority::new(s, authority_key(), *device_key().verifying_key());
    assert!(a.issue_lab(&p, fresh, &mut Device::new(&p, fresh)).is_err());
}
#[test]
fn independent_role_and_pin_checks() {
    let p = plan();
    let j = ready(&p);
    for raw in [[7; 32], [8; 32]] {
        let k = SigningKey::from_bytes((&raw).into()).unwrap();
        assert!(State::provision(
            &p,
            j.clone(),
            anchor(&j),
            2,
            k.verifying_key(),
            device_hash()
        )
        .is_err());
    }
    assert!(State::provision(
        &p,
        j.clone(),
        anchor(&j),
        1,
        authority_key().verifying_key(),
        device_hash()
    )
    .is_err());
    let r = req(&p, &j, Operation::Current, 1);
    let mut wrong = Authority::new(
        Store::new(state(&p, j.clone())),
        device_key(),
        *device_key().verifying_key(),
    );
    assert!(wrong.issue_lab(&p, r, &mut Device::new(&p, r)).is_err());
    let mut wrong = Authority::new(
        Store::new(state(&p, j)),
        authority_key(),
        *authority_key().verifying_key(),
    );
    assert!(wrong.issue_lab(&p, r, &mut Device::new(&p, r)).is_err());
}
#[test]
fn exact_prepared_transition_and_cas_after_crash() {
    let p = plan();
    let j = ready(&p);
    let r = req(&p, &j, Operation::MainWrite, 1);
    let mut a = authority(state(&p, j.clone()));
    let mut d = Device::new(&p, r);
    assert!(a.advance_lab(&p, r, &mut d).is_err());
    let evidence = write_intent(&p, 43);
    let pp = prepared(&p, &j, r, evidence);
    d.report.prepared = Some(pp);
    assert!(a.issue_lab(&p, r, &mut d).is_err());
    for corrupt in 0..4 {
        let mut bad = pp;
        match corrupt {
            0 => bad.anchor = r.anchor,
            1 => bad.proof.revision = 3,
            2 => bad.proof.value = write_intent(&p, 42),
            _ => bad.proof.value = Evidence::MainTrialIntent,
        }
        d.report.prepared = Some(bad);
        assert!(a.advance_lab(&p, r, &mut d).is_err());
    }
    d.report.prepared = Some(pp);
    for cut in [Cut::Before, Cut::After, Cut::Conflict] {
        let mut s = Store::new(state(&p, j.clone()));
        s.cut = cut;
        let mut a = Authority::new(s, authority_key(), *device_key().verifying_key());
        assert!(a.advance_lab(&p, r, &mut d).is_err());
        let mut s = a.into_inner();
        s.cut = Cut::None;
        let mut a = Authority::new(s, authority_key(), *device_key().verifying_key());
        assert_eq!(a.advance_lab(&p, r, &mut d).is_ok(), cut != Cut::After);
        let mut s = a.into_inner();
        let current = s.load().unwrap();
        assert_eq!(current.journal().phase(), Phase::MainWriting);
        assert_eq!(current.anchor(), pp.anchor);
        let mut a = Authority::new(s, authority_key(), *device_key().verifying_key());
        assert!(a.advance_lab(&p, r, &mut d).is_err());
    }
    let mut current = a.advance_lab(&p, r, &mut d).unwrap();
    for (i, (op, e)) in [
        (
            Operation::MainStaged,
            Evidence::MainReadback(p.main_image()),
        ),
        (Operation::MainTrial, Evidence::MainTrialIntent),
    ]
    .into_iter()
    .enumerate()
    {
        let r = req(&p, &current, op, (3 + i * 2) as u8);
        let g = a.issue_lab(&p, r, &mut Device::new(&p, r)).unwrap();
        assert_signed(&g, r);
        let r = req(&p, &current, op, (4 + i * 2) as u8);
        let mut d = Device::new(&p, r);
        d.report.prepared = Some(prepared(&p, &current, r, e));
        current = a.advance_lab(&p, r, &mut d).unwrap();
    }
    let r = req(&p, &current, Operation::SelectMain, 8);
    assert!(a.issue_lab(&p, r, &mut Device::new(&p, r)).is_ok());
}
#[test]
fn same_request_old_device_signature_rejected_after_uncommitted_cut() {
    let p = plan();
    let j = ready(&p);
    let r = req(&p, &j, Operation::Current, 1);
    let mut store = Store::new(state(&p, j));
    store.cut = Cut::Before;
    let mut a = Authority::new(store, authority_key(), *device_key().verifying_key());
    let mut d = Device::new(&p, r);
    assert!(a.issue_lab(&p, r, &mut d).is_err());
    let previous = d.report.signature;
    let mut s = a.into_inner();
    s.cut = Cut::None;
    let mut a = Authority::new(s, authority_key(), *device_key().verifying_key());
    d.replay = Some(previous);
    assert!(a.issue_lab(&p, r, &mut d).is_err());
    d.replay = None;
    assert!(a.issue_lab(&p, r, &mut d).is_ok());
}
#[test]
fn golden_device_attestation_transcripts() {
    let p = plan();
    let ready = ready(&p);
    let writing = ready.next(&p, proof(&ready, write_intent(&p, 42))).unwrap();
    let staged = writing
        .next(&p, proof(&writing, Evidence::MainReadback(p.main_image())))
        .unwrap();
    let cases = [
        ("current", &ready, Operation::Current, None),
        (
            "write",
            &ready,
            Operation::MainWrite,
            Some(write_intent(&p, 42)),
        ),
        (
            "staged",
            &writing,
            Operation::MainStaged,
            Some(Evidence::MainReadback(p.main_image())),
        ),
        (
            "trial",
            &staged,
            Operation::MainTrial,
            Some(Evidence::MainTrialIntent),
        ),
    ];
    let out = std::env::var_os("TR4_GRANT_FIXTURES").map(std::path::PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).unwrap();
        std::fs::write(
            o.join("device.pub"),
            device_key()
                .verifying_key()
                .to_encoded_point(false)
                .as_bytes(),
        )
        .unwrap();
    }
    for (name, j, op, evidence) in cases {
        let mut r = req(&p, j, op, 0x55);
        if evidence.is_some() {
            r.boot_id = 42;
        }
        let mut d = Device::new(&p, r).report;
        d.prepared = evidence.map(|e| prepared(&p, j, r, e));
        let body = d.signing_bytes([0x66; 32]).unwrap();
        let sig: Signature = device_key().sign(&body);
        device_key().verifying_key().verify(&body, &sig).unwrap();
        if let Some(o) = &out {
            std::fs::write(o.join(format!("dev-{name}.body")), &body).unwrap();
            std::fs::write(o.join(format!("dev-{name}.sig")), sig.to_bytes()).unwrap();
        }
        if let Some(c) = std::env::var_os("TR4_C_ATTEST_FIXTURES").map(std::path::PathBuf::from) {
            let actual = std::fs::read(c.join(format!("c-dev-{name}.body"))).unwrap();
            let raw = std::fs::read(c.join(format!("c-dev-{name}.sig"))).unwrap();
            assert_eq!(actual, body);
            device_key()
                .verifying_key()
                .verify(&actual, &Signature::from_slice(&raw).unwrap())
                .unwrap();
        }
    }
}

#[test]
fn actual_file_store_authority_nonce_and_revision_survive_reopen() {
    use crab_update_host::transient_authority::file::{Durability, FileStore};
    let p = plan();
    let j = ready(&p);
    let s = state(&p, j.clone());
    let mut random = [0; 16];
    getrandom::getrandom(&mut random).unwrap();
    let parent = std::fs::canonicalize(std::env::temp_dir()).unwrap();
    let root = parent.join(format!(
        "crab-ota-authority-integration-{}",
        random
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    ));
    assert_eq!(root.parent(), Some(parent.as_path()));
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            for name in ["state.next", "state.bin", "state.lock"] {
                let _ = std::fs::remove_file(self.0.join(name));
            }
            let _ = std::fs::remove_dir(&self.0);
        }
    }
    let cleanup = Cleanup(root.clone());
    let mode = Durability::LabProcessCrash;
    let store = FileStore::provision(&root, &s, mode).unwrap();
    let mut a = Authority::new(store, authority_key(), *device_key().verifying_key());
    let r = req(&p, &j, Operation::MainWrite, 1);
    let g = a.issue_lab(&p, r, &mut Device::new(&p, r)).unwrap();
    assert_signed(&g, r);
    drop(a);
    let store = FileStore::open(&root, mode).unwrap();
    let mut a = Authority::new(store, authority_key(), *device_key().verifying_key());
    assert!(a.issue_lab(&p, r, &mut Device::new(&p, r)).is_err());
    let r = req(&p, &j, Operation::MainWrite, 2);
    let mut d = Device::new(&p, r);
    d.report.prepared = Some(prepared(&p, &j, r, write_intent(&p, 43)));
    let writing = a.advance_lab(&p, r, &mut d).unwrap();
    drop(a);
    let store = FileStore::open(&root, mode).unwrap();
    let mut a = Authority::new(store, authority_key(), *device_key().verifying_key());
    assert!(a.advance_lab(&p, r, &mut d).is_err());
    let r = req(&p, &writing, Operation::MainStaged, 3);
    let g = a.issue_lab(&p, r, &mut Device::new(&p, r)).unwrap();
    assert_signed(&g, r);
    drop(a);
    drop(cleanup);
}

#[test]
fn main_confirmation_requires_new_valid_main_and_exact_prepared_evidence() {
    let p = plan();
    let j = ready(&p);
    let j = j.next(&p, proof(&j, write_intent(&p, 42))).unwrap();
    let j = j
        .next(&p, proof(&j, Evidence::MainReadback(p.main_image())))
        .unwrap();
    let j = j.next(&p, proof(&j, Evidence::MainTrialIntent)).unwrap();
    let r = req(&p, &j, Operation::MainConfirm, 91);
    let e = Evidence::MainBoot {
        image: p.main_image(),
        boot_id: r.boot_id,
        confirmed: true,
    };
    let mut a = authority(state(&p, j.clone()));
    let mut d = Device::new(&p, r);
    d.report.image = p.main_image();
    d.report.running = Slot::A;
    d.report.selected = Slot::A;
    assert!(a.issue_lab(&p, r, &mut d).is_err());
    assert!(a.advance_lab(&p, r, &mut d).is_err()); // no prepared evidence
    d.report.prepared = Some(prepared(&p, &j, r, e));
    for defect in 0..7 {
        let mut bad = Device::new(&p, r);
        bad.report = d.report.clone();
        match defect {
            0 => bad.report.image = p.recovery_image(),
            1 => bad.report.running = Slot::B,
            2 => bad.report.selected = Slot::B,
            3 => bad.report.confirmed = false,
            4 => {
                bad.report.prepared.as_mut().unwrap().proof.value = Evidence::MainBoot {
                    image: p.main_image(),
                    boot_id: 42,
                    confirmed: true,
                }
            }
            5 => {
                bad.report.prepared.as_mut().unwrap().proof.value = Evidence::MainBoot {
                    image: p.main_image(),
                    boot_id: 43,
                    confirmed: false,
                }
            }
            6 => {
                bad.report.prepared.as_mut().unwrap().proof.value = Evidence::MainBoot {
                    image: p.recovery_image(),
                    boot_id: 43,
                    confirmed: true,
                }
            }
            _ => unreachable!(),
        }
        assert!(a.advance_lab(&p, r, &mut bad).is_err());
    }
    let mut stale = r;
    stale.boot_id = j.boot_id();
    let mut older = Device::new(&p, stale);
    older.report = d.report.clone();
    older.report.request = stale;
    assert!(a.advance_lab(&p, stale, &mut older).is_err());
    let mut current = req(&p, &j, Operation::Current, 92);
    let mut live = Device::new(&p, current);
    live.report.image = p.main_image();
    live.report.running = Slot::A;
    live.report.selected = Slot::A;
    assert!(a.issue_lab(&p, current, &mut live).is_ok());
    let confirmed = a.advance_lab(&p, r, &mut d).unwrap();
    assert_eq!(confirmed.phase(), Phase::MainConfirmed);
    assert_eq!(confirmed.boot_id(), 43);
    assert_eq!(confirmed.revision(), j.revision() + 1);
    assert!(a.advance_lab(&p, r, &mut d).is_err()); // old phase/nonce replay
    current = req(&p, &confirmed, Operation::Current, 93);
    assert!(a
        .issue_lab(&p, current, &mut Device::new(&p, current))
        .is_err());
    live.report.request = current;
    assert!(a.issue_lab(&p, current, &mut live).is_ok());
    if let Some(out) = std::env::var_os("TR4_CONFIRM_FIXTURE_DIR").map(std::path::PathBuf::from) {
        std::fs::create_dir_all(&out).unwrap();
        let fixture_req = req(&p, &j, Operation::MainConfirm, 0x55);
        d.report.request = fixture_req;
        let body = d.report.signing_bytes([0x66; 32]).unwrap();
        assert_eq!(body.len(), 423);
        let sig: Signature = device_key().sign(&body);
        std::fs::write(out.join("dev-confirm.body"), &body).unwrap();
        std::fs::write(out.join("dev-confirm.sig"), sig.to_bytes()).unwrap();
        if let Ok(c) = std::fs::read(out.join("c-dev-confirm.body")) {
            assert_eq!(c, body);
            let sig = std::fs::read(out.join("c-dev-confirm.sig")).unwrap();
            device_key()
                .verifying_key()
                .verify(&c, &Signature::from_slice(&sig).unwrap())
                .unwrap();
        }
    }
}

#[test]
fn completed_current_receipt_online_and_offline_mount_require_exact_protected_state() {
    use crab_update::{
        lease_guard::{Geometry, MainObservation, Owner, Target, HEADER_SECTOR},
        lease_receipt::{verify_completed_offline, verify_fresh, ProtectedCompletion},
    };
    let p = plan();
    let mut j = ready(&p);
    for e in [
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
            backup: backup(),
            boot_id: 43,
            running: Slot::A,
            selected: Slot::A,
            confirmed: true,
            sequence: p.sequence(),
            security_epoch: p.security_epoch(),
        },
        Evidence::RestoreOwnership,
    ] {
        j = j.next(&p, proof(&j, e)).unwrap();
    }
    let restoring = j.clone();
    j = j
        .next(&p, proof(&j, Evidence::RestoreReadback(backup())))
        .unwrap();
    assert_eq!(j.phase(), Phase::Complete);

    let r = req(&p, &j, Operation::Current, 51);
    let mut device = Device::new(&p, r);
    device.report.image = p.main_image();
    device.report.running = Slot::A;
    device.report.selected = Slot::A;
    let grant = authority(state(&p, j.clone()))
        .issue_lab(&p, r, &mut device)
        .unwrap();
    let key = authority_key();
    let k = key.verifying_key();
    let proof = verify_fresh(&grant, k, &p, &j, r.anchor, r.boot_id, r.nonce).unwrap();
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").unwrap(),
        exact_bootloader_verified: true,
        exact_partition_table_verified: true,
        flash_encryption_enabled: false,
        skip_validate_always: false,
        skip_validate_on_power_on: false,
        skip_validate_in_deep_sleep: false,
        exclusive_storage_lock: true,
        outputs_inhibited: true,
    };
    let obs = MainObservation {
        tx: j.tx(),
        revision: j.revision(),
        running: Slot::A,
        active_selected: Some(Slot::A),
        ota_state: OtaState::Valid,
        healthy: true,
        sha256: p.main_image().sha256,
        boot_id: r.boot_id,
        sequence: p.sequence(),
        security_epoch: p.security_epoch(),
        backup: None,
    };
    let header = [0xff; HEADER_SECTOR as usize];
    let mounted = proof
        .open_lease(r.anchor, &p, &j, target, obs, &header)
        .unwrap();
    assert_eq!(mounted.completion_digest(), Some(hash(&grant)));
    assert_eq!(mounted.into_lease().owner(), Owner::Storage);

    for offset in [0, 8, 9, 10, 16, 24, 28, 44, 76, 108, 140, 148, 180] {
        // Even a correctly signed but mismatched transcript is rejected.
        let mut bad = grant;
        bad[offset] ^= 0x80;
        let signature: Signature = key.sign(&bad[..PAYLOAD_BYTES]);
        bad[PAYLOAD_BYTES..].copy_from_slice(&signature.to_bytes());
        assert!(verify_fresh(&bad, k, &p, &j, r.anchor, r.boot_id, r.nonce).is_err());
    }
    let mut corrupt = grant;
    corrupt[251] ^= 1;
    assert!(verify_fresh(&corrupt, k, &p, &j, r.anchor, r.boot_id, r.nonce).is_err());
    assert!(verify_fresh(
        &grant,
        device_key().verifying_key(),
        &p,
        &j,
        r.anchor,
        r.boot_id,
        r.nonce
    )
    .is_err());
    assert!(verify_fresh(&grant, k, &p, &j, r.anchor, r.boot_id + 1, r.nonce).is_err());
    assert!(verify_fresh(&grant, k, &p, &j, r.anchor, r.boot_id, [0; 32]).is_err());
    assert!(verify_fresh(
        &grant,
        k,
        &p,
        &restoring,
        anchor(&restoring),
        r.boot_id,
        r.nonce
    )
    .is_err());

    let checkpoint = |floor: u64, digest: [u8; 32], a: Anchor| ProtectedCompletion {
        anchor: a,
        grant_digest: digest,
        boot_floor: floor,
    };
    let offline_boot = r.boot_id + 1;
    let offline = verify_completed_offline(
        &grant,
        k,
        &p,
        &j,
        checkpoint(offline_boot, hash(&grant), r.anchor),
        offline_boot,
    )
    .unwrap();
    let mut later = obs;
    later.boot_id = offline_boot;
    assert!(offline
        .open_lease(r.anchor, &p, &j, target, obs, &header)
        .is_err());
    assert!(offline
        .open_lease(
            r.anchor,
            &p,
            &j,
            target,
            later,
            &[0; HEADER_SECTOR as usize]
        )
        .is_err());
    let mut wrong_image = later;
    wrong_image.sha256[0] ^= 1;
    assert!(offline
        .open_lease(r.anchor, &p, &j, target, wrong_image, &header)
        .is_err());
    let mut unsafe_target = target;
    unsafe_target.exclusive_storage_lock = false;
    assert!(offline
        .open_lease(r.anchor, &p, &j, unsafe_target, later, &header)
        .is_err());
    let mounted = offline
        .open_lease(r.anchor, &p, &j, target, later, &header)
        .unwrap();
    assert_eq!(mounted.completion_digest(), None); // never reissue an offline credential
    assert_eq!(mounted.into_lease().owner(), Owner::Storage);

    assert!(verify_completed_offline(
        &grant,
        k,
        &p,
        &j,
        checkpoint(offline_boot, [0; 32], r.anchor),
        offline_boot
    )
    .is_err());
    assert!(verify_completed_offline(
        &grant,
        k,
        &p,
        &j,
        checkpoint(offline_boot, hash(&grant), anchor(&restoring)),
        offline_boot
    )
    .is_err());
    assert!(verify_completed_offline(
        &grant,
        k,
        &p,
        &j,
        checkpoint(offline_boot, hash(&grant), r.anchor),
        r.boot_id
    )
    .is_err());
    assert!(verify_completed_offline(
        &grant,
        k,
        &p,
        &j,
        checkpoint(r.boot_id - 1, hash(&grant), r.anchor),
        r.boot_id - 1
    )
    .is_err());
    assert!(verify_completed_offline(
        &grant,
        k,
        &p,
        &restoring,
        checkpoint(offline_boot, hash(&grant), r.anchor),
        offline_boot
    )
    .is_err());
}

#[path = "support/tls.rs"]
mod tls;

#[test]
fn encrypted_real_crbm_archive_is_bound_to_authority_and_exact_readback() {
    use crab_update::recovery::Image;
    use crab_update_host::{
        direct::Identity,
        transient_authority::{
            archive::{self, ArchiveStore, Direction},
            file::Durability,
        },
    };
    use std::{
        fs,
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        time::Duration,
    };

    const DATA: &[u8] = fixture!("archive.crbs");
    const TIMEOUT: Duration = Duration::from_secs(3);
    let p = plan();
    let certs = tls::Certs::new();
    let root = certs.0.join("archives");
    fs::create_dir(&root).unwrap();
    let durability = if cfg!(unix) {
        Durability::DirectorySync
    } else {
        Durability::LabProcessCrash
    };
    let archives = ArchiveStore::open(&root, durability).unwrap();
    assert!(ArchiveStore::open(&root, durability).is_err());
    let identity = Identity {
        certificate_sha256: hash(certs.cert("client").as_ref()),
        board_id: p.board_id().into(),
        maintenance: true,
        rights: rights(),
    };

    let make_journal = |data: &[u8], tx: u8| {
        Journal::begin(
            &p,
            Transaction {
                generation: 2,
                id: [tx; 16],
            },
            1,
            Backup {
                bytes: data.len() as u32,
                sha256: hash(data),
            },
        )
        .unwrap()
    };
    let j = make_journal(DATA, 81);
    let mut a = authority(state(&p, j.clone()));
    let device = |r: Request, j: &Journal| {
        let mut d = Device::new(&p, r);
        d.report.running = Slot::A;
        d.report.selected = Slot::A;
        d.report.image = if j.phase() == Phase::Prepared {
            Image {
                bytes: 4096,
                sha256: p.old_main_sha256(),
            }
        } else {
            p.main_image()
        };
        d
    };
    // True mutual TLS via loopback, with clean close_notify as the end of
    // input. Server authorizes fresh signed Current before reading bytes.
    #[allow(clippy::too_many_arguments)]
    let transfer = |a: &mut Authority<Store>,
                    j: &Journal,
                    r: Request,
                    id: &Identity,
                    wire: &[u8],
                    body: &[u8],
                    clean_close: bool,
                    expect_success: bool| {
        let server = certs.server();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::scope(|scope| {
            let handler = scope.spawn(|| {
                let (socket, _) = listener.accept().unwrap();
                a.serve_archive(
                    &p,
                    r,
                    &mut device(r, j),
                    &archives,
                    socket,
                    &server,
                    id,
                    TIMEOUT,
                )
            });
            let client = certs.client("client");
            let result = (|| -> io::Result<Vec<u8>> {
                let mut stream = client.connect(TcpStream::connect(addr)?, "localhost", TIMEOUT)?;
                stream.write_all(wire)?;
                stream.write_all(body)?;
                if clean_close {
                    stream.conn.send_close_notify();
                    stream.flush()?;
                } else {
                    return Ok(Vec::new());
                }
                let mut response = Vec::new();
                stream.read_to_end(&mut response)?;
                Ok(response)
            })();
            let server_result = handler.join().unwrap();
            assert_eq!(server_result.is_ok(), expect_success, "{server_result:?}");
            if expect_success {
                result.unwrap()
            } else {
                assert!(result.as_ref().map_or(true, Vec::is_empty));
                Vec::new()
            }
        })
    };
    let send = |a: &mut Authority<Store>, j: &Journal, nonce, body: &[u8], success| {
        let r = req(&p, j, Operation::Current, nonce);
        let wire = archive::header(Direction::Upload, r, j.backup()).unwrap();
        transfer(a, j, r, &identity, &wire, body, true, success)
    };

    // No disk evidence: even an otherwise valid prepared signature cannot
    // authorize production transition to BackupDurable.
    let r = req(&p, &j, Operation::BackupDurable, 99);
    let mut d = device(r, &j);
    d.report.prepared = Some(prepared(&p, &j, r, Evidence::BackupDurable(j.backup())));
    assert!(a.advance_protected(&p, r, &mut d, &archives).is_err());

    let r = req(&p, &j, Operation::Current, 1);
    let wire = archive::header(Direction::Upload, r, j.backup()).unwrap();
    let mut wrong = identity.clone();
    wrong.certificate_sha256 = [0; 32];
    transfer(&mut a, &j, r, &wrong, &wire, DATA, true, false);
    let r = req(&p, &j, Operation::Current, 2);
    let mut wire = archive::header(Direction::Upload, r, j.backup()).unwrap();
    wire[164] ^= 1; // signed Current context (boot/nonce/anchor)
    transfer(&mut a, &j, r, &identity, &wire, DATA, true, false);
    send(&mut a, &j, 3, &DATA[..DATA.len() - 1], false);
    let mut altered = DATA.to_vec();
    altered[300] ^= 1;
    send(&mut a, &j, 4, &altered, false);
    altered = DATA.to_vec();
    altered.push(0);
    send(&mut a, &j, 5, &altered, false);
    let r = req(&p, &j, Operation::Current, 6);
    let wire = archive::header(Direction::Upload, r, j.backup()).unwrap();
    transfer(&mut a, &j, r, &identity, &wire, DATA, false, false);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1); // only lock
    let response = send(&mut a, &j, 7, DATA, true);
    assert_eq!(response, archive::ack(j.backup()));
    send(&mut a, &j, 7, DATA, false); // nonce consumed
    assert_eq!(send(&mut a, &j, 8, DATA, true), response); // exact retry
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);

    // Advance on a real strict filesystem only; Windows lab explicitly
    // does not claim directory/power-loss durability.
    let mut d = device(r, &j);
    let r = req(&p, &j, Operation::BackupDurable, 100);
    d.report.request = r;
    d.report.prepared = Some(prepared(&p, &j, r, Evidence::BackupDurable(j.backup())));
    let strict = a.advance_protected(&p, r, &mut d, &archives);
    assert_eq!(strict.is_ok(), cfg!(unix));

    // Reconstruct legal restoring journal for same transaction and exact
    // immutable archive. Download must recheck the complete saved body.
    let mut restoring = j.clone();
    for e in [
        Evidence::BackupDurable(j.backup()),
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
            backup: j.backup(),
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
    let mut a = authority(state(&p, restoring.clone()));
    let r = req(&p, &restoring, Operation::Current, 9);
    let wire = archive::header(Direction::Restore, r, j.backup()).unwrap();
    assert_eq!(
        transfer(&mut a, &restoring, r, &identity, &wire, &[], true, true),
        DATA
    );
    let r = req(&p, &restoring, Operation::Current, 10);
    let wire = archive::header(Direction::Upload, r, j.backup()).unwrap();
    transfer(&mut a, &restoring, r, &identity, &wire, DATA, true, false);

    let file = fs::read_dir(&root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|f| f.extension().is_some_and(|s| s == "crbs"))
        .unwrap();
    assert_eq!(fs::read(&file).unwrap(), DATA);
    fs::write(&file, &altered).unwrap(); // synthetic local corruption
    let r = req(&p, &restoring, Operation::Current, 11);
    let wire = archive::header(Direction::Restore, r, j.backup()).unwrap();
    transfer(&mut a, &restoring, r, &identity, &wire, &[], true, false);
    let mut a = authority(state(&p, j.clone()));
    send(&mut a, &j, 12, DATA, false); // corrupted published file isn't replaced
    assert_eq!(fs::read(&file).unwrap(), altered);

    // Correct SHA of an invalid CRBS image is not enough. This checks
    // independent CRBM CRC and structural validation rather than SHA alone.
    let mut bad = DATA.to_vec();
    bad[300] ^= 1;
    let j = make_journal(&bad, 82);
    let mut a = authority(state(&p, j.clone()));
    send(&mut a, &j, 13, &bad, false);
}

#[test]
fn signed_prepared_current_opens_only_quiesced_readonly_snapshot() {
    use crab_update::{
        lease_guard::{Access, Geometry, MainObservation, Owner, Region, Target, HEADER_SECTOR},
        lease_receipt::verify_fresh,
        recovery::Image,
    };
    let p = plan();
    let j = Journal::begin(
        &p,
        Transaction {
            generation: 2,
            id: [7; 16],
        },
        1,
        backup(),
    )
    .unwrap();
    let r = req(&p, &j, Operation::Current, 77);
    let mut device = Device::new(&p, r);
    device.report.image = Image {
        bytes: 4096,
        sha256: p.old_main_sha256(),
    };
    device.report.running = Slot::A;
    device.report.selected = Slot::A;
    let grant = authority(state(&p, j.clone()))
        .issue_lab(&p, r, &mut device)
        .unwrap();
    let key = authority_key();
    let proof = verify_fresh(
        &grant,
        key.verifying_key(),
        &p,
        &j,
        r.anchor,
        r.boot_id,
        r.nonce,
    )
    .unwrap();
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").unwrap(),
        exact_bootloader_verified: true,
        exact_partition_table_verified: true,
        flash_encryption_enabled: false,
        skip_validate_always: false,
        skip_validate_on_power_on: false,
        skip_validate_in_deep_sleep: false,
        exclusive_storage_lock: true,
        outputs_inhibited: true,
    };
    let observation = MainObservation {
        tx: j.tx(),
        revision: j.revision(),
        running: Slot::A,
        active_selected: Some(Slot::A),
        ota_state: OtaState::Valid,
        healthy: true,
        sha256: p.old_main_sha256(),
        boot_id: r.boot_id,
        sequence: 1,
        security_epoch: 1,
        backup: None,
    };
    let header = vec![0xff; HEADER_SECTOR as usize];
    let opened = proof
        .open_lease(r.anchor, &p, &j, target, observation, &header)
        .unwrap();
    assert!(opened.completion_digest().is_none());
    let lease = opened.into_lease();
    assert_eq!(lease.owner(), Owner::Snapshot);
    for (region, offset) in [(Region::Permanent, 0), (Region::Leased, HEADER_SECTOR)] {
        assert!(lease
            .extent(&j, r.boot_id, region, offset, HEADER_SECTOR, Access::Read)
            .is_ok());
        for access in [Access::Write, Access::Erase, Access::MapXip] {
            assert!(lease
                .extent(&j, r.boot_id, region, offset, HEADER_SECTOR, access)
                .is_err());
        }
    }
    assert!(lease
        .extent(&j, r.boot_id, Region::Leased, 0, 1, Access::Read)
        .is_err());
    assert!(lease
        .extent(&j, r.boot_id + 1, Region::Permanent, 0, 1, Access::Read)
        .is_err());
    assert!(proof
        .open_lease(
            r.anchor,
            &p,
            &j,
            Target {
                outputs_inhibited: false,
                ..target
            },
            observation,
            &header
        )
        .is_err());
    assert!(proof
        .open_lease(
            r.anchor,
            &p,
            &j,
            target,
            MainObservation {
                sha256: p.main_image().sha256,
                ..observation
            },
            &header
        )
        .is_err());
    let mut header = header;
    header[0] = 0;
    assert!(proof
        .open_lease(r.anchor, &p, &j, target, observation, &header)
        .is_err());
}

/// Explicit physical LAN bench, not a production listener. Fresh disposable
/// PKI, synthetic CRBM only, test device signed reports generated on host.
#[test]
#[ignore = "explicitly provisioned C6 SDK TLS hardware bench only"]
fn physical_sdk_archive_lab() {
    use crab_update::recovery::Image;
    use crab_update_host::{
        direct::Identity,
        transient_authority::{archive::ArchiveStore, file::Durability},
    };
    use std::{
        fs,
        net::{SocketAddr, TcpListener},
        path::PathBuf,
        time::{Duration, Instant},
    };
    const DATA: &[u8] = fixture!("archive.crbs");
    let root = PathBuf::from(std::env::var_os("TR4_SDK_LAB_ROOT").expect("private lab root"));
    assert!(root.is_dir());
    let addr: SocketAddr = std::env::var("TR4_SDK_LAB_ADDR")
        .expect("explicit lab address")
        .parse()
        .unwrap();
    assert!(match addr.ip() {
        std::net::IpAddr::V4(ip) => ip.is_private(),
        _ => false,
    });
    let certs = tls::Certs::new_at(root.join("certs"));
    let archive_root = root.join("archives");
    fs::create_dir(&archive_root).unwrap();
    let archives = ArchiveStore::open(&archive_root, Durability::LabProcessCrash).unwrap();
    let p = plan();
    let identity = Identity {
        certificate_sha256: hash(certs.cert("client").as_ref()),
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
        fs::write(root.join(format!("req{i}.bin")), r.payload().unwrap()).unwrap();
    }
    // Prepare fresh disposable inputs without binding a new executable on
    // Windows LAN. The existing explicitly approved bench host can serve
    // the same synthetic transaction. All these keys are lab-only.
    if std::env::var_os("TR4_SDK_LAB_PREPARE_ONLY").is_some() {
        let dest = root.join("bench-certs");
        fs::create_dir(&dest).unwrap();
        for name in [
            "ca.der",
            "ca.pem",
            "server.der",
            "server.pk8",
            "client.der",
            "client.pem",
            "client.key",
        ] {
            fs::copy(certs.0.join(name), dest.join(name)).unwrap();
        }
        fs::write(root.join("prepared"), "synthetic inputs only").unwrap();
        return;
    }
    let listener = TcpListener::bind(addr).unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(root.join("ready"), "synthetic archive hardware bench").unwrap();
    let tls = certs.server();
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
}

#[test]
fn compact_autonomous_completion_needs_no_plan_after_boot() {
    use crab_update::{
        lease_guard::{Geometry, MainObservation, Owner, Target, HEADER_SECTOR},
        local_completion::{
            image_identity, verify_fresh_install, verify_local, LocalRecord, RECEIPT_BYTES,
        },
    };
    let p = plan();
    let mut j = ready(&p);
    for e in [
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
            backup: backup(),
            boot_id: 43,
            running: Slot::A,
            selected: Slot::A,
            confirmed: true,
            sequence: p.sequence(),
            security_epoch: p.security_epoch(),
        },
        Evidence::RestoreOwnership,
        Evidence::RestoreReadback(backup()),
    ] {
        j = j.next(&p, proof(&j, e)).unwrap();
    }
    let r = req(&p, &j, Operation::Current, 90);
    let mut d = Device::new(&p, r);
    d.report.image = p.main_image();
    d.report.running = Slot::A;
    d.report.selected = Slot::A;
    let mut a = authority(state(&p, j.clone()));
    let receipt = a.issue_local_completion(&p, r, &mut d).unwrap();
    assert_eq!(receipt.len(), RECEIPT_BYTES);
    assert!(a.issue_local_completion(&p, r, &mut d).is_err());
    let key = authority_key();
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").unwrap(),
        exact_bootloader_verified: true,
        exact_partition_table_verified: true,
        flash_encryption_enabled: false,
        skip_validate_always: false,
        skip_validate_on_power_on: false,
        skip_validate_in_deep_sleep: false,
        exclusive_storage_lock: true,
        outputs_inhibited: false,
    };
    let obs = MainObservation {
        tx: j.tx(),
        revision: j.revision(),
        running: Slot::A,
        active_selected: Some(Slot::A),
        ota_state: OtaState::Valid,
        healthy: true,
        sha256: p.main_image().sha256,
        boot_id: 43,
        sequence: p.sequence(),
        security_epoch: p.security_epoch(),
        backup: None,
    };
    let bytes = p.main_image().bytes;
    let header = vec![0xff; HEADER_SECTOR as usize];
    let (checkpoint, lease) = verify_fresh_install(
        &receipt,
        key.verifying_key(),
        &p,
        &j,
        r.anchor,
        r.nonce,
        target,
        obs,
        bytes,
        &header,
    )
    .unwrap();
    assert_eq!(lease.owner(), Owner::Storage);
    assert!(verify_fresh_install(
        &receipt,
        key.verifying_key(),
        &p,
        &j,
        r.anchor,
        [91; 32],
        target,
        obs,
        bytes,
        &header
    )
    .is_err());
    let local = LocalRecord {
        checkpoint,
        receipt,
    };
    assert_eq!(
        LocalRecord::decode(&local.encode().unwrap()).unwrap(),
        local
    );
    let next = local.next_boot().unwrap();
    let reboot = MainObservation { boot_id: 44, ..obs };
    assert_eq!(
        image_identity(&receipt, key.verifying_key()).unwrap(),
        (p.main_image(), p.sequence(), p.security_epoch())
    );
    let board = p.board_id().to_owned();
    drop(p); // offline boot has no manifest/base inventory
    assert_eq!(
        verify_local(
            &next.receipt,
            key.verifying_key(),
            &board,
            &j,
            next.checkpoint,
            target,
            reboot,
            bytes,
            &header
        )
        .unwrap()
        .owner(),
        Owner::Storage
    );
    assert!(verify_local(
        &next.receipt,
        key.verifying_key(),
        &board,
        &j,
        local.checkpoint,
        target,
        reboot,
        bytes,
        &header
    )
    .is_err());
    assert!(verify_local(
        &next.receipt,
        key.verifying_key(),
        "wrong board",
        &j,
        next.checkpoint,
        target,
        reboot,
        bytes,
        &header
    )
    .is_err());
    assert!(verify_local(
        &next.receipt,
        key.verifying_key(),
        &board,
        &j,
        next.checkpoint,
        target,
        reboot,
        bytes + 1,
        &header
    )
    .is_err());
    assert!(verify_local(
        &next.receipt,
        key.verifying_key(),
        &board,
        &j,
        next.checkpoint,
        target,
        MainObservation {
            sha256: [0; 32],
            ..reboot
        },
        bytes,
        &header
    )
    .is_err());
    let mut bad = next.encode().unwrap();
    bad[57] ^= 1;
    assert!(LocalRecord::decode(&bad).is_err());
    let mut bad_header = header.clone();
    bad_header[0] = 1;
    assert!(verify_local(
        &next.receipt,
        key.verifying_key(),
        &board,
        &j,
        next.checkpoint,
        target,
        reboot,
        bytes,
        &bad_header
    )
    .is_err());
    let mut bad_receipt = next.receipt;
    bad_receipt[44] ^= 1;
    assert!(verify_local(
        &bad_receipt,
        key.verifying_key(),
        &board,
        &j,
        next.checkpoint,
        target,
        reboot,
        bytes,
        &header
    )
    .is_err());
}

fn completed_fixture(p: &Plan) -> Journal {
    let mut j = ready(p);
    for e in [
        write_intent(p, 42),
        Evidence::MainReadback(p.main_image()),
        Evidence::MainTrialIntent,
        Evidence::MainBoot {
            image: p.main_image(),
            boot_id: 43,
            confirmed: true,
        },
        Evidence::HandoffDurable {
            main: p.main_image(),
            backup: backup(),
            boot_id: 43,
            running: Slot::A,
            selected: Slot::A,
            confirmed: true,
            sequence: p.sequence(),
            security_epoch: p.security_epoch(),
        },
        Evidence::RestoreOwnership,
        Evidence::RestoreReadback(backup()),
    ] {
        j = j.next(p, proof(&j, e)).unwrap();
    }
    j
}

fn next_plan(old: &Plan, board: &str) -> Plan {
    use crab_update::manifest::Manifest;
    let (old_bytes, _) = old.main_manifest();
    let mut m: Manifest = serde_json::from_slice(old_bytes).unwrap();
    let mut inv = inventory(board);
    let core = m.core.as_ref().unwrap();
    inv.core_version = core.version.clone();
    inv.core_build_id = core.build_id.clone();
    inv.core_sha256 = old.main_image().sha256;
    inv.core_abi = core.abi;
    inv.service_abi = core.service_abi;
    inv.sequence = old.sequence();
    inv.security_epoch = old.security_epoch();
    m.sequence += 1;
    m.security_epoch += 1;
    m.signing_key_id = "next-main".into();
    let c = m.core.as_mut().unwrap();
    c.version = "9.0.0".into();
    c.build_id = "next-main".into();
    c.sha256 = "31".repeat(32);
    c.size = 16384;
    let mut r = m.clone();
    r.signing_key_id = "next-recovery".into();
    let c = r.core.as_mut().unwrap();
    c.build_id = "next-recovery".into();
    c.sha256 = "32".repeat(32);
    c.size = 8192;
    let mb = serde_json::to_vec(&m).unwrap();
    let rb = serde_json::to_vec(&r).unwrap();
    let mk = SigningKey::from_bytes((&[21; 32]).into()).unwrap();
    let rk = SigningKey::from_bytes((&[22; 32]).into()).unwrap();
    let ms: Signature = mk.sign(&mb);
    let rs: Signature = rk.sign(&rb);
    Plan::authorize(
        &inv,
        rights(),
        layout(),
        SignedPackage {
            manifest: &mb,
            signature: &ms.to_bytes(),
            key_id: "next-main",
            key: mk.verifying_key(),
        },
        SignedPackage {
            manifest: &rb,
            signature: &rs.to_bytes(),
            key_id: "next-recovery",
            key: rk.verifying_key(),
        },
    )
    .unwrap()
}

#[test]
fn reinstall_same_signed_image_reuses_release_not_transaction() {
    use crab_update::{manifest::{Manifest, VerifiedManifest}, next_transaction::{CompactOffer, NextIntent, Offer}};
    let board = "c6-020000000001";
    let previous = authorize(board, MS, RS).unwrap();
    let current = next_plan(&previous, board);
    let mk = SigningKey::from_bytes((&[21; 32]).into()).unwrap();
    let rk = SigningKey::from_bytes((&[22; 32]).into()).unwrap();
    let (main, ms) = current.main_manifest();
    let (rec, rs) = current.recovery_manifest();
    let m: Manifest = serde_json::from_slice(main).unwrap();
    let c = m.core.as_ref().unwrap();
    let mut inv = inventory(board);
    inv.core_version = c.version.clone(); inv.core_build_id = c.build_id.clone();
    inv.core_abi = c.abi; inv.service_abi = c.service_abi;
    inv.core_sha256 = current.main_image().sha256;
    inv.sequence = current.sequence(); inv.security_epoch = current.security_epoch();
    let next_backup = Backup { bytes: 64, sha256: [5;32] };
    let j = completed_fixture(&current);
    let tx = Transaction { generation: j.tx().generation + 1, id: [91;16] };
    // Reuse the same vendor signatures and compact signed bytes; only the
    // fresh, authority-controlled transaction changes.
    let full = Offer { transaction: tx, inventory: serde_json::to_vec(&inv).unwrap(), main: main.to_vec(), main_signature: ms.try_into().unwrap(), recovery: rec.to_vec(), recovery_signature: rs.try_into().unwrap() };
    let repeat = full.authorize(mk.verifying_key(), "next-main", rk.verifying_key(), "next-recovery", rights()).unwrap();
    let compact = CompactOffer { transaction: tx, packages: current.sign_compact_pair(&mk, &rk).unwrap() };
    let device = compact.authorize(board, current.main_image(), inv.sequence, inv.security_epoch, mk.verifying_key(), rk.verifying_key(), rights()).unwrap();
    assert_eq!(repeat.binding(), device.binding());
    assert_eq!(repeat.main_image(), current.main_image());
    assert_eq!(repeat.sequence(), current.sequence());
    assert_eq!(repeat.security_epoch(), current.security_epoch());
    let (_, prepared) = NextIntent::prepare(&j, anchor(&j), board, current.main_image(), current.sequence(), current.security_epoch(), &repeat, tx, next_backup).unwrap();
    assert_eq!(prepared.tx(), tx);
    let j2 = completed_fixture(&repeat);
    let tx2 = Transaction { generation: j2.tx().generation + 1, id: [92;16] };
    // The following reinstall has identical plan binding, but a new tx id,
    // anchored generation, receipt, and nonce are still required.
    assert!(NextIntent::prepare(&j2, anchor(&j2), board, repeat.main_image(), repeat.sequence(), repeat.security_epoch(), &repeat, tx2, next_backup).is_ok());
    assert!(NextIntent::prepare(&j2, anchor(&j2), board, repeat.main_image(), repeat.sequence(), repeat.security_epoch(), &repeat, j2.tx(), next_backup).is_err());
    assert!(NextIntent::prepare(&j2, anchor(&j2), board, repeat.main_image(), repeat.sequence(), repeat.security_epoch(), &repeat, Transaction { id: j2.tx().id, ..tx2 }, next_backup).is_err());
    let changed = crab_update::recovery::Image { sha256: [99;32], ..current.main_image() };
    assert!(compact.authorize(board, changed, inv.sequence, inv.security_epoch, mk.verifying_key(), rk.verifying_key(), rights()).is_err());
    assert!(compact.authorize(board, current.main_image(), inv.sequence + 1, inv.security_epoch, mk.verifying_key(), rk.verifying_key(), rights()).is_err());
    assert!(compact.authorize(board, current.main_image(), inv.sequence, inv.security_epoch + 1, mk.verifying_key(), rk.verifying_key(), rights()).is_err());
    let normal = VerifiedManifest::verify(main, ms, "next-main", mk.verifying_key()).unwrap();
    assert!(crab_update::preflight::preflight(normal, &inv, rights()).is_err());
}

#[test]
fn compact_offer_matches_full_signed_plan_and_rejects_bad_evidence() {
    use crab_update::next_transaction::CompactOffer;
    use sha2::{Digest, Sha256};
    let board = "c6-020000000001";
    let old = authorize(board, MS, RS).unwrap();
    let next = next_plan(&old, board);
    let mk = SigningKey::from_bytes((&[21; 32]).into()).unwrap();
    let rk = SigningKey::from_bytes((&[22; 32]).into()).unwrap();
    let pair = next.sign_compact_pair(&mk, &rk).unwrap();
    let offer = CompactOffer {
        transaction: Transaction {
            generation: 3,
            id: [91; 16],
        },
        packages: pair,
    };
    let mut wire = Vec::new();
    offer.write_to(&mut wire).unwrap();
    assert_eq!(wire.len(), 416);
    let decoded = CompactOffer::read_from(&mut wire.as_slice()).unwrap();
    assert_eq!(decoded.transaction, offer.transaction);
    let auth = |o: &CompactOffer| {
        o.authorize(
            board,
            old.main_image(),
            old.sequence(),
            old.security_epoch(),
            mk.verifying_key(),
            rk.verifying_key(),
            rights(),
        )
    };
    let compact = auth(&decoded).unwrap();
    assert_eq!(compact.binding(), next.binding());
    assert_eq!(compact.main_image(), next.main_image());
    assert_eq!(compact.recovery_image(), next.recovery_image());
    assert_eq!(compact.manifest_hashes(), next.manifest_hashes());
    assert_eq!(compact.sequence(), next.sequence());
    assert_eq!(compact.security_epoch(), next.security_epoch());
    for (role, (json, signature)) in [next.main_manifest(), next.recovery_manifest()]
        .into_iter()
        .enumerate()
    {
        let digest: [u8; 32] = Sha256::digest(json).into();
        compact
            .verify_manifest_digest_signature(role, digest, signature)
            .unwrap();
        let mut bad = digest;
        bad[0] ^= 1;
        assert!(compact
            .verify_manifest_digest_signature(role, bad, signature)
            .is_err());
        let mut bad_sig = signature.to_vec();
        bad_sig[1] ^= 1;
        assert!(compact
            .verify_manifest_digest_signature(role, digest, &bad_sig)
            .is_err());
        assert!(compact
            .verify_manifest_digest_signature(1 - role, digest, signature)
            .is_err());
    }
    let mut bad = CompactOffer {
        transaction: offer.transaction,
        packages: pair,
    };
    bad.packages[0][70] ^= 1;
    assert!(auth(&bad).is_err());
    bad.packages = pair;
    bad.packages.swap(0, 1);
    assert!(auth(&bad).is_err());
    // Independently signed but noncanonical reserved bits are rejected too.
    bad.packages = pair;
    bad.packages[0][10] = 1;
    let sig: Signature = mk.sign(&bad.packages[0][..128]);
    bad.packages[0][128..].copy_from_slice(&sig.to_bytes());
    assert!(auth(&bad).is_err());
    assert!(CompactOffer::read_from(&mut &wire[..415]).is_err());
    assert!(decoded
        .authorize(
            board,
            old.main_image(),
            next.sequence(),
            old.security_epoch(),
            mk.verifying_key(),
            rk.verifying_key(),
            rights()
        )
        .is_err());
    assert!(decoded
        .authorize(
            board,
            old.main_image(),
            old.sequence(),
            next.security_epoch() + 1,
            mk.verifying_key(),
            rk.verifying_key(),
            rights()
        )
        .is_err());
    assert!(decoded
        .authorize(
            board,
            old.main_image(),
            old.sequence(),
            old.security_epoch(),
            rk.verifying_key(),
            mk.verifying_key(),
            rights()
        )
        .is_err());
    assert!(decoded
        .authorize(
            "wrong-board",
            old.main_image(),
            old.sequence(),
            old.security_epoch(),
            mk.verifying_key(),
            rk.verifying_key(),
            rights()
        )
        .is_err());
    let other = decoded
        .authorize(
            "c6-10bda392c44d",
            old.main_image(),
            old.sequence(),
            old.security_epoch(),
            mk.verifying_key(),
            rk.verifying_key(),
            rights(),
        )
        .unwrap();
    assert_ne!(other.binding(), next.binding());
}

#[test]
fn live_admission_requires_fresh_signed_current_and_exact_next_offer() {
    use crab_update::{
        lease_guard::{Geometry, MainObservation, Target, HEADER_SECTOR},
        live_admission::{CurrentContext, OfferTrust, VerifiedLiveOffer},
        local_completion::{LocalCheckpoint, LocalRecord},
        next_transaction::CompactOffer,
    };
    let board = "c6-020000000001";
    let p = authorize(board, MS, RS).unwrap();
    let j = completed_fixture(&p);
    let n = next_plan(&p, board);
    let authority_key = authority_key();
    let device_key = device_key();
    let mk = SigningKey::from_bytes((&[21; 32]).into()).unwrap();
    let rk = SigningKey::from_bytes((&[22; 32]).into()).unwrap();
    let offer = CompactOffer {
        transaction: Transaction {
            generation: j.tx().generation + 1,
            id: [78; 16],
        },
        packages: n.sign_compact_pair(&mk, &rk).unwrap(),
    };
    let mut a = authority(state(&p, j.clone()));
    let mut request = req(&p, &j, Operation::Current, 55);
    request.boot_id = 100;
    let mut d = Device::new(&p, request);
    d.report.running = Slot::A;
    d.report.selected = Slot::A;
    d.report.image = p.main_image();
    let prior = a.issue_local_completion(&p, request, &mut d).unwrap();
    let local = LocalRecord {
        checkpoint: LocalCheckpoint {
            anchor: request.anchor,
            receipt_sha256: hash(&prior),
            boot_floor: 100,
        },
        receipt: prior,
    };
    request.nonce = [56; 32];
    let mut d = Device::new(&p, request);
    d.report.running = Slot::A;
    d.report.selected = Slot::A;
    d.report.image = p.main_image();
    d.report.maintenance = false;
    assert!(a.issue_local_completion(&p, request, &mut d).is_err());
    assert!(a.issue_lab(&p, request, &mut d).is_err());
    let current = a.issue_live_completion(&p, request, &mut d).unwrap();
    assert!(a.issue_live_completion(&p, request, &mut d).is_err());
    let target = Target {
        geometry: Geometry::for_chip("esp32c6").unwrap(),
        exact_bootloader_verified: true,
        exact_partition_table_verified: true,
        flash_encryption_enabled: false,
        skip_validate_always: false,
        skip_validate_on_power_on: false,
        skip_validate_in_deep_sleep: false,
        exclusive_storage_lock: true,
        outputs_inhibited: false,
    };
    let obs = MainObservation {
        tx: j.tx(),
        revision: j.revision(),
        running: Slot::A,
        active_selected: Some(Slot::A),
        ota_state: OtaState::Valid,
        healthy: true,
        sha256: p.main_image().sha256,
        boot_id: 100,
        sequence: p.sequence(),
        security_epoch: p.security_epoch(),
        backup: None,
    };
    let header = [0xff; HEADER_SECTOR as usize];
    let context = || CurrentContext {
        board,
        journal: &j,
        local: &local,
        target,
        observation: obs,
        actual_image_bytes: p.main_image().bytes,
        recovery_header: &header,
    };
    let trust = || OfferTrust {
        authority: authority_key.verifying_key(),
        device: device_key.verifying_key(),
        release: mk.verifying_key(),
        recovery: rk.verifying_key(),
        rights: rights(),
    };
    let permit =
        VerifiedLiveOffer::authorize(context(), trust(), request, &current, &offer).unwrap();
    assert_eq!(permit.binding(), n.binding());
    assert_eq!(
        permit.consume(request.anchor, 100).unwrap().1,
        offer.transaction
    );
    assert!(VerifiedLiveOffer::authorize(context(), trust(), request, &prior, &offer).is_err());
    let mut wrong = request;
    wrong.nonce = [57; 32];
    assert!(VerifiedLiveOffer::authorize(context(), trust(), wrong, &current, &offer).is_err());
    let mut wrong = request;
    wrong.boot_id = 101;
    assert!(VerifiedLiveOffer::authorize(context(), trust(), wrong, &current, &offer).is_err());
    let mut bad = CompactOffer {
        transaction: offer.transaction,
        packages: offer.packages,
    };
    bad.packages[0][70] ^= 1;
    assert!(VerifiedLiveOffer::authorize(context(), trust(), request, &current, &bad).is_err());
    assert!(
        VerifiedLiveOffer::authorize(context(), trust(), request, &current, &offer)
            .unwrap()
            .consume(request.anchor, 101)
            .is_err()
    );
    let mut dirty = header;
    dirty[0] = 0;
    assert!(VerifiedLiveOffer::authorize(
        CurrentContext {
            recovery_header: &dirty,
            ..context()
        },
        trust(),
        request,
        &current,
        &offer
    )
    .is_err());
    // Exercise the new portable device-side exchange over real pinned mTLS.
    // Host first signs read-only Current from a running controller, then
    // sends the exact offer and does not commit until the separate proposal.
    use crab_update::{
        archive_wire::ArchiveStream, control::Purpose, live_control::negotiate,
        next_transaction::NextIntent,
    };
    use crab_update_host::{direct::Identity, transient_authority::control::Session};
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        time::Duration,
    };
    struct Client(rustls::StreamOwned<rustls::ClientConnection, TcpStream>);
    impl Read for Client {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.0.read(b)
        }
    }
    impl Write for Client {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }
    impl ArchiveStream for Client {
        fn finish_write(&mut self) -> io::Result<()> {
            self.0.conn.send_close_notify();
            self.0.flush()
        }
    }
    let (intent, desired) = NextIntent::prepare(
        &j,
        request.anchor,
        board,
        p.main_image(),
        p.sequence(),
        p.security_epoch(),
        &n,
        offer.transaction,
        Backup {
            bytes: 64,
            sha256: [5; 32],
        },
    )
    .unwrap();
    let certs = tls::Certs::new();
    let server = certs.server();
    let id = Identity {
        certificate_sha256: hash(certs.cert("client").as_ref()),
        board_id: board.into(),
        maintenance: true,
        rights: rights(),
    };
    for retry in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut a = authority(state(&p, j.clone()));
        let mut next_req = request;
        next_req.nonce = [59; 32];
        std::thread::scope(|scope| {
            let server_thread = scope.spawn(|| -> io::Result<()> {
                let (sock, _) = listener.accept()?;
                let mut session =
                    Session::accept_routed(sock, &server, &id, &p, Duration::from_secs(5))?;
                assert_eq!(session.purpose(), Some(Purpose::Completion));
                assert_eq!(session.request(), request);
                let receipt = a.issue_live_completion(&p, request, &mut session)?;
                session.finish(&receipt)?;
                let (sock, _) = listener.accept()?;
                let mut session =
                    Session::accept_routed(sock, &server, &id, &p, Duration::from_secs(5))?;
                assert_eq!(session.purpose(), Some(Purpose::Next));
                assert_eq!(session.request(), next_req);
                session.send_compact_offer(&offer)?;
                let proposed = session.read_next_proposal(offer.transaction)?;
                assert_eq!(proposed, intent);
                let ack = a.begin_next_signed(&p, &n, next_req, proposed, &mut session)?;
                session.finish(&ack)
            });
            let connect = || {
                certs
                    .client("client")
                    .connect(
                        TcpStream::connect(addr)?,
                        "localhost",
                        Duration::from_secs(5),
                    )
                    .map(Client)
            };
            if retry {
                use crab_update::control::{self, wire, AuthenticatedDevice};
                // Old Complete after a reset: authenticate fresh Current, then
                // receive the same persisted offer and commit its exact intent.
                let mut stream = connect().unwrap();
                wire::send_route(&mut stream, Purpose::Completion, request).unwrap();
                let (challenge, wants_next) = wire::read_challenge(&mut stream).unwrap();
                assert!(!wants_next);
                let mut report = AuthenticatedDevice {
                    request,
                    device_key_hash: [0; 32],
                    signature: [0; 64],
                    image: p.main_image(),
                    running: Slot::A,
                    selected: Slot::A,
                    confirmed: true,
                    maintenance: true,
                    rights: rights(),
                    prepared: None,
                };
                control::sign_report(&mut report, challenge, &device_key).unwrap();
                wire::send_report(&mut stream, &report, challenge, None).unwrap();
                stream.finish_write().unwrap();
                let fresh =
                    wire::read_result(&mut stream, crab_update::local_completion::RECEIPT_BYTES)
                        .unwrap();
                let mut prefix = request.payload().unwrap();
                prefix[..8].copy_from_slice(b"TR4CMP1\0");
                assert_eq!(&fresh[..prefix.len()], &prefix);
                drop(stream);
                let mut stream = connect().unwrap();
                wire::send_route(&mut stream, Purpose::Next, next_req).unwrap();
                let remote =
                    crab_update::next_transaction::CompactOffer::read_from(&mut stream).unwrap();
                assert_eq!(remote.transaction, offer.transaction);
                assert_eq!(remote.packages, offer.packages);
                crab_update::live_control::commit_exact_retry(
                    stream,
                    next_req,
                    remote,
                    intent,
                    p.main_image(),
                    trust().authority,
                    &device_key,
                    rights(),
                )
                .unwrap();
            } else {
                let pending = negotiate(
                    context(),
                    trust(),
                    &device_key,
                    request.nonce,
                    next_req.nonce,
                    connect,
                )
                .unwrap();
                assert_eq!(pending.session.request(), next_req);
                assert_eq!(pending.session.offer().transaction, offer.transaction);
                let (bound, tx) = pending.permit.consume(request.anchor, 100).unwrap();
                assert_eq!(bound.binding(), n.binding());
                assert_eq!(tx, offer.transaction);
                // Synthetic stand-in for actual quiescence/readback; the board gate is separate.
                pending
                    .session
                    .commit_prepared(intent, &device_key)
                    .unwrap();
            }
            server_thread.join().unwrap().unwrap();
        });
        assert_eq!(a.into_inner().load().unwrap().journal(), &desired);
    }
    // A duplicate nonce must refuse before opening a single connection.
    assert!(negotiate::<Client>(
        context(),
        trust(),
        &device_key,
        request.nonce,
        request.nonce,
        || panic!("invalid nonce must not connect")
    )
    .is_err());
}

struct NextDevice {
    device: Device,
    corrupt: u8,
    prior: Option<[u8; 64]>,
}
impl AuthenticatedNextTransport for NextDevice {
    fn authenticate_next(
        &mut self,
        r: &Request,
        intent: &crab_update::next_transaction::NextIntent,
        challenge: [u8; 32],
    ) -> io::Result<AuthenticatedNext> {
        let current = self.device.authenticate(r, challenge)?;
        let mut i = *intent;
        if self.corrupt == 1 {
            i.backup.sha256[0] ^= 1;
        }
        let challenge_for_next = if self.corrupt == 2 {
            [0; 32]
        } else {
            challenge
        };
        let msg = i
            .signing_bytes(&current.signing_bytes(challenge_for_next)?)
            .map_err(io::Error::other)?;
        let sig: Signature = self.device.signer.sign(&msg);
        let mut signature = self.prior.unwrap_or(sig.to_bytes().into());
        if self.corrupt == 3 {
            signature[0] ^= 1;
        }
        self.prior = Some(signature);
        Ok(AuthenticatedNext {
            current,
            intent: i,
            signature,
        })
    }
}
fn next_device(p: &Plan, r: Request) -> NextDevice {
    let mut device = Device::new(p, r);
    device.report.image = p.main_image();
    device.report.running = Slot::A;
    device.report.selected = Slot::A;
    NextDevice {
        device,
        corrupt: 0,
        prior: None,
    }
}

#[test]
fn repeated_update_exact_prepared_successor_and_cas_cuts() {
    use crab_update::next_transaction::NextIntent;
    let p = plan();
    let j = completed_fixture(&p);
    let n = next_plan(&p, p.board_id());
    let tx = Transaction {
        generation: j.tx().generation + 1,
        id: [49; 16],
    };
    let data = fixture!("archive.crbs");
    let backup = Backup {
        bytes: data.len() as u32,
        sha256: hash(data),
    };
    let start = |candidate: &Plan, transaction| {
        NextIntent::prepare(
            &j,
            anchor(&j),
            p.board_id(),
            p.main_image(),
            p.sequence(),
            p.security_epoch(),
            candidate,
            transaction,
            backup,
        )
    };
    let (intent, expected) = start(&n, tx).unwrap();
    let encoded = intent.proposal_bytes().unwrap();
    assert_eq!(
        crab_update::next_transaction::NextIntent::from_proposal(encoded).unwrap(),
        intent
    );
    let mut bad_frame = encoded;
    bad_frame[101] = 1;
    assert!(crab_update::next_transaction::NextIntent::from_proposal(bad_frame).is_err());
    assert!(
        crab_update::next_transaction::NextIntent::read_proposal(&mut &encoded[..139]).is_err()
    );
    let mut bad_frame = encoded;
    bad_frame[64..68].copy_from_slice(&0u32.to_le_bytes());
    assert!(crab_update::next_transaction::NextIntent::from_proposal(bad_frame).is_err());
    assert!(start(
        &n,
        Transaction {
            generation: tx.generation - 1,
            ..tx
        }
    )
    .is_err());
    assert!(start(
        &n,
        Transaction {
            id: j.tx().id,
            ..tx
        }
    )
    .is_err());
    assert!(start(&next_plan(&p, "wrong-board"), tx).is_err());
    assert!(start(&p, tx).is_err());
    let old = state(&p, j.clone());
    let mut current = req(&p, &j, Operation::Current, 101);
    current.boot_id = 105;
    for corrupt in 1..=3 {
        let mut a = authority(old.clone());
        let mut d = next_device(&p, current);
        d.corrupt = corrupt;
        assert!(a.begin_next(&p, &n, current, intent, &mut d).is_err());
        assert_eq!(a.into_inner().load().unwrap(), old);
    }
    let mut bad = intent;
    bad.prepared_anchor = anchor(&j);
    assert!(authority(old.clone())
        .begin_next(&p, &n, current, bad, &mut next_device(&p, current))
        .is_err());

    // A lost response after CAS must not grant an old generation.
    for cut in [Cut::Before, Cut::Conflict, Cut::After] {
        let mut s = Store::new(old.clone());
        s.cut = cut;
        let mut a = Authority::new(s, authority_key(), *device_key().verifying_key());
        let mut d = next_device(&p, current);
        assert!(a.begin_next(&p, &n, current, intent, &mut d).is_err());
        let mut s = a.into_inner();
        s.cut = Cut::None;
        let loaded = s.load().unwrap();
        assert_eq!(
            loaded.journal(),
            if cut == Cut::After { &expected } else { &j }
        );
        let mut a = Authority::new(s, authority_key(), *device_key().verifying_key());
        // A replayed signature from an earlier challenge is not fresh.
        assert!(a.begin_next(&p, &n, current, intent, &mut d).is_err());
        if cut != Cut::After {
            assert_eq!(
                a.begin_next(&p, &n, current, intent, &mut next_device(&p, current))
                    .unwrap(),
                expected
            );
        }
        let mut a = Authority::new(
            a.into_inner(),
            authority_key(),
            *device_key().verifying_key(),
        );
        assert!(a
            .begin_next(&p, &n, current, intent, &mut next_device(&p, current))
            .is_err());
        let mut q = req(&n, &expected, Operation::Current, 102);
        q.anchor = intent.prepared_anchor;
        q.boot_id = 106;
        let mut d = Device::new(&n, q);
        d.report.running = Slot::A;
        d.report.selected = Slot::A;
        d.report.image = p.main_image();
        let grant = a.issue_lab(&n, q, &mut d).unwrap();
        // Device local mirror remained on prior Complete. Only the exact
        // physically present next Prepared and actual fresh authority
        // Current may reconcile it after the lost next-CAS response.
        use crab_update::recovery_journal::{encode_anchored_record, DeviceStorage};
        struct Mirror {
            old: Anchor,
            slots: [Vec<u8>; 2],
        }
        impl DeviceStorage for Mirror {
            type Error = ();
            fn read(&mut self, slot: RecordSlot, offset: usize, out: &mut [u8]) -> Result<(), ()> {
                let i = if slot == RecordSlot::A { 0 } else { 1 };
                out.copy_from_slice(self.slots[i].get(offset..offset + out.len()).ok_or(())?);
                Ok(())
            }
            fn erase(&mut self, _: RecordSlot) -> Result<(), ()> {
                Err(())
            }
            fn program(&mut self, _: RecordSlot, _: usize, _: &[u8]) -> Result<(), ()> {
                Err(())
            }
            fn anchor(&mut self) -> Result<Anchor, ()> {
                Ok(self.old)
            }
            fn compare_anchor(&mut self, old: Anchor, next: Anchor) -> Result<bool, ()> {
                if self.old != old {
                    return Ok(false);
                }
                self.old = next;
                Ok(true)
            }
        }
        let old_anchor = anchor(&j);
        let mut slots = [vec![0xff; 4096], vec![0xff; 4096]];
        for (an, rec) in [(old_anchor, &j), (intent.prepared_anchor, &expected)] {
            let Anchor::Committed { slot, .. } = an else {
                panic!("fixture anchor")
            };
            slots[if slot == RecordSlot::A { 0 } else { 1 }] =
                encode_anchored_record(rec, an).unwrap();
        }
        // Cut 1: the offer/handoff may be durable, but no inactive journal
        // exists yet. The old Complete remains authoritative. A new Prepared
        // record must be rebuilt from the same measured snapshot, never
        // inferred from the offer alone.
        let Anchor::Committed { slot: old_slot, .. } = old_anchor else {
            panic!("fixture anchor")
        };
        let mut cut1_slots = slots.clone();
        cut1_slots[if old_slot == RecordSlot::A { 1 } else { 0 }].fill(0xff);
        let mut cut1 = crab_update::recovery_journal::Store::new(Mirror {
            old: old_anchor,
            slots: cut1_slots,
        });
        assert_eq!(cut1.load().unwrap(), Some(j.clone()));
        assert_eq!(cut1.reconciliation_candidate(&n).unwrap(), None);
        assert!(cut1
            .reconcile_successor(
                &n,
                old_anchor,
                intent.prepared_anchor,
                authority_key().verifying_key(),
                q.boot_id,
                q.nonce,
                &grant,
            )
            .is_err());
        assert_eq!(cut1.load().unwrap(), Some(j.clone()));

        // Cut 3: the signed Prepared mirror is already authoritative.
        // Restart must load it directly and must not interpret the old
        // Complete slot as a rollback or as a successor.
        let mut cut3 = crab_update::recovery_journal::Store::new(Mirror {
            old: intent.prepared_anchor,
            slots: slots.clone(),
        });
        assert_eq!(cut3.load().unwrap(), Some(expected.clone()));
        assert_eq!(cut3.reconciliation_candidate(&n).unwrap(), None);
        assert!(cut3
            .reconcile_successor(
                &n,
                old_anchor,
                intent.prepared_anchor,
                authority_key().verifying_key(),
                q.boot_id,
                q.nonce,
                &grant,
            )
            .is_err());
        assert_eq!(cut3.load().unwrap(), Some(expected.clone()));

        let mut mirror = crab_update::recovery_journal::Store::new(Mirror {
            old: old_anchor,
            slots,
        });
        assert_eq!(
            mirror.reconciliation_candidate(&n).unwrap(),
            Some((intent.prepared_anchor, expected.clone()))
        );
        assert!(mirror
            .reconcile_successor(
                &n,
                old_anchor,
                intent.prepared_anchor,
                authority_key().verifying_key(),
                q.boot_id,
                [99; 32],
                &grant
            )
            .is_err());
        assert_eq!(mirror.load().unwrap(), Some(j.clone()));
        assert_eq!(
            mirror
                .reconcile_successor(
                    &n,
                    old_anchor,
                    intent.prepared_anchor,
                    authority_key().verifying_key(),
                    q.boot_id,
                    q.nonce,
                    &grant
                )
                .unwrap(),
            expected
        );
    }
}

#[test]
fn repeated_generation_survives_actual_file_store_reopen() {
    use crab_update::next_transaction::NextIntent;
    use crab_update_host::transient_authority::file::{Durability, FileStore};
    let p = plan();
    let j = completed_fixture(&p);
    let n = next_plan(&p, p.board_id());
    let data = fixture!("archive.crbs");
    let (intent, expected) = NextIntent::prepare(
        &j,
        anchor(&j),
        p.board_id(),
        p.main_image(),
        p.sequence(),
        p.security_epoch(),
        &n,
        Transaction {
            generation: j.tx().generation + 1,
            id: [52; 16],
        },
        Backup {
            bytes: data.len() as u32,
            sha256: hash(data),
        },
    )
    .unwrap();
    let mut random = [0; 16];
    getrandom::getrandom(&mut random).unwrap();
    let root = std::env::temp_dir().join(format!("crab-next-{:x}", u128::from_le_bytes(random)));
    let old = state(&p, j.clone());
    let store = FileStore::provision(&root, &old, Durability::LabProcessCrash).unwrap();
    let mut a = Authority::new(store, authority_key(), *device_key().verifying_key());
    let mut current = req(&p, &j, Operation::Current, 105);
    current.boot_id = 112;
    assert_eq!(
        a.begin_next(&p, &n, current, intent, &mut next_device(&p, current))
            .unwrap(),
        expected
    );
    drop(a);
    let mut store = FileStore::open(&root, Durability::LabProcessCrash).unwrap();
    let current = store.load().unwrap();
    assert_eq!(current.journal(), &expected);
    assert_eq!(current.anchor(), intent.prepared_anchor);
    assert!(store.compare_exchange(&current, &old).is_err());
    drop(store);
    for f in ["state.bin", "state.lock", "state.next"] {
        let _ = std::fs::remove_file(root.join(f));
    }
    let _ = std::fs::remove_dir(root);
}

#[cfg(windows)]
#[test]
fn windows_transactional_archive_and_authority_real_tls() {
    use crab_update::recovery::Image;
    use crab_update_host::{
        direct::Identity,
        transient_authority::{
            archive::{self, ArchiveStore, Direction},
            windows_sqlite::WindowsStore,
        },
    };
    use std::{
        fs,
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        time::Duration,
    };
    const DATA: &[u8] = fixture!("archive.crbs");
    let p = plan();
    let j = Journal::begin(
        &p,
        Transaction {
            generation: 2,
            id: [71; 16],
        },
        1,
        Backup {
            bytes: DATA.len() as u32,
            sha256: hash(DATA),
        },
    )
    .unwrap();
    let certs = tls::Certs::new();
    let root = certs.0.join("windows-authority");
    assert!(WindowsStore::open(&root).is_err());
    let store = WindowsStore::provision(&root, &state(&p, j.clone())).unwrap();
    let archives = ArchiveStore::open_windows(&root).unwrap();
    let mut a = Authority::new(store, authority_key(), *device_key().verifying_key());
    let identity = Identity {
        certificate_sha256: hash(certs.cert("client").as_ref()),
        board_id: p.board_id().into(),
        maintenance: true,
        rights: rights(),
    };
    let make_device = |r| {
        let mut d = Device::new(&p, r);
        d.report.running = Slot::A;
        d.report.selected = Slot::A;
        d.report.image = Image {
            bytes: 4096,
            sha256: p.old_main_sha256(),
        };
        d
    };
    let r = req(&p, &j, Operation::BackupDurable, 1);
    let mut d = make_device(r);
    d.report.prepared = Some(prepared(&p, &j, r, Evidence::BackupDurable(j.backup())));
    assert!(a.advance_protected(&p, r, &mut d, &archives).is_err());
    let server = certs.server();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let current = req(&p, &j, Operation::Current, 2);
    std::thread::scope(|scope| {
        let handler = scope.spawn(|| {
            let (socket, _) = listener.accept().unwrap();
            a.serve_archive(
                &p,
                current,
                &mut make_device(current),
                &archives,
                socket,
                &server,
                &identity,
                Duration::from_secs(3),
            )
        });
        let mut stream = certs
            .client("client")
            .connect(
                TcpStream::connect(addr).unwrap(),
                "localhost",
                Duration::from_secs(3),
            )
            .unwrap();
        stream
            .write_all(&archive::header(Direction::Upload, current, j.backup()).unwrap())
            .unwrap();
        stream.write_all(DATA).unwrap();
        stream.conn.send_close_notify();
        stream.flush().unwrap();
        let mut reply = Vec::new();
        stream.read_to_end(&mut reply).unwrap();
        assert_eq!(reply, archive::ack(j.backup()));
        handler.join().unwrap().unwrap();
    });
    let accepted = a.advance_protected(&p, r, &mut d, &archives).unwrap();
    assert_eq!(accepted.phase(), Phase::BackupDurable);
    drop(a);
    drop(archives);
    let mut store = WindowsStore::open(&root).unwrap();
    assert_eq!(store.load().unwrap().journal(), &accepted);
    let archives = ArchiveStore::open_windows(&root).unwrap();
    let mut a = Authority::new(store, authority_key(), *device_key().verifying_key());
    let grant = req(&p, &accepted, Operation::RecoveryOwn, 3);
    assert!(a
        .issue_protected(&p, grant, &mut make_device(grant), &archives)
        .is_ok());
    // Existing published bytes are immutable and persist across reopening.
    drop(a);
    drop(archives);
    assert!(WindowsStore::provision(&root, &state(&p, j)).is_err());
    assert!(fs::metadata(root.join("authority.sqlite3")).unwrap().len() > DATA.len() as u64);
}

#[test]
fn real_tls_control_next_commit_and_replay() {
    use crab_update::{
        control::{self, wire},
        next_transaction::NextIntent,
    };
    use crab_update_host::{direct::Identity, transient_authority::control::Session};
    use std::{
        io::Write,
        net::{TcpListener, TcpStream},
        time::Duration,
    };
    let p = plan();
    let j = completed_fixture(&p);
    let next = next_plan(&p, p.board_id());
    let tx = Transaction {
        generation: j.tx().generation + 1,
        id: [91; 16],
    };
    let (intent, expected) = NextIntent::prepare(
        &j,
        anchor(&j),
        p.board_id(),
        p.main_image(),
        p.sequence(),
        p.security_epoch(),
        &next,
        tx,
        Backup {
            bytes: 64,
            sha256: [5; 32],
        },
    )
    .unwrap();
    let r = req(&p, &j, Operation::Current, 44);
    let certs = tls::Certs::new();
    let server = certs.server();
    let identity = Identity {
        certificate_sha256: hash(certs.cert("client").as_ref()),
        board_id: p.board_id().into(),
        maintenance: true,
        rights: rights(),
    };
    let mut a = authority(state(&p, j.clone()));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::scope(|scope| {
        let server_thread = scope.spawn(|| {
            let (socket, _) = listener.accept().unwrap();
            let mut sess = Session::accept(socket, &server, &identity, &p, Duration::from_secs(5))?;
            assert_eq!(sess.request(), r);
            let result = a.begin_next_signed(&p, &next, r, intent, &mut sess)?;
            sess.finish(&result)
        });
        let mut stream = certs
            .client("client")
            .connect(
                TcpStream::connect(addr).unwrap(),
                "localhost",
                Duration::from_secs(5),
            )
            .unwrap();
        wire::send_request(&mut stream, r).unwrap();
        let (challenge, is_next) = wire::read_challenge(&mut stream).unwrap();
        assert!(is_next);
        let mut d = Device::new(&p, r);
        d.report.running = Slot::A;
        d.report.selected = Slot::A;
        d.report.image = p.main_image();
        let report = d.authenticate(&r, challenge).unwrap();
        let second: Signature = device_key().sign(
            &intent
                .signing_bytes(&report.signing_bytes(challenge).unwrap())
                .unwrap(),
        );
        wire::send_report(
            &mut stream,
            &report,
            challenge,
            Some(second.to_bytes().into()),
        )
        .unwrap();
        stream.conn.send_close_notify();
        stream.flush().unwrap();
        let ack = wire::read_result(&mut stream, control::COMMIT_BYTES).unwrap();
        control::verify_commit(
            &ack,
            authority_key().verifying_key(),
            r,
            intent.prepared_anchor,
        )
        .unwrap();
        assert!(control::verify_commit(
            &ack,
            device_key().verifying_key(),
            r,
            intent.prepared_anchor
        )
        .is_err());
        let mut stale = r;
        stale.nonce[0] ^= 1;
        assert!(control::verify_commit(
            &ack,
            authority_key().verifying_key(),
            stale,
            intent.prepared_anchor
        )
        .is_err());
        server_thread.join().unwrap().unwrap();
    });
    let mut store = a.into_inner();
    assert_eq!(store.load().unwrap().journal(), &expected);
}

#[test]
fn report_wire_exact_roundtrip_all_prepared_evidence() {
    let p = plan();
    let j = ready(&p);
    let r = req(&p, &j, Operation::Current, 45);
    let c = [8; 32];
    let cases = [
        Evidence::MainWriteIntent {
            image: p.recovery_image(),
            boot_id: 42,
            running: Slot::B,
            selected: Slot::B,
            confirmed: true,
        },
        Evidence::MainReadback(p.main_image()),
        Evidence::MainTrialIntent,
        Evidence::MainBoot {
            image: p.main_image(),
            boot_id: 43,
            confirmed: true,
        },
        Evidence::BackupDurable(j.backup()),
        Evidence::RecoveryOwned,
        Evidence::RecoveryReadback(p.recovery_image()),
        Evidence::RecoveryBoot {
            image: p.recovery_image(),
            boot_id: 42,
            confirmed: true,
        },
        Evidence::HandoffDurable {
            main: p.main_image(),
            backup: j.backup(),
            boot_id: 43,
            running: Slot::A,
            selected: Slot::A,
            confirmed: true,
            sequence: p.sequence(),
            security_epoch: p.security_epoch(),
        },
        Evidence::RestoreOwnership,
        Evidence::RestoreReadback(j.backup()),
    ];
    for value in cases {
        let mut d = Device::new(&p, r);
        d.report.prepared = Some(Prepared {
            anchor: anchor(&j),
            proof: proof(&j, value),
        });
        let report = d.authenticate(&r, c).unwrap();
        let b = report.signing_bytes(c).unwrap();
        let decoded = AuthenticatedDevice::decode_report(&b, report.signature, c).unwrap();
        assert_eq!(decoded.prepared, report.prepared);
        assert_eq!(decoded.signing_bytes(c).unwrap(), b);
        for n in 0..b.len() {
            assert!(AuthenticatedDevice::decode_report(&b[..n], report.signature, c).is_err());
        }
        let mut trailing = b.clone();
        trailing.push(0);
        assert!(AuthenticatedDevice::decode_report(&trailing, report.signature, c).is_err());
    }
}

#[cfg(windows)]
#[test]
fn pinned_control_and_exact_archive_same_tls_session() {
    use crab_update::{control::wire, recovery::Image};
    use crab_update_host::{
        direct::Identity,
        transient_authority::{
            archive::{self, ArchiveStore, Direction},
            control::Session,
            windows_sqlite::WindowsStore,
        },
    };
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        time::Duration,
    };
    const DATA: &[u8] = fixture!("archive.crbs");
    let p = plan();
    let j = Journal::begin(
        &p,
        Transaction {
            generation: 2,
            id: [84; 16],
        },
        1,
        Backup {
            bytes: DATA.len() as u32,
            sha256: hash(DATA),
        },
    )
    .unwrap();
    let certs = tls::Certs::new();
    let root = certs.0.join("combined-authority");
    let store = WindowsStore::provision(&root, &state(&p, j.clone())).unwrap();
    let archives = ArchiveStore::open_windows(&root).unwrap();
    let mut a = Authority::new(store, authority_key(), *device_key().verifying_key());
    let id = Identity {
        certificate_sha256: hash(certs.cert("client").as_ref()),
        board_id: p.board_id().into(),
        maintenance: true,
        rights: rights(),
    };
    let server = certs.server();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let device = |r| {
        let mut d = Device::new(&p, r);
        d.report.running = Slot::A;
        d.report.selected = Slot::A;
        d.report.image = Image {
            bytes: 4096,
            sha256: p.old_main_sha256(),
        };
        d
    };
    for (nonce, trailing) in [(31, true), (32, false)] {
        let current = req(&p, &j, Operation::Current, nonce);
        std::thread::scope(|scope| {
            let handler = scope.spawn(|| {
                let (socket, _) = listener.accept().unwrap();
                let sess = Session::accept(socket, &server, &id, &p, Duration::from_secs(5))?;
                a.serve_archive_session(&p, sess, &archives)
            });
            let mut stream = certs
                .client("client")
                .connect(
                    TcpStream::connect(addr).unwrap(),
                    "localhost",
                    Duration::from_secs(5),
                )
                .unwrap();
            wire::send_request(&mut stream, current).unwrap();
            let (challenge, next) = wire::read_challenge(&mut stream).unwrap();
            assert!(!next);
            let report = device(current).authenticate(&current, challenge).unwrap();
            wire::send_report(&mut stream, &report, challenge, None).unwrap();
            stream
                .write_all(&archive::header(Direction::Upload, current, j.backup()).unwrap())
                .unwrap();
            stream.write_all(DATA).unwrap();
            if trailing {
                stream.write_all(&[0x5a]).unwrap();
            }
            stream.conn.send_close_notify();
            stream.flush().unwrap();
            let mut reply = Vec::new();
            let result = stream.read_to_end(&mut reply);
            let h = handler.join().unwrap();
            if trailing {
                assert!(h.is_err());
                assert!(reply.is_empty());
            } else {
                result.unwrap();
                h.unwrap();
                assert_eq!(reply, archive::ack(j.backup()));
            }
        });
    }
    let advance = req(&p, &j, Operation::BackupDurable, 33);
    let mut d = device(advance);
    d.report.prepared = Some(prepared(
        &p,
        &j,
        advance,
        Evidence::BackupDurable(j.backup()),
    ));
    let committed = a
        .advance_protected_signed(&p, advance, &mut d, &archives)
        .unwrap();
    let mut reopen = a.into_inner();
    let cur = reopen.load().unwrap();
    assert_eq!(cur.journal().phase(), Phase::BackupDurable);
    crab_update::control::verify_commit(
        &committed,
        authority_key().verifying_key(),
        advance,
        cur.anchor(),
    )
    .unwrap();
}

#[test]
fn bounded_signed_offer_roundtrip_and_reject_bad_inputs() {
    use crab_update::next_transaction::Offer;
    use std::io::Cursor;
    let p = plan();
    let mk = VerifyingKey::from_sec1_bytes(fixture!("main.pub")).unwrap();
    let rk = VerifyingKey::from_sec1_bytes(fixture!("recovery.pub")).unwrap();
    let offer = Offer {
        transaction: Transaction {
            generation: 3,
            id: [55; 16],
        },
        inventory: serde_json::to_vec(&inventory("test-board")).unwrap(),
        main: MAIN_MANIFEST.to_vec(),
        main_signature: MS.try_into().unwrap(),
        recovery: REC_MANIFEST.to_vec(),
        recovery_signature: RS.try_into().unwrap(),
    };
    let mut b = Vec::new();
    offer.write_to(&mut b).unwrap();
    for n in 0..b.len() {
        assert!(Offer::read_from(&mut Cursor::new(&b[..n])).is_err());
    }
    let mut parsed = Offer::read_from(&mut Cursor::new(&b)).unwrap();
    let signed = parsed
        .authorize(&mk, "release", &rk, "recovery", rights())
        .unwrap();
    assert_eq!(signed.binding(), p.binding());
    assert!(parsed
        .authorize(&rk, "release", &mk, "recovery", rights())
        .is_err());
    parsed.main[0] ^= 1;
    assert!(parsed
        .authorize(&mk, "release", &rk, "recovery", rights())
        .is_err());
    b[32..34].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(Offer::read_from(&mut Cursor::new(&b)).is_err());
}

#[test]
fn c_commit_wire_golden_vector() {
    use crab_update::control::{self, Request};
    let mut r = [0u8; 188];
    r[..8].copy_from_slice(b"TR4GRT1\0");
    r[8] = 1;
    r[9] = 1;
    r[16] = 3;
    r[24] = 2;
    r[28] = 7;
    r[140] = 9;
    r[148] = 11;
    let req = Request::from_payload(&r).unwrap();
    let a = Anchor::Committed {
        slot: RecordSlot::B,
        generation: 3,
        revision: 3,
        sha256: [0x71; 32],
    };
    let b = control::commit_payload(req, a).unwrap();
    let key = authority_key();
    let sig: Signature = key.sign(&b);
    let golden = include_bytes!(
        "../../../specs/modular-master-ota/transient4-handshake/control_wire_golden.bin"
    );
    assert_eq!(
        &golden[..65],
        key.verifying_key().to_encoded_point(false).as_bytes()
    );
    assert_eq!(&golden[65..161], &b);
    assert_eq!(&golden[161..], sig.to_bytes().as_slice());
}
