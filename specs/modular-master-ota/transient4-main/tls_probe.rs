//! Actual bounded ESP-IDF mTLS CRBS device transport; linked only in the
//! isolated nondeployable image. No endpoint or credentials are embedded.
//! Runtime must provision trusted host/CA/device credentials, verify
//! Current, hold the exclusive quiesced storage lease and keep Wi-Fi alive.
use crab_master_rs::storage::{
    extents::{
        archive::{Reader, Sink, Source},
        Authority, ExtentStorage, Layout, ReclaimStep, Restore, Role,
    },
    Flash,
};
use crab_update::{
    archive_wire::{ArchiveStream, Download, Upload},
    lease_receipt::{current_payload, PAYLOAD_BYTES},
    recovery::{Backup, Journal, Phase, Plan},
    recovery_journal::Anchor,
};
use esp_idf_svc::sys as s;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};

fn denied() -> io::Error {
    io::Error::other("C6 TLS archive refused")
}

pub use crate::board::ota_tls::{Endpoint, SdkTls};

struct HashSink(Sha256);
impl Sink for HashSink {
    fn write_all(&mut self, b: &[u8]) -> bool {
        self.0.update(b);
        true
    }
}
/// First measurement under the existing exclusive (quiesced) lease; repeat
/// after transitioning to Prepared and opening a fresh read-only snapshot.
#[inline(never)]
pub fn measure<P: Flash, L: Flash, A: Authority>(
    store: &ExtentStorage<P, L, A>,
) -> io::Result<Backup> {
    let mut sink = HashSink(Sha256::new());
    let bytes = store.write_archive(&mut sink).map_err(|_| denied())?;
    Ok(Backup {
        bytes: u32::try_from(bytes).map_err(|_| denied())?,
        sha256: sink.0.finalize().into(),
    })
}

struct UploadSink(Upload<SdkTls>);
impl Sink for UploadSink {
    fn write_all(&mut self, b: &[u8]) -> bool {
        self.0.write_all(b).is_ok()
    }
}
struct DownloadSource(Download<SdkTls>);
impl Source for DownloadSource {
    fn read_exact(&mut self, b: &mut [u8]) -> bool {
        self.0.read_exact(b).is_ok()
    }
    fn eof(&mut self) -> bool {
        self.0.finish().is_ok()
    }
}

fn request<P: Flash, L: Flash, A: Authority>(
    store: &ExtentStorage<P, L, A>,
    plan: &Plan,
    journal: &Journal,
    anchor: Anchor,
    nonce: [u8; 32],
    role: Role,
) -> io::Result<[u8; PAYLOAD_BYTES]> {
    let stamp = store.stamp();
    let phase = match role {
        Role::Snapshot => Phase::Prepared,
        Role::Restore => Phase::Restoring,
        Role::Storage => return Err(denied()),
    };
    if stamp.role != role
        || stamp.generation != journal.tx().generation
        || stamp.transaction != journal.tx().id
        || stamp.revision != journal.revision()
        || journal.phase() != phase
    {
        return Err(denied());
    }
    current_payload(plan, journal, anchor, stamp.boot_id, nonce).map_err(io::Error::other)
}

/// The same physical snapshot must hash to the journal backup before and
/// throughout transfer. No flash reservation is permitted on byte ACK.
#[inline(never)]
pub fn upload<P: Flash, L: Flash, A: Authority>(
    e: &Endpoint<'_>,
    store: &ExtentStorage<P, L, A>,
    plan: &Plan,
    journal: &Journal,
    anchor: Anchor,
    nonce: [u8; 32],
) -> io::Result<()> {
    let req = request(store, plan, journal, anchor, nonce, Role::Snapshot)?;
    if measure(store)? != journal.backup() {
        return Err(denied());
    }
    let mut sink = UploadSink(Upload::begin(SdkTls::connect(e)?, &req, journal.backup())?);
    if store.write_archive(&mut sink).map_err(|_| denied())? != journal.backup().bytes as usize {
        return Err(denied());
    }
    sink.0.finish()
}

/// Validate the entire independently saved archive before any restore
/// writes, then use a second fresh authorized Current request for replay.
pub struct VerifiedDownload {
    request: [u8; PAYLOAD_BYTES],
    backup: Backup,
}
#[inline(never)]
pub fn verify_download<P: Flash, L: Flash, A: Authority>(
    e: &Endpoint<'_>,
    store: &ExtentStorage<P, L, A>,
    plan: &Plan,
    journal: &Journal,
    anchor: Anchor,
    nonce: [u8; 32],
) -> io::Result<VerifiedDownload> {
    let req = request(store, plan, journal, anchor, nonce, Role::Restore)?;
    let source = DownloadSource(Download::begin(
        SdkTls::connect(e)?,
        &req,
        journal.backup(),
    )?);
    let mut reader = Reader::open(source, Layout::transient4("esp32c6").ok_or_else(denied)?)
        .map_err(|_| denied())?;
    let mut scratch = [0; 1024];
    while reader.next_entry().map_err(|_| denied())?.is_some() {
        while reader.read_body(&mut scratch).map_err(|_| denied())? != 0 {}
    }
    reader.finish().map_err(|_| denied())?;
    Ok(VerifiedDownload {
        request: req,
        backup: journal.backup(),
    })
}

/// Under Restoring, already-present records may be skipped only after
/// exact metadata/body checks; interrupted reservations are reclaimed
/// header-last. No output/module runs until final readback + authority CAS.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
pub fn restore<P: Flash, L: Flash, A: Authority>(
    e: &Endpoint<'_>,
    store: &mut ExtentStorage<P, L, A>,
    plan: &Plan,
    journal: &Journal,
    anchor: Anchor,
    nonce: [u8; 32],
    verified: VerifiedDownload,
) -> io::Result<Backup> {
    let req = request(store, plan, journal, anchor, nonce, Role::Restore)?;
    if verified.backup != journal.backup()
        || verified.request[..148] != req[..148]
        || verified.request[180..] != req[180..]
        || verified.request[148..180] == req[148..180]
    {
        return Err(denied());
    }
    let source = DownloadSource(Download::begin(SdkTls::connect(e)?, &req, verified.backup)?);
    let mut reader = Reader::open(source, Layout::transient4("esp32c6").ok_or_else(denied)?)
        .map_err(|_| denied())?;
    // The full first pass was verified, and this second request is bound
    // to the same journal/boot/hash. Reclaim only recognized abandoned
    // extents; actual authority must also hold the exclusive flash lock.
    let result = (|| {
        while store.reclaim_abandoned_next().map_err(|_| denied())? != ReclaimStep::Idle {}
        let mut scratch = [0; 1024];
        while let Some(entry) = reader.next_entry().map_err(|_| denied())? {
            let reserved = store.begin_restore(&entry).map_err(|_| denied())? == Restore::Reserved;
            if reserved {
                while store.erase_next().map_err(|_| denied())? {}
            }
            loop {
                let n = reader.read_body(&mut scratch).map_err(|_| denied())?;
                if n == 0 {
                    break;
                }
                if reserved {
                    store.write_next(&scratch[..n]).map_err(|_| denied())?;
                }
            }
            if reserved {
                store.commit().map_err(|_| denied())?;
            }
        }
        reader.finish().map_err(|_| denied())?;
        let readback = measure(store)?;
        if readback != verified.backup {
            return Err(denied());
        }
        Ok(readback)
    })();
    if result.is_err() {
        let _ = store.abandon_pending();
    }
    result
}
