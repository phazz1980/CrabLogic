//! Fresh challenge/attestation over the real pinned board mTLS connection.
//! Authority checks and durable CAS remain in the existing Authority API.
use super::{
    denied, AuthenticatedDevice, AuthenticatedNext, AuthenticatedNextTransport,
    AuthenticatedTransport, Request,
};
use crate::direct::{Identity, ServerTls};
use crab_update::{
    control::{wire, Purpose},
    next_transaction::NextIntent,
    recovery::Plan,
};
use rustls::{ServerConnection, StreamOwned};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

pub struct Session {
    stream: StreamOwned<ServerConnection, TcpStream>,
    start: Instant,
    timeout: Duration,
    request: Request,
    authenticated: bool,
    purpose: Option<Purpose>,
}
impl Session {
    pub fn accept(
        socket: TcpStream,
        tls: &ServerTls,
        id: &Identity,
        plan: &Plan,
        timeout: Duration,
    ) -> io::Result<Self> {
        Self::accept_inner(socket, tls, id, plan, timeout, false)
    }
    pub fn accept_routed(
        socket: TcpStream,
        tls: &ServerTls,
        id: &Identity,
        plan: &Plan,
        timeout: Duration,
    ) -> io::Result<Self> {
        Self::accept_inner(socket, tls, id, plan, timeout, true)
    }
    fn accept_inner(
        socket: TcpStream,
        tls: &ServerTls,
        id: &Identity,
        plan: &Plan,
        timeout: Duration,
        routed: bool,
    ) -> io::Result<Self> {
        if timeout.is_zero()
            || timeout > Duration::from_secs(120)
            || id.board_id != plan.board_id()
            || !id.maintenance
            || !id.rights.authenticated
            || !id.rights.core
            || !id.rights.components
        {
            return Err(denied("control connection rights"));
        }
        let start = Instant::now();
        let (mut stream, pin) = tls.accept(socket, timeout)?;
        if pin != id.certificate_sha256 {
            return Err(denied("control certificate pin"));
        }
        fn bounded_read(
            stream: &mut StreamOwned<ServerConnection, TcpStream>,
            start: Instant,
            timeout: Duration,
            buf: &mut [u8],
        ) -> io::Result<()> {
            let mut at = 0;
            while at < buf.len() {
                let remaining = timeout
                    .checked_sub(start.elapsed())
                    .filter(|r| !r.is_zero())
                    .ok_or(io::ErrorKind::TimedOut)?;
                stream.sock.set_read_timeout(Some(remaining))?;
                let n = stream.read(&mut buf[at..])?;
                if n == 0 {
                    return Err(denied("truncated control header"));
                }
                at += n;
            }
            Ok(())
        }
        let purpose = if routed {
            let mut b = [0; 9];
            bounded_read(&mut stream, start, timeout, &mut b)?;
            Some(Purpose::from_bytes(b)?)
        } else {
            None
        };
        let mut hello = [0; crab_update::control::PAYLOAD_BYTES];
        bounded_read(&mut stream, start, timeout, &mut hello)?;
        let request = Request::from_payload(&hello)?;
        if request.board_hash != <[u8; 32]>::from(Sha256::digest(plan.board_id().as_bytes()))
            || request.plan_binding != plan.binding()
        {
            return Err(denied("control board or plan"));
        }
        Ok(Self {
            stream,
            start,
            timeout,
            request,
            authenticated: false,
            purpose,
        })
    }
    pub fn send_offer(&mut self, offer: &crab_update::next_transaction::Offer) -> io::Result<()> {
        if self.authenticated || self.request.op != super::Operation::Current {
            return Err(denied("invalid offer session"));
        }
        offer.write_to(self)
    }
    pub fn send_compact_offer(
        &mut self,
        offer: &crab_update::next_transaction::CompactOffer,
    ) -> io::Result<()> {
        if self.authenticated || self.request.op != super::Operation::Current {
            return Err(denied("invalid compact offer session"));
        }
        offer.write_to(self)
    }
    /// Proposal is received after offer and inactive record readback, before
    /// the independent fresh challenge. No commit until device signatures.
    pub fn read_next_proposal(
        &mut self,
        expected: crab_update::recovery::Transaction,
    ) -> io::Result<NextIntent> {
        if self.authenticated || self.request.op != super::Operation::Current {
            return Err(denied("invalid next proposal session"));
        }
        let intent = NextIntent::read_proposal(self)?;
        if intent.transaction != expected {
            return Err(denied("next proposal transaction differs from offer"));
        }
        Ok(intent)
    }
    pub fn purpose(&self) -> Option<Purpose> {
        self.purpose
    }
    pub(super) fn write_image_grant(&mut self, grant: &[u8]) -> io::Result<()> {
        if !self.authenticated
            || !matches!(
                self.purpose,
                Some(Purpose::MainImage | Purpose::RecoveryImage)
            )
        {
            return Err(denied("missing image attestation"));
        }
        wire::send_result(self, grant)
    }
    pub(super) fn finish_image(&mut self) -> io::Result<()> {
        if !self.authenticated {
            return Err(denied("missing image attestation"));
        }
        self.stream.conn.send_close_notify();
        self.flush()
    }
    pub fn request(&self) -> Request {
        self.request
    }
    fn remaining(&self) -> io::Result<Duration> {
        self.timeout
            .checked_sub(self.start.elapsed())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
    fn report(
        &mut self,
        request: &Request,
        challenge: [u8; 32],
        next: bool,
        archive: bool,
    ) -> io::Result<(AuthenticatedDevice, Option<[u8; 64]>)> {
        if self.authenticated || self.request != *request {
            return Err(denied("control request reuse"));
        }
        wire::send_challenge(self, challenge, next)?;
        let result = wire::read_report(self, challenge, next)?;
        // Authenticated EOF must precede any host CAS. Raw TCP EOF is an
        // error in rustls and cannot authorize a transition.
        if !archive && self.read(&mut [0; 1])? != 0 {
            return Err(denied("trailing control bytes"));
        }
        self.authenticated = true;
        Ok(result)
    }
    pub(super) fn finish_archive(mut self) -> io::Result<()> {
        if !self.authenticated {
            return Err(denied("missing archive proof"));
        }
        self.stream.conn.send_close_notify();
        self.flush()
    }
    /// Call only with a real result from Authority. No unsigned success.
    pub fn finish(mut self, signed: &[u8]) -> io::Result<()> {
        if !self.authenticated {
            return Err(denied("missing control proof"));
        }
        wire::send_result(&mut self, signed)?;
        self.stream.conn.send_close_notify();
        self.flush()
    }
}
impl Read for Session {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.stream.sock.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(b)
    }
}
impl Write for Session {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.stream
            .sock
            .set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream
            .sock
            .set_write_timeout(Some(self.remaining()?))?;
        self.stream.flush()
    }
}
impl AuthenticatedTransport for Session {
    fn authenticate(
        &mut self,
        request: &Request,
        challenge: [u8; 32],
    ) -> io::Result<AuthenticatedDevice> {
        Ok(self.report(request, challenge, false, false)?.0)
    }
}
impl AuthenticatedNextTransport for Session {
    fn authenticate_next(
        &mut self,
        current: &Request,
        intent: &NextIntent,
        challenge: [u8; 32],
    ) -> io::Result<AuthenticatedNext> {
        let (report, signature) = self.report(current, challenge, true, false)?;
        Ok(AuthenticatedNext {
            current: report,
            intent: *intent,
            signature: signature.ok_or_else(|| denied("missing next signature"))?,
        })
    }
}

/// Same pinned stream, but the report is followed by exact archive framing.
/// ArchiveStore subsequently validates authenticated EOF before acknowledgement.
pub(super) struct ArchiveAuth<'a>(pub &'a mut Session);
impl AuthenticatedTransport for ArchiveAuth<'_> {
    fn authenticate(
        &mut self,
        request: &Request,
        challenge: [u8; 32],
    ) -> io::Result<AuthenticatedDevice> {
        Ok(self.0.report(request, challenge, false, true)?.0)
    }
}

/// Concrete authenticated receiver transport. Constructed only by Authority
/// after signed device proof, protected archive verification and durable nonce CAS.
pub(super) struct MainTransfer {
    pub session: Session,
    pub grant: [u8; super::GRANT_BYTES],
    pub proof: Option<crate::transient_frame::AuthenticatedRecovery>,
}
impl Write for MainTransfer {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.session.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.session.flush()
    }
}
impl crate::transient_frame::AuthorizedStream for MainTransfer {
    fn authenticate_recovery(
        &mut self,
        plan: &Plan,
        expected: &crab_update::recovery::Journal,
    ) -> io::Result<crate::transient_frame::AuthenticatedRecovery> {
        let proof = self
            .proof
            .take()
            .ok_or_else(|| denied("image proof reused"))?;
        if proof.board_id != plan.board_id() || proof.current_journal != *expected {
            return Err(denied("image proof changed"));
        }
        self.session.write_image_grant(&self.grant)?;
        Ok(proof)
    }
    fn finish_write(&mut self) -> io::Result<()> {
        self.session.finish_image()
    }
}
