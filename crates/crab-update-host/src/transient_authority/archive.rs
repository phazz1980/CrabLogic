//! Pinned mTLS archive transfer. The host authority chooses the exact
//! transaction and phase before reading any archive bytes. No network
//! listener or provisioned credentials are created by this module.
use super::{archive_format, denied, file, Request, State};
use crate::direct::{Identity, ServerTls};
use crab_update::recovery::{Backup, Phase, Plan};
use rustls::{ServerConnection, StreamOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    net::TcpStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub use crab_update::archive_wire::{ack, Direction, ACK_BYTES, HEADER_BYTES, MAX_ARCHIVE};

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "archive stream mismatch")
}

/// Match the shared device wire encoding using the independent authority
/// request, not the incoming bytes.
pub fn header(
    direction: Direction,
    request: Request,
    backup: Backup,
) -> io::Result<[u8; HEADER_BYTES]> {
    if request.op != super::Operation::Current {
        return Err(invalid());
    }
    crab_update::archive_wire::header(direction, &request.payload()?, backup)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(&mut s, "{b:02x}").expect("String writes cannot fail");
    }
    s
}

/// One lock per independently protected private archive directory. This is
/// local storage, not a physical anti-rollback provider. No lab-mode store
/// may authorize a production BackupDurable CAS.
struct DirectoryArchive {
    root: PathBuf,
    _lock: File,
    durability: file::Durability,
}
impl DirectoryArchive {
    /// Caller provisions permissions and a trusted local directory. Does
    /// not create a directory, follow symlinks, or silently relax sync.
    fn open(root: &Path, durability: file::Durability) -> io::Result<Self> {
        file::directory(root)?;
        let root = fs::canonicalize(root)?;
        file::sync_directory(&root, durability)?;
        let path = root.join("archive.lock");
        let lock = match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                file::regular(&path)?;
                OpenOptions::new().read(true).write(true).open(&path)?
            }
            Err(e) => return Err(e),
        };
        lock.try_lock()?;
        lock.sync_all()?;
        file::sync_directory(&root, durability)?;
        Ok(Self {
            root,
            _lock: lock,
            durability,
        })
    }

    fn path(&self, plan: &Plan, state: &State) -> PathBuf {
        // Only fixed numeric/hex names, no untrusted path fragments.
        self.root.join(format!(
            "{}-{}-{}-{}.crbs",
            hex(&state.board_hash),
            state.journal.tx().generation,
            hex(&state.journal.tx().id),
            hex(&plan.binding())
        ))
    }

    fn check(&self, f: &mut File, backup: Backup) -> io::Result<()> {
        if !(16..=MAX_ARCHIVE).contains(&backup.bytes)
            || f.metadata()?.len() != u64::from(backup.bytes)
        {
            return Err(invalid());
        }
        f.rewind()?;
        backup.verify(&mut *f).map_err(io::Error::other)?;
        f.rewind()?;
        archive_format::validate(&mut *f, backup.bytes)?;
        f.rewind()?;
        f.sync_all()
    }

    fn verified(&self, plan: &Plan, state: &State) -> io::Result<File> {
        let path = self.path(plan, state);
        file::regular(&path)?;
        let mut f = OpenOptions::new().read(true).write(true).open(path)?;
        self.check(&mut f, state.journal.backup())?;
        file::sync_directory(&self.root, self.durability)?;
        Ok(f)
    }

    pub(super) fn require_protected(&self, plan: &Plan, state: &State) -> io::Result<()> {
        if self.durability != file::Durability::DirectorySync {
            return Err(denied(
                "lab archive durability does not authorize production OTA",
            ));
        }
        self.verified(plan, state)?;
        Ok(())
    }

    fn receive(&self, plan: &Plan, state: &State, input: &mut impl Read) -> io::Result<()> {
        let dest = self.path(plan, state);
        let temp = dest.with_extension("part");
        file::remove_stale_temp(&temp)?;
        let result = (|| {
            let backup = state.journal.backup();
            let mut f = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&temp)?;
            let n = io::copy(&mut input.take(u64::from(backup.bytes)), &mut f)?;
            if n != u64::from(backup.bytes) || input.read(&mut [0u8; 1])? != 0 {
                return Err(invalid());
            }
            f.sync_all()?;
            self.check(&mut f, backup)?;
            drop(f);
            // Never replace a previously published backup, even corrupted.
            // A retry must send the same authenticated body and pass readback.
            match fs::symlink_metadata(&dest) {
                Ok(_) => {
                    self.verified(plan, state)?;
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    // Same volume, no overwriting. Hard link publishes
                    // atomically without replacing any pre-existing name.
                    fs::hard_link(&temp, &dest)?;
                    file::sync_directory(&self.root, self.durability)?;
                    self.verified(plan, state)?;
                }
                Err(e) => return Err(e),
            }
            Ok(())
        })();
        // Keep published file on an unknown durability outcome; next retry
        // must read it back and successfully sync again. No delete/recreate.
        let cleanup = file::remove_stale_temp(&temp);
        result.and(cleanup)
    }
}

enum Backend {
    Directory(DirectoryArchive),
    #[cfg(windows)]
    Windows(super::windows_sqlite::WindowsArchive),
}
/// A transaction-bound archive backend; only actual supported durable
/// implementations can authorize the protected path.
pub struct ArchiveStore {
    backend: Backend,
}
impl ArchiveStore {
    pub fn open(root: &Path, durability: file::Durability) -> io::Result<Self> {
        Ok(Self {
            backend: Backend::Directory(DirectoryArchive::open(root, durability)?),
        })
    }
    #[cfg(windows)]
    pub fn open_windows(root: &Path) -> io::Result<Self> {
        Ok(Self {
            backend: Backend::Windows(super::windows_sqlite::WindowsArchive::open(root)?),
        })
    }
    pub(super) fn require_protected(&self, plan: &Plan, state: &State) -> io::Result<()> {
        match &self.backend {
            Backend::Directory(s) => s.require_protected(plan, state),
            #[cfg(windows)]
            Backend::Windows(s) => s.verified(plan, state).map(|_| ()),
        }
    }
    fn receive(&self, plan: &Plan, state: &State, input: &mut impl Read) -> io::Result<()> {
        match &self.backend {
            Backend::Directory(s) => s.receive(plan, state, input),
            #[cfg(windows)]
            Backend::Windows(s) => s.receive(plan, state, input),
        }
    }
    pub(super) fn verified(&self, plan: &Plan, state: &State) -> io::Result<Box<dyn Read>> {
        match &self.backend {
            Backend::Directory(s) => Ok(Box::new(s.verified(plan, state)?)),
            #[cfg(windows)]
            Backend::Windows(s) => Ok(Box::new(s.verified(plan, state)?)),
        }
    }

    /// Reuse the exact archive framing over an already pinned and freshly
    /// attested control connection. No duplicate TLS identity or fabricated
    /// report is needed. Caller owns the authenticated session/deadline.
    pub(super) fn exchange(
        &self,
        plan: &Plan,
        state: &State,
        request: Request,
        stream: &mut (impl Read + Write),
    ) -> io::Result<()> {
        let direction = match state.journal.phase() {
            Phase::Prepared => Direction::Upload,
            Phase::Restoring => Direction::Restore,
            _ => return Err(denied("invalid archive phase")),
        };
        let expected = header(direction, request, state.journal.backup())?;
        let mut received = [0; HEADER_BYTES];
        stream.read_exact(&mut received)?;
        if received != expected {
            return Err(denied("archive transaction/session mismatch"));
        }
        match direction {
            Direction::Upload => {
                self.receive(plan, state, stream)?;
                stream.write_all(&ack(state.journal.backup()))?;
            }
            Direction::Restore => {
                if stream.read(&mut [0u8; 1])? != 0 {
                    return Err(invalid());
                }
                let mut f = self.verified(plan, state)?;
                if io::copy(&mut f, stream)? != u64::from(state.journal.backup().bytes) {
                    return Err(invalid());
                }
            }
        }
        stream.flush()
    }
    /// Called only from Authority while holding the current state and
    /// authenticated one-use Current request. The caller owns the socket.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn transfer(
        &self,
        plan: &Plan,
        state: &State,
        request: Request,
        socket: TcpStream,
        tls: &ServerTls,
        identity: &Identity,
        timeout: Duration,
    ) -> io::Result<()> {
        if identity.board_id != plan.board_id()
            || !identity.maintenance
            || !identity.rights.authenticated
            || !identity.rights.core
            || !identity.rights.components
        {
            return Err(denied("archive board rights denied"));
        }
        let (stream, fingerprint) = tls.accept(socket, timeout)?;
        if fingerprint != identity.certificate_sha256 {
            return Err(denied("archive client certificate pin mismatch"));
        }
        let mut stream = Deadline {
            stream,
            start: Instant::now(),
            timeout,
        };
        self.exchange(plan, state, request, &mut stream)?;
        stream.stream.conn.send_close_notify();
        stream.flush()
    }
}

struct Deadline {
    stream: StreamOwned<ServerConnection, TcpStream>,
    start: Instant,
    timeout: Duration,
}
impl Deadline {
    fn remaining(&self) -> io::Result<Duration> {
        self.timeout
            .checked_sub(self.start.elapsed())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}
impl Read for Deadline {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.stream.sock.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(b)
    }
}
impl Write for Deadline {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.stream
            .sock
            .set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream
            .sock
            .set_write_timeout(Some(self.remaining()?))?;
        self.stream.flush()
    }
}
