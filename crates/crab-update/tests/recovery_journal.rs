use crab_update::{
    preflight::{Inventory, OtaState, Rights, Slot},
    recovery::{
        Backup, Evidence, Journal, Layout, Phase, Plan, Proof, SignedPackage, Transaction, LAYOUT,
        RECOVERY_BYTES,
    },
    recovery_journal::{
        Anchor, DeviceStorage, Error, RecordSlot, Store, PROGRAM_BYTES, RECORD_BYTES,
    },
};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use sha2::{Digest, Sha256};

const MAIN: &[u8] = b"main image";
const REC: &[u8] = b"recovery image";
const BACKUP: &[u8] = b"module state";
fn hash(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}
fn backup() -> Backup {
    Backup {
        bytes: BACKUP.len() as u32,
        sha256: hash(BACKUP),
    }
}
fn plan() -> Plan {
    let inv = Inventory {
        board_id: "test-board".into(),
        update_v1: true,
        chip: "esp32c6".into(),
        cpu: "rv32imc".into(),
        layout: LAYOUT.into(),
        profile_id: "full".into(),
        runtime: "idf53".into(),
        flash_bytes: 4 << 20,
        core_version: "1.0.0".into(),
        core_build_id: "old".into(),
        core_sha256: hash(b"old"),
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
    };
    let key = SigningKey::from_bytes((&[7u8; 32]).into()).unwrap();
    let rkey = SigningKey::from_bytes((&[8u8; 32]).into()).unwrap();
    let package = |data: &[u8], id: &str, key: &SigningKey| {
        let digest: String = hash(data).iter().map(|b| format!("{b:02x}")).collect();
        let raw = serde_json::to_vec(&serde_json::json!({
            "schema":1,"release":"test","sequence":2,"security_epoch":2,"chip":"esp32c6",
            "cpu":"rv32imc","layout":LAYOUT,"flash_min_bytes":4194304,"profile_id":"full",
            "runtime":"idf53","signing_key_id":id,"core":{"version":"2.0.0","build_id":id,"abi":1,
            "service_abi":1,"size":data.len(),"sha256":digest,"file":"image.bin"},"components":[]
        }))
        .unwrap();
        let sig: Signature = key.sign(&raw);
        (raw, sig.to_bytes())
    };
    let (main, sig) = package(MAIN, "release", &key);
    let (rec, rsig) = package(REC, "recovery", &rkey);
    Plan::authorize(
        &inv,
        Rights {
            authenticated: true,
            core: true,
            components: true,
        },
        Layout {
            main_offset: 0x10000,
            recovery_offset: 0x270000,
            main_bytes: 0x260000,
            recovery_bytes: RECOVERY_BYTES,
        },
        SignedPackage {
            manifest: &main,
            signature: &sig,
            key_id: "release",
            key: key.verifying_key(),
        },
        SignedPackage {
            manifest: &rec,
            signature: &rsig,
            key_id: "recovery",
            key: rkey.verifying_key(),
        },
    )
    .unwrap()
}
fn tx(generation: u64) -> Transaction {
    Transaction {
        generation,
        id: [generation as u8; 16],
    }
}
fn proof(j: &Journal, value: Evidence) -> Proof<Evidence> {
    Proof {
        tx: j.tx(),
        revision: j.revision(),
        value,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Fault {
    Cut,
    Invalid,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Cut {
    Before,
    Partial,
    After,
}
#[derive(Clone)]
struct Flash {
    slots: [Vec<u8>; 2],
    // None means unavailable/corrupt, not trusted provisioned empty.
    anchor: Option<Anchor>,
    events: usize,
    fault: Option<(usize, Cut)>,
    skip_erase: bool,
    skip_program: bool,
    deny_cas: bool,
}
impl Default for Flash {
    fn default() -> Self {
        Self {
            slots: [vec![0xff; RECORD_BYTES], vec![0xff; RECORD_BYTES]],
            anchor: Some(Anchor::Empty),
            events: 0,
            fault: None,
            skip_erase: false,
            skip_program: false,
            deny_cas: false,
        }
    }
}
fn index(slot: RecordSlot) -> usize {
    match slot {
        RecordSlot::A => 0,
        RecordSlot::B => 1,
    }
}
impl Flash {
    fn event(&mut self) -> Option<Cut> {
        self.events += 1;
        if self.fault.is_some_and(|(n, _)| n == self.events) {
            self.fault.take().map(|(_, cut)| cut)
        } else {
            None
        }
    }
    fn anchor_slot(&self) -> RecordSlot {
        match self.anchor.unwrap() {
            Anchor::Committed { slot, .. } => slot,
            _ => panic!("empty"),
        }
    }
}
impl DeviceStorage for Flash {
    type Error = Fault;
    fn read(&mut self, slot: RecordSlot, offset: usize, out: &mut [u8]) -> Result<(), Fault> {
        out.copy_from_slice(
            self.slots[index(slot)]
                .get(offset..offset + out.len())
                .ok_or(Fault::Invalid)?,
        );
        Ok(())
    }
    fn erase(&mut self, slot: RecordSlot) -> Result<(), Fault> {
        let cut = self.event();
        if cut == Some(Cut::Before) {
            return Err(Fault::Cut);
        }
        if !self.skip_erase {
            let count = if cut == Some(Cut::Partial) {
                RECORD_BYTES / 2
            } else {
                RECORD_BYTES
            };
            self.slots[index(slot)][..count].fill(0xff);
        }
        if cut.is_some() {
            Err(Fault::Cut)
        } else {
            Ok(())
        }
    }
    fn program(&mut self, slot: RecordSlot, offset: usize, data: &[u8]) -> Result<(), Fault> {
        if data.len() != PROGRAM_BYTES || offset & (PROGRAM_BYTES - 1) != 0 {
            return Err(Fault::Invalid);
        }
        let cut = self.event();
        if cut == Some(Cut::Before) {
            return Err(Fault::Cut);
        }
        if !self.skip_program {
            let count = if cut == Some(Cut::Partial) {
                data.len() / 2
            } else {
                data.len()
            };
            let target = self.slots[index(slot)]
                .get_mut(offset..offset + count)
                .ok_or(Fault::Invalid)?;
            for (dst, src) in target.iter_mut().zip(data) {
                if *dst & *src != *src {
                    return Err(Fault::Invalid);
                }
                *dst &= *src;
            }
        }
        if cut.is_some() {
            Err(Fault::Cut)
        } else {
            Ok(())
        }
    }
    fn anchor(&mut self) -> Result<Anchor, Fault> {
        self.anchor.ok_or(Fault::Invalid)
    }
    fn compare_anchor(&mut self, expected: Anchor, next: Anchor) -> Result<bool, Fault> {
        let cut = self.event();
        if matches!(cut, Some(Cut::Before | Cut::Partial)) {
            return Err(Fault::Cut);
        }
        if self.deny_cas || self.anchor != Some(expected) {
            return Ok(false);
        }
        self.anchor = Some(next);
        if cut == Some(Cut::After) {
            Err(Fault::Cut)
        } else {
            Ok(true)
        }
    }
}

fn started(p: &Plan) -> (Flash, Journal) {
    let mut store = Store::new(Flash::default());
    let j = store.begin(p, tx(1), backup()).unwrap();
    (store.into_inner(), j)
}
fn two_records(p: &Plan) -> (Flash, Journal, Journal) {
    let (flash, prior) = started(p);
    let mut store = Store::new(flash);
    let current = store
        .advance(&prior, p, proof(&prior, Evidence::BackupDurable(backup())))
        .unwrap();
    (store.into_inner(), prior, current)
}

#[test]
fn first_record_cuts_before_partial_and_after_every_mutation() {
    let p = plan();
    let (reference, j) = started(&p);
    for n in 1..=reference.events {
        for cut in [Cut::Before, Cut::Partial, Cut::After] {
            let flash = Flash {
                fault: Some((n, cut)),
                ..Flash::default()
            };
            let mut store = Store::new(flash);
            assert_eq!(
                store.begin(&p, tx(1), backup()),
                Err(Error::Storage(Fault::Cut))
            );
            // New process / backend reconstructs only durable memory.
            let mut restart = Store::new(store.into_inner());
            if n == reference.events && cut == Cut::After {
                assert_eq!(restart.load().unwrap(), Some(j.clone()));
                assert_eq!(restart.begin(&p, tx(1), backup()), Err(Error::Conflict));
            } else {
                assert_eq!(restart.load().unwrap(), None);
                assert_eq!(restart.begin(&p, tx(1), backup()).unwrap(), j);
            }
        }
    }
}

#[test]
fn replacement_record_cuts_and_idempotent_resume() {
    let p = plan();
    let (flash, _, current) = two_records(&p);
    let prev_events = flash.events;
    let mut reference = Store::new(flash.clone());
    let next = reference
        .advance(&current, &p, proof(&current, Evidence::RecoveryOwned))
        .unwrap();
    let end = reference.into_inner().events;
    for n in prev_events + 1..=end {
        for cut in [Cut::Before, Cut::Partial, Cut::After] {
            let mut copy = flash.clone();
            copy.fault = Some((n, cut));
            let mut store = Store::new(copy);
            assert_eq!(
                store.advance(&current, &p, proof(&current, Evidence::RecoveryOwned)),
                Err(Error::Storage(Fault::Cut))
            );
            let mut restart = Store::new(store.into_inner());
            if n == end && cut == Cut::After {
                assert_eq!(restart.load().unwrap(), Some(next.clone()));
                assert_eq!(
                    restart.advance(&current, &p, proof(&current, Evidence::RecoveryOwned)),
                    Err(Error::Conflict)
                );
            } else {
                assert_eq!(restart.load().unwrap(), Some(current.clone()));
                assert_eq!(
                    restart
                        .advance(&current, &p, proof(&current, Evidence::RecoveryOwned))
                        .unwrap(),
                    next
                );
            }
        }
    }
}

#[test]
fn selected_record_corruption_never_falls_back_to_old_valid_slot() {
    let p = plan();
    let (flash, old, current) = two_records(&p);
    let slot = flash.anchor_slot();
    let other = if slot == RecordSlot::A {
        RecordSlot::B
    } else {
        RecordSlot::A
    };
    assert_eq!(old.phase(), Phase::Prepared);
    assert_eq!(current.phase(), Phase::BackupDurable);
    for offset in [0, 4, 8, 16, 20, 36, 40, 128, RECORD_BYTES - 1] {
        let mut copy = flash.clone();
        let stale = copy.slots[index(other)].clone();
        copy.slots[index(slot)][offset] ^= 1;
        let mut store = Store::new(copy);
        assert_eq!(store.load(), Err(Error::Integrity));
        assert_eq!(
            store.advance(&current, &p, proof(&current, Evidence::RecoveryOwned)),
            Err(Error::Integrity)
        );
        assert_eq!(store.begin(&p, tx(2), backup()), Err(Error::Integrity));
        assert_eq!(store.into_inner().slots[index(other)], stale);
    }
    // A replay of an old record into the currently anchored slot is rejected.
    let mut copy = flash.clone();
    copy.slots[index(slot)] = copy.slots[index(other)].clone();
    assert_eq!(Store::new(copy).load(), Err(Error::Integrity));
    // Anchor metadata inconsistent with its digest/current payload fails.
    let mut copy = flash.clone();
    if let Some(Anchor::Committed {
        slot,
        generation,
        revision,
        sha256,
    }) = copy.anchor
    {
        copy.anchor = Some(Anchor::Committed {
            slot,
            generation: generation + 1,
            revision,
            sha256,
        });
    }
    assert_eq!(Store::new(copy).load(), Err(Error::Integrity));
    let mut copy = flash;
    copy.anchor = None;
    let mut store = Store::new(copy);
    assert_eq!(store.load(), Err(Error::Storage(Fault::Invalid)));
    assert_eq!(
        store.begin(&p, tx(2), backup()),
        Err(Error::Storage(Fault::Invalid))
    );
}

#[test]
fn false_success_erase_program_cas_and_stale_generation() {
    let p = plan();
    let (flash, old, current) = two_records(&p);
    for which in 0..3 {
        let mut copy = flash.clone();
        match which {
            0 => copy.skip_erase = true,
            1 => copy.skip_program = true,
            _ => copy.deny_cas = true,
        }
        let mut store = Store::new(copy);
        let outcome = store.advance(&current, &p, proof(&current, Evidence::RecoveryOwned));
        assert_eq!(
            outcome,
            Err(if which == 2 {
                Error::Conflict
            } else {
                Error::Integrity
            })
        );
        assert_eq!(store.load().unwrap(), Some(current.clone()));
    }
    let mut store = Store::new(flash);
    assert_eq!(
        store.advance(&old, &p, proof(&old, Evidence::BackupDurable(backup()))),
        Err(Error::Conflict)
    );
    assert_eq!(
        store.advance(
            &current,
            &p,
            proof(&current, Evidence::MainReadback(p.main_image()))
        ),
        Err(Error::Transition)
    );
    assert_eq!(store.begin(&p, tx(2), backup()), Err(Error::Conflict));
    // Complete a cancellation without reserving any image slot.
    let mut store = Store::new(Flash::default());
    let j = store.begin(&p, tx(1), backup()).unwrap();
    let j = store
        .advance(&j, &p, proof(&j, Evidence::CancelBeforeReservation))
        .unwrap();
    assert_eq!(j.phase(), Phase::Aborted);
    let mut restarted = Store::new(store.into_inner());
    assert_eq!(restarted.begin(&p, tx(1), backup()), Err(Error::Transition));
    assert_eq!(restarted.begin(&p, tx(2), backup()).unwrap().tx(), tx(2));
}

#[test]
fn crc_and_bounded_envelope_checked_independently_of_anchor_digest() {
    let p = plan();
    let (flash, _, _) = two_records(&p);
    let slot = flash.anchor_slot();
    for offset in [0, 4, 6, 8, 16, 20, 36, 40, 128, RECORD_BYTES - 1] {
        let mut copy = flash.clone();
        let data = &mut copy.slots[index(slot)];
        data[offset] ^= 1;
        if let Some(Anchor::Committed {
            slot,
            generation,
            revision,
            ..
        }) = copy.anchor
        {
            // Simulate backend returning a matching digest for structurally
            // malformed record. CRC/header/payload/padding are still checked.
            copy.anchor = Some(Anchor::Committed {
                slot,
                generation,
                revision,
                sha256: hash(data),
            });
        }
        assert_eq!(Store::new(copy).load(), Err(Error::Integrity));
    }
}

#[test]
fn signed_current_reconciles_exact_inactive_after_lost_ack_without_erase() {
    use crab_update::lease_receipt::{current_payload, GRANT_BYTES};
    let p = plan();
    let (mut flash, prior, next) = two_records(&p);
    let candidate = flash.anchor.unwrap();
    let old = Anchor::Committed {
        slot: RecordSlot::A,
        generation: prior.tx().generation,
        revision: prior.revision(),
        sha256: hash(&flash.slots[0]),
    };
    flash.anchor = Some(old); // authority has already committed; local mirror did not
    let key = SigningKey::from_bytes((&[9; 32]).into()).unwrap();
    let nonce = [42; 32];
    let payload = current_payload(&p, &next, candidate, 41, nonce).unwrap();
    let sig: Signature = key.sign(&payload);
    let mut grant = [0u8; GRANT_BYTES];
    grant[..payload.len()].copy_from_slice(&payload);
    grant[payload.len()..].copy_from_slice(&sig.to_bytes());
    let mut store = Store::new(flash.clone());
    assert_eq!(store.load().unwrap(), Some(prior.clone()));
    assert_eq!(
        store.reconciliation_candidate(&p).unwrap(),
        Some((candidate, next.clone()))
    );
    assert!(store
        .reconcile_successor(
            &p,
            old,
            candidate,
            key.verifying_key(),
            41,
            [43; 32],
            &grant
        )
        .is_err());
    assert!(store
        .reconcile_successor(&p, old, candidate, key.verifying_key(), 42, nonce, &grant)
        .is_err());
    let mut bad = grant;
    bad[GRANT_BYTES - 1] ^= 1;
    assert!(store
        .reconcile_successor(&p, old, candidate, key.verifying_key(), 41, nonce, &bad)
        .is_err());
    assert_eq!(store.load().unwrap(), Some(prior.clone()));
    let mut damaged = flash.clone();
    damaged.slots[1][50] ^= 1;
    let mut store = Store::new(damaged);
    assert_eq!(store.reconciliation_candidate(&p).unwrap(), None);
    assert!(store
        .reconcile_successor(&p, old, candidate, key.verifying_key(), 41, nonce, &grant)
        .is_err());
    // Power cut before and after the *only* mutation, local anchor CAS.
    for cut in [Cut::Before, Cut::After] {
        let mut f = flash.clone();
        f.fault = Some((f.events + 1, cut));
        let mut store = Store::new(f);
        assert!(store
            .reconcile_successor(&p, old, candidate, key.verifying_key(), 41, nonce, &grant)
            .is_err());
        let f = store.into_inner();
        assert_eq!(f.slots, flash.slots);
        let mut store = Store::new(f);
        assert_eq!(
            store.load().unwrap(),
            Some(if cut == Cut::Before {
                prior.clone()
            } else {
                next.clone()
            })
        );
    }
    let mut store = Store::new(flash.clone());
    assert_eq!(
        store
            .reconcile_successor(&p, old, candidate, key.verifying_key(), 41, nonce, &grant)
            .unwrap(),
        next
    );
    assert!(store
        .reconcile_successor(&p, old, candidate, key.verifying_key(), 41, nonce, &grant)
        .is_err());
    let f = store.into_inner();
    assert_eq!(f.slots, flash.slots);
    assert_eq!(f.events, flash.events + 1);
}
