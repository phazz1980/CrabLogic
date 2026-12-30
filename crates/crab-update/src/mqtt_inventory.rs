use super::{invalid, Receiver};
use crate::engine::Grant;
use crate::preflight::Inventory;
use p256::ecdsa::{
    signature::{Signer, Verifier},
    Signature, SigningKey, VerifyingKey,
};
use sha2::{Digest, Sha256};
use std::io;

const REQUEST: &[u8; 4] = b"CIQ1";
const RESPONSE: &[u8; 4] = b"CIS1";
const REQUEST_LEN: usize = 60;
const HEADER: usize = 164;
pub const INVENTORY_CHUNK: usize = 1024;
const MAX_INVENTORY: usize = crate::manifest::MAX_MANIFEST;

pub fn is_inventory_request(bytes: &[u8]) -> bool {
    bytes.starts_with(REQUEST)
}

pub fn is_inventory_response(bytes: &[u8]) -> bool {
    bytes.starts_with(RESPONSE)
}

pub fn inventory_request(
    session: u64,
    nonce: [u8; 16],
    challenge: [u8; 32],
) -> io::Result<Vec<u8>> {
    if session == 0 || nonce == [0; 16] || challenge == [0; 32] {
        return Err(invalid());
    }
    let mut out = Vec::with_capacity(REQUEST_LEN);
    out.extend_from_slice(REQUEST);
    out.extend_from_slice(&session.to_le_bytes());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&challenge);
    Ok(out)
}

fn transcript(
    session: u64,
    nonce: &[u8; 16],
    challenge: &[u8; 32],
    len: u32,
    hash: &[u8; 32],
) -> Vec<u8> {
    let mut out = b"CrabLogic signed MQTT inventory v1\0".to_vec();
    out.extend_from_slice(&session.to_le_bytes());
    out.extend_from_slice(nonce);
    out.extend_from_slice(challenge);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(hash);
    out
}

pub fn begin_nonce(nonce: [u8; 16], challenge: [u8; 32], inventory: [u8; 32]) -> [u8; 16] {
    let mut h = Sha256::new();
    h.update(b"CrabLogic MQTT begin v1\0");
    h.update(nonce);
    h.update(challenge);
    h.update(inventory);
    h.finalize()[..16].try_into().expect("fixed digest length")
}

impl Receiver {
    /// The signer is the provisioned device identity, independent of the release signing key.
    pub fn inventory_response(
        &mut self,
        request: &[u8],
        grant: Grant<'_>,
        inventory: &Inventory,
        key: &SigningKey,
    ) -> io::Result<Vec<Vec<u8>>> {
        if request.len() != REQUEST_LEN
            || !is_inventory_request(request)
            || !grant.rights.authenticated
            || grant.board_id != inventory.board_id
            || grant.session == 0
            || super::Topics::new(grant.board_id)?.cmd != self.topics.cmd
            || u64::from_le_bytes(request[4..12].try_into().map_err(|_| invalid())?)
                != grant.session
            || request[12..28] != self.nonce
        {
            return Err(invalid());
        }
        let challenge: [u8; 32] = request[28..60].try_into().map_err(|_| invalid())?;
        if challenge == [0; 32] {
            return Err(invalid());
        }
        let body = inventory.wire_v1().map_err(|_| invalid())?;
        let hash: [u8; 32] = Sha256::digest(&body).into();
        let sig: Signature = key.sign(&transcript(
            grant.session,
            &self.nonce,
            &challenge,
            body.len() as u32,
            &hash,
        ));
        let count = body.len().div_ceil(INVENTORY_CHUNK);
        let mut chunks = Vec::with_capacity(count);
        for (index, chunk) in body.chunks(INVENTORY_CHUNK).enumerate() {
            let mut packet = Vec::with_capacity(HEADER + chunk.len());
            packet.extend_from_slice(RESPONSE);
            packet.extend_from_slice(&grant.session.to_le_bytes());
            packet.extend_from_slice(&self.nonce);
            packet.extend_from_slice(&challenge);
            packet.extend_from_slice(&(body.len() as u32).to_le_bytes());
            packet.extend_from_slice(&(index as u16).to_le_bytes());
            packet.extend_from_slice(&(count as u16).to_le_bytes());
            packet.extend_from_slice(&hash);
            packet.extend_from_slice(&sig.to_bytes());
            packet.extend_from_slice(chunk);
            chunks.push(packet);
        }
        self.inventory_lease = Some((
            challenge,
            inventory.fingerprint_v1().map_err(|_| invalid())?,
        ));
        Ok(chunks)
    }
}

/// Assembles one challenge-bound inventory. Duplicate chunks are accepted only if identical.
pub struct InventoryAssembler {
    session: u64,
    nonce: [u8; 16],
    challenge: [u8; 32],
    board: String,
    key: VerifyingKey,
    hash: Option<[u8; 32]>,
    chunks: Vec<Option<Vec<u8>>>,
    total: usize,
}
impl InventoryAssembler {
    pub fn new(
        session: u64,
        nonce: [u8; 16],
        challenge: [u8; 32],
        board: &str,
        key: VerifyingKey,
    ) -> io::Result<Self> {
        inventory_request(session, nonce, challenge)?;
        super::Topics::new(board)?;
        Ok(Self {
            session,
            nonce,
            challenge,
            board: board.to_owned(),
            key,
            hash: None,
            chunks: Vec::new(),
            total: 0,
        })
    }
    pub fn push(&mut self, packet: &[u8]) -> io::Result<Option<Inventory>> {
        if packet.len() <= HEADER
            || packet.len() > HEADER + INVENTORY_CHUNK
            || !packet.starts_with(RESPONSE)
            || packet[4..12] != self.session.to_le_bytes()
            || packet[12..28] != self.nonce
            || packet[28..60] != self.challenge
        {
            return Err(invalid());
        }
        let total = u32::from_le_bytes(packet[60..64].try_into().map_err(|_| invalid())?) as usize;
        let index = u16::from_le_bytes(packet[64..66].try_into().map_err(|_| invalid())?) as usize;
        let count = u16::from_le_bytes(packet[66..68].try_into().map_err(|_| invalid())?) as usize;
        let hash: [u8; 32] = packet[68..100].try_into().map_err(|_| invalid())?;
        let sig = Signature::from_slice(&packet[100..164]).map_err(|_| invalid())?;
        if total == 0
            || total > MAX_INVENTORY
            || count != total.div_ceil(INVENTORY_CHUNK)
            || index >= count
            || packet.len() - HEADER != (total - index * INVENTORY_CHUNK).min(INVENTORY_CHUNK)
            || self.hash.is_some_and(|old| old != hash)
            || (self.total != 0 && self.total != total)
        {
            return Err(invalid());
        }
        self.key
            .verify(
                &transcript(
                    self.session,
                    &self.nonce,
                    &self.challenge,
                    total as u32,
                    &hash,
                ),
                &sig,
            )
            .map_err(|_| invalid())?;
        if self.hash.is_none() {
            self.hash = Some(hash);
            self.total = total;
            self.chunks = vec![None; count];
        }
        let chunk = &packet[HEADER..];
        if self.chunks[index].as_ref().is_some_and(|old| old != chunk) {
            return Err(invalid());
        }
        self.chunks[index] = Some(chunk.to_vec());
        if self.chunks.iter().any(Option::is_none) {
            return Ok(None);
        }
        let body: Vec<u8> = self.chunks.iter().flatten().flatten().copied().collect();
        if <[u8; 32]>::from(Sha256::digest(&body)) != hash {
            return Err(invalid());
        }
        let inventory = Inventory::decode(&body).map_err(|_| invalid())?;
        if inventory.board_id != self.board || inventory.wire_v1().map_err(|_| invalid())? != body {
            return Err(invalid());
        }
        Ok(Some(inventory))
    }
}
