//! Read-only initial setup planner for the exact stock C6 4 MiB table.
//! Caller keeps an independently durable raw backup and separate USB approval.
//! This module writes no flash, partition table, NVS, radio or bootloader.
use sha2::{Digest, Sha256};
use std::io;
const SECTOR: usize = 4096;
const HEADER: usize = 256;
const LEGACY_BYTES: usize = 0x16f000;
const PERMANENT_BYTES: usize = 0xa5000;
const LEASE_BYTES: usize = 0xc0000;
// ESP-IDF 5.3.3 SDK-generated binary of v2.10.3's exact C6 legacy CSV.
const LEGACY_TABLE_SHA: &str = "42fdd5bd235c686a97cf7a8cb4a29fe9e35591448a3d034c77201aa579cbb1c0";
fn invalid(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}
fn crc32(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for b in bytes {
        c ^= u32::from(*b);
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(c & 1));
        }
    }
    !c
}
fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes(b.try_into().expect("fixed field"))
}
fn text(b: &[u8]) -> io::Result<&str> {
    let n = b
        .iter()
        .position(|&x| x == 0)
        .ok_or_else(|| invalid("missing string terminator"))?;
    std::str::from_utf8(&b[..n]).map_err(|_| invalid("invalid record text"))
}
#[derive(Debug)]
pub struct MigrationPlan {
    /// Original raw region SHA, to bind the independently preserved backup.
    pub raw_sha256: [u8; 32],
    /// Canonical archive carrying every committed version and exact padding.
    pub archive: Vec<u8>,
    /// New permanent and lease extents; first lease sector remains erased.
    pub permanent: Vec<u8>,
    pub lease: Vec<u8>,
    pub record_count: usize,
}
struct Record<'a> {
    bytes: &'a [u8],
    sectors: usize,
}
/// Caller must have obtained the table digest from the actual board over
/// trusted USB and must preserve the raw image before any write. Unknown
/// table, undecodable/torn sector, duplicate generation, insufficient
/// capacity or impossible two-bin packing always deny migration.
pub fn plan_c6_legacy(table_sha256: [u8; 32], raw: &[u8]) -> io::Result<MigrationPlan> {
    if Some(table_sha256) != crab_update::manifest::digest(LEGACY_TABLE_SHA).ok()
        || raw.len() != LEGACY_BYTES
    {
        return Err(invalid("wrong legacy C6 table or region length"));
    }
    let mut records = Vec::new();
    let mut gens = Vec::new();
    let mut at = 0usize;
    while at < raw.len() {
        let sector = &raw[at..at + SECTOR];
        if sector.iter().all(|&b| b == 0xff) {
            at += SECTOR;
            continue;
        }
        let h = &sector[..HEADER];
        if &h[..4] != b"CRBM"
            || h[4..6] != [2, 0]
            || u16::from_le_bytes(h[6..8].try_into().unwrap()) > 1
        {
            return Err(invalid("unknown or torn CRBM header"));
        }
        let mut normalized = [0u8; HEADER];
        normalized.copy_from_slice(h);
        normalized[251] = 0xff;
        let ran = h[251];
        let expected = le32(&h[252..]);
        if !matches!(ran, 0 | 0xff)
            || (crc32(&normalized[..252]) != expected
                && !(ran == 0 && crc32(&h[..252]) == expected))
        {
            return Err(invalid("invalid CRBM header CRC"));
        }
        if text(&h[24..40])?.is_empty() {
            return Err(invalid("empty record name"));
        }
        text(&h[40..240])?;
        let len = le32(&h[8..12]) as usize;
        let gen = le32(&h[16..20]);
        if len == 0 || gen == 0 || gens.contains(&gen) {
            return Err(invalid("invalid record generation or length"));
        }
        let size = len
            .checked_add(HEADER)
            .and_then(|n| n.checked_add(SECTOR - 1))
            .map(|n| n / SECTOR * SECTOR)
            .ok_or_else(|| invalid("record size overflow"))?;
        let end = at
            .checked_add(size)
            .filter(|e| *e <= raw.len())
            .ok_or_else(|| invalid("record out of legacy extent"))?;
        if crc32(&raw[at + HEADER..at + HEADER + len]) != le32(&h[12..16]) {
            return Err(invalid("invalid record image CRC"));
        }
        records.push(Record {
            bytes: &raw[at..end],
            sectors: size / SECTOR,
        });
        gens.push(gen);
        at = end;
    }
    let p = PERMANENT_BYTES / SECTOR;
    let l = LEASE_BYTES / SECTOR - 1;
    let total: usize = records.iter().map(|r| r.sectors).sum();
    if total > p + l {
        return Err(invalid("new layout too small; keep legacy intact"));
    }
    // Exact 0/1 subset-sum. Each record must fit a whole region; a total
    // byte-fit alone does not establish a valid partition assignment.
    let mut choices = vec![None; p + 1];
    choices[0] = Some((usize::MAX, 0));
    for (i, r) in records.iter().enumerate() {
        if r.sectors <= p {
            for sum in (r.sectors..=p).rev() {
                if choices[sum].is_none() && choices[sum - r.sectors].is_some() {
                    choices[sum] = Some((i, sum - r.sectors));
                }
            }
        }
    }
    let mut sum = (total.saturating_sub(l)..=p)
        .rev()
        .find(|&n| choices[n].is_some())
        .ok_or_else(|| invalid("records cannot fit both extents; keep legacy intact"))?;
    let mut assigned = vec![false; records.len()];
    while sum > 0 {
        let (i, prev) = choices[sum].ok_or_else(|| invalid("packing invariant"))?;
        assigned[i] = true;
        sum = prev;
    }
    let mut permanent = vec![0xff; PERMANENT_BYTES];
    let mut lease = vec![0xff; LEASE_BYTES];
    let mut archive = vec![0u8; 16];
    let mut count = 0usize;
    for (region, dst, mut offset) in [(0u8, &mut permanent, 0usize), (1u8, &mut lease, SECTOR)] {
        for (i, r) in records.iter().enumerate() {
            if assigned[i] != (region == 0) {
                continue;
            }
            let end = offset + r.bytes.len();
            dst[offset..end].copy_from_slice(r.bytes);
            archive.push(region);
            archive.extend([0u8; 3]);
            archive.extend((offset as u32).to_le_bytes());
            archive.extend(crc32(&r.bytes[HEADER..]).to_le_bytes());
            archive.extend(r.bytes);
            offset = end;
            count += 1;
        }
    }
    archive[..8].copy_from_slice(b"CRBS1\0\0\0");
    archive[8..10].copy_from_slice(&(count as u16).to_le_bytes());
    let archive_size = archive.len() as u32;
    archive[12..16].copy_from_slice(&archive_size.to_le_bytes());
    crate::transient_authority::archive_format::validate(archive.as_slice(), archive_size)?;
    Ok(MigrationPlan {
        raw_sha256: Sha256::digest(raw).into(),
        archive,
        permanent,
        lease,
        record_count: count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn table() -> [u8; 32] {
        crab_update::manifest::digest(LEGACY_TABLE_SHA).unwrap()
    }
    fn append(raw: &mut [u8], start: usize, sectors: usize, gen: u32, name: &str) {
        let at = start * SECTOR;
        let area = sectors * SECTOR;
        let len = area - HEADER - 3;
        let mut h = [0u8; HEADER];
        h[..4].copy_from_slice(b"CRBM");
        h[4] = 2;
        h[8..12].copy_from_slice(&(len as u32).to_le_bytes());
        raw[at + HEADER..at + HEADER + len].fill((gen % 255) as u8);
        h[12..16].copy_from_slice(&crc32(&raw[at + HEADER..at + HEADER + len]).to_le_bytes());
        h[16..20].copy_from_slice(&gen.to_le_bytes());
        h[24..24 + name.len()].copy_from_slice(name.as_bytes());
        h[251] = 0xff;
        let crc = crc32(&h[..252]);
        h[252..].copy_from_slice(&crc.to_le_bytes());
        raw[at..at + HEADER].copy_from_slice(&h);
    }
    #[test]
    fn exact_pack_keeps_every_record_and_guard() {
        let mut raw = vec![0xff; LEGACY_BYTES];
        append(&mut raw, 2, 100, 1, "mod");
        append(&mut raw, 105, 90, 2, "mod");
        append(&mut raw, 200, 64, 3, "project");
        let plan = plan_c6_legacy(table(), &raw).unwrap();
        assert_eq!(plan.record_count, 3);
        assert_eq!(plan.raw_sha256, <[u8; 32]>::from(Sha256::digest(&raw)));
        assert!(plan.lease[..SECTOR].iter().all(|&b| b == 0xff));
        assert!(plan
            .permanent
            .windows(100 * SECTOR)
            .any(|w| w == &raw[2 * SECTOR..102 * SECTOR]));
        assert!(plan
            .lease
            .windows(90 * SECTOR)
            .any(|w| w == &raw[105 * SECTOR..195 * SECTOR]));
    }
    #[test]
    fn refuses_wrong_table_torn_and_space() {
        let mut raw = vec![0xff; LEGACY_BYTES];
        assert!(plan_c6_legacy([0; 32], &raw).is_err());
        raw[0] = 0;
        assert!(plan_c6_legacy(table(), &raw).is_err());
        raw[0] = 0xff;
        append(&mut raw, 0, 180, 1, "a");
        append(&mut raw, 180, 180, 2, "b");
        assert!(plan_c6_legacy(table(), &raw).is_err());
        let mut raw = vec![0xff; LEGACY_BYTES];
        append(&mut raw, 0, 120, 1, "a");
        append(&mut raw, 120, 120, 2, "b");
        append(&mut raw, 240, 100, 3, "c");
        assert!(plan_c6_legacy(table(), &raw).is_err());
    }
}
