use crab_update::{
    preflight::{Rights, Slot},
    recovery::{Evidence, Image, Proof, Transaction},
    recovery_journal::{Anchor, RecordSlot},
};
use crab_update_host::transient_authority::{AuthenticatedDevice, Operation, Prepared, Request};
use std::io;

pub const HELLO_BYTES: usize = 204;
#[cfg(test)]
pub const CHALLENGE_BYTES: usize = 96;
pub const ACK_PAYLOAD: usize = 281;
pub const ACK_BYTES: usize = 345;
pub const REPORT_MAX: usize = 473;
pub const BODY_CURRENT: usize = 304;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Grant = 1,
    Advance = 2,
    Transfer = 3,
    RecoveryTransfer = 4,
    BackupUpload = 5,
    RestoreTransfer = 6,
}
pub fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}
fn array<const N: usize>(b: &[u8], offset: usize) -> io::Result<[u8; N]> {
    b.get(offset..offset + N)
        .ok_or_else(|| invalid("truncated field"))?
        .try_into()
        .map_err(|_| invalid("field size"))
}
fn u64le(b: &[u8], o: usize) -> io::Result<u64> {
    Ok(u64::from_le_bytes(array(b, o)?))
}
fn u32le(b: &[u8], o: usize) -> io::Result<u32> {
    Ok(u32::from_le_bytes(array(b, o)?))
}
fn record_slot(x: u8) -> io::Result<RecordSlot> {
    match x {
        1 => Ok(RecordSlot::A),
        2 => Ok(RecordSlot::B),
        _ => Err(invalid("record slot")),
    }
}
fn app_slot(x: u8) -> io::Result<Slot> {
    match x {
        1 => Ok(Slot::A),
        2 => Ok(Slot::B),
        3 => Ok(Slot::Legacy),
        _ => Err(invalid("app slot")),
    }
}
fn boolean(x: u8) -> io::Result<bool> {
    match x {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(invalid("noncanonical bool")),
    }
}
fn operation(x: u8) -> io::Result<Operation> {
    match x {
        1 => Ok(Operation::Current),
        2 => Ok(Operation::MainWrite),
        3 => Ok(Operation::MainStaged),
        4 => Ok(Operation::MainTrial),
        5 => Ok(Operation::SelectMain),
        6 => Ok(Operation::MainConfirm),
        7 => Ok(Operation::BackupDurable),
        8 => Ok(Operation::RecoveryOwn),
        9 => Ok(Operation::RecoveryStage),
        10 => Ok(Operation::SelectRecovery),
        11 => Ok(Operation::RecoveryConfirm),
        12 => Ok(Operation::Handoff),
        13 => Ok(Operation::RestoreOwn),
        14 => Ok(Operation::RestoreComplete),
        _ => Err(invalid("unknown op")),
    }
}
pub fn parse_request(b: &[u8]) -> io::Result<Request> {
    if b.len() != 188 || &b[..8] != b"TR4GRT1\0" || b[10..16] != [0; 6] {
        return Err(invalid("invalid request"));
    }
    let r = Request {
        op: operation(b[8])?,
        anchor: Anchor::Committed {
            slot: record_slot(b[9])?,
            generation: u64le(b, 16)?,
            revision: u32le(b, 24)?,
            sha256: array(b, 44)?,
        },
        tx_id: array(b, 28)?,
        plan_binding: array(b, 76)?,
        board_hash: array(b, 108)?,
        boot_id: u64le(b, 140)?,
        nonce: array(b, 148)?,
        journal_boot_id: u64le(b, 180)?,
    };
    if r.payload()?.as_slice() != b {
        return Err(invalid("noncanonical request"));
    }
    Ok(r)
}
pub fn parse_hello(b: &[u8; HELLO_BYTES]) -> io::Result<(Mode, Request)> {
    if &b[..8] != b"TR4LAB1\0" || b[9..16] != [0; 7] {
        return Err(invalid("invalid hello"));
    }
    let mode = match b[8] {
        1 => Mode::Grant,
        2 => Mode::Advance,
        3 => Mode::Transfer,
        4 => Mode::RecoveryTransfer,
        5 => Mode::BackupUpload,
        6 => Mode::RestoreTransfer,
        _ => return Err(invalid("invalid mode")),
    };
    let r = parse_request(&b[16..])?;
    if (mode == Mode::Transfer && r.op != Operation::Current)
        || (mode == Mode::RecoveryTransfer && r.op != Operation::RecoveryStage)
        || (mode == Mode::BackupUpload && r.op != Operation::BackupDurable)
        || (mode == Mode::RestoreTransfer && r.op != Operation::RestoreComplete)
        || (mode == Mode::Advance
            && !matches!(
                r.op,
                Operation::MainWrite
                    | Operation::MainStaged
                    | Operation::MainTrial
                    | Operation::MainConfirm
                    | Operation::BackupDurable
                    | Operation::RecoveryOwn
                    | Operation::RecoveryStage
                    | Operation::RecoveryConfirm
                    | Operation::Handoff
                    | Operation::RestoreOwn
                    | Operation::RestoreComplete
            ))
    {
        return Err(invalid("operation/mode mismatch"));
    }
    Ok((mode, r))
}
#[cfg(test)]
pub fn hello(mode: Mode, r: Request) -> [u8; HELLO_BYTES] {
    let mut b = [0; HELLO_BYTES];
    b[..8].copy_from_slice(b"TR4LAB1\0");
    b[8] = mode as u8;
    b[16..].copy_from_slice(&r.payload().unwrap());
    b
}
pub fn challenge_payload(hello: &[u8; HELLO_BYTES], challenge: &[u8; 32]) -> [u8; 244] {
    let mut b = [0; 244];
    b[..8].copy_from_slice(b"TR4HOST1");
    b[8..212].copy_from_slice(hello);
    b[212..].copy_from_slice(challenge);
    b
}
pub fn parse_report(
    b: &[u8],
    sig: [u8; 64],
    r: Request,
    challenge: [u8; 32],
    mode: Mode,
) -> io::Result<AuthenticatedDevice> {
    let len = match (mode, r.op) {
        (Mode::Advance, Operation::MainWrite) => 425,
        (Mode::Advance, Operation::MainStaged) => 414,
        (Mode::Advance, Operation::MainTrial) => 378,
        (Mode::Advance, Operation::MainConfirm | Operation::RecoveryConfirm) => 423,
        (Mode::Advance, Operation::BackupDurable | Operation::RecoveryStage) => 414,
        (Mode::Advance, Operation::RecoveryOwn | Operation::RestoreOwn) => 378,
        (Mode::Advance, Operation::Handoff) => 473,
        (Mode::Advance, Operation::RestoreComplete) => 414,
        (Mode::Advance, _) => return Err(invalid("bad advance op")),
        _ => BODY_CURRENT,
    };
    if b.len() != len
        || &b[..8] != b"TR4DEV1\0"
        || b[8..40] != challenge
        || b[40..228] != r.payload()?
    {
        return Err(invalid("invalid report/challenge/hello binding"));
    }
    let prep = match b[303] {
        0 if mode != Mode::Advance => None,
        1 if mode == Mode::Advance => {
            let value = match b[377] {
                2 if r.op == Operation::MainWrite => Evidence::MainWriteIntent {
                    image: Image {
                        bytes: u32le(b, 378)?,
                        sha256: array(b, 382)?,
                    },
                    boot_id: u64le(b, 414)?,
                    running: app_slot(b[422])?,
                    selected: app_slot(b[423])?,
                    confirmed: boolean(b[424])?,
                },
                3 if r.op == Operation::MainStaged => Evidence::MainReadback(Image {
                    bytes: u32le(b, 378)?,
                    sha256: array(b, 382)?,
                }),
                4 if r.op == Operation::MainTrial => Evidence::MainTrialIntent,
                5 if r.op == Operation::MainConfirm => Evidence::MainBoot {
                    image: Image {
                        bytes: u32le(b, 378)?,
                        sha256: array(b, 382)?,
                    },
                    boot_id: u64le(b, 414)?,
                    confirmed: boolean(b[422])?,
                },
                6 if r.op == Operation::BackupDurable => {
                    Evidence::BackupDurable(crab_update::recovery::Backup {
                        bytes: u32le(b, 378)?,
                        sha256: array(b, 382)?,
                    })
                }
                7 if r.op == Operation::RecoveryOwn => Evidence::RecoveryOwned,
                8 if r.op == Operation::RecoveryStage => Evidence::RecoveryReadback(Image {
                    bytes: u32le(b, 378)?,
                    sha256: array(b, 382)?,
                }),
                9 if r.op == Operation::RecoveryConfirm => Evidence::RecoveryBoot {
                    image: Image {
                        bytes: u32le(b, 378)?,
                        sha256: array(b, 382)?,
                    },
                    boot_id: u64le(b, 414)?,
                    confirmed: boolean(b[422])?,
                },
                10 if r.op == Operation::Handoff => Evidence::HandoffDurable {
                    main: Image {
                        bytes: u32le(b, 378)?,
                        sha256: array(b, 382)?,
                    },
                    backup: crab_update::recovery::Backup {
                        bytes: u32le(b, 414)?,
                        sha256: array(b, 418)?,
                    },
                    boot_id: u64le(b, 450)?,
                    running: app_slot(b[458])?,
                    selected: app_slot(b[459])?,
                    confirmed: boolean(b[460])?,
                    sequence: u64le(b, 461)?,
                    security_epoch: u32le(b, 469)?,
                },
                11 if r.op == Operation::RestoreOwn => Evidence::RestoreOwnership,
                12 if r.op == Operation::RestoreComplete => {
                    Evidence::RestoreReadback(crab_update::recovery::Backup {
                        bytes: u32le(b, 378)?,
                        sha256: array(b, 382)?,
                    })
                }
                _ => return Err(invalid("unexpected evidence")),
            };
            Some(Prepared {
                anchor: Anchor::Committed {
                    slot: record_slot(b[304])?,
                    generation: u64le(b, 305)?,
                    revision: u32le(b, 313)?,
                    sha256: array(b, 317)?,
                },
                proof: Proof {
                    tx: Transaction {
                        generation: u64le(b, 349)?,
                        id: array(b, 357)?,
                    },
                    revision: u32le(b, 373)?,
                    value,
                },
            })
        }
        _ => return Err(invalid("prepared flag")),
    };
    let a = AuthenticatedDevice {
        request: r,
        device_key_hash: array(b, 228)?,
        signature: sig,
        image: Image {
            bytes: u32le(b, 260)?,
            sha256: array(b, 264)?,
        },
        running: app_slot(b[296])?,
        selected: app_slot(b[297])?,
        confirmed: boolean(b[298])?,
        maintenance: boolean(b[299])?,
        rights: Rights {
            authenticated: boolean(b[300])?,
            core: boolean(b[301])?,
            components: boolean(b[302])?,
        },
        prepared: prep,
    };
    if a.signing_bytes(challenge)?.as_slice() != b {
        return Err(invalid("noncanonical report"));
    }
    Ok(a)
}
pub fn ack_payload(
    r: Request,
    challenge: [u8; 32],
    anchor: Anchor,
    journal_boot: u64,
) -> io::Result<[u8; ACK_PAYLOAD]> {
    let Anchor::Committed {
        slot,
        generation,
        revision,
        sha256,
    } = anchor
    else {
        return Err(invalid("empty CAS anchor"));
    };
    let mut b = [0; ACK_PAYLOAD];
    b[..8].copy_from_slice(b"TR4CAS1\0");
    b[8..196].copy_from_slice(&r.payload()?);
    b[196..228].copy_from_slice(&challenge);
    b[228] = match slot {
        RecordSlot::A => 1,
        RecordSlot::B => 2,
    };
    b[229..237].copy_from_slice(&generation.to_le_bytes());
    b[237..241].copy_from_slice(&revision.to_le_bytes());
    b[241..273].copy_from_slice(&sha256);
    b[273..281].copy_from_slice(&journal_boot.to_le_bytes());
    Ok(b)
}
