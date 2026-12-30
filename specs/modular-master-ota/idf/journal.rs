use super::{ok, s, E};
use std::ptr;

// One NVS blob stores both the confirmed floor and the candidate.
#[derive(Default, Clone, Copy)]
pub struct Journal {
    pub sequence: u64,
    pub epoch: u32,
    pub address: u32,
    pub hash: [u8; 32],
    pub candidate_sequence: u64,
    pub candidate_epoch: u32,
}

impl Journal {
    fn encode(self) -> [u8; 64] {
        let mut b = [0; 64];
        b[..4].copy_from_slice(b"COJ1");
        b[4..12].copy_from_slice(&self.sequence.to_le_bytes());
        b[12..16].copy_from_slice(&self.epoch.to_le_bytes());
        b[16..20].copy_from_slice(&self.address.to_le_bytes());
        b[20..52].copy_from_slice(&self.hash);
        b[52..60].copy_from_slice(&self.candidate_sequence.to_le_bytes());
        b[60..64].copy_from_slice(&self.candidate_epoch.to_le_bytes());
        b
    }

    fn decode(b: [u8; 64]) -> Result<Self, E> {
        if &b[..4] != b"COJ1" {
            return Err(E::Invalid);
        }
        Ok(Self {
            sequence: u64::from_le_bytes(b[4..12].try_into().map_err(|_| E::Invalid)?),
            epoch: u32::from_le_bytes(b[12..16].try_into().map_err(|_| E::Invalid)?),
            address: u32::from_le_bytes(b[16..20].try_into().map_err(|_| E::Invalid)?),
            hash: b[20..52].try_into().map_err(|_| E::Invalid)?,
            candidate_sequence: u64::from_le_bytes(b[52..60].try_into().map_err(|_| E::Invalid)?),
            candidate_epoch: u32::from_le_bytes(b[60..64].try_into().map_err(|_| E::Invalid)?),
        })
    }

    pub fn load_optional() -> Result<Option<Self>, E> {
        let mut h = 0;
        let opened = unsafe {
            s::nvs_open(
                c"crab_ota".as_ptr(),
                s::nvs_open_mode_t_NVS_READONLY,
                &mut h,
            )
        };
        if opened == s::ESP_ERR_NVS_NOT_FOUND {
            return Ok(None);
        }
        ok(opened)?;
        let mut b = [0u8; 64];
        let mut n = b.len();
        let result =
            unsafe { s::nvs_get_blob(h, c"journal".as_ptr(), b.as_mut_ptr().cast(), &mut n) };
        unsafe {
            s::nvs_close(h);
        }
        if result == s::ESP_ERR_NVS_NOT_FOUND {
            return Ok(None);
        }
        ok(result)?;
        if n != b.len() {
            return Err(E::Invalid);
        }
        let j = Self::decode(b)?;
        if j.sequence == 0 {
            return Err(E::Invalid);
        }
        Ok(Some(j))
    }

    pub fn load() -> Result<Self, E> {
        Self::load_optional()?.ok_or(E::Invalid)
    }

    pub fn save(self) -> Result<(), E> {
        let b = self.encode();
        let mut h = 0;
        unsafe {
            ok(s::nvs_open(
                c"crab_ota".as_ptr(),
                s::nvs_open_mode_t_NVS_READWRITE,
                &mut h,
            ))?;
        }
        let result = unsafe {
            let r = s::nvs_set_blob(h, c"journal".as_ptr(), b.as_ptr().cast(), b.len());
            if r == s::ESP_OK {
                s::nvs_commit(h)
            } else {
                r
            }
        };
        unsafe {
            s::nvs_close(h);
        }
        ok(result)
    }

    pub fn clear_candidate(&mut self) {
        self.address = 0;
        self.hash = [0; 32];
        self.candidate_sequence = 0;
        self.candidate_epoch = 0;
    }
}

pub fn hash(part: *const s::esp_partition_t) -> Result<[u8; 32], E> {
    if part == ptr::null() {
        return Err(E::Invalid);
    }
    let mut digest = [0; 32];
    unsafe {
        ok(s::esp_partition_get_sha256(part, digest.as_mut_ptr()))?;
    }
    Ok(digest)
}
