use crate::{
    bundle::Bundle,
    wire::{self, invalid, Mode, HELLO_BYTES, REPORT_MAX},
};
use crab_update::recovery::{Journal, Plan, Proof};
use crab_update_host::{
    recovery::Sources,
    transient_authority::{
        file::{Durability, FileStore},
        AuthenticatedDevice, AuthenticatedTransport, Authority, DurableStore, Operation, Request,
        State,
    },
    transient_frame::{self, AuthenticatedRecovery, AuthorizedStream, LiveRecovery},
};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use std::{
    io::{self, Cursor, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_CLIENTS: usize = 4;
pub struct Service {
    bundle: Bundle,
    store: Mutex<FileStore>,
    root: PathBuf,
    backup_lock: Mutex<()>,
}
impl Service {
    pub fn open(root: &Path) -> io::Result<Self> {
        let bundle = Bundle::load(root)?;
        let mut store = FileStore::open(&root.join("state"), Durability::LabProcessCrash)?;
        let state = store.load()?;
        if !state.journal().matches(&bundle.plan) {
            return Err(invalid("durable plan mismatch"));
        }
        state
            .journal()
            .backup()
            .verify(bundle.backup.as_slice())
            .map_err(io::Error::other)?;
        if !matches!(bundle.backup.len(), 0 | 8192) {
            return Err(invalid(
                "only empty or exact 8192-byte synthetic bench backup",
            ));
        }
        let service = Self {
            bundle,
            store: Mutex::new(store),
            root: root.to_path_buf(),
            backup_lock: Mutex::new(()),
        };
        if state.journal().phase() != crab_update::recovery::Phase::Prepared {
            service.verified_backup(state.journal())?;
        }
        Ok(service)
    }
    pub fn endpoint(&self) -> std::net::SocketAddrV4 {
        self.bundle.endpoint
    }
    fn current(&self) -> io::Result<Journal> {
        self.store
            .lock()
            .map_err(|_| io::Error::other("authority lock poisoned"))?
            .load()
            .map(|s| s.journal().clone())
    }
    fn verified_backup(&self, j: &Journal) -> io::Result<Vec<u8>> {
        let b = if self.bundle.backup.is_empty() {
            Vec::new()
        } else {
            let p = self.root.join("backup-received.bin");
            if std::fs::metadata(&p)?.len() != 8192 {
                return Err(invalid("backup readback size"));
            }
            std::fs::read(p)?
        };
        j.backup().verify(b.as_slice()).map_err(io::Error::other)?;
        if b != self.bundle.backup {
            return Err(invalid("backup differs from synthetic fixture"));
        }
        Ok(b)
    }
    fn store_backup(&self, j: &Journal, b: &[u8]) -> io::Result<()> {
        let _lock = self
            .backup_lock
            .lock()
            .map_err(|_| io::Error::other("backup lock"))?;
        if b.len() != 8192 || b != self.bundle.backup {
            return Err(invalid("wrong backup fixture"));
        }
        j.backup().verify(b).map_err(io::Error::other)?;
        let dst = self.root.join("backup-received.bin");
        if dst.exists() {
            return self.verified_backup(j).map(|_| ());
        }
        let tmp = self.root.join("backup-received.part");
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)?;
        f.write_all(b)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &dst)?;
        self.verified_backup(j)?;
        Ok(())
    }
    fn issue(
        &self,
        stream: &mut Deadline,
        r: Request,
        hello: [u8; HELLO_BYTES],
        mode: Mode,
    ) -> io::Result<(Vec<u8>, AuthenticatedDevice, Journal)> {
        // Lock includes challenge exchange, host-side verification, CAS and
        // reload; deadline bounds each exchange. Released before TR4RX1.
        let mut store = self
            .store
            .lock()
            .map_err(|_| io::Error::other("authority lock poisoned"))?;
        let current = store.load()?.journal().clone();
        if current.phase() != crab_update::recovery::Phase::Prepared
            || (mode == Mode::Advance && r.op == Operation::BackupDurable)
        {
            self.verified_backup(&current)?;
        }
        let mut t = Transport {
            stream,
            hello,
            mode,
            key: &self.bundle.authority,
            challenge: None,
            report: None,
        };
        let mut auth = Authority::new(
            StoreRef(&mut store),
            self.bundle.authority.clone(),
            self.bundle.device,
        );
        let payload = if mode == Mode::Advance {
            let j = auth.advance_lab(&self.bundle.plan, r, &mut t)?;
            drop(auth);
            let state = store.load()?;
            if state.journal() != &j {
                return Err(invalid("CAS readback mismatch"));
            }
            let challenge = t.challenge.ok_or_else(|| invalid("missing challenge"))?;
            let payload = wire::ack_payload(r, challenge, state.anchor(), j.boot_id())?;
            let sig: Signature = self.bundle.authority.sign(&payload);
            let mut ack = Vec::with_capacity(wire::ACK_BYTES);
            ack.extend_from_slice(&payload);
            ack.extend_from_slice(&sig.to_bytes());
            eprintln!(
                "event=cas_committed phase={:?} generation={} revision={} op={:?}",
                j.phase(),
                j.tx().generation,
                j.revision(),
                r.op
            );
            ack
        } else {
            let g = auth.issue_lab(&self.bundle.plan, r, &mut t)?;
            drop(auth);
            eprintln!(
                "event=grant phase={:?} generation={} revision={} op={:?} mode={mode:?}",
                current.phase(),
                current.tx().generation,
                current.revision(),
                r.op
            );
            g.to_vec()
        };
        Ok((
            payload,
            t.report
                .ok_or_else(|| invalid("missing authenticated report"))?,
            current,
        ))
    }
    pub fn handle(&self, stream: TcpStream) -> io::Result<()> {
        let mut s = Deadline::new(stream, HANDSHAKE_TIMEOUT);
        let mut hello = [0; HELLO_BYTES];
        s.read_exact(&mut hello)?;
        let (mode, r) = wire::parse_hello(&hello)?;
        if mode == Mode::Transfer {
            let journal = self.current()?;
            let mut main = Cursor::new(self.bundle.main.as_slice());
            let mut rec = Cursor::new(self.bundle.recovery.as_slice());
            let mut backup = Cursor::new(self.bundle.backup.as_slice());
            let mut sources = Sources {
                main: &mut main,
                recovery: &mut rec,
                backup: &mut backup,
            };
            let mut ss = Transfer {
                service: self,
                stream: s,
                hello,
                request: r,
                authenticated: false,
            };
            let sent = transient_frame::send(&mut ss, &self.bundle.plan, &journal, &mut sources)?;
            eprintln!(
                "event=frame_sent generation={} revision={} expected_trial_revision={} main_bytes={} outcome=await_device",
                sent.tx.generation,
                sent.input_revision,
                sent.expected_trial_revision,
                self.bundle.main.len()
            );
        } else if mode == Mode::RecoveryTransfer {
            // The RecoveryOwned phase and live old-main role are checked by
            // Authority::issue; the bundle was verified on open. Distinct
            // framing prevents a recovery stream being interpreted as main.
            let (grant, _, j) = self.issue(&mut s, r, hello, mode)?;
            if j.phase() != crab_update::recovery::Phase::RecoveryOwned {
                return Err(invalid("recovery slot not owned"));
            }
            reply(&mut s, &grant)?;
            s.extend_transfer();
            let (m, ms) = self.bundle.plan.main_manifest();
            let (rec, rs) = self.bundle.plan.recovery_manifest();
            let mut h = [0u8; 48];
            h[..8].copy_from_slice(b"TR4RS1\0\0");
            h[8..12].copy_from_slice(&(m.len() as u32).to_le_bytes());
            h[12..16].copy_from_slice(&(rec.len() as u32).to_le_bytes());
            h[16..20].copy_from_slice(&(self.bundle.recovery.len() as u32).to_le_bytes());
            h[20..28].copy_from_slice(&j.tx().generation.to_le_bytes());
            h[28..44].copy_from_slice(&j.tx().id);
            h[44..48].copy_from_slice(&j.revision().to_le_bytes());
            for b in [&h[..], m, ms, rec, rs, &self.bundle.recovery[..]] {
                s.write_all(b)?;
            }
            s.flush()?;
            s.stream.shutdown(Shutdown::Write)?;
            eprintln!(
                "event=recovery_frame_sent revision={} recovery_bytes={} outcome=await_device",
                j.revision(),
                self.bundle.recovery.len()
            );
        } else if mode == Mode::BackupUpload {
            let (grant, _, j) = self.issue(&mut s, r, hello, mode)?;
            if j.phase() != crab_update::recovery::Phase::Prepared || j.backup().bytes != 8192 {
                return Err(invalid("backup upload not applicable"));
            }
            reply(&mut s, &grant)?;
            s.extend_transfer();
            let mut b = vec![0; 8192];
            s.read_exact(&mut b)?;
            let mut extra = [0; 1];
            if s.read(&mut extra)? != 0 {
                return Err(invalid("backup trailing data"));
            }
            self.store_backup(&j, &b)?;
            s.write_all(b"TR4BOK1\0")?;
            s.flush()?;
            s.stream.shutdown(Shutdown::Write)?;
            eprintln!(
                "event=backup_uploaded_verified bytes=8192 revision={}",
                j.revision()
            );
        } else if mode == Mode::RestoreTransfer {
            let (grant, _, j) = self.issue(&mut s, r, hello, mode)?;
            if j.phase() != crab_update::recovery::Phase::Restoring {
                return Err(invalid("restore not owned"));
            }
            let b = self.verified_backup(&j)?;
            reply(&mut s, &grant)?;
            s.extend_transfer();
            s.write_all(&b)?;
            s.flush()?;
            s.stream.shutdown(Shutdown::Write)?;
            eprintln!(
                "event=backup_restore_stream bytes={} revision={}",
                b.len(),
                j.revision()
            );
        } else {
            let (payload, _, _) = self.issue(&mut s, r, hello, mode)?;
            reply(&mut s, &payload)?;
            s.flush()?;
            s.stream.shutdown(Shutdown::Write)?;
        }
        Ok(())
    }
}
struct StoreRef<'a>(&'a mut FileStore);
impl DurableStore for StoreRef<'_> {
    fn load(&mut self) -> io::Result<State> {
        self.0.load()
    }
    fn compare_exchange(&mut self, expected: &State, next: &State) -> io::Result<bool> {
        self.0.compare_exchange(expected, next)
    }
}
struct Deadline {
    stream: TcpStream,
    end: Instant,
}
impl Deadline {
    fn new(stream: TcpStream, limit: Duration) -> Self {
        Self {
            stream,
            end: Instant::now() + limit,
        }
    }
    fn remaining(&self) -> io::Result<Duration> {
        self.end
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "whole exchange expired"))
    }
    fn extend_transfer(&mut self) {
        self.end = Instant::now() + TRANSFER_TIMEOUT
    }
}
impl Read for Deadline {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(b)
    }
}
impl Write for Deadline {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.flush()
    }
}
fn reply(stream: &mut Deadline, payload: &[u8]) -> io::Result<()> {
    stream.write_all(&(payload.len() as u32).to_le_bytes())?;
    stream.write_all(payload)
}
struct Transport<'a> {
    stream: &'a mut Deadline,
    hello: [u8; HELLO_BYTES],
    mode: Mode,
    key: &'a SigningKey,
    challenge: Option<[u8; 32]>,
    report: Option<AuthenticatedDevice>,
}
impl AuthenticatedTransport for Transport<'_> {
    fn authenticate(
        &mut self,
        request: &Request,
        challenge: [u8; 32],
    ) -> io::Result<AuthenticatedDevice> {
        if self.challenge.is_some() || challenge == [0; 32] {
            return Err(invalid("challenge replay/zero"));
        }
        let sig: Signature = self
            .key
            .sign(&wire::challenge_payload(&self.hello, &challenge));
        self.stream.write_all(&challenge)?;
        self.stream.write_all(&sig.to_bytes())?;
        self.stream.flush()?;
        self.challenge = Some(challenge);
        let mut len = [0; 4];
        self.stream.read_exact(&mut len)?;
        let n = u32::from_le_bytes(len) as usize;
        if !(wire::BODY_CURRENT..=REPORT_MAX).contains(&n) {
            return Err(invalid("report size bound"));
        }
        let mut body = [0; REPORT_MAX];
        self.stream.read_exact(&mut body[..n])?;
        let mut signature = [0; 64];
        self.stream.read_exact(&mut signature)?;
        let a = wire::parse_report(&body[..n], signature, *request, challenge, self.mode)?;
        self.report = Some(a.clone());
        Ok(a)
    }
}
struct Transfer<'a> {
    service: &'a Service,
    stream: Deadline,
    hello: [u8; HELLO_BYTES],
    request: Request,
    authenticated: bool,
}
impl Write for Transfer<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if !self.authenticated {
            return Err(invalid("transfer not authenticated"));
        }
        self.stream.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
impl AuthorizedStream for Transfer<'_> {
    fn authenticate_recovery(
        &mut self,
        p: &Plan,
        expected: &Journal,
    ) -> io::Result<AuthenticatedRecovery> {
        if self.authenticated || self.request.op != Operation::Current || !expected.matches(p) {
            return Err(invalid("transfer auth state"));
        }
        let (grant, a, current) =
            self.service
                .issue(&mut self.stream, self.request, self.hello, Mode::Transfer)?;
        if current != *expected {
            return Err(invalid("transfer journal moved"));
        }
        // Report signature covers exact current journal anchor; verified backup
        // independently checked against host-owned immutable source and Journal.
        // AuthenticatedDevice does not directly attest another copy of backup.
        reply(&mut self.stream, &grant)?;
        self.stream.flush()?;
        self.stream.extend_transfer();
        self.authenticated = true;
        Ok(AuthenticatedRecovery {
            board_id: p.board_id().into(),
            current_journal: current.clone(),
            generation_floor: current.tx().generation,
            proof: Proof {
                tx: current.tx(),
                revision: current.revision(),
                value: LiveRecovery {
                    image: a.image,
                    boot_id: a.request.boot_id,
                    running: a.running,
                    selected: a.selected,
                    confirmed: a.confirmed,
                    maintenance: a.maintenance,
                    rights: a.rights,
                    verified_backup: current.backup(),
                },
            },
        })
    }
    fn finish_write(&mut self) -> io::Result<()> {
        if !self.authenticated {
            return Err(invalid("no authenticated transfer"));
        }
        self.stream.stream.shutdown(Shutdown::Write)
    }
}
/// Explicit bounded lab server. No endpoint is bound by constructing Service.
pub fn serve(listener: TcpListener, service: Arc<Service>) -> io::Result<()> {
    let active = Arc::new(AtomicUsize::new(0));
    for connection in listener.incoming() {
        let stream = connection?;
        if active.fetch_add(1, Ordering::AcqRel) >= MAX_CLIENTS {
            active.fetch_sub(1, Ordering::AcqRel);
            eprintln!("event=reject reason=connection_limit");
            continue;
        }
        let count = active.clone();
        let s = service.clone();
        let _worker = thread::Builder::new()
            .name("tr4-lab".into())
            .spawn(move || {
                struct Done(Arc<AtomicUsize>);
                impl Drop for Done {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, Ordering::AcqRel);
                    }
                }
                let _done = Done(count);
                if let Err(e) = s.handle(stream) {
                    eprintln!("event=reject_or_unknown kind={:?} detail={}", e.kind(), e);
                }
            })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bundle::{self, Inputs},
        wire::{self, Mode, ACK_BYTES, ACK_PAYLOAD},
    };
    use crab_update::{
        preflight::Slot,
        recovery::{Evidence, Proof},
        recovery_journal::{record_digest, Anchor, RecordSlot},
    };
    use crab_update_host::transient_authority::{Prepared, GRANT_BYTES, PAYLOAD_BYTES};
    use p256::ecdsa::{
        signature::{Signer, Verifier},
        Signature,
    };
    use std::{
        fs,
        net::{Ipv4Addr, SocketAddrV4},
        path::PathBuf,
    };
    type Exchange = (
        Vec<u8>,
        TcpStream,
        thread::JoinHandle<io::Result<()>>,
        [u8; 32],
    );
    struct Bench {
        service: Arc<Service>,
        listener: TcpListener,
        device: SigningKey,
        _cleanup: Cleanup,
    }
    struct Cleanup(PathBuf);
    impl Bench {
        fn new() -> Self {
            Self::new_at(true)
        }
        fn new_at(seed_ready: bool) -> Self {
            Self::with_backup(seed_ready, &[])
        }
        fn with_backup(seed_ready: bool, backup: &[u8]) -> Self {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let port = listener.local_addr().unwrap().port();
            let mut rnd = [0; 16];
            getrandom::getrandom(&mut rnd).unwrap();
            let parent = fs::canonicalize(std::env::temp_dir()).unwrap();
            let root = parent.join(format!("crab-transient4-lab-test-{}", bundle::hex(&rnd)));
            assert_eq!(root.parent(), Some(parent.as_path()));
            let main = vec![0x11; 2_400_000];
            bundle::provision(
                &root,
                Inputs {
                    board: "c6-001122334455",
                    base: b"synthetic A",
                    main: &main,
                    recovery: b"synthetic recovery",
                    backup,
                    endpoint: SocketAddrV4::new(Ipv4Addr::LOCALHOST, port),
                    boot: 42,
                },
                seed_ready,
            )
            .unwrap();
            let device =
                SigningKey::from_slice(&fs::read(root.join("device.key")).unwrap()).unwrap();
            let service = Arc::new(Service::open(&root).unwrap());
            Self {
                service,
                listener,
                device,
                _cleanup: Cleanup(root),
            }
        }
        fn request(&self, op: Operation, nonce: u8) -> Request {
            let s = self.service.store.lock().unwrap().load().unwrap();
            Request {
                op,
                anchor: s.anchor(),
                tx_id: s.journal().tx().id,
                plan_binding: self.service.bundle.plan.binding(),
                board_hash: bundle::hash(self.service.bundle.plan.board_id().as_bytes()),
                boot_id: 43,
                nonce: [nonce; 32],
                journal_boot_id: s.journal().boot_id(),
            }
        }
        fn prepared(&self, r: Request, value: Evidence) -> Prepared {
            let j = self.service.current().unwrap();
            let next = j
                .next(
                    &self.service.bundle.plan,
                    Proof {
                        tx: j.tx(),
                        revision: j.revision(),
                        value,
                    },
                )
                .unwrap();
            let Anchor::Committed { slot, .. } = r.anchor else {
                panic!()
            };
            Prepared {
                anchor: Anchor::Committed {
                    slot: match slot {
                        RecordSlot::A => RecordSlot::B,
                        RecordSlot::B => RecordSlot::A,
                    },
                    generation: next.tx().generation,
                    revision: next.revision(),
                    sha256: record_digest(&next).unwrap(),
                },
                proof: Proof {
                    tx: j.tx(),
                    revision: j.revision(),
                    value,
                },
            }
        }
        fn connect(&self) -> (TcpStream, thread::JoinHandle<io::Result<()>>) {
            let listener = self.listener.try_clone().unwrap();
            let s = self.service.clone();
            let t = thread::spawn(move || {
                let (c, _) = listener.accept()?;
                s.handle(c)
            });
            let c = TcpStream::connect(self.listener.local_addr().unwrap()).unwrap();
            c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            c.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
            (c, t)
        }
        fn report(&self, r: Request, prepared: Option<Prepared>) -> AuthenticatedDevice {
            use crab_update::recovery::{Image, Phase};
            let phase = self.service.current().unwrap().phase();
            let (image, slot) = if matches!(
                r.op,
                Operation::MainConfirm
                    | Operation::Handoff
                    | Operation::RestoreOwn
                    | Operation::RestoreComplete
            ) || matches!(
                phase,
                Phase::MainConfirmed | Phase::Handoff | Phase::Restoring | Phase::Complete
            ) {
                (self.service.bundle.plan.main_image(), Slot::A)
            } else if r.op != Operation::RecoveryConfirm
                && matches!(
                    phase,
                    Phase::Prepared
                        | Phase::BackupDurable
                        | Phase::RecoveryOwned
                        | Phase::RecoveryStaged
                )
            {
                (
                    Image {
                        bytes: b"synthetic A".len() as u32,
                        sha256: self.service.bundle.plan.old_main_sha256(),
                    },
                    Slot::A,
                )
            } else {
                (self.service.bundle.plan.recovery_image(), Slot::B)
            };
            AuthenticatedDevice {
                request: r,
                device_key_hash: bundle::hash(
                    self.device
                        .verifying_key()
                        .to_encoded_point(false)
                        .as_bytes(),
                ),
                signature: [0; 64],
                image,
                running: slot,
                selected: slot,
                confirmed: true,
                maintenance: true,
                rights: bundle::rights(),
                prepared,
            }
        }
        fn exchange(
            &self,
            mode: Mode,
            r: Request,
            mut report: AuthenticatedDevice,
            tamper: bool,
        ) -> io::Result<Exchange> {
            let (mut c, t) = self.connect();
            let result = (|| -> io::Result<(Vec<u8>, [u8; 32])> {
                let h = wire::hello(mode, r);
                c.write_all(&h)?;
                let mut challenge = [0; 32];
                let mut host_sig = [0; 64];
                c.read_exact(&mut challenge)?;
                c.read_exact(&mut host_sig)?;
                self.service
                    .bundle
                    .authority
                    .verifying_key()
                    .verify(
                        &wire::challenge_payload(&h, &challenge),
                        &Signature::from_slice(&host_sig).unwrap(),
                    )
                    .unwrap();
                let body = report.signing_bytes(challenge)?;
                let sig: Signature = self.device.sign(&body);
                report.signature = sig.to_bytes().into();
                if tamper {
                    report.signature[0] ^= 1;
                }
                c.write_all(&(body.len() as u32).to_le_bytes())?;
                c.write_all(&body)?;
                c.write_all(&report.signature)?;
                let mut len = [0; 4];
                c.read_exact(&mut len)?;
                let n = u32::from_le_bytes(len) as usize;
                if n > ACK_BYTES {
                    return Err(invalid("reply size"));
                }
                let mut b = vec![0; n];
                c.read_exact(&mut b)?;
                Ok((b, challenge))
            })();
            match result {
                Ok((b, ch)) => Ok((b, c, t, ch)),
                Err(e) => {
                    drop(c);
                    let outcome = t.join().unwrap();
                    assert!(outcome.is_err());
                    Err(e)
                }
            }
        }
        fn grant(&self, op: Operation, nonce: u8) {
            let r = self.request(op, nonce);
            let (g, mut c, t, _) = self
                .exchange(Mode::Grant, r, self.report(r, None), false)
                .unwrap();
            assert_eq!(g.len(), GRANT_BYTES);
            assert_eq!(&g[..PAYLOAD_BYTES], &r.payload().unwrap());
            self.service
                .bundle
                .authority
                .verifying_key()
                .verify(
                    &g[..PAYLOAD_BYTES],
                    &Signature::from_slice(&g[PAYLOAD_BYTES..]).unwrap(),
                )
                .unwrap();
            let mut rest = Vec::new();
            c.read_to_end(&mut rest).unwrap();
            assert!(rest.is_empty());
            t.join().unwrap().unwrap();
        }
        fn advance(&self, r: Request, p: Prepared) {
            let (a, mut c, t, ch) = self
                .exchange(Mode::Advance, r, self.report(r, Some(p)), false)
                .unwrap();
            assert_eq!(a.len(), ACK_BYTES);
            let j = self.service.current().unwrap();
            assert_eq!(
                &a[..ACK_PAYLOAD],
                &wire::ack_payload(r, ch, p.anchor, j.boot_id()).unwrap()
            );
            self.service
                .bundle
                .authority
                .verifying_key()
                .verify(
                    &a[..ACK_PAYLOAD],
                    &Signature::from_slice(&a[ACK_PAYLOAD..]).unwrap(),
                )
                .unwrap();
            let mut rest = Vec::new();
            c.read_to_end(&mut rest).unwrap();
            assert!(rest.is_empty());
            t.join().unwrap().unwrap();
        }
    }
    impl Drop for Cleanup {
        fn drop(&mut self) {
            // Exact synthetic test-owned files only, no recursive deletion.
            for f in [
                "main.bin",
                "recovery.bin",
                "backup.bin",
                "backup-received.bin",
                "backup-received.part",
                "main.json",
                "recovery.json",
                "main.sig",
                "recovery.sig",
                "main.pub",
                "recovery.pub",
                "authority.pub",
                "device.pub",
                "authority.key",
                "device.key",
                "journal.a",
                "journal.b",
                "anchor.bin",
                "binding.bin",
                "seed.bin",
                "boot.bin",
                "inventory.json",
                "journal.json",
                "otadata-empty.bin",
                "otadata-recovery-new.bin",
                "nvs-anchor.csv",
            ] {
                let _ = fs::remove_file(self.0.join(f));
            }
            for f in ["state.next", "state.bin", "state.lock"] {
                let _ = fs::remove_file(self.0.join("state").join(f));
            }
            let _ = fs::remove_dir(self.0.join("state"));
            let _ = fs::remove_dir(&self.0);
        }
    }
    #[test]
    fn actual_loopback_grant_transfer_and_main_confirmation() {
        let bench = Bench::new();
        bench.grant(Operation::Current, 1);
        let r = bench.request(Operation::Current, 2);
        let (g, mut c, t, _) = bench
            .exchange(Mode::Transfer, r, bench.report(r, None), false)
            .unwrap();
        assert_eq!(g.len(), GRANT_BYTES);
        // Execute actual CAS on separate connection while transfer stream is
        // open (server releases lock immediately after authenticating).
        bench.grant(Operation::MainWrite, 3);
        let r = bench.request(Operation::MainWrite, 4);
        let p = bench.prepared(
            r,
            Evidence::MainWriteIntent {
                image: bench.service.bundle.plan.recovery_image(),
                boot_id: 43,
                running: Slot::B,
                selected: Slot::B,
                confirmed: true,
            },
        );
        bench.advance(r, p);
        let mut frame = Vec::new();
        c.read_to_end(&mut frame).unwrap();
        t.join().unwrap().unwrap();
        let (m, ms) = bench.service.bundle.plan.main_manifest();
        let (rec, rs) = bench.service.bundle.plan.recovery_manifest();
        assert_eq!(&frame[..8], b"TR4RX1\0\0");
        assert_eq!(
            u32::from_le_bytes(frame[8..12].try_into().unwrap()) as usize,
            m.len()
        );
        assert_eq!(
            u32::from_le_bytes(frame[12..16].try_into().unwrap()) as usize,
            rec.len()
        );
        assert_eq!(
            u32::from_le_bytes(frame[16..20].try_into().unwrap()) as usize,
            bench.service.bundle.main.len()
        );
        let exact = [m, ms, rec, rs, bench.service.bundle.main.as_slice()].concat();
        assert_eq!(&frame[48..], exact);
        bench.grant(Operation::MainStaged, 5);
        let r = bench.request(Operation::MainStaged, 6);
        bench.advance(
            r,
            bench.prepared(
                r,
                Evidence::MainReadback(bench.service.bundle.plan.main_image()),
            ),
        );
        bench.grant(Operation::MainTrial, 7);
        let r = bench.request(Operation::MainTrial, 8);
        bench.advance(r, bench.prepared(r, Evidence::MainTrialIntent));
        bench.grant(Operation::SelectMain, 9);
        assert_eq!(
            bench.service.current().unwrap().phase(),
            crab_update::recovery::Phase::MainTrial
        );
        let mut r = bench.request(Operation::MainConfirm, 10);
        r.boot_id = 44;
        let p = bench.prepared(
            r,
            Evidence::MainBoot {
                image: bench.service.bundle.plan.main_image(),
                boot_id: 44,
                confirmed: true,
            },
        );
        let mut wrong = bench.report(r, Some(p));
        wrong.running = Slot::B;
        assert!(bench.exchange(Mode::Advance, r, wrong, false).is_err());
        bench.advance(r, p);
        let j = bench.service.current().unwrap();
        assert_eq!(j.phase(), crab_update::recovery::Phase::MainConfirmed);
        assert_eq!(j.boot_id(), 44);
        assert!(bench
            .exchange(Mode::Advance, r, bench.report(r, Some(p)), false)
            .is_err());
    }
    #[test]
    fn actual_loopback_prepared_to_recovery_ready() {
        use crab_update::recovery::{Backup, Phase};
        let bench = Bench::new_at(false);
        assert_eq!(bench.service.current().unwrap().phase(), Phase::Prepared);
        let blocked = bench.request(Operation::RecoveryStage, 1);
        assert!(bench
            .exchange(
                Mode::RecoveryTransfer,
                blocked,
                bench.report(blocked, None),
                false
            )
            .is_err());
        let r = bench.request(Operation::BackupDurable, 2);
        let p = bench.prepared(
            r,
            Evidence::BackupDurable(bench.service.current().unwrap().backup()),
        );
        let mut wrong = bench.report(r, Some(p));
        wrong.prepared.as_mut().unwrap().proof.value = Evidence::BackupDurable(Backup {
            bytes: 1,
            sha256: [0; 32],
        });
        assert!(bench.exchange(Mode::Advance, r, wrong, false).is_err());
        bench.advance(r, p);
        let r = bench.request(Operation::RecoveryOwn, 3);
        bench.advance(r, bench.prepared(r, Evidence::RecoveryOwned));
        let r = bench.request(Operation::RecoveryStage, 4);
        let (g, mut c, t, _) = bench
            .exchange(Mode::RecoveryTransfer, r, bench.report(r, None), false)
            .unwrap();
        assert_eq!(g.len(), GRANT_BYTES);
        let mut frame = Vec::new();
        c.read_to_end(&mut frame).unwrap();
        t.join().unwrap().unwrap();
        let (m, ms) = bench.service.bundle.plan.main_manifest();
        let (rec, rs) = bench.service.bundle.plan.recovery_manifest();
        assert_eq!(&frame[..8], b"TR4RS1\0\0");
        assert_eq!(
            u32::from_le_bytes(frame[16..20].try_into().unwrap()) as usize,
            bench.service.bundle.recovery.len()
        );
        assert_eq!(
            &frame[48..],
            [m, ms, rec, rs, &bench.service.bundle.recovery[..]].concat()
        );
        let r = bench.request(Operation::RecoveryStage, 5);
        bench.advance(
            r,
            bench.prepared(
                r,
                Evidence::RecoveryReadback(bench.service.bundle.plan.recovery_image()),
            ),
        );
        bench.grant(Operation::SelectRecovery, 6);
        let mut r = bench.request(Operation::RecoveryConfirm, 7);
        let make = |r: Request| {
            bench.prepared(
                r,
                Evidence::RecoveryBoot {
                    image: bench.service.bundle.plan.recovery_image(),
                    boot_id: r.boot_id,
                    confirmed: true,
                },
            )
        };
        let p = make(r);
        assert!(bench
            .exchange(Mode::Advance, r, bench.report(r, Some(p)), false)
            .is_err()); // stale boot
        r.boot_id = 44;
        // Fresh confirmed Recovery can inspect the staged state before
        // committing; read-only probe does not consume the new boot floor.
        let mut probe = bench.request(Operation::Current, 8);
        probe.boot_id = 44;
        let mut report = bench.report(probe, None);
        report.image = bench.service.bundle.plan.recovery_image();
        report.running = Slot::B;
        report.selected = Slot::B;
        let (g, mut c, t, _) = bench.exchange(Mode::Grant, probe, report, false).unwrap();
        assert_eq!(g.len(), GRANT_BYTES);
        let mut rest = Vec::new();
        c.read_to_end(&mut rest).unwrap();
        assert!(rest.is_empty());
        t.join().unwrap().unwrap();
        let p = make(r);
        let mut bad = bench.report(r, Some(p));
        bad.running = Slot::A;
        assert!(bench.exchange(Mode::Advance, r, bad, false).is_err());
        bench.advance(r, p);
        assert_eq!(
            bench.service.current().unwrap().phase(),
            Phase::RecoveryReady
        );
        assert_eq!(bench.service.current().unwrap().boot_id(), 44);
        assert_eq!(bench.service.current().unwrap().revision(), 4);
    }
    #[test]
    fn nonempty_backup_upload_and_restore_cas_over_real_tcp() {
        use crab_update::recovery::Phase;
        let data: Vec<u8> = (0..8192).map(|i| ((i * 37 + 11) % 251) as u8).collect();
        let bench = Bench::with_backup(false, &data);
        let r = bench.request(Operation::BackupDurable, 1);
        let p = bench.prepared(
            r,
            Evidence::BackupDurable(bench.service.current().unwrap().backup()),
        );
        assert!(bench
            .exchange(Mode::Advance, r, bench.report(r, Some(p)), false)
            .is_err()); // no actual upload
        let r = bench.request(Operation::BackupDurable, 2);
        let (_, mut c, t, _) = bench
            .exchange(Mode::BackupUpload, r, bench.report(r, None), false)
            .unwrap();
        let mut bad = data.clone();
        bad[17] ^= 1;
        c.write_all(&bad).unwrap();
        c.shutdown(Shutdown::Write).unwrap();
        let mut response = Vec::new();
        c.read_to_end(&mut response).unwrap();
        assert!(response.is_empty());
        assert!(t.join().unwrap().is_err());
        let r = bench.request(Operation::BackupDurable, 3);
        let (_, mut c, t, _) = bench
            .exchange(Mode::BackupUpload, r, bench.report(r, None), false)
            .unwrap();
        c.write_all(&data).unwrap();
        c.shutdown(Shutdown::Write).unwrap();
        let mut receipt = Vec::new();
        c.read_to_end(&mut receipt).unwrap();
        assert_eq!(receipt, b"TR4BOK1\0");
        t.join().unwrap().unwrap();
        assert_eq!(
            fs::read(bench.service.root.join("backup-received.bin")).unwrap(),
            data
        );
        let r = bench.request(Operation::BackupDurable, 4);
        bench.advance(
            r,
            bench.prepared(
                r,
                Evidence::BackupDurable(bench.service.current().unwrap().backup()),
            ),
        );
        let r = bench.request(Operation::RecoveryOwn, 5);
        bench.advance(r, bench.prepared(r, Evidence::RecoveryOwned));
        let r = bench.request(Operation::RecoveryStage, 6);
        bench.advance(
            r,
            bench.prepared(
                r,
                Evidence::RecoveryReadback(bench.service.bundle.plan.recovery_image()),
            ),
        );
        bench.grant(Operation::SelectRecovery, 7);
        let mut r = bench.request(Operation::RecoveryConfirm, 8);
        r.boot_id = 44;
        bench.advance(
            r,
            bench.prepared(
                r,
                Evidence::RecoveryBoot {
                    image: bench.service.bundle.plan.recovery_image(),
                    boot_id: 44,
                    confirmed: true,
                },
            ),
        );
        let mut r = bench.request(Operation::MainWrite, 9);
        r.boot_id = 44;
        bench.advance(
            r,
            bench.prepared(
                r,
                Evidence::MainWriteIntent {
                    image: bench.service.bundle.plan.recovery_image(),
                    boot_id: 44,
                    running: Slot::B,
                    selected: Slot::B,
                    confirmed: true,
                },
            ),
        );
        let mut r = bench.request(Operation::MainStaged, 10);
        r.boot_id = 44;
        bench.advance(
            r,
            bench.prepared(
                r,
                Evidence::MainReadback(bench.service.bundle.plan.main_image()),
            ),
        );
        let mut r = bench.request(Operation::MainTrial, 11);
        r.boot_id = 44;
        bench.advance(r, bench.prepared(r, Evidence::MainTrialIntent));
        let mut r = bench.request(Operation::MainConfirm, 12);
        r.boot_id = 45;
        bench.advance(
            r,
            bench.prepared(
                r,
                Evidence::MainBoot {
                    image: bench.service.bundle.plan.main_image(),
                    boot_id: 45,
                    confirmed: true,
                },
            ),
        );
        let mut r = bench.request(Operation::Handoff, 13);
        r.boot_id = 45;
        let p = bench.prepared(
            r,
            Evidence::HandoffDurable {
                main: bench.service.bundle.plan.main_image(),
                backup: bench.service.current().unwrap().backup(),
                boot_id: 45,
                running: Slot::A,
                selected: Slot::A,
                confirmed: true,
                sequence: bench.service.bundle.plan.sequence(),
                security_epoch: bench.service.bundle.plan.security_epoch(),
            },
        );
        let mut wrong = bench.report(r, Some(p));
        wrong.running = Slot::B;
        assert!(bench.exchange(Mode::Advance, r, wrong, false).is_err());
        bench.advance(r, p);
        let mut r = bench.request(Operation::RestoreOwn, 14);
        r.boot_id = 45;
        bench.advance(r, bench.prepared(r, Evidence::RestoreOwnership));
        let mut r = bench.request(Operation::RestoreComplete, 15);
        r.boot_id = 45;
        let (_, mut c, t, _) = bench
            .exchange(Mode::RestoreTransfer, r, bench.report(r, None), false)
            .unwrap();
        let mut restored = Vec::new();
        c.read_to_end(&mut restored).unwrap();
        t.join().unwrap().unwrap();
        assert_eq!(restored, data);
        let mut r = bench.request(Operation::RestoreComplete, 16);
        r.boot_id = 45;
        bench.advance(
            r,
            bench.prepared(
                r,
                Evidence::RestoreReadback(bench.service.current().unwrap().backup()),
            ),
        );
        assert_eq!(bench.service.current().unwrap().phase(), Phase::Complete);
        let mut r = bench.request(Operation::Current, 17);
        r.boot_id = 46;
        let (_, mut c, t, _) = bench
            .exchange(Mode::Grant, r, bench.report(r, None), false)
            .unwrap();
        let mut tail = Vec::new();
        c.read_to_end(&mut tail).unwrap();
        assert!(tail.is_empty());
        t.join().unwrap().unwrap();
    }
    #[test]
    fn rejects_bad_signature_role_stale_nonce_and_oversized_report() {
        let bench = Bench::new();
        let r = bench.request(Operation::Current, 1);
        assert!(bench
            .exchange(Mode::Grant, r, bench.report(r, None), true)
            .is_err());
        let mut a = bench.report(r, None);
        a.rights.core = false;
        assert!(bench.exchange(Mode::Grant, r, a, false).is_err());
        bench.grant(Operation::Current, 1);
        assert!(bench
            .exchange(Mode::Grant, r, bench.report(r, None), false)
            .is_err());
        let r = bench.request(Operation::Current, 2);
        let (mut c, t) = bench.connect();
        c.write_all(&wire::hello(Mode::Grant, r)).unwrap();
        let mut reply = [0; wire::CHALLENGE_BYTES];
        c.read_exact(&mut reply).unwrap();
        c.write_all(&474u32.to_le_bytes()).unwrap();
        let mut x = [0; 1];
        assert_eq!(c.read(&mut x).unwrap(), 0);
        assert!(t.join().unwrap().is_err());
        bench.grant(Operation::Current, 2);
    }
}
