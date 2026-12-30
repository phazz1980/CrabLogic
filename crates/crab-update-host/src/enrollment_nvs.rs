//! Narrow ESP-IDF NVS v2 encoder for the dedicated 24 KiB OTA anchor.
/// Does not read/write the ordinary NVS partition. No erase of user settings.
use std::io;

const PAGE: usize = 4096;
const ENTRY: usize = 32;
const MAX_ENTRIES: usize = 126;
const PAGES: usize = 6;
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid or oversized initial OTA NVS")
}
// IDF NVS uses esp_rom_crc32_le(0xffffffff, ...).
fn crc(data: &[u8]) -> u32 {
    let mut c = 0u32;
    for b in data {
        c ^= u32::from(*b);
        for _ in 0..8 { c = (c >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(c & 1)); }
    }
    !c
}
struct Encoder {
    bytes: Vec<u8>,
    page: usize,
    entry: usize,
}
impl Encoder {
    fn new() -> Self {
        let mut s = Self { bytes: vec![0xff; PAGES * PAGE], page: 0, entry: 0 };
        s.header();
        s
    }
    fn header(&mut self) {
        let at = self.page * PAGE;
        let b = &mut self.bytes[at..at + 32];
        b[..4].copy_from_slice(&0xffff_fffeu32.to_le_bytes());
        b[4..8].copy_from_slice(&(self.page as u32).to_le_bytes());
        b[8] = 0xfe;
        let sum = crc(&b[4..28]);
        b[28..32].copy_from_slice(&sum.to_le_bytes());
    }
    fn advance(&mut self) -> io::Result<()> {
        // Keep one entirely erased page for NVS garbage collection.
        if self.page + 1 >= PAGES - 1 { return Err(invalid()); }
        let at = self.page * PAGE;
        self.bytes[at..at + 4].copy_from_slice(&0xffff_fffcu32.to_le_bytes());
        self.page += 1;
        self.entry = 0;
        self.header();
        Ok(())
    }
    fn push(&mut self, data: &[u8]) -> io::Result<()> {
        if self.entry == MAX_ENTRIES { self.advance()?; }
        if data.len() > ENTRY { return Err(invalid()); }
        let page = self.page * PAGE;
        let at = page + 64 + self.entry * ENTRY;
        self.bytes[at..at + data.len()].copy_from_slice(data);
        self.bytes[page + 32 + self.entry / 4] &= !(1 << ((self.entry % 4) * 2));
        self.entry += 1;
        Ok(())
    }
    fn item(ns: u8, typ: u8, span: u8, chunk: u8, name: &str, data: [u8; 8]) -> io::Result<[u8; 32]> {
        if name.is_empty() || name.len() > 15 || !name.is_ascii() || name.contains('\0') { return Err(invalid()); }
        let mut item = [0xffu8; 32];
        item[..4].copy_from_slice(&[ns, typ, span, chunk]);
        item[8..24].fill(0);
        item[8..8+name.len()].copy_from_slice(name.as_bytes());
        item[24..32].copy_from_slice(&data);
        let mut check = [0u8; 28];
        check[..4].copy_from_slice(&item[..4]);
        check[4..].copy_from_slice(&item[8..]);
        item[4..8].copy_from_slice(&crc(&check).to_le_bytes());
        Ok(item)
    }
    fn namespace(&mut self, name: &str, id: u8) -> io::Result<()> {
        let mut data = [0xff; 8]; data[0] = id;
        self.push(&Self::item(0, 1, 1, 0xff, name, data)?)
    }
    fn blob(&mut self, ns: u8, name: &str, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() || bytes.len() > 8192 { return Err(invalid()); }
        let mut offset = 0;
        let mut chunk = 0u8;
        while offset < bytes.len() {
            if self.entry >= MAX_ENTRIES - 1 { self.advance()?; }
            let capacity = (MAX_ENTRIES - self.entry - 1)*ENTRY;
            let size = (bytes.len()-offset).min(capacity);
            let block = &bytes[offset..offset+size];
            let mut data = [0xff; 8];
            data[..2].copy_from_slice(&(size as u16).to_le_bytes());
            data[4..].copy_from_slice(&crc(block).to_le_bytes());
            self.push(&Self::item(ns, 0x42, (1+size.div_ceil(ENTRY)) as u8, chunk, name, data)?)?;
            for slice in block.chunks(ENTRY) { self.push(slice)?; }
            offset += size;
            chunk += 1;
        }
        let mut index = [0xff; 8];
        index[..4].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        index[4] = chunk;
        index[5] = 0;
        self.push(&Self::item(ns, 0x48, 1, 0xff, name, index)?)
    }
}
/// Dedicated OTA anchor only. All secrets are supplied by the local installer;
/// no shared/bootstrap key and no default NVS image.
pub(crate) fn build(anchor: &[u8], local: &[u8], time: &[u8], provision: &[u8]) -> io::Result<Vec<u8>> {
    if anchor.len()!=56 || local.len()!=420 || time.len()!=65 { return Err(invalid()); }
    let mut e = Encoder::new();
    e.namespace("t4anchor", 1)?;
    e.blob(1, "anchor", anchor)?;
    e.blob(1, "local_cp", local)?;
    e.blob(1, "time_pub", time)?;
    e.namespace("ota_ctrl", 2)?;
    e.blob(2, "provision", provision)?;
    // Reserve room for recovery snapshot + atomic boot floor commits.
    let used = e.page * MAX_ENTRIES + e.entry;
    if used + 100 > (PAGES-1)*MAX_ENTRIES { return Err(invalid()); }
    // As in the SDK generator, leave the last used page Active and every
    // remaining physical page erased (including the reserved spare).
    Ok(e.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sdk_format_crc_bitmap_and_guard() {
        let b=build(&[1;56], &[2;420], &[3;65], &[4;8192]).unwrap();
        assert_eq!(b.len(), 0x6000);
        use sha2::{Digest, Sha256};
        assert_eq!(format!("{:x}",Sha256::digest(&b)), "b9f534b4d6a70e9847c6e420fbbfcae6b04813962e31da7b56a489f979276584");
        assert!(b[0x5000..].iter().all(|v| *v==0xff));
        assert_eq!(&b[64..68], &[0,1,1,255]);
        assert_eq!(&b[32..33], &[0xaa]);
        assert_eq!(u32::from_le_bytes(b[28..32].try_into().unwrap()), crc(&b[4..28]));
    }
}
