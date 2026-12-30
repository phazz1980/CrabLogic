//! Read-only MQTT discovery, separate from the update transport and tag topics.
//! Broker TLS/ACL isolates the scope. A reply is only authoritative when its
//! signature is checked against an independently provisioned device key.
use p256::ecdsa::{
    signature::{Signer, Verifier},
    Signature, SigningKey, VerifyingKey,
};
use sha2::{Digest, Sha256};
use std::io;

const REQUEST: &[u8; 4] = b"CDQ1";
const REPLY: &[u8; 4] = b"CDR1";
const DOMAIN: &[u8] = b"CrabLogic MQTT discovery reply v1\0";
pub const MAX_REPLY: usize = 768;
pub const REQUEST_BYTES: usize = 68;
const FIELD_LIMITS: [usize; 6] = [64, 96, 24, 32, 96, 256];

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid MQTT discovery packet")
}
fn token(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// Scope must be provisioned; never accept arbitrary MQTT wildcard input.
#[derive(Clone, Debug)]
pub struct Topics {
    pub request: String,
    pub responses: String,
    prefix: String,
    scope: [u8; 32],
}
impl Topics {
    pub fn new(scope: &str) -> io::Result<Self> {
        if !token(scope, 64) {
            return Err(invalid());
        }
        let base = format!("crablogic/v1/discovery/{scope}");
        let mut h = Sha256::new();
        h.update(b"CrabLogic MQTT discovery scope v1\0");
        h.update(scope.as_bytes());
        Ok(Self {
            request: format!("{base}/request"),
            responses: format!("{base}/response/+"),
            prefix: format!("{base}/response/"),
            scope: h.finalize().into(),
        })
    }
    pub fn response(&self, id: &str) -> io::Result<String> {
        if !token(id, FIELD_LIMITS[0]) {
            return Err(invalid());
        }
        Ok(format!("{}{id}", self.prefix))
    }
    pub fn response_id<'a>(&self, topic: &'a str) -> Option<&'a str> {
        topic
            .strip_prefix(&self.prefix)
            .filter(|id| token(id, FIELD_LIMITS[0]))
    }
    pub fn request(&self, challenge: [u8; 32]) -> io::Result<[u8; REQUEST_BYTES]> {
        if challenge == [0; 32] {
            return Err(invalid());
        }
        let mut b = [0; REQUEST_BYTES];
        b[..4].copy_from_slice(REQUEST);
        b[4..36].copy_from_slice(&self.scope);
        b[36..].copy_from_slice(&challenge);
        Ok(b)
    }
    pub fn parse_request(&self, bytes: &[u8]) -> io::Result<[u8; 32]> {
        if bytes.len() != REQUEST_BYTES
            || &bytes[..4] != REQUEST
            || bytes[4..36] != self.scope
            || bytes[36..] == [0; 32]
        {
            return Err(invalid());
        }
        bytes[36..].try_into().map_err(|_| invalid())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Board {
    pub id: String,
    pub name: String,
    pub chip: String,
    pub version: String,
    pub build_id: String,
    pub capabilities: String,
}
impl Board {
    fn fields(&self) -> [&str; 6] {
        [
            &self.id,
            &self.name,
            &self.chip,
            &self.version,
            &self.build_id,
            &self.capabilities,
        ]
    }
    fn valid(&self) -> bool {
        token(&self.id, FIELD_LIMITS[0])
            && token(&self.chip, FIELD_LIMITS[2])
            && !self.version.is_empty()
            && !self.build_id.is_empty()
            && self
                .fields()
                .into_iter()
                .zip(FIELD_LIMITS)
                .all(|(s, max)| s.len() <= max && !s.chars().any(char::is_control))
    }
    pub fn sign(
        &self,
        topics: &Topics,
        challenge: [u8; 32],
        key: &SigningKey,
    ) -> io::Result<Vec<u8>> {
        if !self.valid() || challenge == [0; 32] {
            return Err(invalid());
        }
        let mut payload = Vec::with_capacity(MAX_REPLY);
        payload.extend_from_slice(REPLY);
        payload.extend_from_slice(&topics.scope);
        payload.extend_from_slice(&challenge);
        for s in self.fields() {
            payload.extend_from_slice(&(s.len() as u16).to_le_bytes());
            payload.extend_from_slice(s.as_bytes());
        }
        let signature: Signature = key.sign(&signing_bytes(&payload));
        payload.extend_from_slice(&signature.to_bytes());
        if payload.len() > MAX_REPLY {
            return Err(invalid());
        }
        Ok(payload)
    }
}
fn signing_bytes(payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(DOMAIN.len() + payload.len());
    bytes.extend_from_slice(DOMAIN);
    bytes.extend_from_slice(payload);
    bytes
}

/// Parse one reply in the current request context. No caller-supplied key is
/// accepted from the packet. Unknown device metadata is only advisory.
pub fn decode(
    topics: &Topics,
    topic: &str,
    challenge: [u8; 32],
    bytes: &[u8],
    pin: Option<&VerifyingKey>,
) -> io::Result<(Board, bool)> {
    if bytes.len() < REQUEST_BYTES + 12 + 64
        || bytes.len() > MAX_REPLY
        || challenge == [0; 32]
        || &bytes[..4] != REPLY
        || bytes[4..36] != topics.scope
        || bytes[36..68] != challenge
    {
        return Err(invalid());
    }
    let end = bytes.len() - 64;
    let mut rest = &bytes[68..end];
    let mut fields = Vec::with_capacity(6);
    for limit in FIELD_LIMITS {
        let n = u16::from_le_bytes(
            rest.get(..2)
                .ok_or_else(invalid)?
                .try_into()
                .map_err(|_| invalid())?,
        ) as usize;
        if n > limit {
            return Err(invalid());
        }
        let text =
            std::str::from_utf8(rest.get(2..2 + n).ok_or_else(invalid)?).map_err(|_| invalid())?;
        fields.push(text.to_owned());
        rest = rest.get(2 + n..).ok_or_else(invalid)?;
    }
    if !rest.is_empty() {
        return Err(invalid());
    }
    let [id, name, chip, version, build_id, capabilities]: [String; 6] =
        fields.try_into().map_err(|_| invalid())?;
    let board = Board {
        id,
        name,
        chip,
        version,
        build_id,
        capabilities,
    };
    if !board.valid() || topics.response_id(topic) != Some(board.id.as_str()) {
        return Err(invalid());
    }
    let sig = Signature::from_slice(&bytes[end..]).map_err(|_| invalid())?;
    if let Some(key) = pin {
        key.verify(&signing_bytes(&bytes[..end]), &sig)
            .map_err(|_| invalid())?;
    }
    Ok((board, pin.is_some()))
}

/// Board-worker rate/replay protection. A finite ring remembers recent request
/// nonces independently of MQTT QoS duplicates. Expiry is local monotonic time;
/// don't run this in the logic scan or allocate a request queue.
#[derive(Default)]
pub struct Responder {
    recent: [[u8; 32]; 8],
    cursor: usize,
    last_ms: Option<u64>,
}
impl Responder {
    pub fn accept(
        &mut self,
        topics: &Topics,
        bytes: &[u8],
        now_ms: u64,
    ) -> io::Result<Option<[u8; 32]>> {
        let challenge = topics.parse_request(bytes)?;
        if self.recent.contains(&challenge)
            || self
                .last_ms
                .is_some_and(|last| now_ms.saturating_sub(last) < 500)
        {
            return Ok(None);
        }
        self.recent[self.cursor] = challenge;
        self.cursor = (self.cursor + 1) % self.recent.len();
        self.last_ms = Some(now_ms);
        Ok(Some(challenge))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn board() -> Board {
        Board {
            id: "board-1".into(),
            name: "Контроллер".into(),
            chip: "esp32c6".into(),
            version: "2.5.12".into(),
            build_id: "image-1".into(),
            capabilities: "debug,ota".into(),
        }
    }
    #[test]
    fn challenge_and_scope_bound_reply() {
        let t = Topics::new("site").unwrap();
        let other = Topics::new("other").unwrap();
        assert!(Topics::new("+").is_err());
        let key = SigningKey::from_slice(&[1; 32]).unwrap();
        let nonce = [2; 32];
        assert_eq!(t.parse_request(&t.request(nonce).unwrap()).unwrap(), nonce);
        assert!(other.parse_request(&t.request(nonce).unwrap()).is_err());
        let reply = board().sign(&t, nonce, &key).unwrap();
        let topic = t.response("board-1").unwrap();
        assert_eq!(
            decode(&t, &topic, nonce, &reply, Some(key.verifying_key())).unwrap(),
            (board(), true)
        );
        assert_eq!(
            decode(&t, &topic, nonce, &reply, None).unwrap(),
            (board(), false)
        );
        assert!(decode(&other, &topic, nonce, &reply, Some(key.verifying_key())).is_err());
        assert!(decode(&t, &topic, [3; 32], &reply, Some(key.verifying_key())).is_err());
        assert!(decode(
            &t,
            &t.response("another").unwrap(),
            nonce,
            &reply,
            Some(key.verifying_key())
        )
        .is_err());
        let wrong = SigningKey::from_slice(&[3; 32]).unwrap();
        assert!(decode(&t, &topic, nonce, &reply, Some(wrong.verifying_key())).is_err());
        let mut edited = reply.clone();
        edited[80] ^= 1;
        assert!(decode(&t, &topic, nonce, &edited, Some(key.verifying_key())).is_err());
        for i in [0, 1, 67, 68, reply.len() - 1] {
            assert!(decode(&t, &topic, nonce, &reply[..i], None).is_err());
        }
    }
    #[test]
    fn replay_rate_bounds_and_malformed() {
        let t = Topics::new("site").unwrap();
        let mut r = Responder::default();
        let a = t.request([1; 32]).unwrap();
        let b = t.request([2; 32]).unwrap();
        assert_eq!(r.accept(&t, &a, 0).unwrap(), Some([1; 32]));
        assert_eq!(r.accept(&t, &a, 1000).unwrap(), None);
        assert_eq!(r.accept(&t, &b, 10).unwrap(), None);
        assert_eq!(r.accept(&t, &b, 500).unwrap(), Some([2; 32]));
        assert!(r.accept(&t, &a[..10], 800).is_err());
        let mut b = board();
        b.name = "x".repeat(97);
        let key = SigningKey::from_slice(&[1; 32]).unwrap();
        assert!(b.sign(&t, [1; 32], &key).is_err());
    }
}
