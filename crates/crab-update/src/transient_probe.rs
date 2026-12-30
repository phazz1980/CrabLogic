//! Read-only, challenge-bound physical boot evidence over the enrolled mTLS channel.
use p256::ecdsa::{
    Signature, SigningKey, VerifyingKey,
    signature::{Signer, Verifier},
};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};

pub const CHALLENGE_MAGIC: &[u8; 8] = b"TR4PROB1";
pub const PROBE_SELECT: &[u8; 8] = b"TR4PSEL1";
pub const POLL_MAGIC: &[u8; 8] = b"TR4POLL1";
pub const ACTION_MAGIC: &[u8; 8] = b"TR4ACT1\0";
/// LAN-only wakeup; neither this packet nor its proof grants OTA authority.
pub const WAKE_PORT: u16 = 4043;
const WAKE_REQUEST: &[u8; 8] = b"TR4WREQ1";
const WAKE_CHALLENGE: &[u8; 8] = b"TR4WCHL1";
const WAKE_PROOF: &[u8; 8] = b"TR4WPRF1";
pub const WAKE_REQUEST_BYTES: usize = 40;
pub const WAKE_CHALLENGE_BYTES: usize = 72;
pub const WAKE_PROOF_BYTES: usize = 136;
/// Optional separately signed clock statement following the wake proof.
pub const WAKE_WITH_TIME_BYTES: usize = WAKE_PROOF_BYTES + crate::trusted_time::STATEMENT_BYTES;

pub fn wake_request(board: [u8; 32]) -> [u8; WAKE_REQUEST_BYTES] {
    let mut packet = [0; WAKE_REQUEST_BYTES];
    packet[..8].copy_from_slice(WAKE_REQUEST);
    packet[8..].copy_from_slice(&board);
    packet
}
pub fn wake_challenge(board: [u8; 32], nonce: [u8; 32]) -> [u8; WAKE_CHALLENGE_BYTES] {
    let mut packet = [0; WAKE_CHALLENGE_BYTES];
    packet[..8].copy_from_slice(WAKE_CHALLENGE);
    packet[8..40].copy_from_slice(&board);
    packet[40..].copy_from_slice(&nonce);
    packet
}
pub fn sign_wake(challenge: &[u8], board: [u8; 32], key: &SigningKey) -> Option<[u8; WAKE_PROOF_BYTES]> {
    if challenge.len() != WAKE_CHALLENGE_BYTES || &challenge[..8] != WAKE_CHALLENGE
        || challenge[8..40] != board || challenge[40..] == [0; 32] { return None; }
    let mut packet = [0; WAKE_PROOF_BYTES];
    packet[..8].copy_from_slice(WAKE_PROOF);
    packet[8..72].copy_from_slice(&challenge[8..]);
    let signature: Signature = key.sign(&packet[..72]);
    packet[72..].copy_from_slice(&signature.to_bytes());
    Some(packet)
}
pub fn verify_wake(packet: &[u8], board: [u8; 32], nonce: [u8; 32], key: &VerifyingKey) -> bool {
    if packet.len() != WAKE_PROOF_BYTES || &packet[..8] != WAKE_PROOF
        || packet[8..40] != board || packet[40..72] != nonce || nonce == [0; 32] { return false; }
    Signature::from_slice(&packet[72..]).is_ok_and(|sig| key.verify(&packet[..72], &sig).is_ok())
}
const PROOF_MAGIC: &[u8; 8] = b"TR4PRF1\0";
pub const STATEMENT_BYTES: usize = 196;
pub const RESPONSE_BYTES: usize = STATEMENT_BYTES + 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Measurement {
    pub board_hash: [u8; 32],
    pub main_sha256: [u8; 32],
    pub table_sha256: [u8; 32],
    pub bootloader_sha256: [u8; 32],
    pub transaction_generation: u64,
    pub transaction_id: [u8; 16],
    pub validated_rollback: bool,
    pub flash_encrypted: bool,
    pub confirmed: bool,
    pub transaction_active: bool,
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Недостоверное подтверждение загрузки",
    )
}

impl Measurement {
    fn statement(self, challenge: [u8; 32]) -> Vec<u8> {
        let mut b = Vec::with_capacity(STATEMENT_BYTES);
        b.extend_from_slice(PROOF_MAGIC);
        b.extend_from_slice(&challenge);
        b.extend_from_slice(&self.board_hash);
        b.extend_from_slice(&self.main_sha256);
        b.extend_from_slice(&self.table_sha256);
        b.extend_from_slice(&self.bootloader_sha256);
        b.extend_from_slice(&self.transaction_generation.to_le_bytes());
        b.extend_from_slice(&self.transaction_id);
        let flags = u32::from(self.validated_rollback)
            | (u32::from(self.flash_encrypted) << 1)
            | (u32::from(self.confirmed) << 2)
            | (u32::from(self.transaction_active) << 3);
        b.extend_from_slice(&flags.to_le_bytes());
        b
    }
    /// Call only with measurements independently obtained from physical storage.
    pub fn sign(self, challenge: [u8; 32], key: &SigningKey) -> Vec<u8> {
        let mut b = self.statement(challenge);
        let signature: Signature = key.sign(&b);
        b.extend_from_slice(&signature.to_bytes());
        b
    }
    pub fn verify(bytes: &[u8], challenge: [u8; 32], key: &VerifyingKey) -> io::Result<Self> {
        if bytes.len() != RESPONSE_BYTES || &bytes[..8] != PROOF_MAGIC || bytes[8..40] != challenge
        {
            return Err(invalid());
        }
        let sig = Signature::from_slice(&bytes[STATEMENT_BYTES..]).map_err(|_| invalid())?;
        key.verify(&bytes[..STATEMENT_BYTES], &sig)
            .map_err(|_| invalid())?;
        let flags = u32::from_le_bytes(bytes[192..196].try_into().map_err(|_| invalid())?);
        if flags & !15 != 0 {
            return Err(invalid());
        }
        Ok(Self {
            board_hash: bytes[40..72].try_into().map_err(|_| invalid())?,
            main_sha256: bytes[72..104].try_into().map_err(|_| invalid())?,
            table_sha256: bytes[104..136].try_into().map_err(|_| invalid())?,
            bootloader_sha256: bytes[136..168].try_into().map_err(|_| invalid())?,
            transaction_generation: u64::from_le_bytes(
                bytes[168..176].try_into().map_err(|_| invalid())?,
            ),
            transaction_id: bytes[176..192].try_into().map_err(|_| invalid())?,
            validated_rollback: flags & 1 != 0,
            flash_encrypted: flags & 2 != 0,
            confirmed: flags & 4 != 0,
            transaction_active: flags & 8 != 0,
        })
    }
}
pub fn board_hash(board: &str) -> [u8; 32] {
    Sha256::digest(board.as_bytes()).into()
}
pub fn read_challenge(stream: &mut impl Read) -> io::Result<[u8; 32]> {
    let mut magic = [0; 8];
    let mut challenge = [0; 32];
    stream.read_exact(&mut magic)?;
    stream.read_exact(&mut challenge)?;
    if &magic != CHALLENGE_MAGIC || challenge == [0; 32] {
        return Err(invalid());
    }
    Ok(challenge)
}
pub fn send_challenge(stream: &mut impl Write, challenge: [u8; 32]) -> io::Result<()> {
    if challenge == [0; 32] {
        return Err(invalid());
    }
    stream.write_all(CHALLENGE_MAGIC)?;
    stream.write_all(&challenge)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lan_wake_is_bound_to_board_nonce_and_authority() {
        let key = SigningKey::from_slice(&[7; 32]).unwrap();
        let wrong = SigningKey::from_slice(&[8; 32]).unwrap();
        let challenge = wake_challenge([1; 32], [2; 32]);
        let proof = sign_wake(&challenge, [1; 32], &key).unwrap();
        assert!(verify_wake(&proof, [1; 32], [2; 32], key.verifying_key()));
        assert!(!verify_wake(&proof, [1; 32], [3; 32], key.verifying_key()));
        assert!(!verify_wake(&proof, [4; 32], [2; 32], key.verifying_key()));
        assert!(!verify_wake(&proof, [1; 32], [2; 32], wrong.verifying_key()));
        assert!(sign_wake(&challenge, [4; 32], &key).is_none());
        assert!(sign_wake(&wake_challenge([1; 32], [0; 32]), [1; 32], &key).is_none());
        for i in 0..proof.len() {
            let mut bad = proof; bad[i] ^= 1;
            assert!(!verify_wake(&bad, [1; 32], [2; 32], key.verifying_key()));
        }
        assert!(!verify_wake(&proof[..135], [1; 32], [2; 32], key.verifying_key()));
    }
    #[test]
    fn proof_binds_every_byte_and_challenge() {
        let key = SigningKey::from_slice(&[7; 32]).unwrap();
        let m = Measurement {
            board_hash: [1; 32],
            main_sha256: [2; 32],
            table_sha256: [3; 32],
            bootloader_sha256: [4; 32],
            transaction_generation: 9,
            transaction_id: [8; 16],
            validated_rollback: true,
            flash_encrypted: false,
            confirmed: true,
            transaction_active: false,
        };
        let proof = m.sign([5; 32], &key);
        assert_eq!(
            Measurement::verify(&proof, [5; 32], key.verifying_key()).unwrap(),
            m
        );
        assert!(Measurement::verify(&proof, [6; 32], key.verifying_key()).is_err());
        for i in 0..proof.len() {
            let mut bad = proof.clone();
            bad[i] ^= 1;
            assert!(Measurement::verify(&bad, [5; 32], key.verifying_key()).is_err());
        }
    }
}
