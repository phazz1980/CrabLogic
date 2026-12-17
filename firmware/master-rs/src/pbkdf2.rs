//! WPA2-PSK key derivation (PBKDF2-HMAC-SHA1, 4096 rounds) for Wi-Fi networks.
//!
//! ESP-IDF's `wpa_supplicant` runs `pbkdf2_sha1` synchronously inside the high-priority `ppTask`
//! (priority 23) when connecting or starting an AP with an ASCII passphrase. On single-core chips
//! (ESP32-C6, ESP32-C3) that blocks the PLC scan task (`crab-runtime`, priority 20) past the
//! 200 ms scan watchdog deadline. Passing the precomputed 64-char hex PMK from the low-priority
//! `crab-net` thread makes ESP-IDF decode it directly via `hexstr2bin` without blocking `ppTask`.

use alloc::string::String;

const PBKDF2_ROUNDS: usize = 4096;
const PMK_BYTES: usize = 32;
const SHA1_BLOCK: usize = 64;
const SHA1_DIGEST: usize = 20;

const SHA1_IV: [u32; 5] = [
    0x6745_2301,
    0xEFCD_AB89,
    0x98BA_DCFE,
    0x1032_5476,
    0xC3D2_E1F0,
];

#[derive(Clone, Copy)]
struct Sha1 {
    state: [u32; 5],
    len_bytes: u64,
    buf: [u8; SHA1_BLOCK],
    buf_len: usize,
}

impl Sha1 {
    const fn new() -> Self {
        Self {
            state: SHA1_IV,
            len_bytes: 0,
            buf: [0; SHA1_BLOCK],
            buf_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.len_bytes = self.len_bytes.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (SHA1_BLOCK - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == SHA1_BLOCK {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= SHA1_BLOCK {
            let (block, rest) = data.split_at(SHA1_BLOCK);
            let mut arr = [0u8; SHA1_BLOCK];
            arr.copy_from_slice(block);
            self.compress(&arr);
            data = rest;
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; SHA1_DIGEST] {
        let bit_len = self.len_bytes.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; SHA1_DIGEST];
        for (chunk, word) in out.chunks_exact_mut(4).zip(self.state) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; SHA1_BLOCK]) {
        let mut w = [0u32; 80];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let [mut a, mut b, mut c, mut d, mut e] = self.state;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDCu32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
    }
}

/// Precomputed HMAC-SHA1 inner/outer base states so each PBKDF2 round avoids re-hashing the key pads.
#[derive(Clone, Copy)]
struct HmacBase {
    inner: Sha1,
    outer: Sha1,
}

impl HmacBase {
    fn new(key: &[u8]) -> Self {
        let mut k = [0u8; SHA1_BLOCK];
        if key.len() > SHA1_BLOCK {
            let mut h = Sha1::new();
            h.update(key);
            k[..SHA1_DIGEST].copy_from_slice(&h.finalize());
        } else {
            k[..key.len()].copy_from_slice(key);
        }

        let mut ipad = [0x36u8; SHA1_BLOCK];
        let mut opad = [0x5Cu8; SHA1_BLOCK];
        for i in 0..SHA1_BLOCK {
            ipad[i] ^= k[i];
            opad[i] ^= k[i];
        }

        let mut inner = Sha1::new();
        inner.update(&ipad);
        let mut outer = Sha1::new();
        outer.update(&opad);
        Self { inner, outer }
    }

    fn hmac(&self, data: &[u8]) -> [u8; SHA1_DIGEST] {
        let mut i_ctx = self.inner;
        i_ctx.update(data);
        let inner_hash = i_ctx.finalize();
        let mut o_ctx = self.outer;
        o_ctx.update(&inner_hash);
        o_ctx.finalize()
    }
}

fn pbkdf2_block(base: &HmacBase, salt: &[u8], block_index: u32) -> [u8; SHA1_DIGEST] {
    let mut i_ctx = base.inner;
    i_ctx.update(salt);
    i_ctx.update(&block_index.to_be_bytes());
    let inner_hash = i_ctx.finalize();
    let mut o_ctx = base.outer;
    o_ctx.update(&inner_hash);
    let mut u = o_ctx.finalize();
    let mut acc = u;

    for _ in 1..PBKDF2_ROUNDS {
        u = base.hmac(&u);
        for (a, &b) in acc.iter_mut().zip(u.iter()) {
            *a ^= b;
        }
    }
    acc
}

/// Computes the 32-byte WPA2-PSK PMK and formats it as 64 lowercase ASCII hex digits.
pub fn wpa2_pmk_hex(passphrase: &str, ssid: &str) -> [u8; 64] {
    let base = HmacBase::new(passphrase.as_bytes());
    let b1 = pbkdf2_block(&base, ssid.as_bytes(), 1);
    let b2 = pbkdf2_block(&base, ssid.as_bytes(), 2);

    let mut pmk = [0u8; PMK_BYTES];
    pmk[..SHA1_DIGEST].copy_from_slice(&b1);
    pmk[SHA1_DIGEST..].copy_from_slice(&b2[..PMK_BYTES - SHA1_DIGEST]);

    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; 64];
    for (i, &byte) in pmk.iter().enumerate() {
        out[i * 2] = HEX[(byte >> 4) as usize];
        out[i * 2 + 1] = HEX[(byte & 0x0F) as usize];
    }
    out
}

/// Returns the precomputed 64-hex PMK for WPA2 passphrases (8..=63 bytes), or keeps empty,
/// short (<8), already 64-hex PMK, or invalid >63-byte inputs unchanged.
pub fn wpa2_password(ssid: &str, password: &str) -> String {
    if ssid.is_empty() || password.len() < 8 {
        return String::from(password);
    }
    if password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit()) {
        return String::from(password);
    }
    if password.len() <= 63 {
        let hex = wpa2_pmk_hex(password, ssid);
        // SAFETY/INVARIANT: `wpa2_pmk_hex` only emits ASCII hex bytes (`0-9`, `a-f`).
        return String::from(core::str::from_utf8(&hex).unwrap_or_default());
    }
    String::from(password)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ieee_802_11i_test_vectors() {
        let pmk1 = wpa2_pmk_hex("password", "IEEE");
        assert_eq!(
            core::str::from_utf8(&pmk1).unwrap(),
            "f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e"
        );

        let pmk2 = wpa2_pmk_hex("ThisIsAPassword", "ThisIsASSID");
        assert_eq!(
            core::str::from_utf8(&pmk2).unwrap(),
            "0dc0d6eb90555ed6419756b9a15ec3e3209b63df707dd508d14581f8982721af"
        );
    }

    #[test]
    fn wpa2_password_handles_passphrase_and_pmk_cases() {
        assert_eq!(wpa2_password("MyNet", ""), "");
        assert_eq!(wpa2_password("MyNet", "short"), "short");
        assert_eq!(wpa2_password("", "password"), "password");

        let ready_pmk = "f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e";
        assert_eq!(wpa2_password("IEEE", ready_pmk), ready_pmk);

        assert_eq!(wpa2_password("IEEE", "password"), ready_pmk);
    }
}
