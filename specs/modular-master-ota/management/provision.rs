use super::{config, core_flash::CoreFlash, hex, invalid, reboot_local};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{io, sync::Mutex};

const MAX: usize = 16384;
struct Upload { size: usize, digest: Vec<u8>, bytes: Vec<u8> }
static UPLOAD: Mutex<Option<Upload>> = Mutex::new(None);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    config: serde_json::Value,
    version: String,
    build_id: String,
    size: u32,
    sha256: String,
    sequence: u64,
    epoch: u32,
    abi: u32,
    service_abi: u32,
}
fn commit(bytes: &[u8]) -> io::Result<()> {
    let p: Payload = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let cfg: config::Config = serde_json::from_value(p.config.clone()).map_err(|_| invalid())?;
    config::validate(&cfg)?;
    p256::ecdsa::VerifyingKey::from_sec1_bytes(&hex(&cfg.key_hex)?).map_err(|_| invalid())?;
    let hash: [u8; 32] = hex(&p.sha256)?.try_into().map_err(|_| invalid())?;
    let cfg_bytes = serde_json::to_vec(&p.config).map_err(|_| invalid())?;
    if cfg_bytes.len() > 12288 { return Err(invalid()); }
    if cfg.core_abi != p.abi || cfg.service_abi != p.service_abi { return Err(invalid()); }
    CoreFlash::provision_local(&p.version, &p.build_id, p.size, hash, p.sequence, p.epoch, p.abi, p.service_abi).map_err(|_| invalid())?;
    config::save(&cfg_bytes)
}

// Only the physical USB reader calls this function. Never echo or log payloads.
pub fn command(line: &str) -> Option<bool> {
    let rest = line.strip_prefix("mgmt provision ")?;
    let mut slot = UPLOAD.lock().unwrap_or_else(|e| e.into_inner());
    let words: Vec<_> = rest.split_ascii_whitespace().collect();
    let result = (|| -> io::Result<()> {
        match words.as_slice() {
            ["begin", size, digest] => {
                let size: usize = size.parse().map_err(|_| invalid())?;
                let digest = hex(digest)?;
                if size == 0 || size > MAX || digest.len() != 32 { return Err(invalid()); }
                *slot = Some(Upload { size, digest, bytes: Vec::with_capacity(size) });
            }
            ["part", offset, data] => {
                let offset: usize = offset.parse().map_err(|_| invalid())?;
                let data = hex(data)?;
                let u = slot.as_mut().ok_or_else(invalid)?;
                if data.is_empty() || data.len() > 192 || offset != u.bytes.len() || offset + data.len() > u.size { return Err(invalid()); }
                u.bytes.extend(data);
            }
            ["commit"] => {
                let u = slot.take().ok_or_else(invalid)?;
                if u.bytes.len() != u.size || Sha256::digest(&u.bytes).as_slice() != u.digest { return Err(invalid()); }
                commit(&u.bytes)?;
            }
            ["cancel"] => { *slot = None; }
            _ => return Err(invalid()),
        }
        Ok(())
    })();
    if result.is_ok() && rest == "commit" { return Some(reboot_local()); }
    Some(result.is_ok())
}
