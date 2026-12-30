use crab_update::mqtt::*;
use crab_update::preflight::VerifiedPlan;
use crab_update::transport::{self, Frame};
use rumqttc::{Client, Connection, Event, MqttOptions, Packet, QoS, RecvTimeoutError, Transport};
use std::io::{self, Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

pub struct Config {
    pub host: String,
    pub port: u16,
    pub client_id: String,
    pub ca_pem: Vec<u8>,
    pub client_cert_pem: Vec<u8>,
    pub client_key_pem: Vec<u8>,
}
/// Rewindable input permits checking every complete payload before sending Begin.
pub trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}
pub struct Source<'a> {
    pub id: &'a str,
    pub size: u32,
    pub reader: &'a mut dyn ReadSeek,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingHealth {
    pub session: u64,
}

pub fn confirm_health(snapshot: &Snapshot, plan: &VerifiedPlan) -> io::Result<()> {
    let manifest = plan.manifest();
    let mismatch = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Образ не подтверждён после обновления",
        )
    };
    if snapshot.board_id != plan.board_id()
        || snapshot.sequence != manifest.sequence
        || snapshot.security_epoch != manifest.security_epoch
        || snapshot.ota_state != crab_update::preflight::OtaState::Valid
        || ![
            crab_update::engine::State::Idle as u8,
            crab_update::engine::State::Success as u8,
        ]
        .contains(&snapshot.state)
        || plan.actions().is_empty()
    {
        return Err(mismatch());
    }
    for action in plan.actions() {
        if action.id == "core" {
            let core = manifest.core.as_ref().ok_or_else(mismatch)?;
            if snapshot.core_build_id != core.build_id
                || snapshot.core_sha256
                    != crab_update::manifest::digest(&core.sha256).map_err(|_| mismatch())?
            {
                return Err(mismatch());
            }
        } else {
            let expected = manifest
                .components
                .iter()
                .find(|c| c.id == action.id)
                .ok_or_else(mismatch)?;
            let actual = snapshot
                .components
                .iter()
                .find(|c| c.id == action.id)
                .ok_or_else(mismatch)?;
            if actual.build_id != expected.build_id
                || actual.sha256
                    != crab_update::manifest::digest(&expected.sha256).map_err(|_| mismatch())?
            {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

pub struct Publisher {
    client: Client,
    connection: Connection,
    topics: Topics,
    session: u64,
    nonce: [u8; 16],
    snapshot: Option<Snapshot>,
    device: String,
    identity: Option<p256::ecdsa::VerifyingKey>,
    assembler: Option<InventoryAssembler>,
    inventory: Option<crab_update::preflight::Inventory>,
    challenge: Option<([u8; 32], [u8; 32])>,
}
fn failure() -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionAborted, "Ошибка служебного MQTT")
}
impl Publisher {
    pub fn connect(config: Config, device: &str) -> io::Result<Self> {
        if config.host.is_empty()
            || config.ca_pem.is_empty()
            || config.client_cert_pem.is_empty()
            || config.client_key_pem.is_empty()
            || config.client_id.is_empty()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "MQTT требует TLS и клиентский сертификат",
            ));
        }
        let topics = Topics::new(device)?;
        let mut options = MqttOptions::new(config.client_id, config.host, config.port);
        options.set_transport(Transport::tls(
            config.ca_pem,
            Some((config.client_cert_pem, config.client_key_pem)),
            None,
        ));
        options.set_keep_alive(Duration::from_secs(10));
        options.set_max_packet_size(MAX_PACKET + 256, MAX_PACKET + 256);
        let (client, connection) = Client::new(options, 32);
        let mut publisher = Self {
            client,
            connection,
            topics,
            session: 0,
            nonce: [0; 16],
            snapshot: None,
            device: device.to_owned(),
            identity: None,
            assembler: None,
            inventory: None,
            challenge: None,
        };
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if let Some((session, nonce, Frame::Progress { .. })) =
                publisher.poll(Duration::from_millis(250))?
            {
                if nonce != [0; 16]
                    && publisher
                        .snapshot
                        .as_ref()
                        .is_some_and(|s| s.session == session && s.nonce == nonce)
                {
                    publisher.session = session;
                    publisher.nonce = nonce;
                    return Ok(publisher);
                }
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }

    /// Pin the device identity independently of the release signing key.
    /// An unpinned connection can inspect advisory status only.
    pub fn connect_pinned(
        config: Config,
        device: &str,
        identity: p256::ecdsa::VerifyingKey,
    ) -> io::Result<Self> {
        let mut publisher = Self::connect(config, device)?;
        publisher.identity = Some(identity);
        Ok(publisher)
    }
    fn poll(&mut self, wait: Duration) -> io::Result<Option<(u64, [u8; 16], Frame)>> {
        match self.connection.recv_timeout(wait) {
            Ok(Ok(Event::Incoming(Packet::ConnAck(_)))) => {
                self.client
                    .try_subscribe(self.topics.ack.clone(), QoS::AtLeastOnce)
                    .map_err(|_| failure())?;
                self.client
                    .try_subscribe(self.topics.status.clone(), QoS::AtLeastOnce)
                    .map_err(|_| failure())?;
            }
            Ok(Ok(Event::Incoming(Packet::Publish(p)))) => {
                if !p.retain
                    && p.qos == QoS::AtLeastOnce
                    && (p.topic == self.topics.ack || p.topic == self.topics.status)
                {
                    if p.topic == self.topics.status && is_inventory_response(&p.payload) {
                        if let Some(assembler) = self.assembler.as_mut() {
                            if let Some(inventory) = assembler.push(&p.payload)? {
                                self.inventory = Some(inventory);
                            }
                        }
                        return Ok(None);
                    }
                    if p.topic == self.topics.status && p.payload.first() == Some(&b'{') {
                        let snapshot = Snapshot::decode(&p.payload)?;
                        if Topics::new(&snapshot.board_id)?.status != self.topics.status {
                            return Err(failure());
                        }
                        let result = (
                            snapshot.session,
                            snapshot.nonce,
                            Frame::Progress {
                                session: snapshot.session,
                                state: snapshot.state,
                                index: snapshot.index,
                                offset: snapshot.offset,
                            },
                        );
                        self.snapshot = Some(snapshot);
                        return Ok(Some(result));
                    }
                    let decoded = unpack(&p.payload)?;
                    if matches!(decoded.2, Frame::Ack { .. }) == (p.topic == self.topics.ack) {
                        return Ok(Some(decoded));
                    }
                }
            }
            Ok(Ok(_)) | Ok(Err(_)) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(failure()),
        }
        Ok(None)
    }
    fn exchange(
        &mut self,
        frame: Frame,
        data: bool,
        accept: impl Fn(&Frame) -> bool,
    ) -> io::Result<Frame> {
        let wire_nonce = if matches!(frame, Frame::Begin { .. }) {
            let (challenge, fingerprint) = self.challenge.ok_or_else(failure)?;
            begin_nonce(self.nonce, challenge, fingerprint)
        } else {
            self.nonce
        };
        let payload = packet(self.session, wire_nonce, &frame)?;
        let topic = if data {
            self.topics.data.clone()
        } else {
            self.topics.cmd.clone()
        };
        for _ in 0..=transport::MAX_RETRIES {
            self.client
                .try_publish(topic.clone(), QoS::AtLeastOnce, false, payload.clone())
                .map_err(|_| failure())?;
            let end = Instant::now() + Duration::from_secs(3);
            while Instant::now() < end {
                if let Some((session, nonce, reply)) = self.poll(Duration::from_millis(100))? {
                    if session == self.session && nonce == self.nonce && accept(&reply) {
                        return Ok(reply);
                    }
                    if session == self.session
                        && nonce == self.nonce
                        && matches!(reply, Frame::Error { .. })
                        && !matches!(frame, Frame::Verify { .. } | Frame::Commit { .. })
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            format!("Обновление отклонено: {reply:?}"),
                        ));
                    }
                }
            }
            if matches!(frame, Frame::Verify { .. } | Frame::Commit { .. }) {
                self.client
                    .try_publish(
                        self.topics.cmd.clone(),
                        QoS::AtLeastOnce,
                        false,
                        packet(
                            self.session,
                            self.nonce,
                            &Frame::Status {
                                session: self.session,
                            },
                        )?,
                    )
                    .map_err(|_| failure())?;
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }

    /// Obtain a fresh, device-signed full inventory. Snapshot is discovery only.
    pub fn refresh_inventory(&mut self) -> io::Result<crab_update::preflight::Inventory> {
        self.refresh_for(
            self.session,
            self.nonce,
            Instant::now() + Duration::from_secs(3 * (transport::MAX_RETRIES as u64 + 1)),
        )
    }

    fn refresh_for(
        &mut self,
        session: u64,
        nonce: [u8; 16],
        deadline: Instant,
    ) -> io::Result<crab_update::preflight::Inventory> {
        let key = self.identity.ok_or_else(failure)?;
        let mut challenge = [0; 32];
        getrandom::getrandom(&mut challenge).map_err(|_| failure())?;
        let request = inventory_request(session, nonce, challenge)?;
        self.assembler = Some(InventoryAssembler::new(
            session,
            nonce,
            challenge,
            &self.device,
            key,
        )?);
        self.inventory = None;
        let result = (|| {
            for _ in 0..=transport::MAX_RETRIES {
                if Instant::now() >= deadline {
                    break;
                }
                self.client
                    .try_publish(
                        self.topics.cmd.clone(),
                        QoS::AtLeastOnce,
                        false,
                        request.clone(),
                    )
                    .map_err(|_| failure())?;
                let attempt_end = deadline.min(Instant::now() + Duration::from_secs(3));
                while Instant::now() < attempt_end {
                    self.poll(
                        Duration::from_millis(100)
                            .min(attempt_end.saturating_duration_since(Instant::now())),
                    )?;
                    if let Some(inventory) = self.inventory.take() {
                        let fingerprint = inventory.fingerprint_v1().map_err(|_| failure())?;
                        self.challenge = Some((challenge, fingerprint));
                        return Ok(inventory);
                    }
                }
            }
            Err(io::ErrorKind::TimedOut.into())
        })();
        self.assembler = None;
        result
    }
    pub fn wait_health(&mut self, plan: &VerifiedPlan, timeout: Duration) -> io::Result<()> {
        self.snapshot = None;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let _ = self.poll(
                Duration::from_millis(100).min(deadline.saturating_duration_since(Instant::now())),
            )?;
            if let Some(snapshot) = self.snapshot.as_ref() {
                if snapshot.session > self.session && snapshot.nonce != self.nonce {
                    let (session, nonce) = (snapshot.session, snapshot.nonce);
                    let inventory = self.refresh_for(session, nonce, deadline)?;
                    if crate::direct::confirmed(plan, &inventory) {
                        return Ok(());
                    }
                }
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
    /// Send a locally verified plan. All sources are checked against the signed
    /// action order, size and hash before Begin; no staging writes are made on
    /// an invalid source. The receiver independently verifies the same manifest.
    pub fn push(
        &mut self,
        plan: &VerifiedPlan,
        sources: &mut [Source<'_>],
    ) -> io::Result<PendingHealth> {
        validate_sources(plan, sources)?;
        let inventory = self.refresh_inventory()?;
        if inventory.ota_state != crab_update::preflight::OtaState::Valid
            || !plan.matches_inventory(&inventory)
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let session = self.session;
        let ready = self.exchange(
            Frame::Begin {
                manifest: plan.signed_bytes().to_vec(),
                signature: plan.signature().to_vec(),
                selected: plan.requested().to_vec(),
            },
            false,
            |f| matches!(f, Frame::Ready { session: s, chunk } if *s == session && *chunk > 0),
        )?;
        let Frame::Ready { chunk, .. } = ready else {
            return Err(failure());
        };
        let chunk = usize::from(chunk).min(transport::MAX_DATA);
        let mut buffer = vec![0; chunk];
        for (index, source) in sources.iter_mut().enumerate() {
            let mut offset = 0;
            while offset < source.size {
                let n = (source.size - offset).min(chunk as u32) as usize;
                source.reader.read_exact(&mut buffer[..n])?;
                let end = offset + n as u32;
                self.exchange(Frame::Data { session, id: source.id.to_owned(), offset, data: buffer[..n].to_vec() }, true,
                    |f| matches!(f, Frame::Ack { session: s, id, offset } if *s == session && id == source.id && *offset == end))?;
                offset = end;
            }
            self.exchange(Frame::Verify { session }, false, |f| matches!(f,
                Frame::Progress { session: s, index: i, .. } if *s == session && *i as usize == index + 1))?;
        }
        self.exchange(Frame::Commit { session }, false, |f| matches!(f,
            Frame::Progress { session: s, state, .. } if *s == session && *state == crab_update::engine::State::PendingHealth as u8))?;
        Ok(PendingHealth { session })
    }
}

/// Validate and rewind the sources, in order, without interacting with the broker.
fn validate_sources(plan: &VerifiedPlan, sources: &mut [Source<'_>]) -> io::Result<()> {
    if plan.signed_bytes().is_empty()
        || plan.signed_bytes().len() > MAX_MQTT_MANIFEST
        || plan.actions().is_empty()
        || sources.len() != plan.actions().len()
        || sources.len() > 65
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    for (source, action) in sources.iter_mut().zip(plan.actions()) {
        if source.id != action.id || source.size != action.size {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let pos = source.reader.stream_position()?;
        let checked =
            crab_update::manifest::verify_payload(&mut *source.reader, action.size, &action.sha256);
        source.reader.seek(SeekFrom::Start(pos))?;
        checked.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    }
    Ok(())
}
