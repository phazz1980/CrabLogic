//! Canonical streaming CRBM backup format for a future authenticated,
//! confidential host transport. This is format/integrity only, NOT trust.
//! The external SHA/signature and durable authority must be verified before
//! a receiver uses RestoreOwnership. Never send this over the plaintext lab.
use super::{
    crc32_update, decode, Address, Authority, Error, ExtentStorage, Flash, Layout, Region,
    SnapshotEntry, HEADER, SECTOR,
};
use alloc::vec::Vec;
const MAGIC: &[u8; 8] = b"CRBS1\0\0\0";
pub const ARCHIVE_HEADER: usize = 16;
pub const ENTRY_HEADER: usize = 12 + HEADER;
const MAX_ENTRIES: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArchiveError {
    Io,
    Format,
    Corrupt,
    Storage(Error),
}
impl From<Error> for ArchiveError {
    fn from(e: Error) -> Self {
        Self::Storage(e)
    }
}
pub trait Sink {
    fn write_all(&mut self, data: &[u8]) -> bool;
}
pub trait Source {
    fn read_exact(&mut self, data: &mut [u8]) -> bool;
    fn eof(&mut self) -> bool;
}

fn region_id(region: Region) -> u8 {
    match region {
        Region::Permanent => 0,
        Region::Leased => 1,
    }
}
fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes(b.try_into().expect("fixed field"))
}
fn max_count(layout: Layout) -> usize {
    let (_, _, p) = layout.bounds(Region::Permanent);
    let (_, start, l) = layout.bounds(Region::Leased);
    ((p + l - start) / SECTOR).min(MAX_ENTRIES)
}
fn max_archive(layout: Layout) -> usize {
    let (_, _, p) = layout.bounds(Region::Permanent);
    let (_, start, l) = layout.bounds(Region::Leased);
    ARCHIVE_HEADER + p + l - start + max_count(layout) * (ENTRY_HEADER - HEADER)
}
fn entry_bytes(e: &SnapshotEntry) -> Result<[u8; ENTRY_HEADER], ArchiveError> {
    let mut b = [0; ENTRY_HEADER];
    b[0] = region_id(e.address().region);
    b[4..8].copy_from_slice(
        &u32::try_from(e.address().offset)
            .map_err(|_| ArchiveError::Format)?
            .to_le_bytes(),
    );
    b[8..12].copy_from_slice(&e.body_crc().to_le_bytes());
    b[12..].copy_from_slice(e.header());
    Ok(b)
}
impl<P: Flash, L: Flash, A: Authority> ExtentStorage<P, L, A> {
    /// Exact archive size without collecting every header into RAM. Caller
    /// holds the exclusive snapshot lock until streaming and external
    /// digest/readback finish. Includes every committed version/project.
    pub fn archive_size(&self) -> Result<usize, ArchiveError> {
        if self.faulted {
            return Err(Error::Faulted.into());
        }
        if self.pending.is_some() {
            return Err(Error::Busy.into());
        }
        if self.areas.len() > max_count(self.layout) {
            return Err(ArchiveError::Format);
        }
        let mut bytes = ARCHIVE_HEADER;
        for a in self.areas() {
            bytes = bytes
                .checked_add(ENTRY_HEADER)
                .and_then(|v| v.checked_add(a.area.size() - HEADER))
                .ok_or(ArchiveError::Format)?;
        }
        if bytes > max_archive(self.layout) {
            return Err(ArchiveError::Format);
        }
        Ok(bytes)
    }
    /// Header, then metadata + complete allocated body for each area in
    /// canonical physical order. 1024-byte transport scratch, no archive
    /// allocation. Sink may compute SHA-256 and count streamed bytes.
    pub fn write_archive(&self, sink: &mut impl Sink) -> Result<usize, ArchiveError> {
        let total = self.archive_size()?;
        let mut header = [0; ARCHIVE_HEADER];
        header[..8].copy_from_slice(MAGIC);
        header[8..10].copy_from_slice(&(self.areas.len() as u16).to_le_bytes());
        header[12..16].copy_from_slice(&(total as u32).to_le_bytes());
        if !sink.write_all(&header) {
            return Err(ArchiveError::Io);
        }
        let mut scratch = [0u8; 1024];
        for a in self.areas() {
            let entry = self.snapshot_entry(a)?;
            if !sink.write_all(&entry_bytes(&entry)?) {
                return Err(ArchiveError::Io);
            }
            let mut crc = 0;
            let mut off = 0;
            while off < entry.body_len() {
                let n = (entry.body_len() - off).min(scratch.len());
                self.read_snapshot(&entry, off, &mut scratch[..n])?;
                crc = crc32_update(crc, &scratch[..n]);
                if !sink.write_all(&scratch[..n]) {
                    return Err(ArchiveError::Io);
                }
                off += n;
            }
            if crc != entry.body_crc() {
                return Err(ArchiveError::Corrupt);
            }
        }
        Ok(total)
    }
}

/// Bounded sequential index/body decoder. It verifies format and body CRC,
/// not external authenticity. Any error is terminal; discard the reader.
/// Callers must not mark a restored area committed until its entire body
/// passed verification, and must authenticate the whole immutable archive
/// via the protected backup evidence before allowing actual flash writes.
pub struct Reader<S> {
    source: S,
    layout: Layout,
    count: usize,
    remaining: usize,
    body: usize,
    body_crc: u32,
    crc: u32,
    last: Option<(u8, usize)>,
    generations: Vec<u32>,
}
impl<S: Source> Reader<S> {
    pub fn open(mut source: S, layout: Layout) -> Result<Self, ArchiveError> {
        let mut h = [0; ARCHIVE_HEADER];
        if !source.read_exact(&mut h) {
            return Err(ArchiveError::Io);
        }
        if &h[..8] != MAGIC || h[10..12] != [0, 0] {
            return Err(ArchiveError::Format);
        }
        let count = u16::from_le_bytes(h[8..10].try_into().unwrap()) as usize;
        let total = le32(&h[12..16]) as usize;
        if count > max_count(layout)
            || total > max_archive(layout)
            || total < ARCHIVE_HEADER + count * (ENTRY_HEADER + SECTOR - HEADER)
            || (count == 0 && total != ARCHIVE_HEADER)
        {
            return Err(ArchiveError::Format);
        }
        Ok(Self {
            source,
            layout,
            count,
            remaining: total - ARCHIVE_HEADER,
            body: 0,
            body_crc: 0,
            crc: 0,
            last: None,
            generations: Vec::with_capacity(count),
        })
    }
    pub fn next_entry(&mut self) -> Result<Option<SnapshotEntry>, ArchiveError> {
        if self.body != 0 {
            return Err(ArchiveError::Format);
        }
        if self.count == 0 {
            return if self.remaining == 0 {
                Ok(None)
            } else {
                Err(ArchiveError::Format)
            };
        }
        if self.remaining < ENTRY_HEADER {
            return Err(ArchiveError::Format);
        }
        let mut b = [0; ENTRY_HEADER];
        if !self.source.read_exact(&mut b) {
            return Err(ArchiveError::Io);
        }
        if b[1..4] != [0; 3] {
            return Err(ArchiveError::Format);
        }
        let region = match b[0] {
            0 => Region::Permanent,
            1 => Region::Leased,
            _ => return Err(ArchiveError::Format),
        };
        let address = Address {
            region,
            offset: le32(&b[4..8]) as usize,
        };
        let header: [u8; HEADER] = b[12..].try_into().map_err(|_| ArchiveError::Format)?;
        let (_, gen, _) = decode(&header).ok_or(ArchiveError::Format)?;
        let entry = SnapshotEntry::from_parts(address, header, le32(&b[8..12]))?;
        let (_, min, max) = self.layout.bounds(region);
        let end = address
            .offset
            .checked_add(HEADER + entry.body_len())
            .ok_or(ArchiveError::Format)?;
        if address.offset < min
            || end > max
            || self
                .last
                .is_some_and(|(r, e)| r > b[0] || (r == b[0] && address.offset < e))
            || self.generations.contains(&gen)
            || ENTRY_HEADER + entry.body_len() > self.remaining
        {
            return Err(ArchiveError::Format);
        }
        self.generations.push(gen);
        self.last = Some((b[0], end));
        self.count -= 1;
        self.remaining -= ENTRY_HEADER;
        self.body = entry.body_len();
        self.body_crc = entry.body_crc();
        self.crc = 0;
        Ok(Some(entry))
    }
    pub fn read_body(&mut self, out: &mut [u8]) -> Result<usize, ArchiveError> {
        if self.body == 0 {
            return Ok(0);
        }
        if out.is_empty() {
            return Err(ArchiveError::Format);
        }
        let n = out.len().min(self.body);
        if !self.source.read_exact(&mut out[..n]) {
            return Err(ArchiveError::Io);
        }
        self.crc = crc32_update(self.crc, &out[..n]);
        self.body -= n;
        self.remaining -= n;
        if self.body == 0 && self.crc != self.body_crc {
            return Err(ArchiveError::Corrupt);
        }
        Ok(n)
    }
    pub fn finish(mut self) -> Result<S, ArchiveError> {
        if self.count != 0 || self.body != 0 || self.remaining != 0 || !self.source.eof() {
            return Err(ArchiveError::Format);
        }
        Ok(self.source)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{layout, new, put};
    use super::super::{Restore, Role};
    use super::*;
    struct Bytes(Vec<u8>);
    impl Sink for Bytes {
        fn write_all(&mut self, b: &[u8]) -> bool {
            self.0.extend_from_slice(b);
            true
        }
    }
    struct Slice<'a>(&'a [u8]);
    impl Source for Slice<'_> {
        fn read_exact(&mut self, b: &mut [u8]) -> bool {
            if self.0.len() < b.len() {
                return false;
            }
            let (a, rest) = self.0.split_at(b.len());
            b.copy_from_slice(a);
            self.0 = rest;
            true
        }
        fn eof(&mut self) -> bool {
            self.0.is_empty()
        }
    }
    #[test]
    fn archive_actual_crbm_extents_restore_and_corruptions() {
        let mut old = new(Role::Storage);
        let a = put(&mut old, "large", &alloc::vec![7;4*SECTOR-HEADER]);
        let b = put(&mut old, "second", &[9; 100]);
        old.mark_ran(&a).unwrap();
        old.mark_ran(&b).unwrap();
        let mut bytes = Bytes(Vec::new());
        let n = old.write_archive(&mut bytes).unwrap();
        assert_eq!(n, bytes.0.len());
        // Cross-crate host decoder must accept the identical real CRBM
        // bytes generated by this two-extent storage fixture.
        assert_eq!(
            bytes.0,
            include_bytes!(
                "../../../specs/modular-master-ota/transient4-receiver/fixtures-large/archive.crbs"
            )
        );
        assert_eq!(n, old.archive_size().unwrap());
        let mut reader = Reader::open(Slice(&bytes.0), layout()).unwrap();
        let mut dest = new(Role::Restore);
        let mut scratch = [0; 333];
        while let Some(e) = reader.next_entry().unwrap() {
            assert_eq!(dest.begin_restore(&e).unwrap(), Restore::Reserved);
            while dest.erase_next().unwrap() {}
            loop {
                let n = reader.read_body(&mut scratch).unwrap();
                if n == 0 {
                    break;
                }
                dest.write_next(&scratch[..n]).unwrap();
            }
            dest.commit().unwrap();
        }
        reader.finish().unwrap();
        assert_eq!(old.snapshot().unwrap(), dest.snapshot().unwrap());
        // Tampered body, malformed entry reserved bits and extra trailing
        // bytes are each refused (independent authenticated SHA still required).
        let mut corrupt = bytes.0.clone();
        corrupt[ARCHIVE_HEADER + ENTRY_HEADER + 5] ^= 1;
        let mut reader = Reader::open(Slice(&corrupt), layout()).unwrap();
        reader.next_entry().unwrap();
        loop {
            match reader.read_body(&mut scratch) {
                Err(ArchiveError::Corrupt) => break,
                Ok(0) => panic!("corruption passed"),
                Ok(_) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
        let mut bad = bytes.0.clone();
        bad[ARCHIVE_HEADER + 1] = 1;
        let mut reader = Reader::open(Slice(&bad), layout()).unwrap();
        assert_eq!(reader.next_entry(), Err(ArchiveError::Format));
        let mut overlap = bytes.0.clone();
        let second = ARCHIVE_HEADER + ENTRY_HEADER + 4 * SECTOR - HEADER;
        overlap[second] = 0;
        overlap[second + 4..second + 8].fill(0);
        let mut reader = Reader::open(Slice(&overlap), layout()).unwrap();
        reader.next_entry().unwrap();
        while reader.read_body(&mut scratch).unwrap() != 0 {}
        assert_eq!(reader.next_entry(), Err(ArchiveError::Format));
        let mut reader = Reader::open(Slice(&bytes.0[..bytes.0.len() - 1]), layout()).unwrap();
        reader.next_entry().unwrap();
        while reader.read_body(&mut scratch).unwrap() != 0 {}
        reader.next_entry().unwrap();
        loop {
            match reader.read_body(&mut scratch) {
                Err(ArchiveError::Io) => break,
                Ok(0) => panic!("truncated payload accepted"),
                Ok(_) => {}
                Err(e) => panic!("{e:?}"),
            }
        }
        let mut extra = bytes.0;
        extra.push(1);
        let mut reader = Reader::open(Slice(&extra), layout()).unwrap();
        while reader.next_entry().unwrap().is_some() {
            while reader.read_body(&mut scratch).unwrap() != 0 {}
        }
        assert!(matches!(reader.finish(), Err(ArchiveError::Format)));
    }
}
