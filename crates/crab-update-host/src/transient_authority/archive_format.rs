//! Bounded CRBS1 validation on the management host, independently of the
//! device. Physical offsets and CRCs match storage_archive.rs (CRBM v2).
//! The digest is independently tied to the authoritative transaction.
use std::io::{self, Read};

use crab_update::archive_wire::MAX_ARCHIVE;
const SECTOR: usize = 4096;
const HEADER: usize = 256;
const MAX_COUNT: usize = 356;

fn bad() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid C6 CRBS1 archive")
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes(b.try_into().expect("fixed field"))
}

fn crc32(crc: u32, bytes: &[u8]) -> u32 {
    let mut c = !crc;
    for byte in bytes {
        c ^= u32::from(*byte);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(c & 1));
        }
    }
    !c
}

fn text(field: &[u8]) -> io::Result<&str> {
    let len = field.iter().position(|b| *b == 0).ok_or_else(bad)?;
    std::str::from_utf8(&field[..len]).map_err(|_| bad())
}

pub(crate) fn validate(mut source: impl Read, size: u32) -> io::Result<()> {
    if !(16..=MAX_ARCHIVE).contains(&size) {
        return Err(bad());
    }
    let mut header = [0; 16];
    source.read_exact(&mut header)?;
    let count = u16::from_le_bytes([header[8], header[9]]) as usize;
    if &header[..8] != b"CRBS1\0\0\0"
        || header[10..12] != [0, 0]
        || le32(&header[12..]) != size
        || count > MAX_COUNT
    {
        return Err(bad());
    }
    let mut remaining = size as usize - header.len();
    let mut last = None;
    let mut generations = Vec::with_capacity(count);
    let mut scratch = [0; 1024];
    for _ in 0..count {
        let mut entry = [0u8; HEADER + 12];
        remaining = remaining.checked_sub(entry.len()).ok_or_else(bad)?;
        source.read_exact(&mut entry)?;
        let region = entry[0];
        let (min, max) = match region {
            0 => (0, 0xa5000),
            1 => (SECTOR, 0xc0000),
            _ => return Err(bad()),
        };
        let offset = le32(&entry[4..8]) as usize;
        let body_expected = le32(&entry[8..12]);
        let h = &mut entry[12..];
        if &h[..4] != b"CRBM" || h[4..6] != [2, 0] {
            return Err(bad());
        }
        let len = le32(&h[8..12]) as usize;
        let image_expected = le32(&h[12..16]);
        let generation = le32(&h[16..20]);
        let ran = h[251];
        let expected = le32(&h[252..]);
        let original_crc = crc32(0, &h[..252]);
        h[251] = 0xff;
        if crc32(0, &h[..252]) != expected && !(ran == 0 && original_crc == expected) {
            return Err(bad());
        }
        if text(&h[24..40])?.is_empty()
            || len == 0
            || generation == 0
            || generations.contains(&generation)
        {
            return Err(bad());
        }
        text(&h[40..240])?;
        let area = len
            .checked_add(HEADER)
            .and_then(|n| n.checked_add(SECTOR - 1))
            .map(|n| n / SECTOR * SECTOR)
            .ok_or_else(bad)?;
        let end = offset.checked_add(area).ok_or_else(bad)?;
        if entry[1..4] != [0; 3]
            || offset < min
            || !offset.is_multiple_of(SECTOR)
            || end > max
            || last.is_some_and(|(r, e)| r > region || (r == region && offset < e))
        {
            return Err(bad());
        }
        last = Some((region, end));
        generations.push(generation);
        let mut body = area - HEADER;
        remaining = remaining.checked_sub(body).ok_or_else(bad)?;
        let mut image = len;
        let mut body_crc = 0;
        let mut image_crc = 0;
        while body > 0 {
            let n = scratch.len().min(body);
            source.read_exact(&mut scratch[..n])?;
            body_crc = crc32(body_crc, &scratch[..n]);
            let i = image.min(n);
            image_crc = crc32(image_crc, &scratch[..i]);
            image -= i;
            body -= n;
        }
        if body_crc != body_expected || image_crc != image_expected {
            return Err(bad());
        }
    }
    if remaining != 0 || source.read(&mut scratch[..1])? != 0 {
        return Err(bad());
    }
    Ok(())
}
