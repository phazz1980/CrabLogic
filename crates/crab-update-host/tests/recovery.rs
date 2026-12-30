use crab_update::{
    preflight::{Inventory, OtaState, Rights, Slot},
    recovery::{
        Backup, Evidence, Image, Journal, Layout, Phase, Plan, Proof, Transaction, LAYOUT,
        RECOVERY_BYTES,
    },
};
use crab_update_host::recovery::{self, Backend, Operation, Sources};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use sha2::{Digest, Sha256};
use std::io::{self, Cursor};

const MAIN: &[u8] = b"new signed master";
const REC: &[u8] = b"temporary recovery";
const OLD: &[u8] = b"original master";
const BACKUP: &[u8] = b"exact frozen module snapshot";
fn hash(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}
fn image(data: &[u8]) -> Image {
    Image {
        bytes: data.len() as u32,
        sha256: hash(data),
    }
}
fn backup() -> Backup {
    Backup {
        bytes: BACKUP.len() as u32,
        sha256: hash(BACKUP),
    }
}
fn layout() -> Layout {
    Layout {
        main_offset: 0x10000,
        recovery_offset: 0x270000,
        main_bytes: 0x260000,
        recovery_bytes: RECOVERY_BYTES,
    }
}
fn inventory() -> Inventory {
    Inventory {
        board_id: "c6-test".into(),
        update_v1: true,
        chip: "esp32c6".into(),
        cpu: "rv32imc".into(),
        layout: LAYOUT.into(),
        profile_id: "full".into(),
        runtime: "idf53".into(),
        flash_bytes: 4 << 20,
        core_version: "1.0.0".into(),
        core_build_id: "old".into(),
        core_sha256: hash(OLD),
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
        metadata_free_bytes: 4096,
        metadata_required_bytes: 256,
        components: vec![],
        previous_core: None,
        previous_components: vec![],
        running_slot: Slot::A,
        ota_state: OtaState::Valid,
        transaction: None,
        transaction_active: false,
    }
}
fn rights() -> Rights {
    Rights {
        authenticated: true,
        core: true,
        components: true,
    }
}
fn package(data: &[u8], key_id: &str, key: &SigningKey, seq: u64) -> (Vec<u8>, Vec<u8>) {
    let digest: String = hash(data).iter().map(|b| format!("{b:02x}")).collect();
    let raw = serde_json::to_vec(&serde_json::json!({
        "schema":1,"release":"test","sequence":seq,"security_epoch":2,"chip":"esp32c6",
        "cpu":"rv32imc","layout":LAYOUT,"flash_min_bytes":4194304,"profile_id":"full",
        "runtime":"idf53","signing_key_id":key_id,
        "core":{"version":"2.0.0","build_id":key_id,"abi":1,"service_abi":1,
            "size":data.len(),"sha256":digest,"file":"image.bin"},"components":[]
    }))
    .unwrap();
    let sig: Signature = key.sign(&raw);
    (raw, sig.to_bytes().to_vec())
}
fn make_plan(inv: &Inventory, layout: Layout, seq: u64, same_key: bool) -> io::Result<Plan> {
    let main_key = SigningKey::from_bytes((&[7u8; 32]).into()).unwrap();
    let recovery_key =
        SigningKey::from_bytes((&[if same_key { 7u8 } else { 8u8 }; 32]).into()).unwrap();
    let (main, sig) = package(MAIN, "release", &main_key, seq);
    let (rec, rec_sig) = package(REC, "recovery", &recovery_key, seq);
    recovery::authorize(
        inv,
        rights(),
        layout,
        (&main, &sig, "release", main_key.verifying_key()),
        (&rec, &rec_sig, "recovery", recovery_key.verifying_key()),
    )
}
fn plan() -> Plan {
    make_plan(&inventory(), layout(), 2, false).unwrap()
}
fn tx(generation: u64) -> Transaction {
    Transaction {
        generation,
        id: [4; 16],
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Owner {
    Data,
    Recovery,
    Restore,
}
struct Fake {
    journal: Option<Journal>,
    floor: u64,
    main: Vec<u8>,
    slot: Vec<u8>,
    owner: Owner,
    backup: Option<Vec<u8>>,
    boot: Slot,
    selected: Slot,
    boot_id: u64,
    recovery_confirmed: bool,
    main_confirmed: bool,
    recovery_boot_allowed: bool,
    cut_before: bool,
    cut_after: bool,
    cut_cas: bool,
    cut_cas_after: bool,
    failed_trial: bool,
    edits: usize,
}
impl Default for Fake {
    fn default() -> Self {
        Self {
            journal: None,
            floor: 0,
            main: OLD.to_vec(),
            slot: BACKUP.to_vec(),
            owner: Owner::Data,
            backup: None,
            boot: Slot::A,
            selected: Slot::A,
            boot_id: 1,
            recovery_confirmed: false,
            main_confirmed: false,
            recovery_boot_allowed: false,
            cut_before: false,
            cut_after: false,
            cut_cas: false,
            cut_cas_after: false,
            failed_trial: false,
            edits: 0,
        }
    }
}
fn interrupted() -> io::Error {
    io::Error::other("simulated power cut")
}
fn require(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other("backend refuses unsafe effect"))
    }
}
fn bytes(source: &mut dyn recovery::ReadSeek) -> io::Result<Vec<u8>> {
    let mut result = Vec::new();
    source.read_to_end(&mut result)?;
    Ok(result)
}
impl Backend for Fake {
    fn journal(&mut self) -> io::Result<Option<Journal>> {
        self.journal
            .as_ref()
            .map(|j| {
                let bytes = serde_json::to_vec(j).unwrap();
                Journal::decode(&bytes).map_err(io::Error::other)
            })
            .transpose()
    }
    fn generation_floor(&mut self) -> io::Result<u64> {
        Ok(self.floor)
    }
    fn begin(&mut self, next: &Journal) -> io::Result<()> {
        require(next.tx().generation > self.floor)?;
        self.floor = next.tx().generation;
        self.journal = Some(next.clone());
        Ok(())
    }
    fn compare_and_swap(&mut self, expected: &Journal, next: &Journal) -> io::Result<()> {
        require(self.journal.as_ref() == Some(expected))?;
        if std::mem::take(&mut self.cut_cas) {
            return Err(interrupted());
        }
        self.journal = Some(next.clone());
        if matches!(next.phase(), Phase::Complete | Phase::Aborted) {
            self.owner = Owner::Data;
        }
        if std::mem::take(&mut self.cut_cas_after) {
            return Err(interrupted());
        }
        Ok(())
    }
    fn execute(
        &mut self,
        j: &Journal,
        plan: &Plan,
        op: Operation,
        sources: &mut Sources<'_>,
    ) -> io::Result<Proof<Evidence>> {
        require(self.journal.as_ref() == Some(j))?;
        if std::mem::take(&mut self.cut_before) {
            return Err(interrupted());
        }
        self.edits += 1;
        use Operation as O;
        let evidence = match op {
            O::VerifyBackupDurable => {
                let b = bytes(sources.backup)?;
                require(self.slot == b && backup().sha256 == hash(&b))?;
                self.backup = Some(b);
                Evidence::BackupDurable(backup())
            }
            O::ReserveRecoveryExclusive => {
                require(self.backup.as_deref() == Some(BACKUP))?;
                self.owner = Owner::Recovery;
                Evidence::RecoveryOwned
            }
            O::WriteAndVerifyRecovery => {
                require(
                    self.owner == Owner::Recovery
                        && self.main == OLD
                        && self.backup.as_deref() == Some(BACKUP),
                )?;
                self.slot = bytes(sources.recovery)?;
                Evidence::RecoveryReadback(image(&self.slot))
            }
            O::BootAndConfirmRecovery => {
                require(image(&self.slot) == plan.recovery_image() && self.main == OLD)?;
                if self.boot != Slot::B {
                    self.boot_id += 1;
                }
                self.boot = Slot::B;
                self.selected = Slot::B;
                self.recovery_boot_allowed = true;
                self.recovery_confirmed = true;
                Evidence::RecoveryBoot {
                    image: image(&self.slot),
                    boot_id: self.boot_id,
                    confirmed: true,
                }
            }
            O::VerifyLiveRecovery => {
                require(
                    self.boot == Slot::B && self.recovery_confirmed && self.recovery_boot_allowed,
                )?;
                Evidence::MainWriteIntent {
                    image: image(&self.slot),
                    boot_id: self.boot_id,
                    running: self.boot,
                    selected: self.selected,
                    confirmed: self.recovery_confirmed,
                }
            }
            O::WriteAndVerifyMain => {
                require(
                    j.phase() == Phase::MainWriting
                        && self.boot == Slot::B
                        && self.selected == Slot::B
                        && self.recovery_confirmed
                        && self.recovery_boot_allowed
                        && image(&self.slot) == plan.recovery_image(),
                )?;
                self.main = bytes(sources.main)?;
                Evidence::MainReadback(image(&self.main))
            }
            O::PrepareMainTrial => {
                require(image(&self.main) == plan.main_image() && self.recovery_boot_allowed)?;
                Evidence::MainTrialIntent
            }
            O::BootAndConfirmMainOrRecovery => {
                require(image(&self.main) == plan.main_image() && self.recovery_boot_allowed)?;
                if std::mem::take(&mut self.failed_trial) {
                    self.boot_id += 2;
                    self.selected = Slot::B;
                    self.boot = Slot::B;
                    Evidence::RecoveryRetry {
                        image: image(&self.slot),
                        boot_id: self.boot_id,
                        confirmed: true,
                    }
                } else {
                    if self.boot != Slot::A {
                        self.boot_id += 1;
                    }
                    self.boot = Slot::A;
                    self.selected = Slot::A;
                    self.main_confirmed = true;
                    Evidence::MainBoot {
                        image: image(&self.main),
                        boot_id: self.boot_id,
                        confirmed: true,
                    }
                }
            }
            O::CommitBootHandoff => {
                require(
                    self.boot == Slot::A
                        && self.selected == Slot::A
                        && self.main_confirmed
                        && image(&self.main) == plan.main_image()
                        && self.backup.as_deref() == Some(BACKUP),
                )?;
                self.recovery_boot_allowed = false;
                Evidence::HandoffDurable {
                    main: image(&self.main),
                    backup: backup(),
                    boot_id: self.boot_id,
                    running: self.boot,
                    selected: self.selected,
                    confirmed: self.main_confirmed,
                    sequence: plan.sequence(),
                    security_epoch: plan.security_epoch(),
                }
            }
            O::ReserveRestoreExclusive => {
                require(
                    !self.recovery_boot_allowed && self.boot == Slot::A && self.selected == Slot::A,
                )?;
                self.owner = Owner::Restore;
                Evidence::RestoreOwnership
            }
            O::RestoreAndVerifyModules => {
                require(self.owner == Owner::Restore && !self.recovery_boot_allowed)?;
                self.slot = bytes(sources.backup)?;
                Evidence::RestoreReadback(Backup {
                    bytes: self.slot.len() as u32,
                    sha256: hash(&self.slot),
                })
            }
            O::CommitOldMainHandoff => {
                require(self.main == OLD && self.backup.as_deref() == Some(BACKUP))?;
                self.boot = Slot::A;
                self.selected = Slot::A;
                self.recovery_boot_allowed = false;
                Evidence::OldMainHandoff {
                    sha256: hash(&self.main),
                    backup: backup(),
                }
            }
            O::CancelBeforeReservation => {
                require(self.owner == Owner::Data && self.main == OLD)?;
                Evidence::CancelBeforeReservation
            }
        };
        if std::mem::take(&mut self.cut_after) {
            return Err(interrupted());
        }
        Ok(Proof {
            tx: j.tx(),
            revision: j.revision(),
            value: evidence,
        })
    }
}
fn with_sources<T>(f: impl FnOnce(&mut Sources<'_>) -> T) -> T {
    f(&mut Sources {
        main: &mut Cursor::new(MAIN),
        recovery: &mut Cursor::new(REC),
        backup: &mut Cursor::new(BACKUP),
    })
}
fn start(dev: &mut Fake, plan: &Plan) {
    with_sources(|s| recovery::start(dev, plan, tx(1), backup(), s)).unwrap();
}
fn step(dev: &mut Fake, plan: &Plan) -> io::Result<Journal> {
    with_sources(|s| recovery::step(dev, plan, s))
}
fn run_to(dev: &mut Fake, plan: &Plan, phase: Phase) {
    for _ in 0..20 {
        if dev.journal.as_ref().unwrap().phase() == phase {
            return;
        }
        step(dev, plan).unwrap();
    }
    panic!("phase not reached");
}
#[test]
fn normal_flow_and_every_phase_interruption() {
    let plan = plan();
    for phase in [
        Phase::Prepared,
        Phase::BackupDurable,
        Phase::RecoveryOwned,
        Phase::RecoveryStaged,
        Phase::RecoveryReady,
        Phase::MainWriting,
        Phase::MainStaged,
        Phase::MainTrial,
        Phase::MainConfirmed,
        Phase::Handoff,
        Phase::Restoring,
    ] {
        for cut in 0..4 {
            let mut dev = Fake::default();
            start(&mut dev, &plan);
            run_to(&mut dev, &plan, phase);
            match cut {
                0 => dev.cut_before = true,
                1 => dev.cut_after = true,
                2 => dev.cut_cas = true,
                _ => dev.cut_cas_after = true,
            }
            assert!(step(&mut dev, &plan).is_err());
            if cut != 3 {
                assert_eq!(dev.journal.as_ref().unwrap().phase(), phase);
            }
            // Recreate host input streams, keep only the fake device's
            // persistent flash/boot/journal across interruption.
            run_to(&mut dev, &plan, Phase::Complete);
            assert_eq!(dev.main, MAIN);
            assert_eq!(dev.slot, BACKUP);
            assert_eq!(dev.owner, Owner::Data);
            assert!(!dev.recovery_boot_allowed);
        }
    }
}
#[test]
fn partial_flash_and_restore_never_activate_unverified_data() {
    let p = plan();
    let mut dev = Fake::default();
    start(&mut dev, &p);
    run_to(&mut dev, &p, Phase::RecoveryOwned);
    dev.slot = REC[..3].to_vec(); // power loss during recovery write
    assert_eq!(dev.main, OLD);
    assert_eq!(dev.selected, Slot::A);
    run_to(&mut dev, &p, Phase::MainWriting);
    dev.main = MAIN[..3].to_vec(); // power loss during main write
    assert_eq!(dev.selected, Slot::B);
    assert!(dev.recovery_boot_allowed);
    run_to(&mut dev, &p, Phase::Restoring);
    dev.slot = BACKUP[..3].to_vec(); // power loss during restore
    assert_eq!(dev.owner, Owner::Restore);
    assert!(!dev.recovery_boot_allowed);
    let mut sources = Sources {
        main: &mut Cursor::new(MAIN),
        recovery: &mut Cursor::new(REC),
        backup: &mut Cursor::new(b"missing"),
    };
    assert!(recovery::step(&mut dev, &p, &mut sources).is_err());
    assert_eq!(dev.owner, Owner::Restore);
    run_to(&mut dev, &p, Phase::Complete);
    assert_eq!(dev.slot, BACKUP);
    assert_eq!(dev.owner, Owner::Data);
}
#[test]
fn preflight_target_replay_and_source_failure() {
    let mut inv = inventory();
    inv.layout = "ota8-v1".into();
    assert!(make_plan(&inv, layout(), 2, false).is_err());
    let mut overlap = layout();
    overlap.recovery_offset = 0x20000;
    assert!(make_plan(&inventory(), overlap, 2, false).is_err());
    assert!(make_plan(&inventory(), layout(), 1, false).is_err());
    assert!(make_plan(&inventory(), layout(), 2, true).is_err());
    let p = plan();
    let mut dev = Fake::default();
    let mut s = Sources {
        main: &mut Cursor::new(MAIN),
        recovery: &mut Cursor::new(REC),
        backup: &mut Cursor::new(b"bad"),
    };
    assert!(recovery::start(&mut dev, &p, tx(1), backup(), &mut s).is_err());
    assert!(dev.journal.is_none());
    assert_eq!(dev.edits, 0);
    start(&mut dev, &p);
    let mut other = inventory();
    other.board_id = "other".into();
    let other = make_plan(&other, layout(), 2, false).unwrap();
    assert!(step(&mut dev, &other).is_err());
    assert_eq!(dev.edits, 0);
    assert!(recovery::step(&mut dev, &p, &mut s).is_err());
    assert_eq!(dev.edits, 0);
    assert!(with_sources(|s| recovery::start(&mut dev, &p, tx(1), backup(), s)).is_err());
    run_to(&mut dev, &p, Phase::Complete);
    assert!(with_sources(|s| recovery::start(&mut dev, &p, tx(1), backup(), s)).is_err());
}
#[test]
fn invalid_evidence_main_trial_failure_and_abort() {
    let p = plan();
    let mut dev = Fake::default();
    start(&mut dev, &p);
    let j = dev.journal.as_ref().unwrap();
    assert!(j
        .next(
            &p,
            Proof {
                tx: tx(2),
                revision: j.revision(),
                value: Evidence::BackupDurable(backup())
            }
        )
        .is_err());
    assert!(j
        .next(
            &p,
            Proof {
                tx: tx(1),
                revision: j.revision(),
                value: Evidence::MainReadback(p.main_image())
            }
        )
        .is_err());
    assert!(j
        .next(
            &p,
            Proof {
                tx: j.tx(),
                revision: j.revision() + 1,
                value: Evidence::BackupDurable(backup())
            }
        )
        .is_err());
    run_to(&mut dev, &p, Phase::RecoveryOwned);
    let j = dev.journal.as_ref().unwrap();
    assert!(j
        .next(
            &p,
            Proof {
                tx: j.tx(),
                revision: j.revision(),
                value: Evidence::RecoveryReadback(image(b"bad"))
            }
        )
        .is_err());
    run_to(&mut dev, &p, Phase::RecoveryStaged);
    let j = dev.journal.as_ref().unwrap();
    assert!(j
        .next(
            &p,
            Proof {
                tx: j.tx(),
                revision: j.revision(),
                value: Evidence::RecoveryBoot {
                    image: p.recovery_image(),
                    boot_id: 2,
                    confirmed: false
                }
            }
        )
        .is_err());
    run_to(&mut dev, &p, Phase::MainWriting);
    let j = dev.journal.as_ref().unwrap();
    assert!(j
        .next(
            &p,
            Proof {
                tx: j.tx(),
                revision: j.revision(),
                value: Evidence::MainReadback(image(b"bad main"))
            }
        )
        .is_err());
    run_to(&mut dev, &p, Phase::MainTrial);
    assert!(!dev.journal.as_ref().unwrap().old_main_preserved());
    assert!(with_sources(|s| recovery::cancel(&mut dev, &p, s)).is_err());
    dev.failed_trial = true;
    assert_eq!(step(&mut dev, &p).unwrap().phase(), Phase::MainWriting);
    assert!(dev.recovery_boot_allowed && dev.main != OLD);
    run_to(&mut dev, &p, Phase::MainConfirmed);
    let j = dev.journal.as_ref().unwrap();
    assert!(j
        .next(
            &p,
            Proof {
                tx: j.tx(),
                revision: j.revision(),
                value: Evidence::HandoffDurable {
                    main: p.main_image(),
                    backup: backup(),
                    boot_id: j.boot_id(),
                    running: Slot::A,
                    selected: Slot::A,
                    confirmed: true,
                    sequence: 1,
                    security_epoch: p.security_epoch()
                }
            }
        )
        .is_err());
    assert!(j
        .next(
            &p,
            Proof {
                tx: j.tx(),
                revision: j.revision(),
                value: Evidence::RestoreOwnership
            }
        )
        .is_err());
    run_to(&mut dev, &p, Phase::Complete);
    let mut dev = Fake::default();
    start(&mut dev, &p);
    run_to(&mut dev, &p, Phase::RecoveryReady);
    with_sources(|s| recovery::cancel(&mut dev, &p, s)).unwrap();
    run_to(&mut dev, &p, Phase::Aborted);
    assert_eq!(dev.main, OLD);
    assert_eq!(dev.slot, BACKUP);
    assert!(!dev.recovery_boot_allowed);
    assert_eq!(dev.owner, Owner::Data);
}

#[test]
fn signed_roles_and_stale_generation_after_restart() {
    let a = SigningKey::from_bytes((&[7u8; 32]).into()).unwrap();
    let b = SigningKey::from_bytes((&[8u8; 32]).into()).unwrap();
    let (main, sig) = package(MAIN, "release", &a, 2);
    let (rec, rec_sig) = package(REC, "recovery", &b, 2);
    assert!(recovery::authorize(
        &inventory(),
        rights(),
        layout(),
        (&main, &[], "release", a.verifying_key()),
        (&rec, &rec_sig, "recovery", b.verifying_key())
    )
    .is_err());
    assert!(recovery::authorize(
        &inventory(),
        rights(),
        layout(),
        (&main, &sig, "release", a.verifying_key()),
        (&rec, &rec_sig, "recovery", a.verifying_key())
    )
    .is_err());
    assert!(recovery::authorize(
        &inventory(),
        rights(),
        layout(),
        (&main, &sig, "release", a.verifying_key()),
        (&rec, &sig, "recovery", b.verifying_key())
    )
    .is_err());
    let p = plan();
    let mut dev = Fake::default();
    start(&mut dev, &p);
    run_to(&mut dev, &p, Phase::MainWriting);
    // Persisted journal round-trip across a host restart; stale generation
    // must not reach a backend effect even though its binding still matches.
    let serialized = serde_json::to_vec(dev.journal.as_ref().unwrap()).unwrap();
    dev.journal = Some(Journal::decode(&serialized).unwrap());
    assert!(Journal::decode(b"{}").is_err());
    let edits = dev.edits;
    dev.floor = 2;
    let restarted_plan = plan(); // same verified packages + original trusted inventory
    assert!(step(&mut dev, &restarted_plan).is_err());
    assert_eq!(dev.edits, edits);
    assert_eq!(dev.main, OLD);
}

#[test]
fn live_confirmed_boot_can_advance_after_reset_in_both_handoffs() {
    let p = plan();
    let mut dev = Fake::default();
    start(&mut dev, &p);
    run_to(&mut dev, &p, Phase::RecoveryReady);
    let earlier = dev.journal.as_ref().unwrap().clone();
    let mut bad = Proof {
        tx: earlier.tx(),
        revision: earlier.revision(),
        value: Evidence::MainWriteIntent {
            image: p.recovery_image(),
            boot_id: earlier.boot_id() + 1,
            running: Slot::A,
            selected: Slot::B,
            confirmed: true,
        },
    };
    assert!(earlier.next(&p, bad).is_err());
    bad.value = Evidence::MainWriteIntent {
        image: p.recovery_image(),
        boot_id: earlier.boot_id() + 1,
        running: Slot::B,
        selected: Slot::B,
        confirmed: false,
    };
    assert!(earlier.next(&p, bad).is_err());
    bad.value = Evidence::MainWriteIntent {
        image: p.recovery_image(),
        boot_id: earlier.boot_id() - 1,
        running: Slot::B,
        selected: Slot::B,
        confirmed: true,
    };
    assert!(earlier.next(&p, bad).is_err());
    // Simulate real reboot into verified recovery, reload durable state.
    dev.boot_id += 1;
    dev.journal = Some(Journal::decode(&serde_json::to_vec(&earlier).unwrap()).unwrap());
    let next = step(&mut dev, &p).unwrap();
    assert_eq!(next.phase(), Phase::MainWriting);
    assert_eq!(next.boot_id(), dev.boot_id);
    run_to(&mut dev, &p, Phase::MainConfirmed);
    let earlier = dev.journal.as_ref().unwrap().clone();
    let mut bad = Proof {
        tx: earlier.tx(),
        revision: earlier.revision(),
        value: Evidence::HandoffDurable {
            main: p.main_image(),
            backup: backup(),
            boot_id: earlier.boot_id() + 1,
            running: Slot::A,
            selected: Slot::B,
            confirmed: true,
            sequence: p.sequence(),
            security_epoch: p.security_epoch(),
        },
    };
    assert!(earlier.next(&p, bad).is_err());
    bad.value = Evidence::HandoffDurable {
        main: p.main_image(),
        backup: backup(),
        boot_id: earlier.boot_id() + 1,
        running: Slot::A,
        selected: Slot::A,
        confirmed: false,
        sequence: p.sequence(),
        security_epoch: p.security_epoch(),
    };
    assert!(earlier.next(&p, bad).is_err());
    bad.value = Evidence::HandoffDurable {
        main: p.main_image(),
        backup: backup(),
        boot_id: earlier.boot_id() - 1,
        running: Slot::A,
        selected: Slot::A,
        confirmed: true,
        sequence: p.sequence(),
        security_epoch: p.security_epoch(),
    };
    assert!(earlier.next(&p, bad).is_err());
    // Main stays valid but boot ID increases; fresh authenticated evidence
    // under identical transaction/revision permits idempotent handoff.
    dev.boot_id += 1;
    dev.journal = Some(Journal::decode(&serde_json::to_vec(&earlier).unwrap()).unwrap());
    let next = step(&mut dev, &p).unwrap();
    assert_eq!(next.phase(), Phase::Handoff);
    assert_eq!(next.boot_id(), dev.boot_id);
    run_to(&mut dev, &p, Phase::Complete);
}

fn target() -> crab_update::lease_guard::Target {
    use crab_update::lease_guard::{Geometry, Target};
    Target {
        geometry: Geometry::for_chip("esp32c6").unwrap(),
        exact_bootloader_verified: true,
        exact_partition_table_verified: true,
        flash_encryption_enabled: false,
        skip_validate_always: false,
        skip_validate_on_power_on: false,
        skip_validate_in_deep_sleep: false,
        exclusive_storage_lock: true,
        outputs_inhibited: true,
    }
}
fn observed(
    j: &Journal,
    p: &Plan,
    old: bool,
    boot_id: u64,
) -> crab_update::lease_guard::MainObservation {
    use crab_update::lease_guard::MainObservation;
    MainObservation {
        tx: j.tx(),
        revision: j.revision(),
        running: Slot::A,
        active_selected: Some(Slot::A),
        ota_state: OtaState::Valid,
        healthy: true,
        sha256: if old {
            hash(OLD)
        } else {
            p.main_image().sha256
        },
        boot_id,
        sequence: if old { 1 } else { p.sequence() },
        security_epoch: if old { 1 } else { p.security_epoch() },
        backup: Some(backup()),
    }
}
#[test]
fn plaintext_header_guard_requires_durable_main_then_erased_sector_and_fresh_selection() {
    use crab_update::lease_guard::{InvalidateHeader, Lease, HEADER_SECTOR};
    let p = plan();
    let mut dev = Fake::default();
    start(&mut dev, &p);
    run_to(&mut dev, &p, Phase::MainTrial);
    let j = dev.journal.as_ref().unwrap();
    let obs = observed(j, &p, false, dev.boot_id + 1);
    let erased = vec![0xff; HEADER_SECTOR as usize];
    assert!(InvalidateHeader::authorize(j, &p, target(), obs).is_err());
    assert!(Lease::open(j, &p, target(), obs, &erased).is_err());
    run_to(&mut dev, &p, Phase::MainConfirmed);
    let j = dev.journal.as_ref().unwrap();
    let obs = observed(j, &p, false, dev.boot_id);
    for mode in 0..7 {
        let mut t = target();
        match mode {
            0 => t.flash_encryption_enabled = true,
            1 => t.skip_validate_always = true,
            2 => t.skip_validate_on_power_on = true,
            3 => t.skip_validate_in_deep_sleep = true,
            4 => t.exact_bootloader_verified = false,
            5 => t.exclusive_storage_lock = false,
            _ => t.outputs_inhibited = false,
        }
        assert!(InvalidateHeader::authorize(j, &p, t, obs).is_err());
    }
    let mut bad = obs;
    bad.active_selected = None; // SDK fallback is not valid active selection
    assert!(InvalidateHeader::authorize(j, &p, target(), bad).is_err());
    bad = obs;
    bad.ota_state = OtaState::PendingVerify;
    assert!(InvalidateHeader::authorize(j, &p, target(), bad).is_err());
    bad = obs;
    bad.sequence = 1;
    assert!(InvalidateHeader::authorize(j, &p, target(), bad).is_err());
    bad = obs;
    bad.backup = None;
    assert!(InvalidateHeader::authorize(j, &p, target(), bad).is_err());
    // Simulated interrupted sector erase: magic still valid or later byte
    // remains programmed. Both must fail, no handoff proof and no lease.
    for offset in [0, HEADER_SECTOR as usize - 1] {
        let mut partial = erased.clone();
        partial[offset] = 0xe9;
        let intent = InvalidateHeader::authorize(j, &p, target(), obs).unwrap();
        assert_eq!(intent.erase_range(), 0x270000..0x271000);
        assert!(intent.finish(j, &p, target(), obs, &partial).is_err());
        assert!(Lease::open(j, &p, target(), obs, &partial).is_err());
    }
    // Main rebooted while the erase was in progress; reacquire fresh proof.
    let obs = observed(j, &p, false, dev.boot_id + 1);
    let intent = InvalidateHeader::authorize(j, &p, target(), obs).unwrap();
    let mut bad = obs;
    bad.active_selected = Some(Slot::B);
    assert!(intent.finish(j, &p, target(), bad, &erased).is_err());
    let intent = InvalidateHeader::authorize(j, &p, target(), obs).unwrap();
    let proof = intent.finish(j, &p, target(), obs, &erased).unwrap();
    let handoff = j.next(&p, proof).unwrap();
    assert_eq!(handoff.phase(), Phase::Handoff);
    assert!(Lease::open(
        &handoff,
        &p,
        target(),
        observed(&handoff, &p, false, obs.boot_id),
        &erased
    )
    .is_err());
}
#[test]
fn guarded_lease_excludes_header_cross_extent_and_stale_handles() {
    use crab_update::lease_guard::{
        Access, Geometry, InvalidateHeader, Lease, Owner as LeaseOwner, Region, HEADER_SECTOR,
        LEASE_BYTES, PERMANENT_OVERHEAD_BYTES,
    };
    assert_eq!(LEASE_BYTES, 764 * 1024);
    assert_eq!(PERMANENT_OVERHEAD_BYTES, 44 * 1024);
    assert_eq!(
        Geometry::for_chip("esp32c6").unwrap().idle_capacity(),
        1424 * 1024
    );
    assert_eq!(
        Geometry::for_chip("esp32c3").unwrap().idle_capacity(),
        1876 * 1024
    );
    let p = plan();
    let mut dev = Fake::default();
    start(&mut dev, &p);
    run_to(&mut dev, &p, Phase::MainConfirmed);
    let j = dev.journal.as_ref().unwrap();
    let obs = observed(j, &p, false, dev.boot_id);
    let erased = vec![0xff; HEADER_SECTOR as usize];
    let proof = InvalidateHeader::authorize(j, &p, target(), obs)
        .unwrap()
        .finish(j, &p, target(), obs, &erased)
        .unwrap();
    let handoff = j.next(&p, proof).unwrap();
    let restoring = handoff
        .next(
            &p,
            Proof {
                tx: handoff.tx(),
                revision: handoff.revision(),
                value: Evidence::RestoreOwnership,
            },
        )
        .unwrap();
    let obs = observed(&restoring, &p, false, dev.boot_id);
    let lease = Lease::open(&restoring, &p, target(), obs, &erased).unwrap();
    assert_eq!(lease.owner(), LeaseOwner::Restore);
    for access in [Access::Read, Access::Write, Access::Erase, Access::MapXip] {
        assert!(lease
            .extent(
                &restoring,
                obs.boot_id,
                Region::Leased,
                0,
                HEADER_SECTOR,
                access
            )
            .is_err());
        assert!(lease
            .extent(
                &restoring,
                obs.boot_id,
                Region::Leased,
                HEADER_SECTOR - 1,
                2,
                access
            )
            .is_err());
        assert!(lease
            .extent(
                &restoring,
                obs.boot_id,
                Region::Leased,
                RECOVERY_BYTES - 1,
                2,
                access
            )
            .is_err());
        assert!(lease
            .extent(&restoring, obs.boot_id, Region::Leased, u32::MAX, 2, access)
            .is_err());
    }
    assert!(lease
        .extent(
            &restoring,
            obs.boot_id,
            Region::Leased,
            HEADER_SECTOR,
            LEASE_BYTES,
            Access::Erase
        )
        .is_ok());
    assert!(lease
        .extent(
            &restoring,
            obs.boot_id,
            Region::Leased,
            HEADER_SECTOR + 1,
            HEADER_SECTOR,
            Access::Erase
        )
        .is_err());
    assert!(lease
        .extent(
            &restoring,
            obs.boot_id,
            Region::Leased,
            HEADER_SECTOR + 256,
            16,
            Access::MapXip
        )
        .is_err());
    assert!(lease
        .extent(
            &restoring,
            obs.boot_id + 1,
            Region::Leased,
            HEADER_SECTOR,
            4,
            Access::Read
        )
        .is_err());
    let complete = restoring
        .next(
            &p,
            Proof {
                tx: restoring.tx(),
                revision: restoring.revision(),
                value: Evidence::RestoreReadback(backup()),
            },
        )
        .unwrap();
    assert!(lease
        .extent(
            &complete,
            obs.boot_id,
            Region::Leased,
            HEADER_SECTOR,
            4,
            Access::Read
        )
        .is_err());
    let mut t = target();
    t.outputs_inhibited = false;
    let mut obs = observed(&complete, &p, false, dev.boot_id + 1);
    obs.backup = None;
    let lease = Lease::open(&complete, &p, t, obs, &erased).unwrap();
    assert_eq!(lease.owner(), LeaseOwner::Storage);
    assert_eq!(
        lease
            .extent(
                &complete,
                obs.boot_id,
                Region::Leased,
                HEADER_SECTOR + 256,
                16,
                Access::MapXip
            )
            .unwrap(),
        0x271100..0x271110
    );
    assert!(lease
        .extent(
            &complete,
            obs.boot_id,
            Region::Leased,
            HEADER_SECTOR + 257,
            16,
            Access::MapXip
        )
        .is_err());
    assert!(lease
        .extent(
            &complete,
            obs.boot_id,
            Region::Permanent,
            0xa5000 - 1,
            2,
            Access::Read
        )
        .is_err());
    assert_eq!(
        lease
            .extent(
                &complete,
                obs.boot_id,
                Region::Permanent,
                0,
                0xa5000,
                Access::Read
            )
            .unwrap(),
        0x33a000..0x3df000
    );
}

#[test]
fn old_main_abort_guard_requires_new_authenticated_boot_and_exact_old_identity() {
    use crab_update::lease_guard::{InvalidateHeader, Lease, HEADER_SECTOR};
    let p = plan();
    let mut dev = Fake::default();
    start(&mut dev, &p);
    run_to(&mut dev, &p, Phase::RecoveryReady);
    let j = dev.journal.as_ref().unwrap();
    let erased = vec![0xff; HEADER_SECTOR as usize];
    let obs = observed(j, &p, true, j.boot_id());
    assert!(InvalidateHeader::authorize(j, &p, target(), obs).is_err()); // same boot ID belonged to recovery
    let obs = observed(j, &p, true, j.boot_id() + 1);
    let mut bad = obs;
    bad.sha256 = p.main_image().sha256;
    assert!(InvalidateHeader::authorize(j, &p, target(), bad).is_err());
    let proof = InvalidateHeader::authorize(j, &p, target(), obs)
        .unwrap()
        .finish(j, &p, target(), obs, &erased)
        .unwrap();
    let handoff = j.next(&p, proof).unwrap();
    assert_eq!(handoff.phase(), Phase::AbortHandoff);
    let restore = handoff
        .next(
            &p,
            Proof {
                tx: handoff.tx(),
                revision: handoff.revision(),
                value: Evidence::RestoreOwnership,
            },
        )
        .unwrap();
    assert_eq!(restore.phase(), Phase::AbortRestoring);
    assert!(Lease::open(
        &restore,
        &p,
        target(),
        observed(&restore, &p, true, obs.boot_id),
        &erased
    )
    .is_ok());
}
