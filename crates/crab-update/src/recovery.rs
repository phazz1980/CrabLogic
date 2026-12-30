//! Transaction coordinator for a transient recovery slot. This is a pure,
//! transport-independent foundation; it does not change the ordinary A/B
//! engine or install a bootloader. All observations must come from a trusted,
//! authenticated device/storage backend (not untrusted network input).
use crate::{
    manifest::{digest, verify_payload, VerifiedManifest},
    preflight::{self, ActionKind, Inventory, Rights, Slot, VerifiedPlan},
};
use p256::ecdsa::VerifyingKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use thiserror::Error;

pub const LAYOUT: &str = "transient4-v1";
pub const RECOVERY_BYTES: u32 = 768 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub bytes: u32,
    pub sha256: [u8; 32],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transaction {
    pub generation: u64,
    pub id: [u8; 16],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    pub main_offset: u32,
    pub recovery_offset: u32,
    pub main_bytes: u32,
    pub recovery_bytes: u32,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("incompatible transient layout, release or image")]
    Target,
    #[error("invalid signature or signing authority")]
    Signature,
    #[error("signed preflight rejected")]
    Preflight,
    #[error("payload size or digest does not match signed image")]
    Payload,
    #[error("missing or stale transaction/phase evidence")]
    Evidence,
    #[error("durable journal does not match this verified plan")]
    Journal,
    #[error("transaction is already completed")]
    Complete,
}

/// Signed metadata with an independently configured trust-store key. Never
/// accept the key itself from a downloaded package.
pub struct SignedPackage<'a> {
    pub manifest: &'a [u8],
    pub signature: &'a [u8],
    pub key_id: &'a str,
    pub key: &'a VerifyingKey,
}

/// The ordinary engine cannot extract the main plan. Both packages must be
/// signed under distinct dedicated trust roles.
pub struct Plan {
    full: Option<Box<(VerifiedPlan, VerifiedManifest)>>,
    board_id: String,
    chip: String,
    base_sequence: u64,
    base_epoch: u32,
    sequence: u64,
    security_epoch: u32,
    manifest_hashes: [[u8; 32]; 2],
    layout: Layout,
    main_image: Image,
    old_main_sha256: [u8; 32],
    recovery_image: Image,
    binding: [u8; 32],
    image_keys: [VerifyingKey; 2],
}

impl Plan {
    pub fn authorize(
        inv: &Inventory,
        rights: Rights,
        layout: Layout,
        main: SignedPackage<'_>,
        recovery: SignedPackage<'_>,
    ) -> Result<Self, Error> {
        if main.key_id == recovery.key_id || main.key == recovery.key {
            return Err(Error::Signature);
        }
        let image_keys = [*main.key, *recovery.key];
        let main = VerifiedManifest::verify(main.manifest, main.signature, main.key_id, main.key)
            .map_err(|_| Error::Signature)?;
        let recovery = VerifiedManifest::verify(
            recovery.manifest,
            recovery.signature,
            recovery.key_id,
            recovery.key,
        )
        .map_err(|_| Error::Signature)?;
        let m = main.manifest();
        let r = recovery.manifest();
        let main_end = layout
            .main_offset
            .checked_add(layout.main_bytes)
            .ok_or(Error::Target)?;
        let recovery_end = layout
            .recovery_offset
            .checked_add(layout.recovery_bytes)
            .ok_or(Error::Target)?;
        if layout.main_offset < 0x10000
            || layout.recovery_offset < 0x10000
            || layout.main_offset & 0xffff != 0
            || layout.recovery_offset & 0xffff != 0
            || layout.main_bytes & 4095 != 0
            || main_end > inv.flash_bytes
            || recovery_end > inv.flash_bytes
            || !(main_end <= layout.recovery_offset || recovery_end <= layout.main_offset)
            || inv.layout != LAYOUT
            || inv.flash_bytes != 4 * 1024 * 1024
            || inv.running_slot != Slot::A
            || inv.core_rollback_available
            || inv.core_slot_bytes != layout.recovery_bytes
            || layout.recovery_bytes != RECOVERY_BYTES
            || layout.main_bytes == 0
            || layout
                .main_bytes
                .checked_add(layout.recovery_bytes)
                .is_none_or(|n| n >= inv.flash_bytes)
            || !rights.authenticated
            || !rights.core
            || !rights.components
            || m.layout != LAYOUT
            || r.layout != LAYOUT
            || r.chip != m.chip
            || r.cpu != m.cpu
            || r.runtime != m.runtime
            || r.profile_id != m.profile_id
            || r.flash_min_bytes != m.flash_min_bytes
            || r.sequence != m.sequence
            || r.security_epoch != m.security_epoch
            || r.signing_key_id == m.signing_key_id
            || !r.components.is_empty()
        {
            return Err(Error::Target);
        }
        let recovery_core = r.core.as_ref().ok_or(Error::Target)?;
        let recovery_image = Image {
            bytes: recovery_core.size,
            sha256: digest(&recovery_core.sha256).map_err(|_| Error::Target)?,
        };
        if recovery_image.bytes > layout.recovery_bytes
            || recovery_image.sha256 == inv.core_sha256
            || !m.components.is_empty()
        // separate component update after recovery
        {
            return Err(Error::Target);
        }
        let recovery_binding = Sha256::digest(recovery.signed_bytes());
        let main = preflight::transient_main(main, inv, rights, layout.main_bytes)
            .map_err(|_| Error::Preflight)?;
        let [action] = main.actions() else {
            return Err(Error::Target);
        };
        if action.kind != ActionKind::Core || action.sha256 == recovery_image.sha256 {
            return Err(Error::Target);
        }
        let main_image = Image {
            bytes: action.size,
            sha256: action.sha256,
        };
        let mut h = Sha256::new();
        h.update(b"CrabLogic/transient4-v1\0");
        h.update(Sha256::digest(main.signed_bytes()));
        h.update(recovery_binding);
        h.update(inv.board_id.as_bytes());
        h.update(inv.sequence.to_le_bytes());
        h.update(inv.security_epoch.to_le_bytes());
        h.update(inv.core_sha256);
        h.update(layout.main_offset.to_le_bytes());
        h.update(layout.recovery_offset.to_le_bytes());
        h.update(layout.main_bytes.to_le_bytes());
        h.update(layout.recovery_bytes.to_le_bytes());
        let binding = h.finalize().into();
        let manifest_hashes = [
            Sha256::digest(main.signed_bytes()).into(),
            Sha256::digest(recovery.signed_bytes()).into(),
        ];
        let sequence = main.manifest().sequence;
        let security_epoch = main.manifest().security_epoch;
        let board_id = main.board_id().to_owned();
        let chip = main.manifest().chip.clone();
        Ok(Self {
            full: Some(Box::new((main, recovery))),
            board_id,
            chip,
            base_sequence: inv.sequence,
            base_epoch: inv.security_epoch,
            sequence,
            security_epoch,
            manifest_hashes,
            layout,
            main_image,
            old_main_sha256: inv.core_sha256,
            recovery_image,
            binding,
            image_keys,
        })
    }
    pub fn binding(&self) -> [u8; 32] {
        self.binding
    }
    pub fn is_image_key(&self, key: &VerifyingKey) -> bool {
        self.image_keys.contains(key)
    }
    pub fn main_manifest(&self) -> (&[u8], &[u8]) {
        self.full.as_ref().map_or((&[][..], &[][..]), |p| {
            (p.0.signed_bytes(), p.0.signature())
        })
    }
    pub fn recovery_manifest(&self) -> (&[u8], &[u8]) {
        self.full.as_ref().map_or((&[][..], &[][..]), |p| {
            (p.1.signed_bytes(), p.1.signature())
        })
    }
    pub fn board_id(&self) -> &str {
        &self.board_id
    }
    pub fn layout(&self) -> Layout {
        self.layout
    }
    pub fn chip(&self) -> &str {
        &self.chip
    }
    pub fn old_main_sha256(&self) -> [u8; 32] {
        self.old_main_sha256
    }
    pub fn matches_old_main(&self, sequence: u64, epoch: u32, sha256: &[u8; 32]) -> bool {
        sequence == self.base_sequence
            && epoch == self.base_epoch
            && sha256 == &self.old_main_sha256
    }
    pub fn main_image(&self) -> Image {
        self.main_image
    }
    pub fn recovery_image(&self) -> Image {
        self.recovery_image
    }
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
    pub fn security_epoch(&self) -> u32 {
        self.security_epoch
    }
    pub fn manifest_hashes(&self) -> [[u8; 32]; 2] {
        self.manifest_hashes
    }
    /// Streamed original manifest must match the signed descriptor and
    /// independently pinned role signature. No JSON parser is required.
    pub fn verify_manifest_digest_signature(
        &self,
        role: usize,
        hash: [u8; 32],
        signature: &[u8],
    ) -> Result<(), Error> {
        use p256::ecdsa::{signature::hazmat::PrehashVerifier, Signature};
        let expected = self.manifest_hashes.get(role).ok_or(Error::Target)?;
        let key = self.image_keys.get(role).ok_or(Error::Target)?;
        if &hash != expected {
            return Err(Error::Signature);
        }
        let sig = Signature::from_slice(signature).map_err(|_| Error::Signature)?;
        key.verify_prehash(&hash, &sig)
            .map_err(|_| Error::Signature)
    }
    /// A signed compact pair is produced from independently verified full
    /// package manifests at packaging (never from unauthenticated wire data).
    pub fn sign_compact_pair(
        &self,
        main_key: &p256::ecdsa::SigningKey,
        recovery_key: &p256::ecdsa::SigningKey,
    ) -> Result<[[u8; COMPACT_SIGNED]; 2], Error> {
        use p256::ecdsa::{signature::Signer, Signature};
        let full = self.full.as_ref().ok_or(Error::Target)?;
        if self.image_keys[0] != *main_key.verifying_key()
            || self.image_keys[1] != *recovery_key.verifying_key()
            || self.chip != "esp32c6"
            || self.layout != compact_layout()
        {
            return Err(Error::Target);
        }
        let mut out = [[0; COMPACT_SIGNED]; 2];
        for (i, (manifest, key, img)) in [
            (full.0.manifest(), main_key, self.main_image),
            (full.1.manifest(), recovery_key, self.recovery_image),
        ]
        .into_iter()
        .enumerate()
        {
            let core = manifest.core.as_ref().ok_or(Error::Target)?;
            if manifest.layout != LAYOUT
                || manifest.chip != "esp32c6"
                || manifest.cpu != "rv32imc"
                || manifest.runtime != "idf53"
                || manifest.profile_id != "full"
                || manifest.flash_min_bytes != 4 << 20
                || !manifest.components.is_empty()
                || core.abi != 1
                || core.service_abi != 1
                || img.bytes & 15 != 0
            {
                return Err(Error::Target);
            }
            let p = compact_payload(
                (i + 1) as u8,
                self.sequence,
                self.security_epoch,
                img,
                self.manifest_hashes[i],
            );
            let sig: Signature = key.sign(&p);
            out[i][..COMPACT_PAYLOAD].copy_from_slice(&p);
            out[i][COMPACT_PAYLOAD..].copy_from_slice(&sig.to_bytes());
        }
        Ok(out)
    }
    /// Device-only bounded interpretation of the independently signed
    /// compact pair. Strict v1 ABI=1, C6 full 4MiB geometry, no component
    /// changes. The base is *measured and independently signed locally*.
    /// Host must still verify the complete original JSON pair and compare
    /// the identical binding before any operation grant.
    #[allow(clippy::too_many_arguments)]
    pub fn authorize_compact(
        board: &str,
        old: Image,
        base_sequence: u64,
        base_epoch: u32,
        rights: Rights,
        main: &[u8; COMPACT_SIGNED],
        recovery: &[u8; COMPACT_SIGNED],
        mk: &VerifyingKey,
        rk: &VerifyingKey,
    ) -> Result<Self, Error> {
        use p256::ecdsa::{signature::Verifier, Signature};
        if mk == rk
            || !rights.authenticated
            || !rights.core
            || !rights.components
            || !board.strip_prefix("c6-").is_some_and(|s| {
                s.len() == 12
                    && s.bytes()
                        .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
            })
            || old.bytes == 0
            || old.bytes > compact_layout().main_bytes
            || old.sha256 == [0; 32]
        {
            return Err(Error::Target);
        }
        let parse = |role: u8,
                     b: &[u8; COMPACT_SIGNED],
                     k: &VerifyingKey|
         -> Result<(u64, u32, Image, [u8; 32]), Error> {
            let p = &b[..COMPACT_PAYLOAD];
            let s = Signature::from_slice(&b[COMPACT_PAYLOAD..]).map_err(|_| Error::Signature)?;
            k.verify(p, &s).map_err(|_| Error::Signature)?;
            let seq = u64::from_le_bytes(p[16..24].try_into().unwrap());
            let epoch = u32::from_le_bytes(p[24..28].try_into().unwrap());
            let image = Image {
                bytes: u32::from_le_bytes(p[36..40].try_into().unwrap()),
                sha256: p[40..72].try_into().unwrap(),
            };
            let hash = p[72..104].try_into().unwrap();
            if p != compact_payload(role, seq, epoch, image, hash)
                || image.bytes == 0
                || image.bytes & 15 != 0
                || image.sha256 == [0; 32]
                || hash == [0; 32]
                || seq < base_sequence
                || epoch < base_epoch
            {
                return Err(Error::Target);
            }
            Ok((seq, epoch, image, hash))
        };
        let (seq, epoch, main_image, mh) = parse(1, main, mk)?;
        let (rs, re, recovery_image, rh) = parse(2, recovery, rk)?;
        let layout = compact_layout();
        if seq != rs
            || epoch != re
            || main_image.bytes > layout.main_bytes
            || recovery_image.bytes > layout.recovery_bytes
            || (main_image.sha256 == old.sha256 && main_image != old)
            || (seq == base_sequence && (epoch != base_epoch || main_image != old))
            || recovery_image.sha256 == old.sha256
            || main_image.sha256 == recovery_image.sha256
        {
            return Err(Error::Target);
        }
        let mut h = Sha256::new();
        h.update(b"CrabLogic/transient4-v1\0");
        h.update(mh);
        h.update(rh);
        h.update(board.as_bytes());
        h.update(base_sequence.to_le_bytes());
        h.update(base_epoch.to_le_bytes());
        h.update(old.sha256);
        for v in [
            layout.main_offset,
            layout.recovery_offset,
            layout.main_bytes,
            layout.recovery_bytes,
        ] {
            h.update(v.to_le_bytes());
        }
        Ok(Self {
            full: None,
            board_id: board.into(),
            chip: "esp32c6".into(),
            base_sequence,
            base_epoch,
            sequence: seq,
            security_epoch: epoch,
            manifest_hashes: [mh, rh],
            layout,
            main_image,
            old_main_sha256: old.sha256,
            recovery_image,
            binding: h.finalize().into(),
            image_keys: [*mk, *rk],
        })
    }
    pub fn verify_images(&self, main: impl Read, recovery: impl Read) -> Result<(), Error> {
        verify_payload(main, self.main_image.bytes, &self.main_image.sha256)
            .map_err(|_| Error::Payload)?;
        verify_payload(
            recovery,
            self.recovery_image.bytes,
            &self.recovery_image.sha256,
        )
        .map_err(|_| Error::Payload)
    }
}

pub const COMPACT_PAYLOAD: usize = 128;
pub const COMPACT_SIGNED: usize = COMPACT_PAYLOAD + 64;
fn compact_layout() -> Layout {
    Layout {
        main_offset: 0x10000,
        recovery_offset: 0x270000,
        main_bytes: 0x260000,
        recovery_bytes: 0xc0000,
    }
}
fn compact_payload(
    role: u8,
    sequence: u64,
    epoch: u32,
    image: Image,
    hash: [u8; 32],
) -> [u8; COMPACT_PAYLOAD] {
    let mut b = [0; COMPACT_PAYLOAD];
    b[..8].copy_from_slice(b"TR4PKG1\0");
    b[8] = role;
    b[9] = 1; // fixed C6 rv32imc/idf53/full/4MiB policy
    b[16..24].copy_from_slice(&sequence.to_le_bytes());
    b[24..28].copy_from_slice(&epoch.to_le_bytes());
    b[28..32].copy_from_slice(&1u32.to_le_bytes());
    b[32..36].copy_from_slice(&1u32.to_le_bytes());
    b[36..40].copy_from_slice(&image.bytes.to_le_bytes());
    b[40..72].copy_from_slice(&image.sha256);
    b[72..104].copy_from_slice(&hash);
    let layout = compact_layout();
    for (i, v) in [
        layout.main_offset,
        layout.recovery_offset,
        layout.main_bytes,
        layout.recovery_bytes,
    ]
    .into_iter()
    .enumerate()
    {
        b[104 + 4 * i..108 + 4 * i].copy_from_slice(&v.to_le_bytes());
    }
    b
}
/// Digest binds the exact module-storage snapshot including metadata, not
/// network configuration, which remains in an independent device partition.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    pub bytes: u32,
    pub sha256: [u8; 32],
}
impl Backup {
    pub fn verify(&self, reader: impl Read) -> Result<(), Error> {
        verify_payload(reader, self.bytes, &self.sha256).map_err(|_| Error::Payload)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Prepared,
    BackupDurable,
    RecoveryOwned,
    RecoveryStaged,
    RecoveryReady,
    MainWriting,
    MainStaged,
    MainTrial,
    MainConfirmed,
    Handoff,
    Restoring,
    Complete,
    AbortHandoff,
    AbortRestoring,
    Aborted,
}

/// Persist in a protected independent journal, with generation floor and
/// CRC/atomicity provided by the backend. Do not deserialize from network data.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    schema: u32,
    tx: Transaction,
    revision: u32,
    binding: [u8; 32],
    backup: Backup,
    boot_id: u64,
    phase: Phase,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Proof<T> {
    pub tx: Transaction,
    pub revision: u32,
    pub value: T,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Evidence {
    // All operations are safe-maintenance/output-inhibited; persistent network
    // config/retain and actual read-back of independent external store required.
    BackupDurable(Backup),
    RecoveryOwned,
    RecoveryReadback(Image),
    RecoveryBoot {
        image: Image,
        boot_id: u64,
        confirmed: bool,
    },
    MainWriteIntent {
        image: Image,
        boot_id: u64,
        running: Slot,
        selected: Slot,
        confirmed: bool,
    },
    MainReadback(Image),
    MainTrialIntent,
    MainBoot {
        image: Image,
        boot_id: u64,
        confirmed: bool,
    },
    // If main trial fails, recovery continues the SAME transaction. Never
    // claim old-main rollback: ota_0 might be partially overwritten.
    RecoveryRetry {
        image: Image,
        boot_id: u64,
        confirmed: bool,
    },
    // Durable boot selection and no stale ota_1 executable boot eligibility.
    HandoffDurable {
        main: Image,
        backup: Backup,
        boot_id: u64,
        running: Slot,
        selected: Slot,
        confirmed: bool,
        sequence: u64,
        security_epoch: u32,
    },
    RestoreOwnership,
    RestoreReadback(Backup),
    // Proven old main is still running, selected and valid, all ota_1
    // boot eligibility removed durably, and external backup still verified.
    OldMainHandoff {
        sha256: [u8; 32],
        backup: Backup,
    },
    CancelBeforeReservation,
}

impl Journal {
    /// Caller supplies the actual durable generation floor. Begin is allowed
    /// only with a fresh transaction; same/older generations are replay.
    pub fn begin(plan: &Plan, tx: Transaction, floor: u64, backup: Backup) -> Result<Self, Error> {
        if tx.generation <= floor || tx.id == [0; 16] {
            return Err(Error::Journal);
        }
        Ok(Self {
            schema: 1,
            tx,
            revision: 0,
            binding: plan.binding,
            backup,
            boot_id: 0,
            phase: Phase::Prepared,
        })
    }
    /// Initial USB enrollment is not a completed network transfer. The trusted
    /// local installer may create the first storage checkpoint only after
    /// exact physical readback of the new layout, main and evacuated modules.
    /// No network request/transition calls this constructor.
    pub fn enroll_usb(
        plan: &Plan,
        tx: Transaction,
        measured: Image,
        migrated: Backup,
    ) -> Result<Self, Error> {
        if tx.generation != 1 || tx.id == [0; 16]
            || plan.chip() != "esp32c6" || plan.layout() != compact_layout()
            || measured != plan.main_image()
            || !plan.matches_old_main(plan.sequence(), plan.security_epoch(), &measured.sha256)
            || !(16..=crate::archive_wire::MAX_ARCHIVE).contains(&migrated.bytes)
            || migrated.sha256 == [0; 32]
        {
            return Err(Error::Journal);
        }
        Ok(Self {
            schema: 1, tx, revision: 1, binding: plan.binding(), backup: migrated,
            boot_id: 1, phase: Phase::Complete,
        })
    }

    pub fn binding(&self) -> [u8; 32] {
        self.binding
    }
    pub fn tx(&self) -> Transaction {
        self.tx
    }
    pub fn revision(&self) -> u32 {
        self.revision
    }
    pub fn boot_id(&self) -> u64 {
        self.boot_id
    }
    pub fn backup(&self) -> Backup {
        self.backup
    }
    pub fn phase(&self) -> Phase {
        self.phase
    }
    /// Strict bounded decode for trusted durable storage only. The backend
    /// must still validate CRC/atomic record and monotonic generation floor.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > 2048 {
            return Err(Error::Journal);
        }
        let journal: Self = serde_json::from_slice(bytes).map_err(|_| Error::Journal)?;
        if journal.schema != 1
            || journal.tx.generation == 0
            || journal.tx.id == [0; 16]
            || (journal.revision == 0) != (journal.phase == Phase::Prepared)
            || (matches!(
                journal.phase,
                Phase::RecoveryReady
                    | Phase::MainWriting
                    | Phase::MainStaged
                    | Phase::MainTrial
                    | Phase::MainConfirmed
                    | Phase::Handoff
                    | Phase::Restoring
                    | Phase::Complete
            ) && journal.boot_id == 0)
        {
            return Err(Error::Journal);
        }
        Ok(journal)
    }
    pub fn matches(&self, plan: &Plan) -> bool {
        self.schema == 1
            && self.binding == plan.binding
            && self.tx.generation != 0
            && self.tx.id != [0; 16]
    }
    pub fn old_main_preserved(&self) -> bool {
        matches!(
            self.phase,
            Phase::Prepared
                | Phase::BackupDurable
                | Phase::RecoveryOwned
                | Phase::RecoveryStaged
                | Phase::RecoveryReady
                | Phase::AbortHandoff
                | Phase::AbortRestoring
                | Phase::Aborted
        )
    }
    pub fn recovery_reclaimed(&self) -> bool {
        matches!(
            self.phase,
            Phase::Restoring | Phase::Complete | Phase::AbortRestoring | Phase::Aborted
        )
    }
    /// Pure transition: the caller MUST atomically CAS this next record before
    /// starting a subsequent phase. Proofs are bound to exact revision/tx and
    /// cannot replay after a transition.
    pub fn next(&self, plan: &Plan, proof: Proof<Evidence>) -> Result<Self, Error> {
        if !self.matches(plan) {
            return Err(Error::Journal);
        }
        if self.tx != proof.tx || self.revision != proof.revision {
            return Err(Error::Evidence);
        }
        use Evidence as E;
        use Phase as P;
        let mut last_boot = self.boot_id;
        let phase = match (self.phase, proof.value) {
            (P::Prepared, E::BackupDurable(b)) if b == self.backup => P::BackupDurable,
            (P::BackupDurable, E::RecoveryOwned) => P::RecoveryOwned,
            (P::RecoveryOwned, E::RecoveryReadback(i)) if i == plan.recovery_image => {
                P::RecoveryStaged
            }
            (
                P::RecoveryStaged,
                E::RecoveryBoot {
                    image,
                    boot_id,
                    confirmed: true,
                },
            ) if image == plan.recovery_image && boot_id != 0 => {
                last_boot = boot_id;
                P::RecoveryReady
            }
            (
                P::RecoveryReady,
                E::MainWriteIntent {
                    image,
                    boot_id,
                    running: Slot::B,
                    selected: Slot::B,
                    confirmed: true,
                },
            ) if image == plan.recovery_image && boot_id >= self.boot_id && boot_id != 0 => {
                // A fresh authenticated report for this exact revision may
                // observe a newer boot after reset. Equal means the same live
                // boot, not a cached/replayed report (backend authenticates).
                last_boot = boot_id;
                P::MainWriting
            }
            (P::MainWriting, E::MainReadback(i)) if i == plan.main_image => P::MainStaged,
            (P::MainStaged, E::MainTrialIntent) => P::MainTrial,
            (
                P::MainTrial,
                E::MainBoot {
                    image,
                    boot_id,
                    confirmed: true,
                },
            ) if image == plan.main_image && boot_id > self.boot_id => {
                last_boot = boot_id;
                P::MainConfirmed
            }
            (
                P::MainTrial,
                E::RecoveryRetry {
                    image,
                    boot_id,
                    confirmed: true,
                },
            ) if image == plan.recovery_image && boot_id > self.boot_id => {
                last_boot = boot_id;
                P::MainWriting
            }
            (
                P::MainConfirmed,
                E::HandoffDurable {
                    main,
                    backup,
                    boot_id,
                    running: Slot::A,
                    selected: Slot::A,
                    confirmed: true,
                    sequence,
                    security_epoch,
                },
            ) if main == plan.main_image
                && backup == self.backup
                && boot_id >= self.boot_id
                && boot_id != 0
                && sequence == plan.sequence()
                && security_epoch == plan.security_epoch() =>
            {
                last_boot = boot_id;
                P::Handoff
            }
            (P::Handoff, E::RestoreOwnership) => P::Restoring,
            (P::Restoring, E::RestoreReadback(b)) if b == self.backup => P::Complete,
            (P::Prepared, E::CancelBeforeReservation) => P::Aborted,
            (
                P::BackupDurable | P::RecoveryOwned | P::RecoveryStaged | P::RecoveryReady,
                E::OldMainHandoff { sha256, backup },
            ) if sha256 == plan.old_main_sha256 && backup == self.backup => P::AbortHandoff,
            (P::AbortHandoff, E::RestoreOwnership) => P::AbortRestoring,
            (P::AbortRestoring, E::RestoreReadback(b)) if b == self.backup => P::Aborted,
            (P::Complete | P::Aborted, _) => return Err(Error::Complete),
            _ => return Err(Error::Evidence),
        };
        Ok(Self {
            revision: self.revision.checked_add(1).ok_or(Error::Journal)?,
            phase,
            boot_id: last_boot,
            ..self.clone()
        })
    }
}
