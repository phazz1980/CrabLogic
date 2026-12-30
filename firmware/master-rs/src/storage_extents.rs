//! Experimental portable two-region CRBM v2 store. Does not change the
//! legacy single-partition Storage API/on-flash format or board backend.
//! The caller supplies real lease-guard authority tied to the durable
//! transaction and live boot. No production device adapter is implemented.
use super::{
    crc32_update, decode, encode, Area, Flash, Meta, AT_RAN, HEADER, MAGIC, MAX_ALLOW, MAX_NAME,
    SECTOR,
};
use alloc::vec::Vec;
use core::ops::Range;
#[path = "storage_archive.rs"]
pub mod archive;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    Permanent,
    Leased,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Read,
    Write,
    Erase,
    MapXip,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Storage,
    Restore,
    Snapshot,
}

/// Live platform authority, not a wire flag. Each operation is checked by
/// the backend against the protected journal, phase, exclusive owner and
/// current boot generation. Revocation must also stop/unmap all XIP users
/// before removing the lease or reusing an extent. This library never maps
/// an actual flash pointer and cannot implement that hardware lifetime.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Stamp {
    pub generation: u64,
    pub transaction: [u8; 16],
    pub revision: u32,
    pub boot_id: u64,
    pub role: Role,
}
pub trait Authority {
    fn allows(&self, stamp: Stamp, address: Address, len: usize, access: Access) -> bool;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Layout {
    permanent_base: u32,
    permanent_bytes: usize,
    recovery_base: u32,
    recovery_bytes: usize,
}
impl Layout {
    pub fn transient4(chip: &str) -> Option<Self> {
        let (permanent_base, permanent_bytes, recovery_base) = match chip {
            "esp32c6" => (0x33a000, 0xa5000, 0x270000),
            "esp32c3" => (0x2da000, 0x116000, 0x210000),
            _ => return None,
        };
        Some(Self {
            permanent_base,
            permanent_bytes,
            recovery_base,
            recovery_bytes: 0xc0000,
        })
    }
    fn bounds(self, region: Region) -> (u32, usize, usize) {
        match region {
            Region::Permanent => (self.permanent_base, 0, self.permanent_bytes),
            Region::Leased => (self.recovery_base, SECTOR, self.recovery_bytes),
        }
    }
}

/// Fail closed before any legacy mount on a managed transient layout. A
/// single OTA journal/anchor marker is sufficient to block fallback, even
/// if the table is incomplete. Exact permanent geometry is a second guard
/// against a missing or renamed marker. Ordinary A/B sysmeta is unrelated.
pub fn requires_leased_mount(
    permanent_base: u32,
    permanent_bytes: usize,
    has_transient_marker: bool,
) -> bool {
    has_transient_marker
        || ["esp32c6", "esp32c3"]
            .into_iter()
            .filter_map(Layout::transient4)
            .any(|l| l.permanent_base == permanent_base && l.permanent_bytes == permanent_bytes)
}
#[cfg(test)]
#[test]
fn legacy_mount_is_never_an_implicit_transient_fallback() {
    assert!(requires_leased_mount(0x33a000, 0xa5000, false));
    assert!(requires_leased_mount(0x2da000, 0x116000, false));
    assert!(requires_leased_mount(0x270000, 0x16f000, true));
    assert!(!requires_leased_mount(0x270000, 0x16f000, false)); // released C6
    assert!(!requires_leased_mount(0x5f6000, 0x1fa000, false)); // ordinary OTA8
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Address {
    pub region: Region,
    /// Relative to the actual physical partition (ota_1 starts at SECTOR).
    pub offset: usize,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocatedArea {
    pub region: Region,
    /// Existing CRBM ABI (at is relative to that physical partition).
    pub area: Area,
}
impl LocatedArea {
    pub fn address(&self) -> Address {
        Address {
            region: self.region,
            offset: self.area.at,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Layout,
    Denied,
    Bounds,
    NoSpace,
    Busy,
    Metadata,
    Corrupt,
    Flash,
    Generation,
    Faulted,
}

fn sized(len: usize) -> Option<usize> {
    if len == 0 || u32::try_from(len).is_err() {
        return None;
    }
    len.checked_add(HEADER)?
        .checked_add(SECTOR - 1)
        .map(|n| n / SECTOR * SECTOR)
}
fn valid_meta(meta: &Meta) -> bool {
    !meta.name.is_empty()
        && meta.name.len() <= MAX_NAME
        && meta.allow.len() <= MAX_ALLOW
        && !meta.name.contains('\0')
        && !meta.allow.contains('\0')
        && sized(meta.len).is_some()
}

/// Exact observed CRBM header (includes generation, rights, memory, mode,
/// ran flag and header CRC) plus the complete allocated body (image and
/// padding). Body CRC is a local corruption check, NOT authorization. The
/// OTA backend must authenticate the externally verified snapshot and
/// stream SHA-256/readback before updating the protected restore journal.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SnapshotEntry {
    location: Address,
    header: [u8; HEADER],
    body_crc: u32,
}
impl SnapshotEntry {
    /// Decode transport metadata only after the external snapshot has been
    /// authenticated by the update backend; this checks format, not trust.
    pub fn from_parts(
        location: Address,
        header: [u8; HEADER],
        body_crc: u32,
    ) -> Result<Self, Error> {
        let (meta, gen, _) = decode(&header).ok_or(Error::Metadata)?;
        if gen == 0 || !valid_meta(&meta) || location.offset & (SECTOR - 1) != 0 {
            return Err(Error::Metadata);
        }
        Ok(Self {
            location,
            header,
            body_crc,
        })
    }
    pub fn address(&self) -> Address {
        self.location
    }
    pub fn header(&self) -> &[u8; HEADER] {
        &self.header
    }
    pub fn body_crc(&self) -> u32 {
        self.body_crc
    }
    pub fn body_len(&self) -> usize {
        // from_parts constructs only validated headers/lengths.
        sized(decode(&self.header).expect("validated header").0.len).expect("validated size")
            - HEADER
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Restore {
    Reserved,
    AlreadyPresent,
}

#[derive(Clone)]
struct Pending {
    address: Address,
    size: usize,
    meta: Meta,
    generation: u32,
    ran: bool,
    header: [u8; HEADER],
    body_len: usize,
    body_crc: Option<u32>,
    erased: usize,
    written: usize,
    defer_mode: bool,
    header_written: bool,
}

#[derive(Clone, Copy)]
struct Abandoned {
    address: Address,
    size: usize,
    erased: usize,
}
impl Abandoned {
    fn new(address: Address, size: usize) -> Self {
        Self {
            address,
            size,
            erased: 0,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReclaimStep {
    Idle,
    Sector,
    Area,
}

/// Two independent physical extents, never a concatenated virtual flash.
/// One pending upload/restore transaction at a time; failed/ambiguous flash
/// effects poison this in-memory store until explicit rescan. Existing area
/// remains reserved on forget failure. Scanning never erases stale areas.
pub struct ExtentStorage<P, L, A> {
    permanent: P,
    leased: Option<L>,
    authority: A,
    stamp: Stamp,
    layout: Layout,
    areas: Vec<LocatedArea>,
    abandoned: Vec<Abandoned>,
    next_gen: u32,
    pending: Option<Pending>,
    faulted: bool,
}

impl<P: Flash, L: Flash, A: Authority> ExtentStorage<P, L, A> {
    pub fn open(
        permanent: P,
        leased: Option<L>,
        authority: A,
        stamp: Stamp,
        layout: Layout,
    ) -> Result<Self, Error> {
        if stamp.generation == 0
            || stamp.transaction == [0; 16]
            || stamp.boot_id == 0
            || permanent.size() != layout.permanent_bytes
            || leased
                .as_ref()
                .is_some_and(|f| f.size() != layout.recovery_bytes)
        {
            return Err(Error::Layout);
        }
        let mut s = Self {
            permanent,
            leased,
            authority,
            stamp,
            layout,
            areas: Vec::new(),
            abandoned: Vec::new(),
            next_gen: 1,
            pending: None,
            faulted: false,
        };
        for region in [Region::Permanent, Region::Leased] {
            if region == Region::Leased && s.leased.is_none() {
                continue;
            }
            let (_, min, end) = layout.bounds(region);
            let mut at = min;
            while at < end {
                let location = Address { region, offset: at };
                let mut header = [0; HEADER];
                s.read(location, &mut header)?;
                if let Some((meta, generation, ran)) = decode(&header) {
                    let size = sized(meta.len).ok_or(Error::Corrupt)?;
                    if generation == 0
                        || !valid_meta(&meta)
                        || s.range(location, size, Access::Read).is_err()
                        || s.crc(
                            Address {
                                region,
                                offset: at + HEADER,
                            },
                            meta.len,
                        )? != meta.crc
                        || s.areas.iter().any(|a| a.area.gen == generation)
                    {
                        return Err(Error::Corrupt);
                    }
                    s.areas.push(LocatedArea {
                        region,
                        area: Area {
                            at,
                            gen: generation,
                            ran,
                            meta,
                        },
                    });
                    s.next_gen = s
                        .next_gen
                        .max(generation.checked_add(1).ok_or(Error::Generation)?);
                    at += size;
                } else {
                    // A provisional/tombstoned or torn final magic can
                    // retain an otherwise valid final CRBM header + CRC.
                    // Normalize magic only and reserve the whole span:
                    // never parse its payload sectors as separate records.
                    let mut normalized = header;
                    normalized[..4].copy_from_slice(&MAGIC.to_le_bytes());
                    if let Some((meta, generation, _)) = decode(&normalized) {
                        let size = sized(meta.len).ok_or(Error::Corrupt)?;
                        if generation == 0
                            || !valid_meta(&meta)
                            || s.range(location, size, Access::Read).is_err()
                        {
                            return Err(Error::Corrupt);
                        }
                        s.abandoned.push(Abandoned::new(location, size));
                        s.next_gen = s
                            .next_gen
                            .max(generation.checked_add(1).ok_or(Error::Generation)?);
                        at += size;
                    } else {
                        // Unknown bytes may be a damaged committed header;
                        // do not scan arbitrary interior payload after it.
                        // A torn provisional metadata write also lands here
                        // before payload bytes are written: fail closed.
                        if header.iter().any(|b| *b != 0xff) {
                            return Err(Error::Corrupt);
                        }
                        let mut buf = [0; 256];
                        for i in (HEADER..SECTOR).step_by(buf.len()) {
                            s.read(
                                Address {
                                    offset: at + i,
                                    ..location
                                },
                                &mut buf,
                            )?;
                            if buf.iter().any(|b| *b != 0xff) {
                                return Err(Error::Corrupt);
                            }
                        }
                        at += SECTOR;
                    }
                }
            }
        }
        Ok(s)
    }
    pub fn stamp(&self) -> Stamp {
        self.stamp
    }
    pub fn areas(&self) -> &[LocatedArea] {
        &self.areas
    }
    /// The newest started copy wins across *both* regions, matching legacy
    /// reopen semantics. Commit returns the exact new area for explicit
    /// start; do not silently select an unstarted update over a running one.
    pub fn winner(&self, name: &str) -> Option<&LocatedArea> {
        self.areas
            .iter()
            .filter(|a| a.area.meta.name == name)
            .max_by_key(|a| (a.area.ran, a.area.gen))
    }
    pub fn capacity(&self) -> usize {
        self.layout.permanent_bytes
            + self
                .leased
                .as_ref()
                .map_or(0, |_| self.layout.recovery_bytes - SECTOR)
    }
    pub fn permanent_flash(&self) -> &P {
        &self.permanent
    }
    pub fn leased_flash(&self) -> Option<&L> {
        self.leased.as_ref()
    }
    pub fn into_parts(self) -> (P, Option<L>, A) {
        (self.permanent, self.leased, self.authority)
    }
    fn range(&self, adr: Address, len: usize, op: Access) -> Result<Range<u32>, Error> {
        if self.faulted {
            return Err(Error::Faulted);
        }
        if (self.stamp.role == Role::Snapshot && op != Access::Read)
            || !self.authority.allows(self.stamp, adr, len, op)
        {
            return Err(Error::Denied);
        }
        if adr.region == Region::Leased && self.leased.is_none() {
            return Err(Error::Denied);
        }
        let (base, min, end) = self.layout.bounds(adr.region);
        let limit = adr.offset.checked_add(len).ok_or(Error::Bounds)?;
        if len == 0 || adr.offset < min || limit > end {
            return Err(Error::Bounds);
        }
        let start = base
            .checked_add(u32::try_from(adr.offset).map_err(|_| Error::Bounds)?)
            .ok_or(Error::Bounds)?;
        let stop = base
            .checked_add(u32::try_from(limit).map_err(|_| Error::Bounds)?)
            .ok_or(Error::Bounds)?;
        if op == Access::Erase && (start as usize & (SECTOR - 1) != 0 || len & (SECTOR - 1) != 0) {
            return Err(Error::Bounds);
        }
        if op == Access::MapXip && (self.stamp.role != Role::Storage || start % 16 != 0) {
            return Err(Error::Denied);
        }
        Ok(start..stop)
    }
    fn read(&self, adr: Address, buf: &mut [u8]) -> Result<(), Error> {
        self.range(adr, buf.len(), Access::Read)?;
        let ok = match adr.region {
            Region::Permanent => self.permanent.read(adr.offset, buf),
            Region::Leased => self
                .leased
                .as_ref()
                .ok_or(Error::Denied)?
                .read(adr.offset, buf),
        };
        if ok {
            Ok(())
        } else {
            Err(Error::Flash)
        }
    }
    fn write(&mut self, adr: Address, data: &[u8]) -> Result<(), Error> {
        self.range(adr, data.len(), Access::Write)?;
        let ok = match adr.region {
            Region::Permanent => self.permanent.write(adr.offset, data),
            Region::Leased => self
                .leased
                .as_mut()
                .ok_or(Error::Denied)?
                .write(adr.offset, data),
        };
        if ok {
            Ok(())
        } else {
            self.faulted = true;
            Err(Error::Flash)
        }
    }
    fn erase(&mut self, adr: Address) -> Result<(), Error> {
        self.range(adr, SECTOR, Access::Erase)?;
        let ok = match adr.region {
            Region::Permanent => self.permanent.erase(adr.offset, SECTOR),
            Region::Leased => self
                .leased
                .as_mut()
                .ok_or(Error::Denied)?
                .erase(adr.offset, SECTOR),
        };
        if !ok {
            self.faulted = true;
            return Err(Error::Flash);
        }
        // Detect false-success and torn erase before any payload write.
        let mut buf = [0; 256];
        for i in (0..SECTOR).step_by(buf.len()) {
            if self
                .read(
                    Address {
                        offset: adr.offset + i,
                        ..adr
                    },
                    &mut buf,
                )
                .is_err()
                || buf.iter().any(|b| *b != 0xff)
            {
                self.faulted = true;
                return Err(Error::Flash);
            }
        }
        Ok(())
    }
    fn crc(&self, adr: Address, len: usize) -> Result<u32, Error> {
        let mut buf = [0; 256];
        let mut crc = 0;
        let mut pos = 0;
        self.range(adr, len, Access::Read)?;
        while pos < len {
            let n = buf.len().min(len - pos);
            self.read(
                Address {
                    offset: adr.offset + pos,
                    ..adr
                },
                &mut buf[..n],
            )?;
            crc = crc32_update(crc, &buf[..n]);
            pos += n;
        }
        Ok(crc)
    }
    fn gaps(&self, region: Region) -> Vec<(usize, usize)> {
        if region == Region::Leased && self.leased.is_none() {
            return Vec::new();
        }
        let (_, mut at, end) = self.layout.bounds(region);
        let mut gaps = Vec::new();
        let mut occupied: Vec<(usize, usize)> = self
            .areas
            .iter()
            .filter(|a| a.region == region)
            .map(|a| (a.area.at, a.area.size()))
            .collect();
        occupied.extend(
            self.abandoned
                .iter()
                .filter(|a| a.address.region == region)
                .map(|a| (a.address.offset, a.size)),
        );
        if let Some(p) = self.pending.as_ref().filter(|p| p.address.region == region) {
            occupied.push((p.address.offset, p.size));
        }
        occupied.sort_unstable_by_key(|(start, _)| *start);
        for (start, n) in occupied {
            if start > at {
                gaps.push((at, start - at));
            }
            at = at.max(start + n);
        }
        if end > at {
            gaps.push((at, end - at));
        }
        gaps
    }
    pub fn free(&self) -> usize {
        [Region::Permanent, Region::Leased]
            .iter()
            .flat_map(|r| self.gaps(*r))
            .map(|(_, n)| n)
            .sum()
    }
    pub fn largest(&self) -> usize {
        [Region::Permanent, Region::Leased]
            .iter()
            .flat_map(|r| self.gaps(*r))
            .map(|(_, n)| n)
            .max()
            .unwrap_or(0)
            .saturating_sub(HEADER)
    }
    fn free_at(&self, adr: Address, size: usize) -> bool {
        self.gaps(adr.region).iter().any(|&(at, n)| {
            adr.offset >= at
                && adr
                    .offset
                    .checked_add(size)
                    .is_some_and(|end| end <= at + n)
        })
    }
    /// Reserve a single physical extent; no concatenation. Prefer permanent
    /// region so small projects need no leased storage. Bounded sequential
    /// erase/upload avoids legacy unchecked arbitrary offset writes.
    pub fn begin_put(&mut self, meta: Meta) -> Result<Address, Error> {
        self.reserve_put(meta, false)
    }
    pub(super) fn pending_address(&self) -> Option<Address> {
        self.pending.as_ref().map(|p| p.address)
    }
    /// Existing upload protocol identifies WASM/AOT in the first body
    /// chunk, after the master has already reported ready. Reserve/erase
    /// the extent now, but write no provisional header or payload until
    /// the caller explicitly classifies the first chunk via select_mode.
    pub fn begin_put_untyped(&mut self, meta: Meta) -> Result<Address, Error> {
        self.reserve_put(meta, true)
    }
    fn reserve_put(&mut self, meta: Meta, defer_mode: bool) -> Result<Address, Error> {
        if self.stamp.role != Role::Storage {
            return Err(Error::Denied);
        }
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        if !valid_meta(&meta) {
            return Err(Error::Metadata);
        }
        let size = sized(meta.len).ok_or(Error::Metadata)?;
        if self.next_gen == u32::MAX {
            return Err(Error::Generation);
        }
        for region in [Region::Permanent, Region::Leased] {
            for (at, n) in self.gaps(region) {
                if n < size {
                    continue;
                }
                let adr = Address { region, offset: at };
                self.range(adr, size, Access::Write)?;
                self.range(adr, size, Access::Erase)?;
                self.pending = Some(Pending {
                    address: adr,
                    size,
                    generation: self.next_gen,
                    ran: false,
                    header: encode(&meta, self.next_gen),
                    body_len: meta.len,
                    body_crc: None,
                    meta,
                    erased: 0,
                    written: 0,
                    defer_mode,
                    header_written: false,
                });
                return Ok(adr);
            }
        }
        Err(Error::NoSpace)
    }
    /// Exact snapshot entry restore; if committed and verified at same
    /// physical location already, return AlreadyPresent. Other occupied
    /// extents cannot be silently erased. Caller must authenticate all
    /// external snapshot metadata and SHA before entering restore.
    pub fn begin_restore(&mut self, entry: &SnapshotEntry) -> Result<Restore, Error> {
        if self.stamp.role != Role::Restore {
            return Err(Error::Denied);
        }
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        let (meta, generation, ran) = decode(&entry.header).ok_or(Error::Metadata)?;
        let size = sized(meta.len).ok_or(Error::Metadata)?;
        let adr = entry.location;
        self.range(adr, size, Access::Read)?;
        if let Some(area) = self.areas.iter().find(|a| a.address() == adr) {
            let existing = self.snapshot_entry(area)?;
            return if existing == *entry {
                Ok(Restore::AlreadyPresent)
            } else {
                Err(Error::Corrupt)
            };
        }
        if generation == u32::MAX
            || self.areas.iter().any(|a| a.area.gen == generation)
            || !self.free_at(adr, size)
        {
            return Err(Error::Generation);
        }
        self.range(adr, size, Access::Write)?;
        self.range(adr, size, Access::Erase)?;
        self.pending = Some(Pending {
            address: adr,
            size,
            meta,
            generation,
            ran,
            header: entry.header,
            body_len: size - HEADER,
            body_crc: Some(entry.body_crc),
            erased: 0,
            written: 0,
            defer_mode: false,
            header_written: false,
        });
        Ok(Restore::Reserved)
    }
    pub fn erase_next(&mut self) -> Result<bool, Error> {
        let p = self.pending.as_ref().ok_or(Error::Busy)?.clone();
        if p.erased == p.size {
            return Ok(false);
        }
        // Erase last sector first and header sector last, so a valid
        // provisional/tombstone span is not removed before its body.
        let adr = Address {
            offset: p.address.offset + p.size - p.erased - SECTOR,
            ..p.address
        };
        self.erase(adr)?;
        if p.erased + SECTOR == p.size && !p.defer_mode {
            self.write_provisional(p.address, p.header)?;
            self.pending.as_mut().ok_or(Error::Busy)?.header_written = true;
        }
        self.pending.as_mut().ok_or(Error::Busy)?.erased += SECTOR;
        Ok(true)
    }
    fn write_provisional(
        &mut self,
        address: Address,
        mut header: [u8; HEADER],
    ) -> Result<(), Error> {
        header[..4].fill(0xff);
        self.write(address, &header)?;
        let mut actual = [0; HEADER];
        if self.read(address, &mut actual).is_err() || actual != header {
            self.faulted = true;
            return Err(Error::Flash);
        }
        Ok(())
    }
    /// Exactly once, after all sectors are erased and before the first
    /// payload byte. A cut before this step leaves erased sectors; after
    /// it the CRC-valid provisional header reserves the entire span.
    pub fn select_mode(&mut self, mode: super::ExecutionMode) -> Result<(), Error> {
        if self.stamp.role != Role::Storage {
            return Err(Error::Denied);
        }
        let p = self.pending.as_ref().ok_or(Error::Busy)?.clone();
        if !p.defer_mode || p.header_written || p.erased != p.size || p.written != 0 {
            return Err(Error::Bounds);
        }
        let mut meta = p.meta;
        meta.mode = mode;
        let header = encode(&meta, p.generation);
        self.write_provisional(p.address, header)?;
        let current = self.pending.as_mut().ok_or(Error::Busy)?;
        current.meta = meta;
        current.header = header;
        current.header_written = true;
        Ok(())
    }
    pub fn write_next(&mut self, data: &[u8]) -> Result<(), Error> {
        let p = self.pending.as_ref().ok_or(Error::Busy)?;
        if p.erased != p.size
            || !p.header_written
            || data.is_empty()
            || p.written
                .checked_add(data.len())
                .is_none_or(|n| n > p.body_len)
        {
            return Err(Error::Bounds);
        }
        let adr = Address {
            offset: p.address.offset + HEADER + p.written,
            ..p.address
        };
        self.write(adr, data)?;
        self.pending.as_mut().ok_or(Error::Busy)?.written += data.len();
        Ok(())
    }
    /// Metadata is committed last, then header + image/body read back.
    pub fn commit(&mut self) -> Result<LocatedArea, Error> {
        let p = self.pending.as_ref().ok_or(Error::Busy)?.clone();
        if p.erased != p.size || !p.header_written || p.written != p.body_len {
            return Err(Error::Bounds);
        }
        let body = Address {
            offset: p.address.offset + HEADER,
            ..p.address
        };
        if self.crc(body, p.meta.len)? != p.meta.crc
            || match p.body_crc {
                Some(expected) => self.crc(body, p.body_len)? != expected,
                None => false,
            }
        {
            return Err(Error::Corrupt);
        }
        // All metadata was written and checked before any payload bytes.
        // Final one-way commit programs only magic; a torn magic still
        // normalizes to the verified provisional span on reopen.
        self.write(p.address, &p.header[..4])?;
        let mut readback = [0; HEADER];
        if self.read(p.address, &mut readback).is_err()
            || readback != p.header
            || self.crc(body, p.meta.len).ok() != Some(p.meta.crc)
            || p.body_crc
                .is_some_and(|expected| self.crc(body, p.body_len).ok() != Some(expected))
        {
            self.faulted = true;
            return Err(Error::Flash);
        }
        let area = LocatedArea {
            region: p.address.region,
            area: Area {
                at: p.address.offset,
                gen: p.generation,
                ran: p.ran,
                meta: p.meta,
            },
        };
        self.next_gen = self
            .next_gen
            .max(p.generation.checked_add(1).ok_or(Error::Generation)?);
        self.areas.push(area.clone());
        self.areas
            .sort_by_key(|a| (a.region == Region::Leased, a.area.at));
        self.pending = None;
        Ok(area)
    }
    /// Drop an incomplete, uncommitted reservation only. If any flash
    /// effect failed ambiguously, require reopen before any further writes.
    pub fn abort(&mut self) -> Result<(), Error> {
        if self.faulted {
            return Err(Error::Faulted);
        }
        if let Some(p) = self.pending.as_ref().cloned() {
            for i in (0..p.size).step_by(SECTOR).rev() {
                self.erase(Address {
                    offset: p.address.offset + i,
                    ..p.address
                })?;
            }
        }
        self.pending = None;
        Ok(())
    }
    /// Runtime upload timeout/cancel path: no flash erase in this call.
    /// A written provisional header continues to reserve the whole span.
    /// Reclaim later, at most one sector per background/scan step. Before
    /// a header existed no payload could have been written.
    pub fn abandon_pending(&mut self) -> Result<(), Error> {
        if self.faulted {
            return Err(Error::Faulted);
        }
        if let Some(p) = self.pending.take() {
            if p.header_written {
                self.next_gen = self
                    .next_gen
                    .max(p.generation.checked_add(1).ok_or(Error::Generation)?);
                self.abandoned.push(Abandoned::new(p.address, p.size));
            }
        }
        Ok(())
    }
    fn exact_area(&self, area: &LocatedArea) -> Result<(), Error> {
        if self.areas.iter().any(|a| a == area) {
            Ok(())
        } else {
            Err(Error::Metadata)
        }
    }
    pub fn xip_extent(&self, area: &LocatedArea) -> Result<Range<u32>, Error> {
        if area.area.meta.mode != super::ExecutionMode::AotXip {
            return Err(Error::Metadata);
        }
        self.mapped_extent(area)
    }

    /// Exact read-only view of a live record, including interpreted WASM
    /// and project copy. Authorization always requires Storage role;
    /// Snapshot/Restore cannot expose a mapped view.
    pub fn mapped_extent(&self, area: &LocatedArea) -> Result<Range<u32>, Error> {
        self.exact_area(area)?;
        self.range(
            Address {
                region: area.region,
                offset: area.area.data_at(),
            },
            area.area.meta.len,
            Access::MapXip,
        )
    }

    pub fn mark_ran(&mut self, area: &LocatedArea) -> Result<(), Error> {
        if self.stamp.role != Role::Storage {
            return Err(Error::Denied);
        }
        self.exact_area(area)?;
        if area.area.ran {
            return Ok(());
        }
        self.write(
            Address {
                offset: area.area.at + AT_RAN,
                ..area.address()
            },
            &[0],
        )?;
        let mut marker = [0xff];
        if self
            .read(
                Address {
                    offset: area.area.at + AT_RAN,
                    ..area.address()
                },
                &mut marker,
            )
            .is_err()
            || marker != [0]
        {
            self.faulted = true;
            return Err(Error::Flash);
        }
        self.areas
            .iter_mut()
            .find(|a| *a == area)
            .ok_or(Error::Metadata)?
            .area
            .ran = true;
        Ok(())
    }
    /// Caller must already stop/unmap physical area; authority rechecks
    /// that no old XIP handle can be used during write. Never free on a
    /// failed forget (unlike the legacy API, which remains untouched).
    pub fn remove(&mut self, area: &LocatedArea) -> Result<(), Error> {
        if self.stamp.role != Role::Storage {
            return Err(Error::Denied);
        }
        let pos = self
            .areas
            .iter()
            .position(|a| a == area)
            .ok_or(Error::Metadata)?;
        self.write(area.address(), &[0; 4])?;
        let mut magic = [0xff; 4];
        if self.read(area.address(), &mut magic).is_err() || magic != [0; 4] {
            self.faulted = true;
            return Err(Error::Flash);
        }
        self.areas.remove(pos);
        self.abandoned
            .push(Abandoned::new(area.address(), area.area.size()));
        Ok(())
    }
    /// Reclaim known incomplete/tombstoned spans only. Erase every body
    /// sector before erasing the header; a cut leaves the span marker
    /// recoverable until no interior record bytes remain. Unknown/corrupt
    /// headers require authenticated repair, not scanning inside payload.
    /// Erase at most one sector (body last-to-first, header last). No
    /// partially erased extent is reported free. After a restart the
    /// provisional header reserves the whole span again and erases can
    /// be repeated safely.
    pub fn has_abandoned(&self) -> bool {
        !self.faulted && self.pending.is_none() && !self.abandoned.is_empty()
    }
    pub fn reclaim_abandoned_next(&mut self) -> Result<ReclaimStep, Error> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        if self.faulted {
            return Err(Error::Faulted);
        }
        let Some(a) = self.abandoned.last().copied() else {
            return Ok(ReclaimStep::Idle);
        };
        let adr = Address {
            offset: a.address.offset + a.size - a.erased - SECTOR,
            ..a.address
        };
        self.erase(adr)?;
        if a.erased + SECTOR == a.size {
            self.abandoned.pop();
            Ok(ReclaimStep::Area)
        } else {
            self.abandoned.last_mut().ok_or(Error::Metadata)?.erased += SECTOR;
            Ok(ReclaimStep::Sector)
        }
    }
    pub fn reclaim_abandoned(&mut self) -> Result<usize, Error> {
        let mut count = 0;
        loop {
            match self.reclaim_abandoned_next()? {
                ReclaimStep::Idle => return Ok(count),
                ReclaimStep::Sector => {}
                ReclaimStep::Area => count += 1,
            }
        }
    }
    /// Snapshot is read-only and includes *all* committed versions plus
    /// physical positions, exact header and allocated body including padding.
    pub fn snapshot_entry(&self, area: &LocatedArea) -> Result<SnapshotEntry, Error> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        self.exact_area(area)?;
        let adr = area.address();
        let mut header = [0; HEADER];
        self.read(adr, &mut header)?;
        let (meta, generation, ran) = decode(&header).ok_or(Error::Corrupt)?;
        if meta != area.area.meta || generation != area.area.gen || ran != area.area.ran {
            return Err(Error::Corrupt);
        }
        let body = Address {
            offset: adr.offset + HEADER,
            ..adr
        };
        if self.crc(body, meta.len)? != meta.crc {
            return Err(Error::Corrupt);
        }
        SnapshotEntry::from_parts(adr, header, self.crc(body, area.area.size() - HEADER)?)
    }
    pub fn snapshot(&self) -> Result<Vec<SnapshotEntry>, Error> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        self.areas
            .iter()
            .map(|area| self.snapshot_entry(area))
            .collect()
    }
    /// Bounded streaming of body (image + exact padding) for independent
    /// external SHA-256 backup/readback. Snapshot caller must quiesce all
    /// module writes and hold exclusive snapshot lock for the whole stream.
    pub fn read_snapshot(
        &self,
        entry: &SnapshotEntry,
        offset: usize,
        out: &mut [u8],
    ) -> Result<(), Error> {
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        let area = self
            .areas
            .iter()
            .find(|a| a.address() == entry.location)
            .ok_or(Error::Metadata)?;
        let mut header = [0; HEADER];
        self.read(entry.location, &mut header)?;
        if header != entry.header
            || out.is_empty()
            || offset
                .checked_add(out.len())
                .is_none_or(|end| end > entry.body_len())
            || entry.body_len() != area.area.size() - HEADER
        {
            return Err(Error::Bounds);
        }
        self.read(
            Address {
                offset: entry.location.offset + HEADER + offset,
                ..entry.location
            },
            out,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::{crc32, ExecutionMode, RamFlash, Storage};
    use super::*;
    use alloc::{rc::Rc, string::String, vec};
    use core::cell::Cell;

    #[derive(Clone)]
    pub(super) struct Policy {
        live: Rc<Cell<Stamp>>,
        deny: Rc<Cell<Option<Access>>>,
    }
    impl Authority for Policy {
        fn allows(&self, stamp: Stamp, _: Address, _: usize, access: Access) -> bool {
            self.live.get() == stamp && self.deny.get() != Some(access)
        }
    }
    fn stamp(role: Role) -> Stamp {
        Stamp {
            generation: 1,
            transaction: [5; 16],
            revision: 1,
            boot_id: 2,
            role,
        }
    }
    fn policy(role: Role) -> Policy {
        Policy {
            live: Rc::new(Cell::new(stamp(role))),
            deny: Rc::new(Cell::new(None)),
        }
    }
    pub(super) fn layout() -> Layout {
        // miniature disjoint geometry, same sector/guard rules
        Layout {
            permanent_base: 0x10000,
            permanent_bytes: 4 * SECTOR,
            recovery_base: 0x20000,
            recovery_bytes: 5 * SECTOR,
        }
    }
    pub(super) type Store = ExtentStorage<RamFlash, RamFlash, Policy>;
    pub(super) fn new(role: Role) -> Store {
        let l = layout();
        let a = policy(role);
        ExtentStorage::open(
            RamFlash::new(l.permanent_bytes),
            Some(RamFlash::new(l.recovery_bytes)),
            a,
            stamp(role),
            l,
        )
        .unwrap()
    }
    fn meta(name: &str, data: &[u8]) -> Meta {
        Meta {
            name: String::from(name),
            len: data.len(),
            crc: crc32(data),
            mode: ExecutionMode::AotXip,
            memory: 4096,
            allow: String::from("millis,gpio_read"),
        }
    }
    pub(super) fn put(s: &mut Store, name: &str, data: &[u8]) -> LocatedArea {
        s.begin_put(meta(name, data)).unwrap();
        while s.erase_next().unwrap() {}
        for chunk in data.chunks(257) {
            s.write_next(chunk).unwrap();
        }
        s.commit().unwrap()
    }
    fn reopen(s: Store, role: Role) -> Store {
        let (p, l, a) = s.into_parts();
        a.live.set(stamp(role));
        ExtentStorage::open(p, l, a, stamp(role), layout()).unwrap()
    }

    #[test]
    fn snapshot_role_cannot_mutate_even_with_permissive_authority() {
        let mut old = new(Role::Storage);
        let area = put(&mut old, "x", &[1, 2, 3]);
        let before = old.snapshot().unwrap();
        let mut read = reopen(old, Role::Snapshot);
        assert_eq!(read.snapshot().unwrap(), before);
        assert!(read.begin_put(meta("y", &[4])).is_err());
        assert!(read.mark_ran(&area).is_err());
        assert!(read.xip_extent(&area).is_err());
        assert!(read.range(area.address(), 1, Access::Write).is_err());
        assert!(read.range(area.address(), SECTOR, Access::Erase).is_err());
        assert_eq!(read.snapshot().unwrap(), before);
    }

    #[test]
    fn deferred_mode_matches_existing_upload_protocol_and_cut_boundaries() {
        let body = vec![0x77; SECTOR + 100];
        let mut initial = meta("late-mode", &body);
        initial.mode = ExecutionMode::Interpreter;
        let mut s = new(Role::Storage);
        let at = s.begin_put_untyped(initial.clone()).unwrap();
        assert_eq!(s.select_mode(ExecutionMode::AotXip), Err(Error::Bounds));
        while s.erase_next().unwrap() {}
        assert_eq!(s.write_next(&body[..100]), Err(Error::Bounds));
        // A reset before the first chunk leaves completely erased free space.
        s = reopen(s, Role::Storage);
        assert!(s.areas().is_empty());
        assert_eq!(s.free(), 8 * SECTOR);
        assert_eq!(s.begin_put_untyped(initial.clone()).unwrap(), at);
        while s.erase_next().unwrap() {}
        s.select_mode(ExecutionMode::AotXip).unwrap();
        assert_eq!(
            s.select_mode(ExecutionMode::Interpreter),
            Err(Error::Bounds)
        );
        s.write_next(&body[..257]).unwrap();
        // After provisional header an interrupted body is abandoned,
        // never scanned as an independent area.
        s = reopen(s, Role::Storage);
        assert!(s.areas().is_empty());
        assert_eq!(s.reclaim_abandoned().unwrap(), 1);
        assert_eq!(s.begin_put_untyped(initial).unwrap(), at);
        while s.erase_next().unwrap() {}
        s.select_mode(ExecutionMode::AotXip).unwrap();
        for chunk in body.chunks(257) {
            s.write_next(chunk).unwrap();
        }
        let area = s.commit().unwrap();
        assert_eq!(area.area.meta.mode, ExecutionMode::AotXip);
        assert!(s.xip_extent(&area).is_ok());
        let s = reopen(s, Role::Storage);
        assert_eq!(s.winner("late-mode"), Some(&area));
    }
    #[test]
    fn cancel_and_incremental_reclaim_preserve_reserved_span_across_reset() {
        let data = vec![0x68; 2 * SECTOR];
        let mut s = new(Role::Storage);
        let total = s.free();
        let at = s.begin_put_untyped(meta("cancel", &data)).unwrap();
        while s.erase_next().unwrap() {}
        s.select_mode(ExecutionMode::Interpreter).unwrap();
        s.write_next(&data[..800]).unwrap();
        let reserved = s.free();
        assert!(reserved < total);
        s.abandon_pending().unwrap();
        assert_eq!(s.free(), reserved); // no blocking erase, no false free space
        assert_eq!(s.reclaim_abandoned_next().unwrap(), ReclaimStep::Sector);
        assert_eq!(s.free(), reserved);
        s = reopen(s, Role::Storage);
        assert_eq!(s.free(), reserved);
        assert_eq!(s.reclaim_abandoned_next().unwrap(), ReclaimStep::Sector);
        assert_eq!(s.reclaim_abandoned_next().unwrap(), ReclaimStep::Sector);
        assert_eq!(s.free(), reserved);
        assert_eq!(s.reclaim_abandoned_next().unwrap(), ReclaimStep::Area);
        assert_eq!(s.reclaim_abandoned_next().unwrap(), ReclaimStep::Idle);
        assert_eq!(s.free(), total);
        assert_eq!(s.begin_put_untyped(meta("new", &data)).unwrap(), at);
        s.abandon_pending().unwrap(); // before header: no body written, free immediately
        assert_eq!(s.free(), total);
    }
    #[test]
    fn separate_regions_never_cross_header_or_gap_and_xip_contiguous() {
        let mut s = new(Role::Storage);
        assert_eq!(s.capacity(), 8 * SECTOR);
        assert_eq!(s.largest(), 4 * SECTOR - HEADER);
        assert_eq!(
            s.begin_put(meta("huge", &vec![0; 4 * SECTOR])),
            Err(Error::NoSpace)
        );
        let full = put(&mut s, "full", &vec![1; 4 * SECTOR - HEADER]);
        assert_eq!(
            full.address(),
            Address {
                region: Region::Permanent,
                offset: 0
            }
        );
        let lease = put(&mut s, "lease", &[2; 128]);
        assert_eq!(
            lease.address(),
            Address {
                region: Region::Leased,
                offset: SECTOR
            }
        );
        assert_eq!(s.xip_extent(&lease).unwrap(), 0x21100..0x21180);
        assert_eq!(
            s.range(
                Address {
                    region: Region::Leased,
                    offset: 0
                },
                SECTOR,
                Access::Erase
            ),
            Err(Error::Bounds)
        );
        assert_eq!(
            s.range(
                Address {
                    region: Region::Leased,
                    offset: 5 * SECTOR - 1
                },
                2,
                Access::Write
            ),
            Err(Error::Bounds)
        );
        assert_eq!(
            s.range(
                Address {
                    region: Region::Permanent,
                    offset: 4 * SECTOR - 1
                },
                2,
                Access::Read
            ),
            Err(Error::Bounds)
        );
        let (_, lease, _) = s.into_parts();
        assert!(lease.unwrap().bytes[..SECTOR].iter().all(|b| *b == 0xff));
        let l = Layout::transient4("esp32c6").unwrap();
        assert_eq!(l.permanent_bytes + l.recovery_bytes - SECTOR, 1424 * 1024);
    }

    #[test]
    fn globally_unique_generation_and_started_winner_across_regions() {
        let mut s = new(Role::Storage);
        let old = put(&mut s, "pump", &vec![1; 4 * SECTOR - HEADER]);
        s.mark_ran(&old).unwrap();
        let latest = put(&mut s, "pump", &[2; 100]);
        assert_eq!(latest.region, Region::Leased);
        assert!(latest.area.gen > old.area.gen);
        assert_eq!(s.winner("pump").unwrap().region, Region::Permanent);
        let mut s = reopen(s, Role::Storage);
        assert_eq!(s.winner("pump").unwrap().region, Region::Permanent);
        s.mark_ran(&latest).unwrap();
        let s = reopen(s, Role::Storage);
        assert_eq!(s.winner("pump").unwrap().region, Region::Leased);
        assert_eq!(s.snapshot().unwrap().len(), 2); // snapshot preserves both versions
    }

    #[test]
    fn authority_revocation_blocks_erase_write_commit_and_xip() {
        let mut s = new(Role::Storage);
        let a = put(&mut s, "full", &vec![1; 4 * SECTOR - HEADER]);
        let b = put(&mut s, "lease", &[3; 100]);
        let changed = Stamp {
            revision: 2,
            ..stamp(Role::Storage)
        };
        s.authority.live.set(changed);
        assert_eq!(s.xip_extent(&b), Err(Error::Denied));
        assert_eq!(s.remove(&a), Err(Error::Denied));
        s.authority.live.set(stamp(Role::Storage));
        s.begin_put(meta("new", &[1; 5])).unwrap();
        s.authority.live.set(changed);
        assert_eq!(s.erase_next(), Err(Error::Denied));
        s.authority.live.set(stamp(Role::Storage));
        while s.erase_next().unwrap() {}
        s.authority.deny.set(Some(Access::Write));
        assert_eq!(s.write_next(&[1; 5]), Err(Error::Denied));
        s.authority.deny.set(None);
        s.write_next(&[1; 5]).unwrap();
        s.authority.live.set(changed);
        assert_eq!(s.commit(), Err(Error::Denied));
    }

    fn frozen(s: &Store) -> Vec<(SnapshotEntry, Vec<u8>)> {
        s.snapshot()
            .unwrap()
            .into_iter()
            .map(|e| {
                let mut body = vec![0; e.body_len()];
                for (i, buf) in body.chunks_mut(113).enumerate() {
                    s.read_snapshot(&e, i * 113, buf).unwrap();
                }
                (e, body)
            })
            .collect()
    }
    fn restore_one(dst: &mut Store, entry: &SnapshotEntry, body: &[u8]) {
        if dst.begin_restore(entry).unwrap() == Restore::AlreadyPresent {
            return;
        }
        while dst.erase_next().unwrap() {}
        for chunk in body.chunks(127) {
            dst.write_next(chunk).unwrap();
        }
        dst.commit().unwrap();
    }
    #[test]
    fn restore_exact_metadata_generation_body_padding_and_resume_partial() {
        let mut s = new(Role::Storage);
        let old = put(&mut s, "pump", &vec![1; 4 * SECTOR - HEADER]);
        s.mark_ran(&old).unwrap();
        let latest = put(&mut s, "pump", &[2; 900]);
        s.mark_ran(&latest).unwrap();
        let backup = frozen(&s);
        let mut dst = new(Role::Restore);
        for (entry, body) in &backup {
            assert_eq!(dst.begin_restore(entry).unwrap(), Restore::Reserved);
            while dst.erase_next().unwrap() {}
            dst.write_next(&body[..100]).unwrap();
            // power cut before committed header; re-open only durable flash.
            dst = reopen(dst, Role::Restore);
            assert_eq!(dst.reclaim_abandoned().unwrap(), 1);
            restore_one(&mut dst, entry, body);
            assert_eq!(dst.begin_restore(entry).unwrap(), Restore::AlreadyPresent);
        }
        assert_eq!(frozen(&dst), backup);
        let winner = dst.winner("pump").unwrap().clone();
        assert_eq!(dst.xip_extent(&winner), Err(Error::Denied));
        let mut dst = reopen(dst, Role::Storage);
        assert!(dst.xip_extent(dst.winner("pump").unwrap()).is_ok());
        let next = put(&mut dst, "next", &[9; 10]);
        assert!(next.area.gen > latest.area.gen);
        let (_, lease, _) = dst.into_parts();
        assert!(lease.unwrap().bytes[..SECTOR].iter().all(|b| *b == 0xff));
    }
    #[test]
    fn restore_rejects_bad_body_crc_and_header_sector_target() {
        let mut s = new(Role::Storage);
        put(&mut s, "a", &[1; 200]);
        let mut snap = frozen(&s).pop().unwrap();
        let forbidden = SnapshotEntry::from_parts(
            Address {
                region: Region::Leased,
                offset: 0,
            },
            *snap.0.header(),
            snap.0.body_crc(),
        )
        .unwrap();
        let mut dst = new(Role::Restore);
        assert_eq!(dst.begin_restore(&forbidden), Err(Error::Bounds));
        snap.1[300] ^= 1; // corrupt padding only, image CRC still good
        dst.begin_restore(&snap.0).unwrap();
        while dst.erase_next().unwrap() {}
        dst.write_next(&snap.1).unwrap();
        assert_eq!(dst.commit(), Err(Error::Corrupt));
        dst.abort().unwrap();
        let dst = reopen(dst, Role::Restore);
        assert!(dst.areas().is_empty());
    }
    #[test]
    fn existing_crbm_bytes_reused_without_legacy_abi_change() {
        let l = layout();
        let data = [7; 200];
        let mut legacy = Storage::open(RamFlash::new(l.permanent_bytes));
        let at = legacy.reserve(data.len()).unwrap();
        legacy.erase_sector(at).unwrap();
        legacy.write(at, 0, &data).unwrap();
        let area = legacy.commit(at, meta("old", &data)).unwrap().clone();
        legacy.mark_ran(at);
        let s = ExtentStorage::<_, RamFlash, _>::open(
            legacy.flash().clone(),
            None,
            policy(Role::Storage),
            stamp(Role::Storage),
            l,
        )
        .unwrap();
        assert_eq!(s.capacity(), 4 * SECTOR);
        let found = s.winner("old").unwrap();
        assert_eq!(found.area.meta, area.meta);
        assert_eq!(found.area.gen, area.gen);
        assert!(found.area.ran);
        let backup = frozen(&s);
        let (p, _, _) = s.into_parts();
        let restored = Storage::open(p);
        assert_eq!(restored.find("old").unwrap().meta, area.meta);
        assert_eq!(backup[0].0.address().region, Region::Permanent);
    }

    #[test]
    fn nested_record_never_loaded_after_torn_final_magic_or_reclaim() {
        let mut s = new(Role::Storage);
        let inner = [9; 64];
        let header = encode(&meta("nested", &inner), 99);
        let mut outer = vec![0x11; 2 * SECTOR];
        let interior = SECTOR - HEADER;
        outer[interior..interior + HEADER].copy_from_slice(&header);
        outer[interior + HEADER..interior + HEADER + inner.len()].copy_from_slice(&inner);
        let adr = s.begin_put(meta("outer", &outer)).unwrap();
        assert_eq!(adr.offset, 0);
        while s.erase_next().unwrap() {}
        s.write_next(&outer).unwrap();
        let (p, l, a) = s.into_parts();
        for count in 0..5 {
            let mut torn = p.clone();
            if count < 4 {
                torn.bytes[..count].copy_from_slice(&MAGIC.to_le_bytes()[..count]);
            } else {
                // Incomplete NOR programming within a single magic byte.
                torn.bytes[..4].copy_from_slice(&MAGIC.to_le_bytes());
                torn.bytes[0] |= 0x80;
            }
            // Reopen after incomplete programming of final magic. The
            // reconstructed metadata and CRC make outer span unexecutable.
            let mut restart =
                ExtentStorage::open(torn, l.clone(), a.clone(), stamp(Role::Storage), layout())
                    .unwrap();
            assert!(restart.winner("nested").is_none());
            assert!(restart.areas().is_empty());
            assert_eq!(restart.abandoned.len(), 1);
            // Simulate power cut mid-reclaim after last body sector erased.
            restart.permanent.erase(2 * SECTOR, SECTOR);
            let mut restart = reopen(restart, Role::Storage);
            assert_eq!(restart.abandoned.len(), 1);
            assert!(restart.winner("nested").is_none());
            assert_eq!(restart.reclaim_abandoned().unwrap(), 1);
            let restart = reopen(restart, Role::Storage);
            assert!(restart.areas().is_empty());
            assert_eq!(restart.free(), 8 * SECTOR);
        }
        let mut torn = p;
        torn.bytes[AT_RAN] ^= 1; // normalized metadata CRC invalid
                                 // AT_RAN is normalized for CRC, so corrupt another signed header
                                 // field to emulate a torn provisional metadata write.
        torn.bytes[super::super::AT_VERSION] ^= 1;
        assert!(matches!(
            ExtentStorage::open(torn, l, a, stamp(Role::Storage), layout()),
            Err(Error::Corrupt)
        ));
    }
    #[test]
    fn tombstone_reclaim_and_partial_provisional_metadata_fail_closed() {
        let mut s = new(Role::Storage);
        let area = put(&mut s, "old", &vec![0x55; 2 * SECTOR]);
        s.remove(&area).unwrap();
        let mut s = reopen(s, Role::Storage);
        assert!(s.areas().is_empty());
        assert_eq!(s.abandoned.len(), 1);
        assert_eq!(s.reclaim_abandoned().unwrap(), 1);
        let s = reopen(s, Role::Storage);
        assert_eq!(s.free(), 8 * SECTOR);
        let (mut p, l, a) = s.into_parts();
        // Torn provisional header metadata written before any payload.
        p.bytes[4] = 0x02;
        assert!(p.bytes[HEADER..].iter().all(|b| *b == 0xff));
        assert!(matches!(
            ExtentStorage::open(p, l, a, stamp(Role::Storage), layout()),
            Err(Error::Corrupt)
        ));
    }
}
