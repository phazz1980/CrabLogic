use crab_update::{
    preflight::{Inventory, OtaState, Rights, Slot},
    recovery::{
        Backup, Evidence, Journal, Layout, Phase, Plan, Proof, SignedPackage, Transaction, LAYOUT,
        RECOVERY_BYTES,
    },
};
use crab_update_host::{
    recovery::Sources,
    transient_frame::{
        self, AuthenticatedRecovery, AuthorizedStream, LiveRecovery, CHUNK_BYTES, HEADER_BYTES,
    },
};
use p256::ecdsa::VerifyingKey;
use sha2::{Digest, Sha256};
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../specs/modular-master-ota/transient4-receiver/fixtures-large/",
            $name
        ))
    };
}
const MAIN: &[u8] = fixture!("main.payload");
const REC: &[u8] = fixture!("recovery.payload");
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
            boot_id: 10,
            confirmed: true,
        },
    ] {
        j = j.next(p, proof(&j, e)).unwrap();
    }
    assert_eq!(j.phase(), Phase::RecoveryReady);
    assert_eq!(j.revision(), 4);
    let json = serde_json::to_value(&j).unwrap();
    let binding: Vec<u8> = serde_json::from_value(json["binding"].clone()).unwrap();
    // Different board intentionally used in negative tests.
    if p.board_id() == "test-board" {
        assert_eq!(binding, fixture!("binding.fixture"));
    }
    j
}
fn writing(p: &Plan, j: &Journal) -> Journal {
    j.next(
        p,
        proof(
            j,
            Evidence::MainWriteIntent {
                image: p.recovery_image(),
                boot_id: 11,
                running: Slot::B,
                selected: Slot::B,
                confirmed: true,
            },
        ),
    )
    .unwrap()
}
fn grant(p: &Plan, j: &Journal) -> AuthenticatedRecovery {
    AuthenticatedRecovery {
        board_id: p.board_id().into(),
        current_journal: j.clone(),
        generation_floor: j.tx().generation,
        proof: Proof {
            tx: j.tx(),
            revision: j.revision(),
            value: LiveRecovery {
                image: p.recovery_image(),
                boot_id: j.boot_id(),
                running: Slot::B,
                selected: Slot::B,
                confirmed: true,
                maintenance: true,
                rights: rights(),
                verified_backup: j.backup(),
            },
        },
    }
}
struct Peer {
    grant: Option<AuthenticatedRecovery>,
    bytes: Vec<u8>,
    limit: usize,
    fail_after: Option<usize>,
    write_zero: bool,
    interrupted_once: bool,
    flush_error: bool,
    finish_error: bool,
    auth_calls: usize,
    flush_calls: usize,
    finish_calls: usize,
    maximum_request: usize,
}
impl Peer {
    fn new(g: AuthenticatedRecovery) -> Self {
        Self {
            grant: Some(g),
            bytes: Vec::new(),
            limit: 7,
            fail_after: None,
            write_zero: false,
            interrupted_once: false,
            flush_error: false,
            finish_error: false,
            auth_calls: 0,
            flush_calls: 0,
            finish_calls: 0,
            maximum_request: 0,
        }
    }
}
impl Write for Peer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        assert_eq!(self.auth_calls, 1);
        self.maximum_request = self.maximum_request.max(buf.len());
        if std::mem::take(&mut self.interrupted_once) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if self.write_zero {
            return Ok(0);
        }
        let mut n = buf.len().min(self.limit);
        if let Some(after) = self.fail_after {
            if self.bytes.len() >= after {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            n = n.min(after - self.bytes.len());
        }
        self.bytes.extend_from_slice(&buf[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.flush_calls += 1;
        if self.flush_error {
            Err(io::ErrorKind::BrokenPipe.into())
        } else {
            Ok(())
        }
    }
}
impl AuthorizedStream for Peer {
    fn authenticate_recovery(
        &mut self,
        _: &Plan,
        _: &Journal,
    ) -> io::Result<AuthenticatedRecovery> {
        self.auth_calls += 1;
        assert!(self.bytes.is_empty());
        self.grant
            .take()
            .ok_or_else(|| io::ErrorKind::PermissionDenied.into())
    }
    fn finish_write(&mut self) -> io::Result<()> {
        self.finish_calls += 1;
        if self.finish_error {
            Err(io::ErrorKind::BrokenPipe.into())
        } else {
            Ok(())
        }
    }
}
fn with_sources<T>(f: impl FnOnce(&mut Sources<'_>) -> T) -> T {
    f(&mut Sources {
        main: &mut Cursor::new(MAIN),
        recovery: &mut Cursor::new(REC),
        backup: &mut Cursor::new(BACKUP),
    })
}
fn send(peer: &mut Peer, p: &Plan, j: &Journal) -> io::Result<transient_frame::FrameSent> {
    with_sources(|s| transient_frame::send(peer, p, j, s))
}
fn c_frame(j: &Journal) -> Vec<u8> {
    // Independent manual encoding mirrors C test.c frame() offsets.
    let mut header = [0; 48];
    header[..8].copy_from_slice(b"TR4RX1\0\0");
    header[8..12].copy_from_slice(&(MAIN_MANIFEST.len() as u32).to_le_bytes());
    header[12..16].copy_from_slice(&(REC_MANIFEST.len() as u32).to_le_bytes());
    header[16..20].copy_from_slice(&(MAIN.len() as u32).to_le_bytes());
    header[20..28].copy_from_slice(&j.tx().generation.to_le_bytes());
    header[28..44].copy_from_slice(&j.tx().id);
    header[44..48].copy_from_slice(&j.revision().to_le_bytes());
    [&header[..], MAIN_MANIFEST, MS, REC_MANIFEST, RS, MAIN].concat()
}
#[test]
fn golden_frame_matches_c_exactly_and_short_writes_complete() {
    let p = plan();
    let j = ready(&p);
    let mut peer = Peer::new(grant(&p, &j));
    peer.interrupted_once = true;
    let sent = send(&mut peer, &p, &j).unwrap();
    assert_eq!(sent.tx, j.tx());
    assert_eq!(sent.input_revision, 4);
    assert_eq!(sent.expected_trial_revision, 7);
    assert_eq!(peer.bytes, c_frame(&j));
    assert_eq!(
        peer.bytes.len(),
        HEADER_BYTES + MAIN_MANIFEST.len() + 64 + REC_MANIFEST.len() + 64 + 6144
    );
    assert_eq!(peer.maximum_request, CHUNK_BYTES);
    assert_eq!(
        (peer.auth_calls, peer.flush_calls, peer.finish_calls),
        (1, 1, 1)
    );
    // Optional real C receiver integration test input. The output path is
    // explicitly provided by developer test environment, never default.
    if let Some(path) = std::env::var_os("CRAB_TR4_FRAME_FIXTURE_OUT") {
        std::fs::write(path, &peer.bytes).unwrap();
    }
}
#[test]
fn retry_main_writing_uses_exact_fresh_revision_and_no_extra_transition() {
    let p = plan();
    let j = writing(&p, &ready(&p));
    assert_eq!(j.revision(), 5);
    let mut peer = Peer::new(grant(&p, &j));
    assert_eq!(send(&mut peer, &p, &j).unwrap().expected_trial_revision, 7);
    assert_eq!(peer.bytes, c_frame(&j));
}
#[test]
fn malformed_sources_and_wrong_plan_write_nothing() {
    let p = plan();
    let j = ready(&p);
    for mode in 0..6 {
        let mut m = MAIN.to_vec();
        let mut r = REC.to_vec();
        let mut b = BACKUP.to_vec();
        match mode {
            0 => {
                m[0] ^= 1;
            }
            1 => {
                m.pop();
            }
            2 => m.push(0),
            3 => {
                r[0] ^= 1;
            }
            4 => {
                r.push(0);
            }
            _ => {
                b[0] ^= 1;
            }
        }
        let mut m = Cursor::new(m);
        let mut r = Cursor::new(r);
        let mut b = Cursor::new(b);
        let mut peer = Peer::new(grant(&p, &j));
        assert!(transient_frame::send(
            &mut peer,
            &p,
            &j,
            &mut Sources {
                main: &mut m,
                recovery: &mut r,
                backup: &mut b
            }
        )
        .is_err());
        assert_eq!((m.position(), r.position(), b.position()), (0, 0, 0));
        assert!(peer.bytes.is_empty());
        assert_eq!(peer.auth_calls, 0);
    }
    let different = authorize("different-board", MS, RS).unwrap();
    let mut peer = Peer::new(grant(&p, &j));
    assert!(send(&mut peer, &different, &j).is_err());
    assert!(peer.bytes.is_empty());
    assert_eq!(peer.auth_calls, 0);
    let mut bad = MS.to_vec();
    bad[0] ^= 1;
    assert!(authorize("test-board", &bad, RS).is_err());
    let mut bad = RS.to_vec();
    bad[0] ^= 1;
    assert!(authorize("test-board", MS, &bad).is_err());
}
#[test]
fn reject_stale_or_unconfirmed_recovery_evidence_before_first_write() {
    let p = plan();
    let j = ready(&p);
    for mode in 0..17 {
        let mut g = grant(&p, &j);
        match mode {
            0 => g.board_id = "other".into(),
            1 => g.generation_floor += 1,
            2 => g.proof.tx.generation += 1,
            3 => g.proof.tx.id[0] ^= 1,
            4 => g.proof.revision += 1,
            5 => g.current_journal = writing(&p, &j),
            6 => g.proof.value.image = p.main_image(),
            7 => g.proof.value.boot_id -= 1,
            8 => g.proof.value.running = Slot::A,
            9 => g.proof.value.selected = Slot::A,
            10 => g.proof.value.confirmed = false,
            11 => g.proof.value.maintenance = false,
            12 => g.proof.value.rights.authenticated = false,
            13 => g.proof.value.rights.components = false,
            14 => g.proof.value.rights.core = false,
            15 => g.proof.value.boot_id = 0,
            _ => g.proof.value.verified_backup.sha256[0] ^= 1,
        }
        let mut peer = Peer::new(g);
        assert!(send(&mut peer, &p, &j).is_err());
        assert!(peer.bytes.is_empty());
        assert_eq!(
            (peer.auth_calls, peer.flush_calls, peer.finish_calls),
            (1, 0, 0)
        );
    }
    let mut peer = Peer::new(grant(&p, &j));
    peer.grant = None;
    assert!(send(&mut peer, &p, &j).is_err());
    assert!(peer.bytes.is_empty());
    let mut altered = serde_json::to_value(&j).unwrap();
    altered["revision"] = serde_json::json!(u32::MAX);
    let overflow = Journal::decode(&serde_json::to_vec(&altered).unwrap()).unwrap();
    let mut peer = Peer::new(grant(&p, &overflow));
    assert!(send(&mut peer, &p, &overflow).is_err());
    assert!(peer.bytes.is_empty());
    assert_eq!(peer.auth_calls, 0);
    let early = Journal::begin(&p, j.tx(), 1, backup()).unwrap();
    let mut peer = Peer::new(grant(&p, &early));
    assert!(send(&mut peer, &p, &early).is_err());
    assert!(peer.bytes.is_empty());
    assert_eq!(peer.auth_calls, 0);
}
#[test]
fn failed_write_flush_or_half_close_does_not_report_success() {
    let p = plan();
    let j = ready(&p);
    let exact = c_frame(&j);
    for after in [0, 20, 48, 100, exact.len() - 1] {
        let mut peer = Peer::new(grant(&p, &j));
        peer.fail_after = Some(after);
        assert!(send(&mut peer, &p, &j).is_err());
        assert_eq!(peer.bytes, &exact[..after]);
        assert_eq!((peer.flush_calls, peer.finish_calls), (0, 0));
    }
    let mut peer = Peer::new(grant(&p, &j));
    peer.write_zero = true;
    assert_eq!(
        send(&mut peer, &p, &j).unwrap_err().kind(),
        io::ErrorKind::WriteZero
    );
    assert_eq!((peer.flush_calls, peer.finish_calls), (0, 0));
    let mut peer = Peer::new(grant(&p, &j));
    peer.flush_error = true;
    assert!(send(&mut peer, &p, &j).is_err());
    assert_eq!(peer.bytes, exact);
    assert_eq!(peer.finish_calls, 0);
    let mut peer = Peer::new(grant(&p, &j));
    peer.finish_error = true;
    assert!(send(&mut peer, &p, &j).is_err());
    assert_eq!(peer.bytes, exact);
    assert_eq!(peer.finish_calls, 1);
}
/// File changed between initial validation and seek-reset (simulates another
/// writer changing same file). Sender must transmit its verified snapshot.
struct ChangeOnRewind {
    inner: Cursor<Vec<u8>>,
    did_read: bool,
    changed: bool,
}
impl Read for ChangeOnRewind {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.did_read = true;
        self.inner.read(out)
    }
}
impl Seek for ChangeOnRewind {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        if to == SeekFrom::Start(0) && self.did_read && !self.changed {
            self.inner.get_mut()[0] ^= 1;
            self.changed = true;
        }
        self.inner.seek(to)
    }
}
#[test]
fn main_payload_is_snapshot_not_reopened_mutable_reader() {
    let p = plan();
    let j = ready(&p);
    let mut peer = Peer::new(grant(&p, &j));
    let mut m = ChangeOnRewind {
        inner: Cursor::new(MAIN.to_vec()),
        did_read: false,
        changed: false,
    };
    transient_frame::send(
        &mut peer,
        &p,
        &j,
        &mut Sources {
            main: &mut m,
            recovery: &mut Cursor::new(REC),
            backup: &mut Cursor::new(BACKUP),
        },
    )
    .unwrap();
    assert!(m.changed);
    assert_ne!(m.inner.get_ref(), MAIN);
    assert_eq!(peer.bytes, c_frame(&j));
}

#[test]
fn progress_counts_only_main_payload_and_never_claims_flash_confirmation() {
    let p = plan();
    let j = ready(&p);
    let mut peer = Peer::new(grant(&p, &j));
    let mut progress = Vec::new();
    transient_frame::send_with_progress(
        &mut peer,
        &p,
        &j,
        &mut Sources {
            main: &mut Cursor::new(MAIN),
            recovery: &mut Cursor::new(REC),
            backup: &mut Cursor::new(BACKUP),
        },
        &mut |sent| progress.push(sent),
    )
    .unwrap();
    assert_eq!(progress.first(), Some(&0));
    assert_eq!(progress.last(), Some(&MAIN.len()));
    assert!(progress
        .windows(2)
        .all(|w| w[0] < w[1] && w[1] - w[0] <= CHUNK_BYTES));
    assert_eq!(peer.bytes, c_frame(&j));
}
