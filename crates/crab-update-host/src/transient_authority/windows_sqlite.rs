//! Windows local transactional store using the operating system SQLite
//! VFS (winsqlite3). No new bundled C/native dependency. FULL synchronous
//! rollback journal, atomic transaction and readback. This relies on OS
//! and storage honoring flushes; not a physical tamper or power-cut proof.
//! Caller provisions a private local directory. Never recreate missing,
//! corrupt or partially initialized databases.
use super::{archive_format, denied, file, DurableStore, State, MAX_NONCES};
use crab_update::{
    archive_wire::MAX_ARCHIVE,
    recovery::{Backup, Plan},
};
use std::{
    ffi::{c_char, c_int, c_void, CStr, CString},
    fs,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
    ptr,
    sync::Mutex,
};

const DB_NAME: &str = "authority.sqlite3";
const MAX_STATE: usize = 165 + 2048 + MAX_NONCES * 32 + 32;
const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
const SQLITE_BLOB: c_int = 4;
const READWRITE: c_int = 2;
const CREATE: c_int = 4;
const FULLMUTEX: c_int = 0x10000;

#[link(name = "winsqlite3")]
unsafe extern "C" {
    fn sqlite3_open_v2(
        name: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_exec(
        db: *mut c_void,
        sql: *const c_char,
        cb: Option<
            unsafe extern "C" fn(*mut c_void, c_int, *mut *mut c_char, *mut *mut c_char) -> c_int,
        >,
        ctx: *mut c_void,
        errmsg: *mut *mut c_char,
    ) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        sql: *const c_char,
        n: c_int,
        stmt: *mut *mut c_void,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_bind_blob(
        stmt: *mut c_void,
        i: c_int,
        b: *const c_void,
        n: c_int,
        destructor: Option<unsafe extern "C" fn(*mut c_void)>,
    ) -> c_int;
    fn sqlite3_column_type(stmt: *mut c_void, i: c_int) -> c_int;
    fn sqlite3_column_blob(stmt: *mut c_void, i: c_int) -> *const c_void;
    fn sqlite3_column_bytes(stmt: *mut c_void, i: c_int) -> c_int;
    fn sqlite3_column_text(stmt: *mut c_void, i: c_int) -> *const u8;
    fn sqlite3_column_int64(stmt: *mut c_void, i: c_int) -> i64;
    fn sqlite3_changes(db: *mut c_void) -> c_int;
}
fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid transactional OTA database",
    )
}
fn sqlite_error(_db: *mut c_void, code: c_int) -> io::Error {
    // Do not surface potentially sensitive SQL/record contents. Only
    // SQLite's generic status; no user module bytes or keys are logged.
    io::Error::other(format!("Windows SQLite status {code}"))
}
struct Db(*mut c_void);
// SQLite FULLMUTEX connection can be moved, never accessed simultaneously
// through this wrapper; archive shares it behind a Rust Mutex.
unsafe impl Send for Db {}
impl Drop for Db {
    fn drop(&mut self) {
        unsafe { sqlite3_close(self.0) };
    }
}
struct Statement<'a> {
    raw: *mut c_void,
    db: &'a Db,
}
impl Drop for Statement<'_> {
    fn drop(&mut self) {
        unsafe { sqlite3_finalize(self.raw) };
    }
}
impl Statement<'_> {
    fn step(&mut self) -> io::Result<c_int> {
        let r = unsafe { sqlite3_step(self.raw) };
        if matches!(r, SQLITE_ROW | SQLITE_DONE) {
            Ok(r)
        } else {
            Err(sqlite_error(self.db.0, r))
        }
    }
    // SQLITE_STATIC: the bound data is borrowed by the calling operation
    // until the statement is finalized; never store the statement.
    unsafe fn bind(&mut self, i: c_int, b: &[u8]) -> io::Result<()> {
        let n = c_int::try_from(b.len()).map_err(|_| invalid())?;
        let r = unsafe { sqlite3_bind_blob(self.raw, i, b.as_ptr().cast(), n, None) };
        if r == SQLITE_OK {
            Ok(())
        } else {
            Err(sqlite_error(self.db.0, r))
        }
    }
    fn blob(&self, max: usize) -> io::Result<Vec<u8>> {
        let n = unsafe { sqlite3_column_bytes(self.raw, 0) };
        if unsafe { sqlite3_column_type(self.raw, 0) } != SQLITE_BLOB || n <= 0 || n as usize > max
        {
            return Err(invalid());
        }
        let p = unsafe { sqlite3_column_blob(self.raw, 0) };
        if p.is_null() {
            return Err(invalid());
        }
        Ok(unsafe { std::slice::from_raw_parts(p.cast::<u8>(), n as usize) }.to_vec())
    }
}
impl Db {
    fn connect(path: &Path, create: bool) -> io::Result<Self> {
        let name = CString::new(path.to_str().ok_or_else(invalid)?).map_err(|_| invalid())?;
        let mut raw = ptr::null_mut();
        let flags = READWRITE | FULLMUTEX | if create { CREATE } else { 0 };
        let r = unsafe { sqlite3_open_v2(name.as_ptr(), &mut raw, flags, ptr::null()) };
        if raw.is_null() {
            return Err(sqlite_error(raw, r));
        }
        let db = Self(raw);
        if r != SQLITE_OK {
            return Err(sqlite_error(raw, r));
        }
        let r = unsafe { sqlite3_busy_timeout(raw, 5000) };
        if r != SQLITE_OK {
            return Err(sqlite_error(raw, r));
        }
        if db.text(c"PRAGMA journal_mode=PERSIST")? != "persist" {
            return Err(invalid());
        }
        db.exec(c"PRAGMA synchronous=FULL; PRAGMA temp_store=MEMORY;")?;
        if db.integer(c"PRAGMA synchronous")? != 2
            || db.text(c"PRAGMA journal_mode")? != "persist"
            || db.text(c"PRAGMA integrity_check(1)")? != "ok"
        {
            return Err(invalid());
        }
        Ok(db)
    }
    fn exec(&self, sql: &CStr) -> io::Result<()> {
        let r =
            unsafe { sqlite3_exec(self.0, sql.as_ptr(), None, ptr::null_mut(), ptr::null_mut()) };
        if r == SQLITE_OK {
            Ok(())
        } else {
            Err(sqlite_error(self.0, r))
        }
    }
    fn prepare(&self, sql: &CStr) -> io::Result<Statement<'_>> {
        let mut raw = ptr::null_mut();
        let r = unsafe { sqlite3_prepare_v2(self.0, sql.as_ptr(), -1, &mut raw, ptr::null_mut()) };
        if r != SQLITE_OK || raw.is_null() {
            if !raw.is_null() {
                unsafe { sqlite3_finalize(raw) };
            }
            return Err(sqlite_error(self.0, r));
        }
        Ok(Statement { raw, db: self })
    }
    fn text(&self, sql: &CStr) -> io::Result<String> {
        let mut s = self.prepare(sql)?;
        if s.step()? != SQLITE_ROW {
            return Err(invalid());
        }
        let p = unsafe { sqlite3_column_text(s.raw, 0) };
        let n = unsafe { sqlite3_column_bytes(s.raw, 0) };
        if p.is_null() || !(1..=128).contains(&n) {
            return Err(invalid());
        }
        let r = std::str::from_utf8(unsafe { std::slice::from_raw_parts(p, n as usize) })
            .map_err(|_| invalid())?
            .to_owned();
        if s.step()? != SQLITE_DONE {
            return Err(invalid());
        }
        Ok(r)
    }
    fn integer(&self, sql: &CStr) -> io::Result<i64> {
        let mut s = self.prepare(sql)?;
        if s.step()? != SQLITE_ROW {
            return Err(invalid());
        }
        let v = unsafe { sqlite3_column_int64(s.raw, 0) };
        if s.step()? != SQLITE_DONE {
            return Err(invalid());
        }
        Ok(v)
    }
    fn get(&self, sql: &CStr, key: Option<&[u8]>, max: usize) -> io::Result<Option<Vec<u8>>> {
        let mut s = self.prepare(sql)?;
        if let Some(key) = key {
            // SAFETY: key lives until statement drops.
            unsafe { s.bind(1, key)? };
        }
        if s.step()? == SQLITE_DONE {
            return Ok(None);
        }
        let b = s.blob(max)?;
        if s.step()? != SQLITE_DONE {
            return Err(invalid());
        }
        Ok(Some(b))
    }
    fn put(&self, sql: &CStr, first: &[u8], second: Option<&[u8]>) -> io::Result<()> {
        let mut s = self.prepare(sql)?;
        // SAFETY: input slices remain alive until the statement is finalized.
        unsafe { s.bind(1, first)? };
        if let Some(b) = second {
            unsafe { s.bind(2, b)? };
        }
        if s.step()? != SQLITE_DONE || unsafe { sqlite3_changes(self.0) } != 1 {
            return Err(invalid());
        }
        Ok(())
    }
    fn txn<T>(&self, f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        self.exec(c"BEGIN IMMEDIATE")?;
        match f() {
            Ok(v) => match self.exec(c"COMMIT") {
                Ok(()) => Ok(v),
                Err(e) => {
                    let _ = self.exec(c"ROLLBACK");
                    Err(e)
                }
            },
            Err(e) => {
                let _ = self.exec(c"ROLLBACK");
                Err(e)
            }
        }
    }
    fn state(&self) -> io::Result<State> {
        let b = self
            .get(c"SELECT data FROM ota_state WHERE id=1", None, MAX_STATE)?
            .ok_or_else(invalid)?;
        let s = State::decode(&b)?;
        if !s.structurally_consistent() || s.encode()? != b {
            return Err(invalid());
        }
        Ok(s)
    }
}
fn existing(root: &Path) -> io::Result<PathBuf> {
    file::directory(root)?;
    let dir = fs::canonicalize(root)?;
    let p = dir.join(DB_NAME);
    file::regular(&p)?;
    Ok(p)
}
/// Both state and immutable backups live in one explicitly provisioned
/// database. SQLite performs transactional writes and serializes writers.
pub struct WindowsStore {
    db: Db,
}
impl WindowsStore {
    pub fn provision(root: &Path, state: &State) -> io::Result<Self> {
        if !state.structurally_consistent() {
            return Err(invalid());
        }
        let parent = root.parent().ok_or_else(invalid)?;
        file::directory(parent)?;
        fs::create_dir(root)?;
        let p = fs::canonicalize(root)?.join(DB_NAME);
        let db = Db::connect(&p, true)?;
        db.txn(||{
            db.exec(c"CREATE TABLE ota_state(id INTEGER PRIMARY KEY CHECK(id=1),data BLOB NOT NULL); CREATE TABLE backups(id BLOB PRIMARY KEY,data BLOB NOT NULL) WITHOUT ROWID;")?;
            db.put(c"INSERT INTO ota_state(id,data) VALUES (1,?1)",&state.encode()?,None)
        })?;
        if db.state()? != *state {
            return Err(invalid());
        }
        Ok(Self { db })
    }
    pub fn open(root: &Path) -> io::Result<Self> {
        let db = Db::connect(&existing(root)?, false)?;
        db.state()?;
        // Never synthesize a missing backup table from a broken DB.
        db.integer(c"SELECT count(*) FROM backups")?;
        Ok(Self { db })
    }
}
impl DurableStore for WindowsStore {
    fn load(&mut self) -> io::Result<State> {
        self.db.state()
    }
    fn compare_exchange(&mut self, expected: &State, next: &State) -> io::Result<bool> {
        let result = self.db.txn(|| {
            if self.db.state()? != *expected {
                return Ok(false);
            }
            if !expected.permits_disk_successor(next) {
                return Err(denied("nonmonotonic SQLite authority"));
            }
            self.db.put(
                c"UPDATE ota_state SET data=?1 WHERE id=1",
                &next.encode()?,
                None,
            )?;
            Ok(true)
        })?;
        if result && self.db.state()? != *next {
            return Err(invalid());
        }
        Ok(result)
    }
}
pub(super) struct WindowsArchive {
    db: Mutex<Db>,
}
impl WindowsArchive {
    pub(super) fn open(root: &Path) -> io::Result<Self> {
        let db = Db::connect(&existing(root)?, false)?;
        db.state()?;
        db.integer(c"SELECT count(*) FROM backups")?;
        Ok(Self { db: Mutex::new(db) })
    }
    fn id(plan: &Plan, state: &State) -> Vec<u8> {
        let mut id = Vec::with_capacity(88);
        id.extend_from_slice(&state.board_hash);
        id.extend_from_slice(&state.journal.tx().generation.to_le_bytes());
        id.extend_from_slice(&state.journal.tx().id);
        id.extend_from_slice(&plan.binding());
        id
    }
    fn check(bytes: &[u8], backup: Backup) -> io::Result<()> {
        if !(16..=MAX_ARCHIVE).contains(&backup.bytes) || bytes.len() != backup.bytes as usize {
            return Err(invalid());
        }
        backup.verify(bytes).map_err(io::Error::other)?;
        archive_format::validate(bytes, backup.bytes)
    }
    pub(super) fn verified(&self, plan: &Plan, state: &State) -> io::Result<Cursor<Vec<u8>>> {
        let db = self.db.lock().map_err(|_| invalid())?;
        let data = db
            .get(
                c"SELECT data FROM backups WHERE id=?1",
                Some(&Self::id(plan, state)),
                MAX_ARCHIVE as usize,
            )?
            .ok_or_else(invalid)?;
        Self::check(&data, state.journal.backup())?;
        Ok(Cursor::new(data))
    }
    pub(super) fn receive(
        &self,
        plan: &Plan,
        state: &State,
        input: &mut impl Read,
    ) -> io::Result<()> {
        let backup = state.journal.backup();
        if !(16..=MAX_ARCHIVE).contains(&backup.bytes) {
            return Err(invalid());
        }
        let mut data = vec![0u8; backup.bytes as usize];
        input.read_exact(&mut data)?;
        if input.read(&mut [0u8; 1])? != 0 {
            return Err(invalid());
        }
        Self::check(&data, backup)?;
        let id = Self::id(plan, state);
        {
            let db = self.db.lock().map_err(|_| invalid())?;
            db.txn(|| {
                if let Some(prior) = db.get(
                    c"SELECT data FROM backups WHERE id=?1",
                    Some(&id),
                    MAX_ARCHIVE as usize,
                )? {
                    if prior != data {
                        return Err(invalid());
                    }
                    return Ok(());
                }
                db.put(
                    c"INSERT INTO backups(id,data) VALUES (?1,?2)",
                    &id,
                    Some(&data),
                )
            })?;
        }
        // Durably committed exact immutable bytes, reopened through DB.
        if self.verified(plan, state)?.into_inner() != data {
            return Err(invalid());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transaction_process_exit() {
        const CHILD: &str = "CRAB_SQLITE_TEST_CHILD_20261229";
        const PATH: &str = "CRAB_SQLITE_TEST_DB_20261229";
        if let Some(mode) = std::env::var_os(CHILD) {
            let path = PathBuf::from(std::env::var_os(PATH).unwrap());
            let db = Db::connect(&path, false).unwrap();
            db.exec(c"BEGIN IMMEDIATE").unwrap();
            db.put(c"UPDATE crash_test SET data=?1 WHERE id=1", b"new", None)
                .unwrap();
            if mode == "commit" {
                db.exec(c"COMMIT").unwrap();
            } else {
                assert_eq!(mode, "rollback");
            }
            // Deliberately skip all destructor-based SQLite cleanup. The
            // parent reopens the actual Windows VFS after this process exits.
            std::process::exit(42);
        }
        let mut random = [0u8; 16];
        getrandom::getrandom(&mut random).unwrap();
        let dirname = format!(
            "crab-sqlite-cut-{}-{:032x}",
            std::process::id(),
            u128::from_le_bytes(random)
        );
        let root = std::env::temp_dir().join(dirname);
        fs::create_dir(&root).unwrap();
        let path = root.join(DB_NAME);
        {
            let db = Db::connect(&path, true).unwrap();
            db.exec(c"CREATE TABLE crash_test(id INTEGER PRIMARY KEY,data BLOB NOT NULL)")
                .unwrap();
            db.put(c"INSERT INTO crash_test VALUES (1,?1)", b"old", None)
                .unwrap();
        }
        for (mode, expected) in [("rollback", b"old"), ("commit", b"new")] {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("--exact")
                .arg("transient_authority::windows_sqlite::tests::transaction_process_exit")
                .env(CHILD, mode)
                .env(PATH, &path)
                .output()
                .unwrap();
            assert_eq!(child.status.code(), Some(42), "{child:?}");
            let db = Db::connect(&path, false).unwrap();
            assert_eq!(
                db.get(c"SELECT data FROM crash_test WHERE id=1", None, 64)
                    .unwrap()
                    .as_deref(),
                Some(expected.as_slice())
            );
        }
        fs::remove_file(&path).unwrap();
        let journal = root.join(format!("{DB_NAME}-journal"));
        if journal.exists() {
            fs::remove_file(journal).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }
}
