use crate::engine::{Engine, Flash, Grant, ReceiverPolicy};
use crate::transport::{self, Frame};
use sha2::{Digest, Sha256};
use std::io::{self, Cursor};

#[path = "mqtt_inventory.rs"]
mod inventory_wire;
pub use inventory_wire::{
    begin_nonce, inventory_request, is_inventory_request, is_inventory_response,
    InventoryAssembler, INVENTORY_CHUNK,
};

/// Maximum encoded MQTT payload, including the session header and escaped frame.
pub const MAX_MQTT_MANIFEST: usize = 8192;
pub const MAX_PACKET: usize = 24 + 2 * (MAX_MQTT_MANIFEST + 4352) + 2;
const MAX_DATA_PACKET: usize = 24 + 2 * (transport::MAX_DATA + 96) + 2;

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Некорректное сообщение MQTT обновления",
    )
}

#[derive(Debug, Clone)]
pub struct Topics {
    pub cmd: String,
    pub data: String,
    pub ack: String,
    pub status: String,
}
impl Topics {
    pub fn new(id: &str) -> io::Result<Self> {
        if id.is_empty()
            || id.len() > 64
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err(invalid());
        }
        let base = format!("crablogic/v1/device/{id}/update");
        Ok(Self {
            cmd: format!("{base}/cmd"),
            data: format!("{base}/data"),
            ack: format!("{base}/ack"),
            status: format!("{base}/status"),
        })
    }
}

#[derive(Debug)]
pub struct Publication {
    pub topic: String,
    pub payload: Vec<u8>,
}

/// Session must be issued locally with a durable monotonically increasing counter.
/// The broker authenticates the peer and enforces per-device publish/subscribe ACLs.
pub fn packet(session: u64, nonce: [u8; 16], frame: &Frame) -> io::Result<Vec<u8>> {
    if session == 0
        || matches!(frame, Frame::Begin { manifest, .. } if manifest.len() > MAX_MQTT_MANIFEST)
    {
        return Err(invalid());
    }
    let mut out = session.to_le_bytes().to_vec();
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&transport::encode(frame)?);
    if out.len() > MAX_PACKET {
        return Err(invalid());
    }
    Ok(out)
}

pub fn unpack(bytes: &[u8]) -> io::Result<(u64, [u8; 16], Frame)> {
    if bytes.len() < 26 || bytes.len() > MAX_PACKET {
        return Err(invalid());
    }
    let session = u64::from_le_bytes(bytes[..8].try_into().map_err(|_| invalid())?);
    if session == 0 {
        return Err(invalid());
    }
    let nonce = bytes[8..24].try_into().map_err(|_| invalid())?;
    let wire = &bytes[24..];
    if wire.first() != Some(&0x7e)
        || wire.last() != Some(&0x7e)
        || wire[1..wire.len() - 1].contains(&0x7e)
    {
        return Err(invalid());
    }
    let mut cursor = Cursor::new(wire);
    let frame = transport::read_frame(&mut cursor)?;
    // Reject prefix/suffix garbage and noncanonical escaping.
    if cursor.position() as usize != wire.len() {
        return Err(invalid());
    }
    Ok((session, nonce, frame))
}

pub const MAX_SNAPSHOT: usize = 16 * 1024;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotComponent {
    pub id: String,
    pub build_id: String,
    pub sha256: [u8; 32],
}

/// A periodic, non-retained report from the authenticated device identity.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub version: u8,
    pub session: u64,
    pub nonce: [u8; 16],
    pub board_id: String,
    pub sequence: u64,
    pub security_epoch: u32,
    pub ota_state: crate::preflight::OtaState,
    pub core_build_id: String,
    pub core_sha256: [u8; 32],
    #[serde(deserialize_with = "crate::manifest::bounded_vec::<_, _, 64>")]
    pub components: Vec<SnapshotComponent>,
    pub state: u8,
    pub index: u32,
    pub offset: u32,
}
impl Snapshot {
    fn valid(&self) -> bool {
        self.version == 1
            && self.session != 0
            && self.nonce != [0; 16]
            && Topics::new(&self.board_id).is_ok()
            && self.core_build_id.len() <= 64
            && self.components.len() <= 64
            && self
                .components
                .iter()
                .all(|c| !c.id.is_empty() && c.id.len() <= 64 && c.build_id.len() <= 64)
    }
    pub fn decode(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() > MAX_SNAPSHOT {
            return Err(invalid());
        }
        let snapshot: Self = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if !snapshot.valid() {
            return Err(invalid());
        }
        Ok(snapshot)
    }
}
pub struct Receiver {
    topics: Topics,
    partial: Option<(String, usize, Vec<u8>)>,
    last_begin: Option<([u8; 32], u64)>,
    nonce: [u8; 16],
    inventory_lease: Option<([u8; 32], [u8; 32])>,
}
impl Receiver {
    pub fn new(id: &str, nonce: [u8; 16]) -> io::Result<Self> {
        if nonce == [0; 16] {
            return Err(invalid());
        }
        Ok(Self {
            topics: Topics::new(id)?,
            partial: None,
            last_begin: None,
            nonce,
            inventory_lease: None,
        })
    }
    pub fn topics(&self) -> &Topics {
        &self.topics
    }
    /// Drop only incomplete MQTT fragments. The update transaction remains in Engine.
    pub fn reset_fragments(&mut self) {
        self.partial = None;
    }

    pub fn snapshot<F: Flash>(
        &self,
        engine: &Engine<F>,
        grant: Grant<'_>,
        inventory: &crate::preflight::Inventory,
    ) -> io::Result<Publication> {
        if !grant.rights.authenticated
            || grant.board_id != inventory.board_id
            || grant.session == 0
            || inventory.components.len() > 64
        {
            return Err(invalid());
        }
        let (state, index, offset) = engine
            .status(grant.session)
            .unwrap_or((engine.state(), 0, 0));
        let snapshot = Snapshot {
            version: 1,
            session: grant.session,
            nonce: self.nonce,
            board_id: inventory.board_id.clone(),
            sequence: inventory.sequence,
            security_epoch: inventory.security_epoch,
            ota_state: inventory.ota_state,
            core_build_id: inventory.core_build_id.clone(),
            core_sha256: inventory.core_sha256,
            components: inventory
                .components
                .iter()
                .map(|c| SnapshotComponent {
                    id: c.id.clone(),
                    build_id: c.build_id.clone(),
                    sha256: c.sha256,
                })
                .collect(),
            state: state as u8,
            index: index as u32,
            offset,
        };
        if !snapshot.valid() {
            return Err(invalid());
        }
        let payload = serde_json::to_vec(&snapshot).map_err(|_| invalid())?;
        if payload.len() > MAX_SNAPSHOT {
            return Err(invalid());
        }
        Ok(Publication {
            topic: self.topics.status.clone(),
            payload,
        })
    }
    pub fn rotate_nonce(&mut self, nonce: [u8; 16]) -> io::Result<()> {
        if nonce == [0; 16] {
            return Err(invalid());
        }
        self.nonce = nonce;
        self.last_begin = None;
        self.inventory_lease = None;
        self.reset_fragments();
        Ok(())
    }
    /// Publish on connection after subscribing to cmd/data. The session is a challenge,
    /// not a credential. Only a broker-authorized publisher may send commands.
    pub fn status<F: Flash>(
        &self,
        engine: &Engine<F>,
        grant: Grant<'_>,
    ) -> io::Result<Publication> {
        if grant.session == 0 || !grant.rights.authenticated {
            return Err(invalid());
        }
        let (state, index, offset) = engine.status(grant.session).unwrap_or((
            match engine.state() {
                crate::engine::State::PendingHealth
                | crate::engine::State::Success
                | crate::engine::State::RolledBack
                | crate::engine::State::Faulted => engine.state(),
                _ => crate::engine::State::Idle,
            },
            0,
            0,
        ));
        Ok(Publication {
            topic: self.topics.status.clone(),
            payload: packet(
                grant.session,
                self.nonce,
                &Frame::Progress {
                    session: grant.session,
                    state: state as u8,
                    index: index as u32,
                    offset,
                },
            )?,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fragment<F: Flash>(
        &mut self,
        topic: &str,
        data: &[u8],
        offset: usize,
        total: usize,
        retained: bool,
        qos: u8,
        engine: &mut Engine<F>,
        policy: ReceiverPolicy<'_>,
        grant: Grant<'_>,
        now: u64,
    ) -> io::Result<Option<Publication>> {
        let limit = if topic == self.topics.cmd {
            MAX_PACKET
        } else if topic == self.topics.data {
            MAX_DATA_PACKET
        } else {
            self.partial = None;
            return Err(invalid());
        };
        if retained
            || qos != 1
            || total == 0
            || total > limit
            || data.is_empty()
            || offset.checked_add(data.len()).is_none_or(|end| end > total)
        {
            self.partial = None;
            return Err(invalid());
        }
        if offset == 0 {
            let mut buffer = Vec::new();
            buffer.try_reserve_exact(total).map_err(|_| {
                io::Error::new(io::ErrorKind::OutOfMemory, "Недостаточно памяти MQTT")
            })?;
            self.partial = Some((topic.to_owned(), total, buffer));
        }
        let Some((current_topic, expected, buf)) = self.partial.as_mut() else {
            return Err(invalid());
        };
        if current_topic != topic || *expected != total || buf.len() != offset {
            self.partial = None;
            return Err(invalid());
        }
        buf.extend_from_slice(data);
        if buf.len() != total {
            return Ok(None);
        }
        let (_, _, bytes) = self.partial.take().ok_or_else(invalid)?;
        let (session, nonce, frame) = unpack(&bytes)?;
        if matches!(&frame, Frame::Begin { manifest, .. } if manifest.len() > MAX_MQTT_MANIFEST) {
            return Err(invalid());
        }
        let begin = matches!(frame, Frame::Begin { .. });
        let expected_nonce = if begin {
            let (challenge, fingerprint) = self.inventory_lease.ok_or_else(invalid)?;
            inventory_wire::begin_nonce(self.nonce, challenge, fingerprint)
        } else {
            self.nonce
        };
        if nonce != expected_nonce {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Неверный nonce MQTT",
            ));
        }
        if session != grant.session
            || !grant.rights.authenticated
            || !grant.maintenance
            || grant.board_id != policy.inventory.board_id
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Нет доступа к обновлению",
            ));
        }
        let is_data = matches!(frame, Frame::Data { .. });
        if is_data != (topic == self.topics.data)
            || !matches!(
                frame,
                Frame::Begin { .. }
                    | Frame::Data { .. }
                    | Frame::Status { .. }
                    | Frame::Verify { .. }
                    | Frame::Commit { .. }
                    | Frame::Abort { .. }
            )
        {
            return Err(invalid());
        }
        let fingerprint: [u8; 32] = Sha256::digest(&bytes).into();
        drop(bytes);
        if begin && self.last_begin != Some((fingerprint, session)) {
            let (_, expected) = self.inventory_lease.ok_or_else(invalid)?;
            if policy.inventory.fingerprint_v1().map_err(|_| invalid())? != expected {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "Inventory изменился до начала обновления",
                ));
            }
        }
        let reply = if matches!(frame, Frame::Begin { .. })
            && self.last_begin == Some((fingerprint, session))
            && engine
                .status(session)
                .is_ok_and(|(state, _, _)| state == crate::engine::State::Receiving)
            && engine.authorize(session, grant.rights).is_ok()
            && engine.tick(now).is_ok()
        {
            Frame::Ready {
                session,
                chunk: engine.chunk() as u16,
            }
        } else if let Frame::Data { session: s, .. }
        | Frame::Status { session: s }
        | Frame::Verify { session: s }
        | Frame::Commit { session: s }
        | Frame::Abort { session: s } = &frame
        {
            if *s != session {
                return Err(invalid());
            }
            transport::dispatch(frame, engine, policy, grant, now)
        } else {
            let reply = transport::dispatch(frame, engine, policy, grant, now);
            if matches!(reply, Frame::Ready { .. }) {
                self.last_begin = Some((fingerprint, session));
            }
            reply
        };
        let topic = if matches!(reply, Frame::Ack { .. }) {
            &self.topics.ack
        } else {
            &self.topics.status
        };
        Ok(Some(Publication {
            topic: topic.clone(),
            payload: packet(session, self.nonce, &reply)?,
        }))
    }
}
