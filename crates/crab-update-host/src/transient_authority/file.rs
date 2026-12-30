//! Local lab-only desktop State file. This is not a protected trust store.
//! All cooperating writers/readers MUST use the same persistent lock file.
//! Directory must be independently protected and on a local filesystem.
use super::{DurableStore, State, MAX_NONCES};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const STATE_FILE: &str = "state.bin";
const TEMP_FILE: &str = "state.next";
const LOCK_FILE: &str = "state.lock";
const MAX_BYTES: usize = 165 + 2048 + MAX_NONCES * 32 + 32;

/// Process-only lab mode is explicitly not a power-loss durability guarantee.
/// DirectorySync demands supported directory sync and refuses to fall back.
/// Neither mode proves physical anti-rollback or a power-cut contract.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Durability {
    LabProcessCrash,
    DirectorySync,
}

pub struct FileStore {
    root: PathBuf,
    // Keep a permanent lock inode/file, never delete or replace it. Lock
    // releases automatically on handle close/process exit. No stale PID logic.
    _lock: File,
    durability: Durability,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) fn regular(path: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(invalid("authority file not a regular file"));
    }
    Ok(())
}
pub(super) fn directory(path: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(path)?.file_type().is_dir() {
        return Err(invalid("authority directory not a regular directory"));
    }
    Ok(())
}
pub(super) fn sync_directory(path: &Path, mode: Durability) -> io::Result<()> {
    if mode == Durability::LabProcessCrash {
        return Ok(());
    }
    // Safe std file opens do not provide the required Windows directory
    // flags/flush semantics. Do not silently downgrade strict mode.
    #[cfg(unix)]
    {
        File::open(path)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "strict directory sync unsupported by this backend on this OS",
        ))
    }
}
fn lock_existing(path: &Path) -> io::Result<File> {
    regular(path)?;
    let f = OpenOptions::new().read(true).write(true).open(path)?;
    f.try_lock()?;
    Ok(f)
}
fn state_bytes(path: &Path) -> io::Result<Vec<u8>> {
    regular(path)?;
    let f = File::open(path)?;
    let mut bytes = Vec::new();
    f.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        return Err(invalid("authority file exceeds bound"));
    }
    Ok(bytes)
}
fn decode_state(path: &Path) -> io::Result<State> {
    let bytes = state_bytes(path)?;
    let s = State::decode(&bytes)?;
    if !s.structurally_consistent() || s.encode()? != bytes {
        return Err(invalid("inconsistent authority state"));
    }
    Ok(s)
}
pub(super) fn remove_stale_temp(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_file() => fs::remove_file(path),
        Ok(_) => Err(invalid("invalid temporary authority file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

impl FileStore {
    /// Explicit offline provisioning in a NEW directory only. Existing
    /// directory (even empty or partially initialized) never auto-resets.
    /// Caller supplies already trusted State; no private key written here.
    pub fn provision(root: &Path, state: &State, durability: Durability) -> io::Result<Self> {
        if !state.structurally_consistent() {
            return Err(invalid("invalid provisioning state"));
        }
        let parent = root
            .parent()
            .ok_or_else(|| invalid("missing authority parent directory"))?;
        let parent = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        directory(parent)?;
        sync_directory(parent, durability)?;
        // New directory required; if a cut leaves it incomplete, fail closed.
        fs::create_dir(root)?;
        let root = fs::canonicalize(root)?;
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(root.join(LOCK_FILE))?;
        f.try_lock()?;
        f.sync_all()?;
        sync_directory(&root, durability)?;
        sync_directory(parent, durability)?;
        let mut store = Self {
            root,
            _lock: f,
            durability,
        };
        store.replace(state, |_| Ok(()))?;
        Ok(store)
    }

    /// Existing initialized state only; no create option or fallback.
    pub fn open(root: &Path, durability: Durability) -> io::Result<Self> {
        directory(root)?;
        let root = fs::canonicalize(root)?;
        sync_directory(&root, durability)?;
        let f = lock_existing(&root.join(LOCK_FILE))?;
        let mut store = Self {
            root,
            _lock: f,
            durability,
        };
        // The authoritative file is read and checked before any cleanup.
        store.load()?;
        Ok(store)
    }

    // Private fault boundary for tests. Atomic replacement is never
    // emulated by deleting the current state; rename failure is an error.
    fn replace(
        &mut self,
        state: &State,
        mut boundary: impl FnMut(Boundary) -> io::Result<()>,
    ) -> io::Result<()> {
        let bytes = state.encode()?;
        if bytes.len() > MAX_BYTES
            || State::decode(&bytes)? != *state
            || !state.structurally_consistent()
        {
            return Err(invalid("invalid replacement authority state"));
        }
        let tmp = self.root.join(TEMP_FILE);
        let target = self.root.join(STATE_FILE);
        // Caller holds lock, and (except explicit new provision) has
        // already loaded the valid authoritative target. Never recover
        // authority from a stale/fully formed temp file.
        remove_stale_temp(&tmp)?;
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
        drop(f);
        if state_bytes(&tmp)? != bytes {
            return Err(invalid("temporary state readback mismatch"));
        }
        boundary(Boundary::BeforeRename)?;
        fs::rename(&tmp, &target)?;
        boundary(Boundary::AfterRename)?;
        // Reopen authoritative pathname, verify bytes, flush file itself.
        // On strict mode, require directory sync before success.
        if state_bytes(&target)? != bytes {
            return Err(invalid("authority state readback mismatch"));
        }
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(&target)?
            .sync_all()?;
        sync_directory(&self.root, self.durability)?;
        if decode_state(&target)? != *state {
            return Err(invalid("authority state decode mismatch"));
        }
        Ok(())
    }

    fn cas(
        &mut self,
        expected: &State,
        next: &State,
        boundary: impl FnMut(Boundary) -> io::Result<()>,
    ) -> io::Result<bool> {
        if self.load()? != *expected {
            return Ok(false);
        }
        if !expected.permits_disk_successor(next) {
            return Err(invalid("nonmonotonic authority state replacement"));
        }
        self.replace(next, boundary)?;
        Ok(true)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Boundary {
    BeforeRename,
    AfterRename,
}

impl DurableStore for FileStore {
    fn load(&mut self) -> io::Result<State> {
        decode_state(&self.root.join(STATE_FILE))
    }
    fn compare_exchange(&mut self, expected: &State, next: &State) -> io::Result<bool> {
        self.cas(expected, next, |_| Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transient_authority::{record_digest, Anchor, Journal, RecordSlot};
    use std::{
        env,
        process::{self, Command},
    };

    const LAB: Durability = Durability::LabProcessCrash;
    // Public, unrelated fixture journal only. No private keys or real records.
    fn initial() -> State {
        let bytes = include_bytes!(
            "../../../../specs/modular-master-ota/transient4-authority/fixtures/ready.a"
        );
        let len = u32::from_le_bytes(bytes[36..40].try_into().unwrap()) as usize;
        let journal = Journal::decode(&bytes[40..40 + len]).unwrap();
        let anchor = Anchor::Committed {
            slot: RecordSlot::A,
            generation: journal.tx().generation,
            revision: journal.revision(),
            sha256: record_digest(&journal).unwrap(),
        };
        State {
            journal,
            anchor,
            board_hash: [1; 32],
            authority_hash: [2; 32],
            device_key_hash: [3; 32],
            last_boot: 42,
            nonces: vec![],
        }
    }
    fn next(s: &State, n: u8) -> State {
        let mut p = s.clone();
        p.nonces.push([n; 32]);
        p.last_boot += 1;
        p
    }
    struct TempRoot(PathBuf);
    impl TempRoot {
        fn new() -> Self {
            let mut r = [0; 16];
            getrandom::getrandom(&mut r).unwrap();
            let name = format!(
                "crab-ota-authority-test-{}",
                r.iter().map(|x| format!("{x:02x}")).collect::<String>()
            );
            let base = fs::canonicalize(env::temp_dir()).unwrap();
            let root = base.join(name);
            assert!(!root.exists() && root.parent() == Some(base.as_path()));
            Self(root)
        }
    }
    impl Drop for TempRoot {
        fn drop(&mut self) {
            // Exact test-owned paths only, no recursive deletion.
            for name in [TEMP_FILE, STATE_FILE, LOCK_FILE] {
                let p = self.0.join(name);
                if let Ok(m) = fs::symlink_metadata(&p) {
                    if m.file_type().is_dir() {
                        let _ = fs::remove_dir(&p);
                    } else {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
            let _ = fs::remove_dir(&self.0);
        }
    }
    #[test]
    fn provision_open_missing_and_corrupt_state() {
        let root = TempRoot::new();
        assert!(FileStore::open(&root.0, LAB).is_err());
        let s = initial();
        let mut store = FileStore::provision(&root.0, &s, LAB).unwrap();
        assert_eq!(store.load().unwrap(), s);
        assert!(FileStore::provision(&root.0, &s, LAB).is_err());
        drop(store);
        let target = root.0.join(STATE_FILE);
        let mut bytes = fs::read(&target).unwrap();
        bytes[30] ^= 1;
        fs::write(&target, bytes).unwrap();
        assert!(FileStore::open(&root.0, LAB).is_err());
        fs::remove_file(&target).unwrap();
        // Even a valid orphan temp cannot become authoritative.
        fs::write(root.0.join(TEMP_FILE), s.encode().unwrap()).unwrap();
        assert!(FileStore::open(&root.0, LAB).is_err());
        assert!(FileStore::provision(&root.0, &s, LAB).is_err());
        assert!(root.0.join(TEMP_FILE).exists());
        assert!(!target.exists());
    }
    #[test]
    fn uninitialized_directory_and_lock_not_created_on_open() {
        let root = TempRoot::new();
        fs::create_dir(&root.0).unwrap();
        assert!(FileStore::open(&root.0, LAB).is_err());
        assert!(!root.0.join(LOCK_FILE).exists());
        assert!(FileStore::provision(&root.0, &initial(), LAB).is_err());
    }
    #[test]
    fn replacement_and_stale_expected_never_rewind() {
        let root = TempRoot::new();
        let s = initial();
        let n = next(&s, 1);
        let mut store = FileStore::provision(&root.0, &s, LAB).unwrap();
        assert!(store.compare_exchange(&s, &n).unwrap());
        // Actual replacement of an existing file, not delete+rename.
        assert_eq!(store.load().unwrap(), n);
        assert!(!store.compare_exchange(&s, &next(&s, 2)).unwrap());
        assert!(store.compare_exchange(&n, &s).is_err());
        let mut bad = next(&n, 2);
        bad.authority_hash = [9; 32];
        assert!(store.compare_exchange(&n, &bad).is_err());
        drop(store);
        let mut reopened = FileStore::open(&root.0, LAB).unwrap();
        assert_eq!(reopened.load().unwrap(), n);
        let mut bad = next(&n, 2);
        bad.last_boot = 41;
        assert!(reopened.compare_exchange(&n, &bad).is_err());
        assert!(reopened.compare_exchange(&n, &next(&n, 2)).unwrap());
    }
    #[test]
    fn fail_closed_temporary_collision_and_oversized_state() {
        let root = TempRoot::new();
        let s = initial();
        let n = next(&s, 1);
        let mut store = FileStore::provision(&root.0, &s, LAB).unwrap();
        fs::create_dir(root.0.join(TEMP_FILE)).unwrap();
        assert!(store.compare_exchange(&s, &n).is_err());
        assert_eq!(store.load().unwrap(), s);
        assert!(root.0.join(TEMP_FILE).is_dir());
        drop(store);
        fs::write(root.0.join(STATE_FILE), vec![0; MAX_BYTES + 1]).unwrap();
        assert!(FileStore::open(&root.0, LAB).is_err());
    }
    #[test]
    fn strict_mode_no_silent_fallback() {
        let root = TempRoot::new();
        #[cfg(not(unix))]
        {
            assert!(
                matches!(FileStore::provision(&root.0,&initial(),Durability::DirectorySync),Err(e) if e.kind()==io::ErrorKind::Unsupported)
            );
            assert!(!root.0.exists());
            let _s = FileStore::provision(&root.0, &initial(), LAB).unwrap();
            assert!(
                matches!(FileStore::open(&root.0,Durability::DirectorySync),Err(e) if e.kind()==io::ErrorKind::Unsupported)
            );
        }
        #[cfg(unix)]
        {
            let s = initial();
            let mut store = FileStore::provision(&root.0, &s, Durability::DirectorySync).unwrap();
            assert!(store.compare_exchange(&s, &next(&s, 1)).unwrap());
        }
    }
    fn child(root: &Path, mode: &str) -> process::Output {
        Command::new(env::current_exe().unwrap())
            .args([
                "--exact",
                "transient_authority::file::tests::subprocess_helper",
                "--nocapture",
            ])
            .env("CRAB_FILESTORE_TEST_ROOT", root)
            .env("CRAB_FILESTORE_TEST_MODE", mode)
            .output()
            .unwrap()
    }
    #[test]
    fn subprocess_helper() {
        let Some(root) = env::var_os("CRAB_FILESTORE_TEST_ROOT") else {
            return;
        };
        let root = PathBuf::from(root);
        let mode = env::var("CRAB_FILESTORE_TEST_MODE").unwrap();
        // Defensive guard: only our own explicitly named test directory.
        let base = fs::canonicalize(env::temp_dir()).unwrap();
        assert!(root.parent() == Some(base.as_path()));
        assert!(root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("crab-ota-authority-test-"));
        if mode == "lock" {
            assert!(FileStore::open(&root, LAB).is_err());
            process::exit(73);
        }
        let mut store = FileStore::open(&root, LAB).unwrap();
        let s = store.load().unwrap();
        let n = next(&s, 1);
        store
            .cas(&s, &n, |boundary| match (mode.as_str(), boundary) {
                ("before", Boundary::BeforeRename) => process::exit(71),
                ("after", Boundary::AfterRename) => process::exit(72),
                _ => Ok(()),
            })
            .unwrap();
        panic!("child did not reach requested cut");
    }
    #[test]
    fn actual_exclusive_lock_across_processes() {
        let root = TempRoot::new();
        let store = FileStore::provision(&root.0, &initial(), LAB).unwrap();
        assert!(FileStore::open(&root.0, LAB).is_err());
        let out = child(&root.0, "lock");
        assert_eq!(out.status.code(), Some(73), "{out:?}");
        drop(store);
        assert!(FileStore::open(&root.0, LAB).is_ok());
    }
    #[test]
    fn process_termination_before_after_replace_and_stale_temp() {
        for (mode, code) in [("before", 71), ("after", 72)] {
            let root = TempRoot::new();
            let s = initial();
            let n = next(&s, 1);
            drop(FileStore::provision(&root.0, &s, LAB).unwrap());
            let out = child(&root.0, mode);
            assert_eq!(out.status.code(), Some(code), "{out:?}");
            let mut store = FileStore::open(&root.0, LAB).unwrap();
            if mode == "before" {
                assert!(root.0.join(TEMP_FILE).is_file());
                assert_eq!(decode_state(&root.0.join(TEMP_FILE)).unwrap(), n);
                assert_eq!(store.load().unwrap(), s);
                assert!(store.compare_exchange(&s, &n).unwrap());
                assert!(!root.0.join(TEMP_FILE).exists());
            } else {
                assert!(!root.0.join(TEMP_FILE).exists());
                assert_eq!(store.load().unwrap(), n);
                assert!(!store.compare_exchange(&s, &next(&s, 2)).unwrap());
            }
            assert!(store.compare_exchange(&n, &next(&n, 2)).unwrap());
        }
    }
    #[test]
    fn io_error_on_either_side_has_unknown_outcome() {
        for at in [Boundary::BeforeRename, Boundary::AfterRename] {
            let root = TempRoot::new();
            let s = initial();
            let n = next(&s, 1);
            let mut store = FileStore::provision(&root.0, &s, LAB).unwrap();
            assert!(store
                .cas(&s, &n, |b| if b == at {
                    Err(io::Error::other("injected boundary error"))
                } else {
                    Ok(())
                })
                .is_err());
            drop(store);
            let mut store = FileStore::open(&root.0, LAB).unwrap();
            assert_eq!(
                store.load().unwrap(),
                if at == Boundary::BeforeRename { s } else { n }
            );
        }
    }
}
