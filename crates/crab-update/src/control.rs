//! Canonical signed device control transcript, shared by desktop and MCU.
//! Parsing checks exact framing, but the caller must independently verify
//! signatures, freshness and the actual physical boot/maintenance evidence.
use crate::{
    preflight::{Rights, Slot},
    recovery::{Backup, Evidence, Image, Phase, Proof, Transaction},
    recovery_journal::{Anchor, RecordSlot},
};
use std::io;
pub const PAYLOAD_BYTES: usize = 188;
pub const GRANT_BYTES: usize = 252;
const MAGIC: &[u8; 8] = b"TR4GRT1\0";
fn denied(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, msg)
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Current = 1,
    MainWrite = 2,
    MainStaged = 3,
    MainTrial = 4,
    SelectMain = 5,
    MainConfirm = 6,
    BackupDurable = 7,
    RecoveryOwn = 8,
    RecoveryStage = 9,
    SelectRecovery = 10,
    RecoveryConfirm = 11,
    Handoff = 12,
    RestoreOwn = 13,
    RestoreComplete = 14,
}
impl Operation {
    pub fn permitted(self, phase: Phase) -> bool {
        match self {
            Self::Current => matches!(
                phase,
                Phase::Prepared
                    | Phase::BackupDurable
                    | Phase::RecoveryOwned
                    | Phase::RecoveryStaged
                    | Phase::RecoveryReady
                    | Phase::MainWriting
                    | Phase::MainStaged
                    | Phase::MainTrial
                    | Phase::MainConfirmed
                    | Phase::Handoff
                    | Phase::Restoring
                    | Phase::Complete
            ),
            Self::MainWrite => matches!(phase, Phase::RecoveryReady | Phase::MainWriting),
            Self::MainStaged => phase == Phase::MainWriting,
            Self::MainTrial => phase == Phase::MainStaged,
            Self::SelectMain | Self::MainConfirm => phase == Phase::MainTrial,
            Self::BackupDurable => phase == Phase::Prepared,
            Self::RecoveryOwn => phase == Phase::BackupDurable,
            Self::RecoveryStage => phase == Phase::RecoveryOwned,
            Self::SelectRecovery | Self::RecoveryConfirm => phase == Phase::RecoveryStaged,
            Self::Handoff => phase == Phase::MainConfirmed,
            Self::RestoreOwn => phase == Phase::Handoff,
            Self::RestoreComplete => phase == Phase::Restoring,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    pub op: Operation,
    pub anchor: Anchor,
    pub tx_id: [u8; 16],
    pub plan_binding: [u8; 32],
    pub board_hash: [u8; 32],
    pub boot_id: u64,
    pub nonce: [u8; 32],
    pub journal_boot_id: u64,
}
impl Request {
    pub fn payload(self) -> io::Result<[u8; PAYLOAD_BYTES]> {
        let Anchor::Committed {
            slot,
            generation,
            revision,
            sha256,
        } = self.anchor
        else {
            return Err(denied("unprovisioned anchor"));
        };
        let mut b = [0; PAYLOAD_BYTES];
        b[..8].copy_from_slice(MAGIC);
        b[8] = self.op as u8;
        b[9] = match slot {
            RecordSlot::A => 1,
            RecordSlot::B => 2,
        };
        b[16..24].copy_from_slice(&generation.to_le_bytes());
        b[24..28].copy_from_slice(&revision.to_le_bytes());
        b[28..44].copy_from_slice(&self.tx_id);
        b[44..76].copy_from_slice(&sha256);
        b[76..108].copy_from_slice(&self.plan_binding);
        b[108..140].copy_from_slice(&self.board_hash);
        b[140..148].copy_from_slice(&self.boot_id.to_le_bytes());
        b[148..180].copy_from_slice(&self.nonce);
        b[180..188].copy_from_slice(&self.journal_boot_id.to_le_bytes());
        Ok(b)
    }
}

/// The authentication implementation must verify a fresh challenge-bound
/// report from the pinned device key on the authenticated channel. Merely
/// echoing a request or trusting firmware-supplied role/rights is NOT valid.
/// Prepared evidence, if present, must be independently authenticated and
/// bind the complete readback to this nonce, current anchor and operation.
#[derive(Clone, Debug)]
pub struct AuthenticatedDevice {
    pub request: Request,
    pub device_key_hash: [u8; 32],
    pub signature: [u8; 64],
    pub image: Image,
    pub running: Slot,
    pub selected: Slot,
    pub confirmed: bool,
    pub maintenance: bool,
    pub rights: Rights,
    pub prepared: Option<Prepared>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Prepared {
    pub anchor: Anchor,
    pub proof: Proof<Evidence>,
}
impl AuthenticatedDevice {
    /// Fixed domain-separated challenge-response transcript for the future
    /// device attestation provider. Device boot/measurement authority must
    /// itself be protected; a valid signature does not establish hardware truth.
    pub fn signing_bytes(&self, challenge: [u8; 32]) -> io::Result<Vec<u8>> {
        fn app_slot_id(s: Slot) -> u8 {
            match s {
                Slot::A => 1,
                Slot::B => 2,
                Slot::Legacy => 3,
            }
        }
        let mut b = Vec::with_capacity(400);
        b.extend_from_slice(b"TR4DEV1\0");
        b.extend_from_slice(&challenge);
        b.extend_from_slice(&self.request.payload()?);
        b.extend_from_slice(&self.device_key_hash);
        b.extend_from_slice(&self.image.bytes.to_le_bytes());
        b.extend_from_slice(&self.image.sha256);
        b.extend_from_slice(&[
            app_slot_id(self.running),
            app_slot_id(self.selected),
            u8::from(self.confirmed),
            u8::from(self.maintenance),
            u8::from(self.rights.authenticated),
            u8::from(self.rights.core),
            u8::from(self.rights.components),
        ]);
        match self.prepared {
            None => b.push(0),
            Some(p) => {
                b.push(1);
                let Anchor::Committed {
                    slot,
                    generation,
                    revision,
                    sha256,
                } = p.anchor
                else {
                    return Err(denied("uncommitted prepared sector"));
                };
                b.push(match slot {
                    RecordSlot::A => 1,
                    RecordSlot::B => 2,
                });
                b.extend_from_slice(&generation.to_le_bytes());
                b.extend_from_slice(&revision.to_le_bytes());
                b.extend_from_slice(&sha256);
                b.extend_from_slice(&p.proof.tx.generation.to_le_bytes());
                b.extend_from_slice(&p.proof.tx.id);
                b.extend_from_slice(&p.proof.revision.to_le_bytes());
                match p.proof.value {
                    Evidence::MainWriteIntent {
                        image,
                        boot_id,
                        running,
                        selected,
                        confirmed,
                    } => {
                        b.push(2);
                        b.extend_from_slice(&image.bytes.to_le_bytes());
                        b.extend_from_slice(&image.sha256);
                        b.extend_from_slice(&boot_id.to_le_bytes());
                        b.extend_from_slice(&[
                            match running {
                                Slot::A => 1,
                                Slot::B => 2,
                                Slot::Legacy => 3,
                            },
                            match selected {
                                Slot::A => 1,
                                Slot::B => 2,
                                Slot::Legacy => 3,
                            },
                            u8::from(confirmed),
                        ]);
                    }
                    Evidence::MainReadback(image) => {
                        b.push(3);
                        b.extend_from_slice(&image.bytes.to_le_bytes());
                        b.extend_from_slice(&image.sha256);
                    }
                    Evidence::MainTrialIntent => b.push(4),
                    Evidence::MainBoot {
                        image,
                        boot_id,
                        confirmed,
                    } => {
                        b.push(5);
                        b.extend_from_slice(&image.bytes.to_le_bytes());
                        b.extend_from_slice(&image.sha256);
                        b.extend_from_slice(&boot_id.to_le_bytes());
                        b.push(u8::from(confirmed));
                    }
                    Evidence::BackupDurable(backup) => {
                        b.push(6);
                        b.extend_from_slice(&backup.bytes.to_le_bytes());
                        b.extend_from_slice(&backup.sha256);
                    }
                    Evidence::RecoveryOwned => b.push(7),
                    Evidence::RecoveryReadback(image) => {
                        b.push(8);
                        b.extend_from_slice(&image.bytes.to_le_bytes());
                        b.extend_from_slice(&image.sha256);
                    }
                    Evidence::RecoveryBoot {
                        image,
                        boot_id,
                        confirmed,
                    } => {
                        b.push(9);
                        b.extend_from_slice(&image.bytes.to_le_bytes());
                        b.extend_from_slice(&image.sha256);
                        b.extend_from_slice(&boot_id.to_le_bytes());
                        b.push(u8::from(confirmed));
                    }
                    Evidence::HandoffDurable {
                        main,
                        backup,
                        boot_id,
                        running,
                        selected,
                        confirmed,
                        sequence,
                        security_epoch,
                    } => {
                        b.push(10);
                        b.extend_from_slice(&main.bytes.to_le_bytes());
                        b.extend_from_slice(&main.sha256);
                        b.extend_from_slice(&backup.bytes.to_le_bytes());
                        b.extend_from_slice(&backup.sha256);
                        b.extend_from_slice(&boot_id.to_le_bytes());
                        b.extend_from_slice(&[
                            app_slot_id(running),
                            app_slot_id(selected),
                            u8::from(confirmed),
                        ]);
                        b.extend_from_slice(&sequence.to_le_bytes());
                        b.extend_from_slice(&security_epoch.to_le_bytes());
                    }
                    Evidence::RestoreOwnership => b.push(11),
                    Evidence::RestoreReadback(backup) => {
                        b.push(12);
                        b.extend_from_slice(&backup.bytes.to_le_bytes());
                        b.extend_from_slice(&backup.sha256);
                    }
                    _ => return Err(denied("unsupported prepared evidence")),
                }
            }
        }
        Ok(b)
    }
}

/// The largest supported signed report (HandoffDurable), plus raw P-256
/// signature. Explicit caps keep the MCU from allocating peer-sized data.
pub const MAX_REPORT: usize = 512;
const CHALLENGE_MAGIC: &[u8; 8] = b"TR4CHL1\0";
const REPORT_MAGIC: &[u8; 8] = b"TR4PRF1\0";
const RESULT_MAGIC: &[u8; 8] = b"TR4RES1\0";
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid OTA control frame")
}
struct Parse<'a>(&'a [u8]);
impl Parse<'_> {
    fn take<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let b = self.0.get(..N).ok_or_else(invalid)?;
        self.0 = &self.0[N..];
        b.try_into().map_err(|_| invalid())
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take::<1>()?[0])
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take()?))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take()?))
    }
    fn flag(&mut self) -> io::Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid()),
        }
    }
    fn slot(&mut self) -> io::Result<Slot> {
        match self.u8()? {
            1 => Ok(Slot::A),
            2 => Ok(Slot::B),
            3 => Ok(Slot::Legacy),
            _ => Err(invalid()),
        }
    }
    fn record_slot(&mut self) -> io::Result<RecordSlot> {
        match self.u8()? {
            1 => Ok(RecordSlot::A),
            2 => Ok(RecordSlot::B),
            _ => Err(invalid()),
        }
    }
    fn anchor(&mut self) -> io::Result<Anchor> {
        Ok(Anchor::Committed {
            slot: self.record_slot()?,
            generation: self.u64()?,
            revision: self.u32()?,
            sha256: self.take()?,
        })
    }
    fn image(&mut self) -> io::Result<Image> {
        Ok(Image {
            bytes: self.u32()?,
            sha256: self.take()?,
        })
    }
    fn backup(&mut self) -> io::Result<Backup> {
        Ok(Backup {
            bytes: self.u32()?,
            sha256: self.take()?,
        })
    }
    fn eof(&self) -> io::Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(invalid())
        }
    }
}
impl Operation {
    fn decode(b: u8) -> io::Result<Self> {
        use Operation::*;
        Ok(match b {
            1 => Current,
            2 => MainWrite,
            3 => MainStaged,
            4 => MainTrial,
            5 => SelectMain,
            6 => MainConfirm,
            7 => BackupDurable,
            8 => RecoveryOwn,
            9 => RecoveryStage,
            10 => SelectRecovery,
            11 => RecoveryConfirm,
            12 => Handoff,
            13 => RestoreOwn,
            14 => RestoreComplete,
            _ => return Err(invalid()),
        })
    }
}
impl Request {
    pub fn from_payload(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() != PAYLOAD_BYTES {
            return Err(invalid());
        }
        let mut p = Parse(bytes);
        if p.take::<8>()? != *MAGIC {
            return Err(invalid());
        }
        let op = Operation::decode(p.u8()?)?;
        let slot = p.record_slot()?;
        if p.take::<6>()? != [0; 6] {
            return Err(invalid());
        }
        let generation = p.u64()?;
        let revision = p.u32()?;
        let tx_id = p.take()?;
        let sha256 = p.take()?;
        let r = Self {
            op,
            anchor: Anchor::Committed {
                slot,
                generation,
                revision,
                sha256,
            },
            tx_id,
            plan_binding: p.take()?,
            board_hash: p.take()?,
            boot_id: p.u64()?,
            nonce: p.take()?,
            journal_boot_id: p.u64()?,
        };
        p.eof()?;
        if r.payload()? != bytes
            || r.boot_id == 0
            || generation == 0
            || r.tx_id == [0; 16]
            || r.nonce == [0; 32]
        {
            return Err(invalid());
        }
        Ok(r)
    }
}
impl AuthenticatedDevice {
    pub fn decode_report(
        bytes: &[u8],
        signature: [u8; 64],
        challenge: [u8; 32],
    ) -> io::Result<Self> {
        if bytes.len() > MAX_REPORT || challenge == [0; 32] {
            return Err(invalid());
        }
        let mut p = Parse(bytes);
        if p.take::<8>()? != *b"TR4DEV1\0" || p.take::<32>()? != challenge {
            return Err(invalid());
        }
        let request = Request::from_payload(&p.take::<PAYLOAD_BYTES>()?)?;
        let device_key_hash = p.take()?;
        let image = p.image()?;
        let running = p.slot()?;
        let selected = p.slot()?;
        let confirmed = p.flag()?;
        let maintenance = p.flag()?;
        let rights = Rights {
            authenticated: p.flag()?,
            core: p.flag()?,
            components: p.flag()?,
        };
        let prepared = if p.flag()? {
            let anchor = p.anchor()?;
            let tx = Transaction {
                generation: p.u64()?,
                id: p.take()?,
            };
            let revision = p.u32()?;
            let value = match p.u8()? {
                2 => Evidence::MainWriteIntent {
                    image: p.image()?,
                    boot_id: p.u64()?,
                    running: p.slot()?,
                    selected: p.slot()?,
                    confirmed: p.flag()?,
                },
                3 => Evidence::MainReadback(p.image()?),
                4 => Evidence::MainTrialIntent,
                5 => Evidence::MainBoot {
                    image: p.image()?,
                    boot_id: p.u64()?,
                    confirmed: p.flag()?,
                },
                6 => Evidence::BackupDurable(p.backup()?),
                7 => Evidence::RecoveryOwned,
                8 => Evidence::RecoveryReadback(p.image()?),
                9 => Evidence::RecoveryBoot {
                    image: p.image()?,
                    boot_id: p.u64()?,
                    confirmed: p.flag()?,
                },
                10 => Evidence::HandoffDurable {
                    main: p.image()?,
                    backup: p.backup()?,
                    boot_id: p.u64()?,
                    running: p.slot()?,
                    selected: p.slot()?,
                    confirmed: p.flag()?,
                    sequence: p.u64()?,
                    security_epoch: p.u32()?,
                },
                11 => Evidence::RestoreOwnership,
                12 => Evidence::RestoreReadback(p.backup()?),
                _ => return Err(invalid()),
            };
            Some(Prepared {
                anchor,
                proof: Proof {
                    tx,
                    revision,
                    value,
                },
            })
        } else {
            None
        };
        p.eof()?;
        let report = Self {
            request,
            device_key_hash,
            signature,
            image,
            running,
            selected,
            confirmed,
            maintenance,
            rights,
            prepared,
        };
        if report.signing_bytes(challenge)? != bytes {
            return Err(invalid());
        }
        Ok(report)
    }
}

/// Transport is already mutually authenticated. The challenge, signed
/// transcript and returned signed result are explicit, bounded frames.
/// No authority grant may be inferred from EOF or an unsigned status.
/// Explicit operation routing within the already authenticated TLS stream.
/// The authority still checks signed request, exact phase and operation;
/// changing routing can never create a new right or bypass a journal CAS.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Purpose {
    Grant = 1,
    Advance = 2,
    MainImage = 3,
    RecoveryImage = 4,
    Archive = 5,
    Completion = 6,
    Next = 7,
}
impl Purpose {
    pub const fn bytes(self) -> [u8; 9] {
        let mut out = *b"TR4SES1\0\0";
        out[8] = self as u8;
        out
    }
    pub fn from_bytes(b: [u8; 9]) -> io::Result<Self> {
        if &b[..8] != b"TR4SES1\0" {
            return Err(invalid());
        }
        Ok(match b[8] {
            1 => Self::Grant,
            2 => Self::Advance,
            3 => Self::MainImage,
            4 => Self::RecoveryImage,
            5 => Self::Archive,
            6 => Self::Completion,
            7 => Self::Next,
            _ => return Err(invalid()),
        })
    }
}
pub mod wire {
    use super::*;
    use std::io::{Read, Write};
    pub const MAX_RESULT: usize = crate::local_completion::RECEIPT_BYTES;
    pub fn send_route(w: &mut impl Write, purpose: Purpose, req: Request) -> io::Result<()> {
        w.write_all(&purpose.bytes())?;
        send_request(w, req)
    }
    pub fn send_request(w: &mut impl Write, req: Request) -> io::Result<()> {
        w.write_all(&req.payload()?)?;
        w.flush()
    }
    pub fn read_request(r: &mut impl Read) -> io::Result<Request> {
        let mut b = [0; PAYLOAD_BYTES];
        r.read_exact(&mut b)?;
        Request::from_payload(&b)
    }
    pub fn send_challenge(w: &mut impl Write, challenge: [u8; 32], next: bool) -> io::Result<()> {
        if challenge == [0; 32] {
            return Err(invalid());
        }
        w.write_all(CHALLENGE_MAGIC)?;
        w.write_all(&[u8::from(next)])?;
        w.write_all(&challenge)?;
        w.flush()
    }
    pub fn read_challenge(r: &mut impl Read) -> io::Result<([u8; 32], bool)> {
        let mut b = [0; 41];
        r.read_exact(&mut b)?;
        let mut p = Parse(&b);
        if p.take::<8>()? != *CHALLENGE_MAGIC {
            return Err(invalid());
        }
        let next = p.flag()?;
        let c = p.take()?;
        if c == [0; 32] {
            return Err(invalid());
        }
        Ok((c, next))
    }
    pub fn send_report(
        w: &mut impl Write,
        report: &AuthenticatedDevice,
        challenge: [u8; 32],
        next: Option<[u8; 64]>,
    ) -> io::Result<()> {
        let b = report.signing_bytes(challenge)?;
        if b.len() > MAX_REPORT {
            return Err(invalid());
        }
        w.write_all(REPORT_MAGIC)?;
        w.write_all(&(b.len() as u16).to_le_bytes())?;
        w.write_all(&b)?;
        w.write_all(&report.signature)?;
        if let Some(sig) = next {
            w.write_all(&sig)?;
        }
        w.flush()
    }
    pub fn read_report(
        r: &mut impl Read,
        challenge: [u8; 32],
        next: bool,
    ) -> io::Result<(AuthenticatedDevice, Option<[u8; 64]>)> {
        let mut h = [0; 10];
        r.read_exact(&mut h)?;
        if &h[..8] != REPORT_MAGIC {
            return Err(invalid());
        }
        let n = u16::from_le_bytes(h[8..].try_into().map_err(|_| invalid())?) as usize;
        if n == 0 || n > MAX_REPORT {
            return Err(invalid());
        }
        let mut bytes = vec![0; n];
        r.read_exact(&mut bytes)?;
        let mut sig = [0; 64];
        r.read_exact(&mut sig)?;
        let report = AuthenticatedDevice::decode_report(&bytes, sig, challenge)?;
        let next_sig = if next {
            r.read_exact(&mut sig)?;
            Some(sig)
        } else {
            None
        };
        Ok((report, next_sig))
    }
    pub fn send_result(w: &mut impl Write, signed: &[u8]) -> io::Result<()> {
        if signed.len() > MAX_RESULT || signed.is_empty() {
            return Err(invalid());
        }
        w.write_all(RESULT_MAGIC)?;
        w.write_all(&(signed.len() as u16).to_le_bytes())?;
        w.write_all(signed)?;
        w.flush()
    }
    pub fn read_result_prefix(r: &mut impl Read, expected: usize) -> io::Result<Vec<u8>> {
        let mut h = [0; 10];
        r.read_exact(&mut h)?;
        if &h[..8] != RESULT_MAGIC
            || expected == 0
            || expected > MAX_RESULT
            || u16::from_le_bytes(h[8..].try_into().map_err(|_| invalid())?) as usize != expected
        {
            return Err(invalid());
        }
        let mut bytes = vec![0; expected];
        r.read_exact(&mut bytes)?;
        Ok(bytes)
    }
    pub fn read_result(r: &mut impl Read, expected: usize) -> io::Result<Vec<u8>> {
        let bytes = read_result_prefix(r, expected)?;
        if r.read(&mut [0; 1])? != 0 {
            return Err(invalid());
        }
        Ok(bytes)
    }
}

pub const COMMIT_PAYLOAD: usize = 96;
pub const COMMIT_BYTES: usize = COMMIT_PAYLOAD + 64;
/// Signed acknowledgement of the exact host CAS. Never an erase or write
/// grant. A peer can locally publish the inactive journal only after this
/// result verifies; on unknown CAS it must reconcile with fresh Current.
pub fn commit_payload(request: Request, successor: Anchor) -> io::Result<[u8; COMMIT_PAYLOAD]> {
    use sha2::{Digest, Sha256};
    let Anchor::Committed {
        slot,
        generation,
        revision,
        sha256,
    } = successor
    else {
        return Err(invalid());
    };
    let Anchor::Committed {
        slot: prior_slot,
        generation: prior_generation,
        revision: prior_revision,
        ..
    } = request.anchor
    else {
        return Err(invalid());
    };
    if slot == prior_slot
        || !((generation == prior_generation && prior_revision.checked_add(1) == Some(revision))
            || (prior_generation.checked_add(1) == Some(generation) && revision == 0))
    {
        return Err(invalid());
    }
    let mut b = [0; COMMIT_PAYLOAD];
    b[..8].copy_from_slice(b"TR4ACK1\0");
    b[8..40].copy_from_slice(&Sha256::digest(request.payload()?));
    b[40] = match slot {
        RecordSlot::A => 1,
        RecordSlot::B => 2,
    };
    b[48..56].copy_from_slice(&generation.to_le_bytes());
    b[56..60].copy_from_slice(&revision.to_le_bytes());
    b[64..96].copy_from_slice(&sha256);
    Ok(b)
}
pub fn verify_commit(
    bytes: &[u8],
    key: &p256::ecdsa::VerifyingKey,
    request: Request,
    successor: Anchor,
) -> io::Result<()> {
    use p256::ecdsa::{signature::Verifier, Signature};
    if bytes.len() != COMMIT_BYTES || bytes[..COMMIT_PAYLOAD] != commit_payload(request, successor)?
    {
        return Err(invalid());
    }
    let sig = Signature::from_slice(&bytes[COMMIT_PAYLOAD..]).map_err(|_| invalid())?;
    key.verify(&bytes[..COMMIT_PAYLOAD], &sig)
        .map_err(|_| denied("invalid authority commit signature"))
}

/// The platform supplies an explicitly provisioned device signing key.
/// The report must come from measured boot and actual quiescence. This
/// helper does not establish that physical truth by itself.
pub fn sign_report(
    report: &mut AuthenticatedDevice,
    challenge: [u8; 32],
    key: &p256::ecdsa::SigningKey,
) -> io::Result<()> {
    use p256::ecdsa::{signature::Signer, Signature};
    use sha2::{Digest, Sha256};
    report.device_key_hash =
        Sha256::digest(key.verifying_key().to_encoded_point(false).as_bytes()).into();
    let signature: Signature = key.sign(&report.signing_bytes(challenge)?);
    report.signature = signature.to_bytes().into();
    Ok(())
}
pub use p256::ecdsa::SigningKey as DeviceSigningKey;

pub fn sign_next(
    report: &AuthenticatedDevice,
    challenge: [u8; 32],
    intent: crate::next_transaction::NextIntent,
    key: &DeviceSigningKey,
) -> io::Result<[u8; 64]> {
    use p256::ecdsa::{signature::Signer, Signature};
    let b = intent
        .signing_bytes(&report.signing_bytes(challenge)?)
        .map_err(io::Error::other)?;
    let s: Signature = key.sign(&b);
    Ok(s.to_bytes().into())
}

/// Exact operation-specific grant, not a phase-commit acknowledgement.
/// Caller supplies fresh unique request nonce, independent pinned key and
/// checks actual physical observations before the destructive side effect.
pub fn verify_grant(
    bytes: &[u8],
    key: &p256::ecdsa::VerifyingKey,
    request: Request,
) -> io::Result<()> {
    use p256::ecdsa::{signature::Verifier, Signature};
    let payload = request.payload()?;
    if bytes.len() != GRANT_BYTES || bytes[..PAYLOAD_BYTES] != payload {
        return Err(invalid());
    }
    let sig = Signature::from_slice(&bytes[PAYLOAD_BYTES..]).map_err(|_| invalid())?;
    key.verify(&payload, &sig)
        .map_err(|_| denied("invalid operation grant"))
}
