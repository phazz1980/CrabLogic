use crab_update::engine::{Engine, Error, Grant, ReceiverPolicy, State};
use crab_update::fake_flash::FakeFlash;
use crab_update::preflight::{Inventory, Rights};
use crab_update::transport::{self, Frame};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{self, Cursor, Read, Write};

fn inventory() -> Inventory {
    Inventory {
        board_id: "board-1".into(),
        update_v1: true,
        chip: "esp32c6".into(),
        cpu: "rv32imc".into(),
        layout: "ota8-v1".into(),
        profile_id: "full".into(),
        runtime: "idf53".into(),
        flash_bytes: 8 << 20,
        core_version: "1.0.0".into(),
        core_build_id: "old".into(),
        core_sha256: [0; 32],
        core_abi: 1,
        service_abi: 1,
        security_epoch: 1,
        sequence: 1,
        core_slot_bytes: 1 << 20,
        core_rollback_available: true,
        component_staging_bytes: 1 << 20,
        rollback_reserve_bytes: 4096,
        allowed_capabilities: vec!["web".into()],
        transport: "usb".into(),
        metadata_free_bytes: 4096,
        metadata_required_bytes: 256,
        previous_core: None,
        previous_components: vec![],
        running_slot: crab_update::preflight::Slot::A,
        ota_state: crab_update::preflight::OtaState::Valid,
        transaction: None,
        components: vec![],
        transaction_active: false,
    }
}
fn key() -> SigningKey {
    SigningKey::from_bytes((&[7u8; 32]).into()).unwrap()
}
fn manifest(payload: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let hash = Sha256::digest(payload)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let bytes = serde_json::to_vec(&json!({
        "schema":1,"release":"test","sequence":2,"security_epoch":2,"chip":"esp32c6",
        "cpu":"rv32imc","layout":"ota8-v1","flash_min_bytes":8388608,"profile_id":"full",
        "runtime":"idf53","core":null,"signing_key_id":"test",
        "components":[{"id":"web.resources","version":"1.0.0","build_id":"new",
        "kind":"resource","core_abi_min":1,"core_abi_max":1,"service_abi":1,
        "dependencies":[],"capabilities":["web"],"size":payload.len(),
        "sha256":hash,"file":"web.bin"}]
    }))
    .unwrap();
    let sig: Signature = key().sign(&bytes);
    (bytes, sig.to_bytes().to_vec())
}
fn grant() -> Grant<'static> {
    Grant {
        board_id: "board-1",
        session: 42,
        maintenance: true,
        rights: Rights {
            authenticated: true,
            core: true,
            components: true,
        },
    }
}
fn start(
    engine: &mut Engine<FakeFlash>,
    bytes: &[u8],
    sig: &[u8],
    inv: &Inventory,
) -> Result<(), Error> {
    let verifying = *key().verifying_key();
    engine.begin(
        bytes,
        sig,
        ReceiverPolicy {
            inventory: inv,
            key_id: "test",
            key: &verifying,
        },
        grant(),
        0,
    )
}
fn flash() -> FakeFlash {
    let mut f = FakeFlash {
        healthy: true,
        ..Default::default()
    };
    f.active.insert("web.resources".into(), b"old".to_vec());
    f
}

struct Usb<'a> {
    engine: &'a mut Engine<FakeFlash>,
    written: Vec<u8>,
    reply: Cursor<Vec<u8>>,
    drop_ack: bool,
    frames: usize,
}
impl Write for Usb<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.written.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        let mut ack = Vec::new();
        transport::receive_chunk(
            &mut Cursor::new(std::mem::take(&mut self.written)),
            &mut ack,
            self.engine,
            1,
        )
        .unwrap();
        self.frames += 1;
        if self.drop_ack {
            self.drop_ack = false;
            ack.clear();
        }
        self.reply = Cursor::new(ack);
        Ok(())
    }
}
impl Read for Usb<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.reply.position() as usize == self.reply.get_ref().len() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.reply.read(b)
    }
}

#[test]
fn signed_usb_lost_ack_reboot_health() {
    let payload = b"ab\x7e\x7dcd123";
    let (bytes, sig) = manifest(payload);
    let mut e = Engine::new(flash(), 4, 100);
    start(&mut e, &bytes, &sig, &inventory()).unwrap();
    {
        let mut usb = Usb {
            engine: &mut e,
            written: vec![],
            reply: Cursor::new(vec![]),
            drop_ack: true,
            frames: 0,
        };
        for (i, chunk) in payload.chunks(4).enumerate() {
            assert_eq!(
                transport::send_chunk(&mut usb, 42, "web.resources", (i * 4) as u32, chunk, 2)
                    .unwrap(),
                (i * 4 + chunk.len()) as u32
            );
        }
        assert_eq!(usb.frames, payload.len().div_ceil(4) + 1);
    }
    e.verify_component(42, 2).unwrap();
    assert_eq!(e.state(), State::Verified);
    assert_eq!(e.commit(42, 3, false), Err(Error::State));
    e.commit(42, 3, true).unwrap();
    let mut f = e.into_flash();
    f.reboot();
    let mut e = Engine::new(f, 4, 100);
    assert!(e.recover_pending(4).unwrap());
    e.complete_health(5).unwrap();
    assert_eq!(e.state(), State::Success);
    assert_eq!(e.flash().active["web.resources"], payload);
    assert_eq!(e.flash().confirmed, Some((2, 2)));
    assert_eq!(
        start(&mut e, &bytes, &sig, &inventory()),
        Err(Error::Preflight)
    );
}

#[test]
fn reject_before_any_flash_operation() {
    let (bytes, sig) = manifest(b"abc");
    let mut e = Engine::new(flash(), 4, 100);
    let mut bad = bytes.clone();
    bad[0] ^= 1;
    assert_eq!(
        start(&mut e, &bad, &sig, &inventory()),
        Err(Error::Manifest)
    );
    let mut inv = inventory();
    inv.layout = "other".into();
    assert_eq!(start(&mut e, &bytes, &sig, &inv), Err(Error::Preflight));
    inv = inventory();
    inv.transaction_active = true;
    assert_eq!(start(&mut e, &bytes, &sig, &inv), Err(Error::Preflight));
    let k = key();
    let inv = inventory();
    let mut g = grant();
    g.rights.authenticated = false;
    assert_eq!(
        e.begin(
            &bytes,
            &sig,
            ReceiverPolicy {
                inventory: &inv,
                key_id: "test",
                key: k.verifying_key()
            },
            g,
            0
        ),
        Err(Error::Preflight)
    );
    assert_eq!(e.flash().operations, 0);
}

#[test]
fn every_offset_conflicts_timeouts_and_payload_substitution() {
    let payload = b"1234567";
    let (bytes, sig) = manifest(payload);
    for offset in 0..payload.len() {
        let mut e = Engine::new(flash(), 4, 10);
        start(&mut e, &bytes, &sig, &inventory()).unwrap();
        for (i, b) in payload[..offset].iter().enumerate() {
            e.data(
                42,
                "web.resources",
                i as u32,
                &[*b],
                crc32fast::hash(&[*b]),
                1,
            )
            .unwrap();
        }
        assert_eq!(start(&mut e, &bytes, &sig, &inventory()), Err(Error::Busy));
        assert_eq!(
            e.data(42, "web.resources", offset as u32, &[0], 0, 2),
            Err(Error::Crc)
        );
        e.data(
            42,
            "web.resources",
            offset as u32,
            &[0],
            crc32fast::hash(&[0]),
            2,
        )
        .unwrap();
        assert_eq!(
            e.data(
                42,
                "web.resources",
                offset as u32,
                &[1],
                crc32fast::hash(&[1]),
                2
            ),
            Err(Error::Conflict)
        );
        for (i, b) in payload.iter().enumerate().skip(offset + 1) {
            e.data(
                42,
                "web.resources",
                i as u32,
                &[*b],
                crc32fast::hash(&[*b]),
                3,
            )
            .unwrap();
        }
        assert_eq!(e.verify_component(42, 4), Err(Error::Digest));
        assert_eq!(e.flash().active["web.resources"], b"old");
    }
    let mut e = Engine::new(flash(), 4, 10);
    start(&mut e, &bytes, &sig, &inventory()).unwrap();
    assert_eq!(e.tick(10), Err(Error::Timeout));
    assert_eq!(e.state(), State::Aborted);
    assert!(e.flash().staged.is_empty());
}

#[test]
fn health_failure_and_timeout_rollback() {
    for timeout in [false, true] {
        let p = b"abc";
        let (bytes, sig) = manifest(p);
        let mut f = flash();
        f.healthy = false;
        let mut e = Engine::new(f, 4, 10);
        start(&mut e, &bytes, &sig, &inventory()).unwrap();
        e.data(42, "web.resources", 0, p, crc32fast::hash(p), 1)
            .unwrap();
        e.verify_component(42, 2).unwrap();
        e.commit(42, 3, true).unwrap();
        assert_eq!(
            e.complete_health(if timeout { 13 } else { 4 }),
            Err(if timeout {
                Error::Timeout
            } else {
                Error::Health
            })
        );
        assert_eq!(e.state(), State::RolledBack);
        assert_eq!(e.flash().active["web.resources"], b"old");
        assert_eq!(e.flash().confirmed, None);
    }
}

#[test]
fn frame_corruption_and_ack_component() {
    let frame = Frame::Data {
        session: 42,
        id: "web.resources".into(),
        offset: 0,
        data: vec![0x7e, 0x7d, 1],
    };
    let wire = transport::encode(&frame).unwrap();
    assert_eq!(
        transport::read_frame(&mut Cursor::new(&wire)).unwrap(),
        frame
    );
    for i in 1..wire.len() - 1 {
        let mut bad = wire.clone();
        bad[i] ^= 1;
        assert!(transport::read_frame(&mut Cursor::new(bad)).is_err());
    }
}

#[test]
fn injected_flash_failures_and_partial_write_never_confirm() {
    let p = b"1234567";
    let (bytes, sig) = manifest(p);
    for failure in 1..=16 {
        let mut f = flash();
        f.fail_at = Some(failure);
        let mut e = Engine::new(f, 4, 100);
        let result = (|| {
            start(&mut e, &bytes, &sig, &inventory())?;
            for (i, c) in p.chunks(4).enumerate() {
                e.data(
                    42,
                    "web.resources",
                    (i * 4) as u32,
                    c,
                    crc32fast::hash(c),
                    1,
                )?;
            }
            e.verify_component(42, 2)?;
            e.commit(42, 3, true)?;
            e.complete_health(4)
        })();
        if result.is_err() {
            assert_ne!(e.state(), State::Success);
            assert_eq!(e.flash().confirmed, None);
            if e.flash().pending {
                let mut f = e.into_flash();
                f.reboot();
                f.reboot();
                assert_eq!(f.active["web.resources"], b"old");
            } else {
                assert_eq!(e.flash().active["web.resources"], b"old");
            }
        }
    }
    let mut f = flash();
    f.partial_write_at = Some(4);
    let mut e = Engine::new(f, 4, 100);
    start(&mut e, &bytes, &sig, &inventory()).unwrap();
    assert!(e
        .data(42, "web.resources", 0, &p[..4], crc32fast::hash(&p[..4]), 1)
        .is_err());
    assert_eq!(e.state(), State::Aborted);
    assert!(e.flash().staged.is_empty());
}

#[test]
fn every_flash_byte_is_hashed_and_reboot_discards_uncommitted() {
    let p = b"1234567";
    let (bytes, sig) = manifest(p);
    for offset in 0..p.len() {
        let mut f = flash();
        f.corrupt_read_at = Some(offset as u32);
        let mut e = Engine::new(f, 8, 100);
        start(&mut e, &bytes, &sig, &inventory()).unwrap();
        e.data(42, "web.resources", 0, p, crc32fast::hash(p), 1)
            .unwrap();
        assert_eq!(e.verify_component(42, 2), Err(Error::Digest));
        assert_eq!(e.flash().active["web.resources"], b"old");
    }
    let mut e = Engine::new(flash(), 4, 100);
    start(&mut e, &bytes, &sig, &inventory()).unwrap();
    e.data(42, "web.resources", 0, &p[..4], crc32fast::hash(&p[..4]), 1)
        .unwrap();
    let mut f = e.into_flash();
    f.reboot();
    let mut e = Engine::new(f, 4, 100);
    assert!(!e.recover_pending(2).unwrap());
    assert_eq!(e.flash().active["web.resources"], b"old");
    assert!(e.flash().staged.is_empty());
}

struct ControlUsb<'a> {
    engine: &'a mut Engine<FakeFlash>,
    policy: ReceiverPolicy<'a>,
    written: Vec<u8>,
    reply: Cursor<Vec<u8>>,
    writes: usize,
    rights: Rights,
}
impl Write for ControlUsb<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.written.extend_from_slice(b);
        self.writes += 1;
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        // A duplex stream reads the request and writes the response independently.
        struct Duplex {
            input: Cursor<Vec<u8>>,
            output: Vec<u8>,
        }
        impl Read for Duplex {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                self.input.read(b)
            }
        }
        impl Write for Duplex {
            fn write(&mut self, b: &[u8]) -> io::Result<usize> {
                self.output.write(b)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut wire = Duplex {
            input: Cursor::new(std::mem::take(&mut self.written)),
            output: vec![],
        };
        let mut grant = grant();
        grant.rights = self.rights;
        transport::serve_one(&mut wire, self.engine, self.policy, grant, 1)?;
        self.reply = Cursor::new(wire.output);
        Ok(())
    }
}
impl Read for ControlUsb<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.reply.read(b)
    }
}

#[test]
fn control_usb_signed_bytes_and_legacy_guard() {
    let payload = b"abc";
    let (bytes, sig) = manifest(payload);
    let inv = inventory();
    let k = key();
    let mut e = Engine::new(flash(), 4, 100);
    let mut usb = ControlUsb {
        engine: &mut e,
        policy: ReceiverPolicy {
            inventory: &inv,
            key_id: "test",
            key: k.verifying_key(),
        },
        written: vec![],
        reply: Cursor::new(vec![]),
        writes: 0,
        rights: grant().rights,
    };
    let mut legacy = inv.clone();
    legacy.update_v1 = false;
    assert!(transport::begin_usb(&mut usb, &legacy, &bytes, &sig, &[]).is_err());
    assert_eq!(usb.writes, 0);
    let mut bad = bytes.clone();
    bad[0] ^= 1;
    assert!(transport::begin_usb(&mut usb, &inv, &bad, &sig, &[]).is_err());
    assert_eq!(usb.engine.flash().operations, 0);
    let (session, chunk) =
        transport::begin_usb(&mut usb, &inv, &bytes, &sig, &["web.resources"]).unwrap();
    assert_eq!((session, chunk), (42, 4));
    assert!(matches!(
        transport::exchange(&mut usb, &Frame::Status { session: 99 }).unwrap(),
        Frame::Error { .. }
    ));
    assert!(matches!(
        transport::exchange(&mut usb, &Frame::Status { session }).unwrap(),
        Frame::Progress { offset: 0, .. }
    ));
    transport::send_chunk(&mut usb, session, "web.resources", 0, payload, 1).unwrap();
    assert!(matches!(
        transport::exchange(&mut usb, &Frame::Verify { session }).unwrap(),
        Frame::Progress { .. }
    ));
    assert!(matches!(
        transport::exchange(&mut usb, &Frame::Commit { session }).unwrap(),
        Frame::Progress { .. }
    ));
    assert_eq!(usb.engine.state(), State::PendingHealth);
    drop(usb);
    let mut f = e.into_flash();
    f.reboot();
    let mut e = Engine::new(f, 4, 100);
    assert!(e.recover_pending(2).unwrap());
    e.complete_health(2).unwrap();
    assert_eq!(e.state(), State::Success);
}

#[test]
fn control_abort_and_invalid_selection_do_not_activate() {
    let (bytes, sig) = manifest(b"abc");
    let inv = inventory();
    let k = key();
    let mut e = Engine::new(flash(), 4, 100);
    let mut usb = ControlUsb {
        engine: &mut e,
        policy: ReceiverPolicy {
            inventory: &inv,
            key_id: "test",
            key: k.verifying_key(),
        },
        written: vec![],
        reply: Cursor::new(vec![]),
        writes: 0,
        rights: grant().rights,
    };
    assert!(transport::begin_usb(&mut usb, &inv, &bytes, &sig, &["unknown"]).is_err());
    assert_eq!(usb.engine.flash().operations, 0);
    let (session, _) = transport::begin_usb(&mut usb, &inv, &bytes, &sig, &[]).unwrap();
    transport::send_chunk(&mut usb, session, "web.resources", 0, b"a", 0).unwrap();
    assert!(matches!(
        transport::exchange(&mut usb, &Frame::Abort { session }).unwrap(),
        Frame::Progress { .. }
    ));
    assert_eq!(usb.engine.state(), State::Aborted);
    assert_eq!(usb.engine.flash().active["web.resources"], b"old");
    assert!(usb.engine.flash().staged.is_empty());
}

#[test]
fn reboot_rejects_replay_stale_inventory_and_epoch() {
    let p = b"abc";
    let (bytes, sig) = manifest(p);
    let mut e = Engine::new(flash(), 4, 100);
    start(&mut e, &bytes, &sig, &inventory()).unwrap();
    e.data(42, "web.resources", 0, p, crc32fast::hash(p), 1)
        .unwrap();
    e.verify_component(42, 2).unwrap();
    e.commit(42, 3, true).unwrap();
    let mut f = e.into_flash();
    f.reboot();
    let mut e = Engine::new(f, 4, 100);
    assert!(e.recover_pending(4).unwrap());
    e.complete_health(5).unwrap();
    let mut f = e.into_flash();
    f.reboot();
    let mut e = Engine::new(f, 4, 100);
    let before = e.flash().operations;
    // A stale local snapshot must not permit even a newer signed manifest.
    let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    value["sequence"] = json!(3);
    let newer = serde_json::to_vec(&value).unwrap();
    let sign = |b: &[u8]| -> Vec<u8> {
        let s: Signature = key().sign(b);
        s.to_bytes().to_vec()
    };
    assert_eq!(
        start(&mut e, &newer, &sign(&newer), &inventory()),
        Err(Error::Preflight)
    );
    let mut current = inventory();
    current.sequence = 2;
    current.security_epoch = 2;
    assert_eq!(start(&mut e, &bytes, &sig, &current), Err(Error::Preflight));
    value["security_epoch"] = json!(1);
    let downgrade = serde_json::to_vec(&value).unwrap();
    assert_eq!(
        start(&mut e, &downgrade, &sign(&downgrade), &current),
        Err(Error::Preflight)
    );
    assert!(e.flash().staged.is_empty());
    assert_eq!(e.flash().active["web.resources"], p);
    assert!(e.flash().operations > before); // Only durable metadata reads.
}

#[test]
fn stale_session_and_revoked_rights_are_rejected() {
    let (bytes, sig) = manifest(b"abc");
    let k = key();
    let inv = inventory();
    let policy = ReceiverPolicy {
        inventory: &inv,
        key_id: "test",
        key: k.verifying_key(),
    };
    let mut e = Engine::new(flash(), 4, 100);
    e.begin(&bytes, &sig, policy, grant(), 0).unwrap();
    let mut revoked = grant().rights;
    revoked.components = false;
    assert_eq!(e.authorize(42, revoked), Err(Error::Unauthorized));
    revoked = grant().rights;
    revoked.authenticated = false;
    assert_eq!(e.authorize(42, revoked), Err(Error::Unauthorized));
    e.abort(42).unwrap();
    assert_eq!(
        e.begin(&bytes, &sig, policy, grant(), 1),
        Err(Error::Session)
    );
    let mut next = grant();
    next.session = 43;
    e.begin(&bytes, &sig, policy, next, 2).unwrap();
    assert_eq!(
        e.data(42, "web.resources", 0, b"a", crc32fast::hash(b"a"), 3),
        Err(Error::Session)
    );
    assert_eq!(e.authorize(42, grant().rights), Err(Error::Session));
    assert_eq!(e.progress(), (0, 0));
}

#[test]
fn truncated_frames_resynchronize_at_next_flag() {
    let frame = Frame::Data {
        session: 42,
        id: "web.resources".into(),
        offset: 0,
        data: vec![0x7e, 0x7d, 1],
    };
    let wire = transport::encode(&frame).unwrap();
    for cut in 0..wire.len() {
        let mut stream = wire[..cut].to_vec();
        stream.extend_from_slice(&wire);
        assert_eq!(
            transport::read_frame(&mut Cursor::new(stream)).unwrap(),
            frame,
            "cut {cut}"
        );
    }
}

#[test]
fn stale_acks_do_not_confirm_a_chunk() {
    struct Replies {
        input: Cursor<Vec<u8>>,
        writes: usize,
    }
    impl Read for Replies {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.input.read(b)
        }
    }
    impl Write for Replies {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut input = Vec::new();
    for (session, id, offset) in [
        (41, "web.resources", 3),
        (42, "other", 3),
        (42, "web.resources", 1),
        (42, "web.resources", 3),
    ] {
        input.extend(
            transport::encode(&Frame::Ack {
                session,
                id: id.into(),
                offset,
            })
            .unwrap(),
        );
    }
    let mut stream = Replies {
        input: Cursor::new(input),
        writes: 0,
    };
    assert_eq!(
        transport::send_chunk(&mut stream, 42, "web.resources", 0, b"abc", 0).unwrap(),
        3
    );
    assert_eq!(stream.writes, 1);
}

#[test]
fn rollback_restores_all_components_and_unrelated_data() {
    let (bytes, _) = manifest(b"abc");
    let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let mut second = value["components"][0].clone();
    second["id"] = json!("web.extra");
    second["file"] = json!("extra.bin");
    value["components"].as_array_mut().unwrap().push(second);
    let bytes = serde_json::to_vec(&value).unwrap();
    let sig: Signature = key().sign(&bytes);
    let mut f = flash();
    f.healthy = false;
    f.active.insert("web.extra".into(), b"old extra".to_vec());
    f.active.insert("other".into(), b"untouched".to_vec());
    let original = f.active.clone();
    let mut e = Engine::new(f, 4, 100);
    start(&mut e, &bytes, &sig.to_bytes(), &inventory()).unwrap();
    for id in ["web.resources", "web.extra"] {
        e.data(42, id, 0, b"abc", crc32fast::hash(b"abc"), 1)
            .unwrap();
        e.verify_component(42, 2).unwrap();
    }
    e.commit(42, 3, true).unwrap();
    let mut f = e.into_flash();
    f.reboot();
    let mut e = Engine::new(f, 4, 100);
    assert!(e.recover_pending(4).unwrap());
    assert_eq!(e.complete_health(5), Err(Error::Health));
    assert_eq!(e.flash().active, original);
    assert_eq!(e.flash().confirmed, None);
}

#[test]
fn usb_revocation_after_begin_blocks_writes_and_commit() {
    let (bytes, sig) = manifest(b"abc");
    let inv = inventory();
    let k = key();
    let mut e = Engine::new(flash(), 4, 100);
    let mut usb = ControlUsb {
        engine: &mut e,
        policy: ReceiverPolicy {
            inventory: &inv,
            key_id: "test",
            key: k.verifying_key(),
        },
        written: vec![],
        reply: Cursor::new(vec![]),
        writes: 0,
        rights: grant().rights,
    };
    let (session, _) = transport::begin_usb(&mut usb, &inv, &bytes, &sig, &[]).unwrap();
    usb.rights.components = false;
    let request = Frame::Data {
        session,
        id: "web.resources".into(),
        offset: 0,
        data: b"abc".to_vec(),
    };
    assert_eq!(
        transport::exchange(&mut usb, &request).unwrap(),
        Frame::Error { code: 1 }
    );
    assert_eq!(
        transport::exchange(&mut usb, &Frame::Commit { session }).unwrap(),
        Frame::Error { code: 1 }
    );
    assert_eq!(usb.engine.progress(), (0, 0));
    assert_eq!(usb.engine.flash().active["web.resources"], b"old");
}

#[test]
fn usb_core_only_rights_reject_mixed_but_allow_selected_core() {
    let (bytes, _) = manifest(b"abc");
    let mut value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let hash = Sha256::digest(b"core")
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    value["core"] = json!({"version":"1.1.0","build_id":"newcore","abi":1,"service_abi":1,
        "size":4,"sha256":hash,"file":"core.bin"});
    let bytes = serde_json::to_vec(&value).unwrap();
    let sig: Signature = key().sign(&bytes);
    let inv = inventory();
    let k = key();
    let mut e = Engine::new(flash(), 4, 100);
    let mut rights = grant().rights;
    rights.components = false;
    let mut usb = ControlUsb {
        engine: &mut e,
        policy: ReceiverPolicy {
            inventory: &inv,
            key_id: "test",
            key: k.verifying_key(),
        },
        written: vec![],
        reply: Cursor::new(vec![]),
        writes: 0,
        rights,
    };
    assert!(transport::begin_usb(&mut usb, &inv, &bytes, &sig.to_bytes(), &[]).is_err());
    assert_eq!(usb.engine.flash().operations, 0);
    let (session, _) =
        transport::begin_usb(&mut usb, &inv, &bytes, &sig.to_bytes(), &["core"]).unwrap();
    assert_eq!(usb.engine.flash().staged.len(), 1);
    assert!(usb.engine.flash().staged.contains_key("core"));
    transport::send_chunk(&mut usb, session, "core", 0, b"core", 0).unwrap();
    assert!(matches!(
        transport::exchange(&mut usb, &Frame::Verify { session }).unwrap(),
        Frame::Progress { .. }
    ));
    assert!(matches!(
        transport::exchange(&mut usb, &Frame::Commit { session }).unwrap(),
        Frame::Progress { .. }
    ));
}
