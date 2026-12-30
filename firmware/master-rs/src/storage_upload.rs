//! Shared, bounded upload state for the existing put/body/ack protocol.
//! No network, clock or mapping. The board currently uses only the legacy
//! backend. The extent implementation requires an already-authorized store;
//! this layer never grants a lease or changes OTA ownership.
use super::extents::{Address, Authority, Error as ExtentError, ExtentStorage, Region};
use super::{
    crc32_update, Flash, Meta, Storage, StorageError, HEADER, MAX_ALLOW, MAX_NAME, MAX_PROJECT,
    PROJECT_AREA, SECTOR,
};
use crate::wamr::ExecutionMode;
use core::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    BadPut,
    NotModule,
    NotProject,
    Crc,
    Storage(StorageError),
}
impl From<StorageError> for Error {
    fn from(e: StorageError) -> Self {
        Self::Storage(e)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadPut => f.write_str("bad put"),
            Self::NotModule => f.write_str("not a module"),
            Self::NotProject => f.write_str("not a project"),
            Self::Crc => f.write_str("crc/len"),
            Self::Storage(e) => e.fmt(f),
        }
    }
}

/// Exactly one pending transfer is driven per store. Callers must not
/// mutate the reserved range or swap backends while it is pending.
pub trait Backend {
    fn reserve_upload(&mut self, meta: &Meta) -> Result<Address, StorageError>;
    fn erase_upload(&mut self, at: Address, erased: usize) -> Result<(), StorageError>;
    fn classify_upload(&mut self, at: Address, mode: ExecutionMode) -> Result<(), StorageError>;
    fn write_upload(&mut self, at: Address, offset: usize, data: &[u8])
        -> Result<(), StorageError>;
    fn commit_upload(&mut self, at: Address, meta: Meta) -> Result<(), StorageError>;
    fn cancel_upload(&mut self, at: Address) -> Result<(), StorageError>;
}
fn permanent(at: Address) -> Result<usize, StorageError> {
    match at.region {
        Region::Permanent => Ok(at.offset),
        Region::Leased => Err(StorageError::Flash),
    }
}
impl<F: Flash> Backend for Storage<F> {
    fn reserve_upload(&mut self, meta: &Meta) -> Result<Address, StorageError> {
        Ok(Address {
            region: Region::Permanent,
            offset: self.reserve(meta.len)?,
        })
    }
    fn erase_upload(&mut self, at: Address, erased: usize) -> Result<(), StorageError> {
        self.erase_sector(
            permanent(at)?
                .checked_add(erased)
                .ok_or(StorageError::Flash)?,
        )
    }
    fn classify_upload(&mut self, at: Address, _: ExecutionMode) -> Result<(), StorageError> {
        permanent(at).map(|_| ())
    }
    fn write_upload(
        &mut self,
        at: Address,
        offset: usize,
        data: &[u8],
    ) -> Result<(), StorageError> {
        self.write(permanent(at)?, offset, data)
    }
    fn commit_upload(&mut self, at: Address, meta: Meta) -> Result<(), StorageError> {
        self.commit(permanent(at)?, meta).map(|_| ())
    }
    fn cancel_upload(&mut self, at: Address) -> Result<(), StorageError> {
        // Legacy writes no header until commit. It already treats those
        // erased or partially written sectors as free on timeout.
        permanent(at).map(|_| ())
    }
}
fn extent_error(e: ExtentError) -> StorageError {
    match e {
        ExtentError::NoSpace => StorageError::NoSpace,
        ExtentError::Corrupt | ExtentError::Bounds | ExtentError::Metadata => StorageError::Crc,
        _ => StorageError::Flash,
    }
}
impl<P: Flash, L: Flash, A: Authority> Backend for ExtentStorage<P, L, A> {
    fn reserve_upload(&mut self, meta: &Meta) -> Result<Address, StorageError> {
        self.begin_put_untyped(meta.clone()).map_err(extent_error)
    }
    fn erase_upload(&mut self, at: Address, _: usize) -> Result<(), StorageError> {
        if self.pending_address() != Some(at) {
            return Err(StorageError::Flash);
        }
        if self.erase_next().map_err(extent_error)? {
            Ok(())
        } else {
            Err(StorageError::Flash)
        }
    }
    fn classify_upload(&mut self, at: Address, mode: ExecutionMode) -> Result<(), StorageError> {
        if self.pending_address() != Some(at) {
            return Err(StorageError::Flash);
        }
        self.select_mode(mode).map_err(extent_error)
    }
    fn write_upload(&mut self, at: Address, _: usize, data: &[u8]) -> Result<(), StorageError> {
        if self.pending_address() != Some(at) {
            return Err(StorageError::Flash);
        }
        self.write_next(data).map_err(extent_error)
    }
    fn commit_upload(&mut self, at: Address, _: Meta) -> Result<(), StorageError> {
        if self.pending_address() != Some(at) {
            return Err(StorageError::Flash);
        }
        self.commit().map(|_| ()).map_err(extent_error)
    }
    fn cancel_upload(&mut self, at: Address) -> Result<(), StorageError> {
        if self.pending_address() != Some(at) {
            return Err(StorageError::Flash);
        }
        self.abandon_pending().map_err(extent_error)
    }
}

pub struct Upload {
    meta: Meta,
    at: Address,
    erased: usize,
    size: usize,
    received: usize,
    crc: u32,
    failed: bool,
}
impl Upload {
    pub fn begin(backend: &mut impl Backend, meta: Meta) -> Result<Self, Error> {
        if meta.len == 0
            || u32::try_from(meta.len).is_err()
            || meta.name.is_empty()
            || meta.name.len() > MAX_NAME
            || meta.allow.len() > MAX_ALLOW
            || meta.name.contains('\0')
            || meta.allow.contains('\0')
            || (meta.name == PROJECT_AREA && meta.len > MAX_PROJECT)
        {
            return Err(Error::BadPut);
        }
        let size = meta
            .len
            .checked_add(HEADER)
            .and_then(|n| n.checked_add(SECTOR - 1))
            .map(|n| n / SECTOR * SECTOR)
            .ok_or(Error::BadPut)?;
        let at = backend.reserve_upload(&meta)?;
        Ok(Self {
            meta,
            at,
            size,
            erased: 0,
            received: 0,
            crc: 0,
            failed: false,
        })
    }
    pub fn address(&self) -> Address {
        self.at
    }
    pub fn meta(&self) -> &Meta {
        &self.meta
    }
    pub fn received(&self) -> usize {
        self.received
    }
    pub fn ready(&self) -> bool {
        !self.failed && self.erased == self.size
    }
    pub fn complete(&self) -> bool {
        self.ready() && self.received == self.meta.len
    }

    /// At most one sector per call. True means the body may now be sent.
    pub fn erase_step(&mut self, backend: &mut impl Backend) -> Result<bool, Error> {
        if self.failed {
            return Err(Error::Crc);
        }
        if self.erased < self.size {
            if let Err(e) = backend.erase_upload(self.at, self.erased) {
                self.failed = true;
                return Err(e.into());
            }
            self.erased += SECTOR;
        }
        Ok(self.ready())
    }
    /// Accept bytes only after ready, classify at first chunk, and refuse
    /// overlong/empty chunks before any write. All errors poison this transfer.
    pub fn push(
        &mut self,
        backend: &mut impl Backend,
        data: &[u8],
        supports_aot: bool,
    ) -> Result<(), Error> {
        let result = self.push_inner(backend, data, supports_aot);
        if result.is_err() {
            self.failed = true;
        }
        result
    }
    fn push_inner(
        &mut self,
        backend: &mut impl Backend,
        data: &[u8],
        supports_aot: bool,
    ) -> Result<(), Error> {
        if !self.ready()
            || data.is_empty()
            || self
                .received
                .checked_add(data.len())
                .is_none_or(|n| n > self.meta.len)
        {
            return Err(Error::Crc);
        }
        if self.received == 0 {
            self.meta.mode = if self.meta.name == PROJECT_AREA {
                if !(data.starts_with(b"PK") || data.starts_with(b"CRB1")) {
                    return Err(Error::NotProject);
                }
                ExecutionMode::Interpreter
            } else {
                match data.get(..4) {
                    Some(b"\0asm") => ExecutionMode::Interpreter,
                    Some(b"\0aot") if supports_aot => ExecutionMode::AotXip,
                    _ => return Err(Error::NotModule),
                }
            };
            backend.classify_upload(self.at, self.meta.mode)?;
        }
        backend.write_upload(self.at, self.received, data)?;
        self.crc = crc32_update(self.crc, data);
        self.received += data.len();
        Ok(())
    }
    /// Call after the final ack. A failed finish is explicitly cancelled;
    /// an ambiguous flash failure remains faulted in the extent backend.
    pub fn finish(self, backend: &mut impl Backend) -> Result<Address, Error> {
        let at = self.at;
        if !self.complete() || self.crc != self.meta.crc {
            backend.cancel_upload(at)?;
            return Err(Error::Crc);
        }
        match backend.commit_upload(at, self.meta) {
            Ok(()) => Ok(at),
            Err(e) => {
                // Preserve the original diagnostic. Storage faults are
                // latched in the backend; never treat this as free space.
                let _ = backend.cancel_upload(at);
                Err(e.into())
            }
        }
    }
    pub fn cancel(self, backend: &mut impl Backend) -> Result<(), Error> {
        backend.cancel_upload(self.at).map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::extents::{Access, Layout, Role, Stamp};
    use crate::storage::{crc32, RamFlash};
    use alloc::{string::String, vec};
    use core::cell::Cell;

    fn meta(name: &str, bytes: &[u8]) -> Meta {
        Meta {
            name: String::from(name),
            len: bytes.len(),
            crc: crc32(bytes),
            mode: ExecutionMode::Interpreter,
            memory: 4096,
            allow: String::from("millis"),
        }
    }
    fn send(backend: &mut impl Backend, name: &str, body: &[u8], aot: bool) -> Address {
        let mut transfer = Upload::begin(backend, meta(name, body)).unwrap();
        let mut erases = 0;
        loop {
            erases += 1;
            if transfer.erase_step(backend).unwrap() {
                break;
            }
        }
        assert_eq!(erases, (HEADER + body.len()).div_ceil(SECTOR));
        for chunk in body.chunks(1024) {
            transfer.push(backend, chunk, aot).unwrap();
        }
        assert!(transfer.complete());
        transfer.finish(backend).unwrap()
    }
    fn rejected(backend: &mut impl Backend) {
        let body = b"\0asmX";
        let mut transfer = Upload::begin(backend, meta("bad", body)).unwrap();
        assert_eq!(transfer.push(backend, body, true), Err(Error::Crc));
        assert_eq!(transfer.erase_step(backend), Err(Error::Crc));
        transfer.cancel(backend).unwrap();

        let mut transfer = Upload::begin(backend, meta("bad", body)).unwrap();
        while !transfer.erase_step(backend).unwrap() {}
        assert_eq!(transfer.push(backend, b"\0asmXX", true), Err(Error::Crc));
        assert_eq!(transfer.push(backend, body, true), Err(Error::Crc));
        transfer.cancel(backend).unwrap();

        let mut transfer = Upload::begin(backend, meta("bad", b"\0aotX")).unwrap();
        while !transfer.erase_step(backend).unwrap() {}
        assert_eq!(
            transfer.push(backend, b"\0aotX", false),
            Err(Error::NotModule)
        );
        transfer.cancel(backend).unwrap();

        let mut transfer = Upload::begin(backend, meta(PROJECT_AREA, body)).unwrap();
        while !transfer.erase_step(backend).unwrap() {}
        assert_eq!(transfer.push(backend, body, true), Err(Error::NotProject));
        transfer.cancel(backend).unwrap();

        let mut transfer = Upload::begin(backend, meta("bad", body)).unwrap();
        while !transfer.erase_step(backend).unwrap() {}
        transfer.push(backend, b"\0asmY", true).unwrap();
        assert_eq!(transfer.finish(backend), Err(Error::Crc));

        let mut transfer = Upload::begin(backend, meta("bad", body)).unwrap();
        while !transfer.erase_step(backend).unwrap() {}
        transfer.push(backend, &body[..4], true).unwrap();
        transfer.cancel(backend).unwrap(); // timeout midway through body
    }

    #[test]
    fn legacy_wire_sequence_and_rejections() {
        let mut store = Storage::open(RamFlash::new(16 * SECTOR));
        rejected(&mut store);
        assert!(store.areas().is_empty());
        let mut body = vec![0x55; SECTOR + 11];
        body[..4].copy_from_slice(b"\0aot");
        let address = send(&mut store, "code", &body, true);
        assert_eq!(address.region, Region::Permanent);
        assert_eq!(
            store.area(address.offset).unwrap().meta.mode,
            ExecutionMode::AotXip
        );
        let project = send(&mut store, PROJECT_AREA, b"PKtest", false);
        assert_eq!(store.project().unwrap().at, project.offset);
        let mut readback = vec![0; body.len()];
        assert!(store.flash().read(address.offset + HEADER, &mut readback));
        assert_eq!(readback, body);
    }

    #[test]
    fn legacy_backend_rejects_every_leased_address() {
        let mut store = Storage::open(RamFlash::new(4 * SECTOR));
        let at = Address {
            region: Region::Leased,
            offset: SECTOR,
        };
        let body = b"\0asmX";
        assert_eq!(store.erase_upload(at, 0), Err(StorageError::Flash));
        assert_eq!(
            store.classify_upload(at, ExecutionMode::Interpreter),
            Err(StorageError::Flash)
        );
        assert_eq!(store.write_upload(at, 0, body), Err(StorageError::Flash));
        assert_eq!(
            store.commit_upload(at, meta("code", body)),
            Err(StorageError::Flash)
        );
        assert_eq!(store.cancel_upload(at), Err(StorageError::Flash));
        let mut all = vec![0; 4 * SECTOR];
        assert!(store.flash().read(0, &mut all));
        assert!(all.iter().all(|&b| b == 0xff));
    }

    struct Policy(Cell<bool>);
    impl Authority for Policy {
        fn allows(&self, _: Stamp, _: Address, _: usize, _: Access) -> bool {
            self.0.get()
        }
    }
    fn extent_store() -> ExtentStorage<RamFlash, RamFlash, Policy> {
        ExtentStorage::open(
            RamFlash::new(0xa5000),
            Some(RamFlash::new(0xc0000)),
            Policy(Cell::new(true)),
            Stamp {
                generation: 1,
                transaction: [5; 16],
                revision: 1,
                boot_id: 2,
                role: Role::Storage,
            },
            Layout::transient4("esp32c6").unwrap(),
        )
        .unwrap()
    }
    #[test]
    fn rejected_replacement_does_not_replace_confirmed_generation() {
        let mut store = extent_store();
        let original = send(&mut store, "code", b"\0asmoriginal", false);
        let running = store.winner("code").unwrap().clone();
        store.mark_ran(&running).unwrap();
        let mut transfer = Upload::begin(&mut store, meta("code", b"\0asmreplacement")).unwrap();
        while !transfer.erase_step(&mut store).unwrap() {}
        transfer.push(&mut store, b"\0asmreplace", false).unwrap();
        transfer.cancel(&mut store).unwrap();
        assert_eq!(store.winner("code").unwrap().address(), original);
        assert!(store.winner("code").unwrap().area.ran);
        store.reclaim_abandoned().unwrap();
        assert_eq!(store.areas().len(), 1);
        let replacement = send(&mut store, "code", b"\0asmreplacement", false);
        assert_ne!(replacement, original);
        // A stored but not yet started replacement must not win at boot.
        assert_eq!(store.winner("code").unwrap().address(), original);
        let latest = store
            .areas()
            .iter()
            .find(|area| area.address() == replacement)
            .unwrap()
            .clone();
        store.mark_ran(&latest).unwrap();
        assert_eq!(store.winner("code").unwrap().address(), replacement);
    }

    #[test]
    fn same_protocol_on_guarded_extents_and_cancel_reclaim() {
        let mut store = extent_store();
        let capacity = store.capacity();
        rejected(&mut store);
        assert!(store.areas().is_empty());
        assert!(store.free() < capacity);
        store.reclaim_abandoned().unwrap();
        assert_eq!(store.free(), capacity);

        // This image cannot fit in the permanent partition: it must be
        // contiguous in the leased slot after the erased boot guard.
        let mut body = vec![0x88; 0xa5000];
        body[..4].copy_from_slice(b"\0aot");
        let address = send(&mut store, "code", &body, true);
        assert_eq!(address.region, Region::Leased);
        assert_eq!(address.offset, SECTOR);
        let area = store.winner("code").unwrap();
        assert_eq!(area.address(), address);
        assert_eq!(area.area.meta.mode, ExecutionMode::AotXip);
        let range = store.xip_extent(area).unwrap();
        assert_eq!(range.start, 0x270000 + SECTOR as u32 + HEADER as u32);
        assert_eq!(range.end - range.start, body.len() as u32);

        let project = send(&mut store, PROJECT_AREA, b"CRB1test", false);
        assert_eq!(project.region, Region::Permanent);
        let (permanent, leased, _) = store.into_parts();
        let leased = leased.unwrap();
        assert!(leased.bytes[..SECTOR].iter().all(|&b| b == 0xff));
        assert_eq!(
            &leased.bytes[address.offset + HEADER..address.offset + HEADER + body.len()],
            &body
        );
        assert_eq!(
            &permanent.bytes[project.offset + HEADER..project.offset + HEADER + 8],
            b"CRB1test"
        );
    }
}
