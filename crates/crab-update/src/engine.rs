use crate::manifest::VerifiedManifest;
use crate::preflight::{self, Action, Inventory, Rights};
use p256::ecdsa::VerifyingKey;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashError {
    Io,
    Invalid,
    Busy,
    NoSpace,
}

/// Implementations must keep active data intact until activate and retain a rollback target.
pub trait Flash {
    /// Bind the inactive Core slot to the identity from the verified manifest.
    fn bind_core_identity(
        &mut self,
        _version: &str,
        _build_id: &str,
        _size: u32,
        _sha256: [u8; 32],
        _abi: u32,
        _service_abi: u32,
    ) -> Result<(), FlashError> {
        Ok(())
    }
    fn begin(&mut self, id: &str, size: u32) -> Result<(), FlashError>;
    fn write(&mut self, id: &str, offset: u32, data: &[u8]) -> Result<(), FlashError>;
    fn read(&mut self, id: &str, offset: u32, out: &mut [u8]) -> Result<(), FlashError>;
    fn finish(&mut self, id: &str) -> Result<(), FlashError>;
    fn activate(&mut self, sequence: u64, security_epoch: u32) -> Result<(), FlashError>;
    /// Durable anti-replay floor. None is valid only for trusted factory state.
    fn confirmed(&mut self) -> Result<Option<(u64, u32)>, FlashError>;
    fn pending(&mut self) -> Result<Option<(u64, u32)>, FlashError>;
    fn health(&mut self) -> Result<bool, FlashError>;
    fn confirm(&mut self) -> Result<(), FlashError>;
    fn rollback(&mut self) -> Result<(), FlashError>;
    fn discard(&mut self) -> Result<(), FlashError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    Idle,
    Receiving,
    Verified,
    PendingHealth,
    Success,
    Aborted,
    RolledBack,
    Faulted,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Unauthorized,
    Manifest,
    Preflight,
    Busy,
    State,
    Session,
    Timeout,
    Bounds,
    Conflict,
    Crc,
    Digest,
    Health,
    Flash(FlashError),
}
impl From<FlashError> for Error {
    fn from(e: FlashError) -> Self {
        Self::Flash(e)
    }
}

/// Construct only after authenticating the transport and checking update privileges.
#[derive(Clone, Copy)]
pub struct Grant<'a> {
    pub board_id: &'a str,
    pub session: u64,
    pub maintenance: bool,
    pub rights: Rights,
}
/// All fields are obtained from the local device and trust store, never from the transport.
#[derive(Clone, Copy)]
pub struct ReceiverPolicy<'a> {
    pub inventory: &'a Inventory,
    pub key_id: &'a str,
    pub key: &'a VerifyingKey,
}

pub struct Engine<F> {
    flash: F,
    state: State,
    actions: Vec<Action>,
    index: usize,
    offset: u32,
    session: u64,
    deadline: u64,
    timeout_ms: u64,
    chunk: usize,
    sequence: u64,
    epoch: u32,
    confirmed_sequence: u64,
}
impl<F: Flash> Engine<F> {
    pub fn new(flash: F, chunk: usize, timeout_ms: u64) -> Self {
        Self {
            flash,
            state: State::Idle,
            actions: Vec::new(),
            index: 0,
            offset: 0,
            session: 0,
            deadline: 0,
            timeout_ms,
            chunk: chunk.clamp(1, 4096),
            sequence: 0,
            epoch: 0,
            confirmed_sequence: 0,
        }
    }
    pub fn state(&self) -> State {
        self.state
    }
    pub fn progress(&self) -> (usize, u32) {
        (self.index, self.offset)
    }
    pub fn flash(&self) -> &F {
        &self.flash
    }
    pub fn into_flash(self) -> F {
        self.flash
    }
    pub fn begin(
        &mut self,
        bytes: &[u8],
        signature: &[u8],
        policy: ReceiverPolicy<'_>,
        grant: Grant<'_>,
        now: u64,
    ) -> Result<(), Error> {
        self.begin_selected(bytes, signature, policy, grant, None, now)
    }
    /// Selection is untrusted input and is validated against the signed manifest.
    pub fn begin_selected(
        &mut self,
        bytes: &[u8],
        signature: &[u8],
        policy: ReceiverPolicy<'_>,
        grant: Grant<'_>,
        selected: Option<&[&str]>,
        now: u64,
    ) -> Result<(), Error> {
        if grant.board_id != policy.inventory.board_id || grant.session == 0 || !grant.maintenance {
            return Err(Error::Unauthorized);
        }
        if matches!(
            self.state,
            State::Receiving | State::Verified | State::PendingHealth
        ) {
            return Err(Error::Busy);
        }
        if grant.session <= self.session {
            return Err(Error::Session);
        }
        let verified = VerifiedManifest::verify(bytes, signature, policy.key_id, policy.key)
            .map_err(|_| Error::Manifest);
        let verified = verified?;
        if verified.manifest().sequence <= self.confirmed_sequence {
            return Err(Error::Preflight);
        }
        let plan = match selected {
            Some(ids) => {
                preflight::preflight_selected(verified, policy.inventory, grant.rights, ids)
            }
            None => preflight::preflight(verified, policy.inventory, grant.rights),
        }
        .map_err(|_| Error::Preflight)?;
        if plan.actions().is_empty() {
            return Err(Error::State);
        }
        if self.state == State::Faulted {
            return Err(Error::State);
        }
        // Inventory may have been cached before a reboot or a successful update.
        // The durable floor is authoritative even when that inventory is stale.
        if self.flash.pending()?.is_some() {
            return Err(Error::Busy);
        }
        if let Some((sequence, epoch)) = self.flash.confirmed()? {
            if policy.inventory.sequence != sequence
                || policy.inventory.security_epoch != epoch
                || plan.manifest().sequence <= sequence
                || plan.manifest().security_epoch < epoch
            {
                return Err(Error::Preflight);
            }
        }
        if let Some(action) = plan
            .actions()
            .iter()
            .find(|a| a.kind == crate::preflight::ActionKind::Core)
        {
            let core = plan.manifest().core.as_ref().ok_or(Error::Preflight)?;
            self.flash.bind_core_identity(
                &core.version,
                &core.build_id,
                action.size,
                action.sha256,
                core.abi,
                core.service_abi,
            )?;
        }
        if let Err(e) = self
            .flash
            .begin(&plan.actions()[0].id, plan.actions()[0].size)
        {
            self.state = State::Faulted;
            return Err(e.into());
        }
        self.sequence = plan.manifest().sequence;
        self.epoch = plan.manifest().security_epoch;
        self.actions = plan.actions().to_vec();
        self.index = 0;
        self.offset = 0;
        self.session = grant.session;
        self.deadline = now.saturating_add(self.timeout_ms);
        self.state = State::Receiving;
        Ok(())
    }
    fn check(&mut self, session: u64, now: u64) -> Result<(), Error> {
        if session != self.session {
            return Err(Error::Session);
        }
        if !matches!(self.state, State::Receiving | State::Verified) {
            return Err(Error::State);
        }
        if now >= self.deadline {
            self.abort(session)?;
            return Err(Error::Timeout);
        }
        Ok(())
    }
    pub fn data(
        &mut self,
        session: u64,
        id: &str,
        offset: u32,
        data: &[u8],
        crc: u32,
        now: u64,
    ) -> Result<u32, Error> {
        self.check(session, now)?;
        if self.state != State::Receiving {
            return Err(Error::State);
        }
        let action = &self.actions[self.index];
        if id != action.id || data.is_empty() || data.len() > self.chunk {
            return Err(Error::Bounds);
        }
        if crc32fast::hash(data) != crc {
            return Err(Error::Crc);
        }
        let end = offset.checked_add(data.len() as u32).ok_or(Error::Bounds)?;
        if end > action.size || offset > self.offset {
            return Err(Error::Bounds);
        }
        if offset < self.offset {
            if end > self.offset {
                return Err(Error::Conflict);
            }
            let mut buf = [0u8; 256];
            for (i, part) in data.chunks(buf.len()).enumerate() {
                let pos = offset + (i * buf.len()) as u32;
                self.flash.read(id, pos, &mut buf[..part.len()])?;
                if &buf[..part.len()] != part {
                    return Err(Error::Conflict);
                }
            }
        } else {
            // A failed write may have partially changed flash. Abort instead of retrying it.
            if let Err(e) = self.flash.write(id, offset, data) {
                let _ = self.abort(session);
                return Err(e.into());
            }
            self.offset = end;
        }
        self.deadline = now.saturating_add(self.timeout_ms);
        Ok(self.offset)
    }
    pub fn verify_component(&mut self, session: u64, now: u64) -> Result<(), Error> {
        self.check(session, now)?;
        if self.state != State::Receiving {
            return Err(Error::State);
        }
        let action = &self.actions[self.index];
        if self.offset != action.size {
            return Err(Error::Bounds);
        }
        let mut hash = Sha256::new();
        let mut buf = [0u8; 1024];
        let mut pos = 0;
        while pos < action.size {
            let n = (action.size - pos).min(buf.len() as u32) as usize;
            self.flash.read(&action.id, pos, &mut buf[..n])?;
            hash.update(&buf[..n]);
            pos += n as u32;
        }
        let digest: [u8; 32] = hash.finalize().into();
        if digest != action.sha256 {
            self.abort(session)?;
            return Err(Error::Digest);
        }
        if let Err(e) = self.flash.finish(&action.id) {
            let _ = self.abort(session);
            return Err(e.into());
        }
        self.index += 1;
        self.offset = 0;
        if self.index == self.actions.len() {
            self.state = State::Verified;
        } else {
            let next = &self.actions[self.index];
            if let Err(e) = self.flash.begin(&next.id, next.size) {
                let _ = self.abort(session);
                return Err(e.into());
            }
        }
        self.deadline = now.saturating_add(self.timeout_ms);
        Ok(())
    }
    pub fn commit(&mut self, session: u64, now: u64, maintenance: bool) -> Result<(), Error> {
        self.check(session, now)?;
        if self.state != State::Verified || !maintenance {
            return Err(Error::State);
        }
        if let Err(e) = self.flash.activate(self.sequence, self.epoch) {
            self.state = State::Faulted;
            return Err(e.into());
        }
        self.deadline = now.saturating_add(self.timeout_ms);
        self.state = State::PendingHealth;
        Ok(())
    }
    /// Recover only a candidate recorded durably by the flash backend.
    pub fn recover_pending(&mut self, now: u64) -> Result<bool, Error> {
        if self.state != State::Idle && self.state != State::Faulted {
            return Err(Error::State);
        }
        match self.flash.pending()? {
            Some((sequence, epoch)) => {
                self.sequence = sequence;
                self.epoch = epoch;
                self.deadline = now.saturating_add(self.timeout_ms);
                self.state = State::PendingHealth;
                Ok(true)
            }
            None => {
                self.flash.discard()?;
                self.state = State::Idle;
                Ok(false)
            }
        }
    }
    /// Call periodically even when the transport is silent.
    pub fn tick(&mut self, now: u64) -> Result<(), Error> {
        if now < self.deadline {
            return Ok(());
        }
        match self.state {
            State::Receiving | State::Verified => {
                self.abort(self.session)?;
                Err(Error::Timeout)
            }
            State::PendingHealth => {
                self.rollback()?;
                Err(Error::Timeout)
            }
            _ => Ok(()),
        }
    }
    fn rollback(&mut self) -> Result<(), Error> {
        self.state = State::Faulted;
        self.flash.rollback()?;
        self.state = State::RolledBack;
        Ok(())
    }
    /// Called after restart and local self-tests, before the health deadline.
    pub fn complete_health(&mut self, now: u64) -> Result<(), Error> {
        if self.state != State::PendingHealth {
            return Err(Error::State);
        }
        self.tick(now)?;
        match self.flash.health() {
            Ok(true) => {
                self.state = State::Faulted;
                self.flash.confirm()?;
                self.confirmed_sequence = self.sequence;
                self.state = State::Success;
                Ok(())
            }
            _ => {
                self.rollback()?;
                Err(Error::Health)
            }
        }
    }
    pub fn abort(&mut self, session: u64) -> Result<(), Error> {
        if session != self.session {
            return Err(Error::Session);
        }
        if !matches!(self.state, State::Receiving | State::Verified) {
            return Err(Error::State);
        }
        self.state = State::Faulted;
        self.flash.discard()?;
        self.state = State::Aborted;
        Ok(())
    }
}

impl<F: Flash> Engine<F> {
    pub fn chunk(&self) -> usize {
        self.chunk
    }

    pub fn status(&self, session: u64) -> Result<(State, usize, u32), Error> {
        if session == 0 || session != self.session {
            return Err(Error::Session);
        }
        Ok((self.state, self.index, self.offset))
    }
}

impl<F: Flash> Engine<F> {
    /// Recheck locally granted privileges for an existing transaction.
    pub fn authorize(&self, session: u64, rights: Rights) -> Result<(), Error> {
        if session == 0 || session != self.session {
            return Err(Error::Session);
        }
        if !rights.authenticated
            || self.actions.iter().any(|a| match a.kind {
                crate::preflight::ActionKind::Core => !rights.core,
                crate::preflight::ActionKind::Component => !rights.components,
            })
        {
            return Err(Error::Unauthorized);
        }
        Ok(())
    }
}
