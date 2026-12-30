//! Verification of a provisioned time authority's fresh signed response.
//! Transport is untrusted. The caller must use a cryptographically random,
//! single-use challenge, measure elapsed time with a monotonic clock, and
//! supply a separately provisioned time-authority key. This module does not
//! set the system clock or establish key provenance.
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};

const DOMAIN: &[u8; 8] = b"CRBTIM1\0";
pub const STATEMENT_BYTES: usize = 144;
pub const MIN_UNIX_SECONDS: u64 = 1_577_836_800;
pub const MAX_UNIX_SECONDS: u64 = 4_102_444_800;
pub const MAX_ROUND_TRIP_MS: u64 = 5_000;

/// Fixed wire format: domain, board hash, challenge, Unix seconds, signature.
/// The signature is P-256 ECDSA/SHA-256 in 64-byte r||s form.
pub struct TimeStatement;

impl TimeStatement {
    pub fn signing_bytes(board_hash: [u8; 32], challenge: [u8; 32], seconds: u64) -> [u8; 80] {
        let mut out = [0; 80];
        out[..8].copy_from_slice(DOMAIN);
        out[8..40].copy_from_slice(&board_hash);
        out[40..72].copy_from_slice(&challenge);
        out[72..].copy_from_slice(&seconds.to_le_bytes());
        out
    }
}

/// The signed timestamp is a lower bound at receipt. The caller must account
/// for the measured uncertainty when using it for certificate validity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedTime {
    unix_seconds: u64,
    round_trip_ms: u64,
}
impl VerifiedTime {
    pub fn unix_seconds(self) -> u64 {
        self.unix_seconds
    }
    pub fn round_trip_ms(self) -> u64 {
        self.round_trip_ms
    }
}

pub struct TimeVerifier<'a> {
    authority: &'a VerifyingKey,
    board_hash: [u8; 32],
    floor: u64,
}
impl<'a> TimeVerifier<'a> {
    pub fn new(authority: &'a VerifyingKey, board_hash: [u8; 32], floor: u64) -> Self {
        Self {
            authority,
            board_hash,
            floor,
        }
    }

    /// Verify exactly one response against the outstanding challenge. The
    /// caller must retire the challenge on success, failure or timeout.
    pub fn verify(
        &self,
        response: &[u8],
        challenge: [u8; 32],
        round_trip_ms: u64,
    ) -> Option<VerifiedTime> {
        if response.len() != STATEMENT_BYTES
            || challenge == [0; 32]
            || round_trip_ms > MAX_ROUND_TRIP_MS
            || !(MIN_UNIX_SECONDS..MAX_UNIX_SECONDS).contains(&self.floor)
        {
            return None;
        }
        let seconds = u64::from_le_bytes(response[72..80].try_into().ok()?);
        if !(MIN_UNIX_SECONDS..MAX_UNIX_SECONDS).contains(&seconds) || seconds < self.floor {
            return None;
        }
        let message = TimeStatement::signing_bytes(self.board_hash, challenge, seconds);
        if response[..80] != message {
            return None;
        }
        let signature = Signature::from_slice(&response[80..]).ok()?;
        self.authority.verify(&message, &signature).ok()?;
        Some(VerifiedTime {
            unix_seconds: seconds,
            round_trip_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{signature::Signer, SigningKey};

    fn key(n: u8) -> SigningKey {
        SigningKey::from_bytes((&[n; 32]).into()).unwrap()
    }
    fn signed(key: &SigningKey, board: [u8; 32], nonce: [u8; 32], time: u64) -> Vec<u8> {
        let mut message = TimeStatement::signing_bytes(board, nonce, time).to_vec();
        let signature: Signature = key.sign(&message);
        message.extend_from_slice(&signature.to_bytes());
        message
    }

    #[test]
    fn authenticated_fresh_time_only() {
        let key = key(7);
        let board = [1; 32];
        let nonce = [2; 32];
        let floor = MIN_UNIX_SECONDS + 20;
        let verifier = TimeVerifier::new(key.verifying_key(), board, floor);
        let response = signed(&key, board, nonce, floor);
        let time = verifier
            .verify(&response, nonce, MAX_ROUND_TRIP_MS)
            .unwrap();
        assert_eq!(time.unix_seconds(), floor);
        assert_eq!(time.round_trip_ms(), MAX_ROUND_TRIP_MS);
        assert!(verifier.verify(&response, [3; 32], 1).is_none());
        assert!(verifier.verify(&response, [0; 32], 1).is_none());
        assert!(verifier
            .verify(&response, nonce, MAX_ROUND_TRIP_MS + 1)
            .is_none());
        assert!(verifier
            .verify(&signed(&key, [4; 32], nonce, floor), nonce, 1)
            .is_none());
        assert!(verifier
            .verify(
                &signed(&super::tests::key(8), board, nonce, floor),
                nonce,
                1
            )
            .is_none());
        for time in [
            0,
            MIN_UNIX_SECONDS - 1,
            floor - 1,
            MAX_UNIX_SECONDS,
            u64::MAX,
        ] {
            assert!(verifier
                .verify(&signed(&key, board, nonce, time), nonce, 1)
                .is_none());
        }
        assert!(TimeVerifier::new(key.verifying_key(), board, 0)
            .verify(&response, nonce, 1)
            .is_none());
    }

    #[test]
    fn rejects_corruption_and_noncanonical_lengths() {
        let key = key(7);
        let verifier = TimeVerifier::new(key.verifying_key(), [1; 32], MIN_UNIX_SECONDS);
        let response = signed(&key, [1; 32], [2; 32], MIN_UNIX_SECONDS);
        for i in 0..response.len() {
            let mut corrupted = response.clone();
            corrupted[i] ^= 1;
            assert!(
                verifier.verify(&corrupted, [2; 32], 1).is_none(),
                "byte {i}"
            );
        }
        assert!(verifier
            .verify(&response[..response.len() - 1], [2; 32], 1)
            .is_none());
        let mut extended = response;
        extended.push(0);
        assert!(verifier.verify(&extended, [2; 32], 1).is_none());
    }
}
