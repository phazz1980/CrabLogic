use super::{ok, s, E};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub version: String,
    pub build_id: String,
    pub size: u32,
    pub sha256: [u8; 32],
    pub abi: u32,
    pub service_abi: u32,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    pub sequence: u64,
    pub epoch: u32,
    pub address: u32,
    pub hash: [u8; 32],
    pub candidate_sequence: u64,
    pub candidate_epoch: u32,
    pub identity: Option<Identity>,
    pub candidate_identity: Option<Identity>,
}

impl Journal {
    pub fn exists() -> Result<bool, E> {
        let mut h = 0;
        let r = unsafe { s::nvs_open(c"crab_ota".as_ptr(), s::nvs_open_mode_t_NVS_READONLY, &mut h) };
        if r == s::ESP_ERR_NVS_NOT_FOUND { return Ok(false); }
        ok(r)?;
        let mut n = 0;
        let r = unsafe { s::nvs_get_blob(h, c"journal".as_ptr(), std::ptr::null_mut(), &mut n) };
        unsafe { s::nvs_close(h) };
        if r == s::ESP_ERR_NVS_NOT_FOUND { return Ok(false); }
        ok(r)?;
        Ok(true)
    }
    pub fn load() -> Result<Self, E> {
        let mut h = 0;
        unsafe { ok(s::nvs_open(c"crab_ota".as_ptr(), s::nvs_open_mode_t_NVS_READONLY, &mut h))?; }
        let mut n = 0;
        let result = unsafe { s::nvs_get_blob(h, c"journal".as_ptr(), std::ptr::null_mut(), &mut n) };
        if result != s::ESP_OK || n < 4 || n > 2048 { unsafe { s::nvs_close(h) }; return Err(E::Invalid); }
        let mut bytes = vec![0; n];
        let result = unsafe { s::nvs_get_blob(h, c"journal".as_ptr(), bytes.as_mut_ptr().cast(), &mut n) };
        unsafe { s::nvs_close(h) };
        ok(result)?;
        // Preserve old anti-replay floors. Legacy records lack a trusted image identity,
        // so they cannot authorize another update until locally provisioned.
        let j = if bytes.starts_with(b"COJ1") && bytes.len() == 64 {
            Journal {
                sequence: u64::from_le_bytes(bytes[4..12].try_into().map_err(|_| E::Invalid)?),
                epoch: u32::from_le_bytes(bytes[12..16].try_into().map_err(|_| E::Invalid)?),
                address: u32::from_le_bytes(bytes[16..20].try_into().map_err(|_| E::Invalid)?),
                hash: bytes[20..52].try_into().map_err(|_| E::Invalid)?,
                candidate_sequence: u64::from_le_bytes(bytes[52..60].try_into().map_err(|_| E::Invalid)?),
                candidate_epoch: u32::from_le_bytes(bytes[60..64].try_into().map_err(|_| E::Invalid)?),
                ..Default::default()
            }
        } else if bytes.starts_with(b"COJ2") {
            serde_json::from_slice(&bytes[4..]).map_err(|_| E::Invalid)?
        } else { return Err(E::Invalid); };
        if j.sequence == 0 { return Err(E::Invalid); }
        Ok(j)
    }
    pub fn save(&self) -> Result<(), E> {
        let mut bytes = b"COJ2".to_vec();
        bytes.extend(serde_json::to_vec(self).map_err(|_| E::Invalid)?);
        if bytes.len() > 2048 { return Err(E::Invalid); }
        let mut h = 0;
        unsafe { ok(s::nvs_open(c"crab_ota".as_ptr(), s::nvs_open_mode_t_NVS_READWRITE, &mut h))?; }
        let r = unsafe {
            let r = s::nvs_set_blob(h, c"journal".as_ptr(), bytes.as_ptr().cast(), bytes.len());
            let r = if r == s::ESP_OK { s::nvs_commit(h) } else { r };
            s::nvs_close(h); r
        };
        ok(r)
    }
    pub fn clear_candidate(&mut self) {
        self.address = 0; self.hash = [0;32]; self.candidate_sequence = 0;
        self.candidate_epoch = 0; self.candidate_identity = None;
    }
}

pub fn hash(part: *const s::esp_partition_t) -> Result<[u8;32], E> {
    if part.is_null() { return Err(E::Invalid); }
    let mut digest = [0;32];
    unsafe { ok(s::esp_partition_get_sha256(part, digest.as_mut_ptr()))?; }
    Ok(digest)
}

pub fn image_hash(part: *const s::esp_partition_t, size: u32) -> Result<[u8;32], E> {
    if part.is_null() || size == 0 || size > unsafe { (*part).size } { return Err(E::Invalid); }
    let mut sha = Sha256::new();
    let mut buf = [0u8; 1024];
    let mut offset = 0;
    while offset < size {
        let n = (size - offset).min(buf.len() as u32) as usize;
        unsafe { ok(s::esp_partition_read(part, offset as usize, buf.as_mut_ptr().cast(), n))?; }
        sha.update(&buf[..n]); offset += n as u32;
    }
    Ok(sha.finalize().into())
}
