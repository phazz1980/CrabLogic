use crab_update::engine::{Engine, Flash, FlashError, ReceiverPolicy};
use crab_update::fake_flash::FakeFlash;
use crab_update::preflight::{Inventory, OtaState, Rights, Slot};
use crab_update_host::direct::{self as host, ClientTls, Identity, SessionIssuer};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    net::{TcpListener, TcpStream},
    time::Duration,
};

#[path = "support/tls.rs"]
mod tls;
use tls::Certs;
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
        transport: "direct".into(),
        metadata_free_bytes: 4096,
        metadata_required_bytes: 256,
        components: vec![],
        previous_core: None,
        previous_components: vec![],
        running_slot: Slot::A,
        ota_state: OtaState::Valid,
        transaction: None,
        transaction_active: false,
    }
}
fn rights() -> Rights {
    Rights {
        authenticated: true,
        core: true,
        components: true,
    }
}

// Simulate an immediate candidate boot for this in-process transport test.
struct BootFlash(FakeFlash, Option<(String, String, u32, [u8; 32])>);
impl Flash for BootFlash {
    fn bind_core_identity(
        &mut self,
        version: &str,
        build: &str,
        size: u32,
        sha: [u8; 32],
        _abi: u32,
        _service_abi: u32,
    ) -> Result<(), FlashError> {
        self.1 = Some((version.into(), build.into(), size, sha));
        Ok(())
    }
    fn begin(&mut self, id: &str, n: u32) -> Result<(), FlashError> {
        self.0.begin(id, n)
    }
    fn write(&mut self, id: &str, o: u32, b: &[u8]) -> Result<(), FlashError> {
        self.0.write(id, o, b)
    }
    fn read(&mut self, id: &str, o: u32, b: &mut [u8]) -> Result<(), FlashError> {
        self.0.read(id, o, b)
    }
    fn finish(&mut self, id: &str) -> Result<(), FlashError> {
        self.0.finish(id)
    }
    fn activate(&mut self, s: u64, e: u32) -> Result<(), FlashError> {
        self.0.activate(s, e)?;
        self.0.reboot();
        Ok(())
    }
    fn confirmed(&mut self) -> Result<Option<(u64, u32)>, FlashError> {
        self.0.confirmed()
    }
    fn pending(&mut self) -> Result<Option<(u64, u32)>, FlashError> {
        self.0.pending()
    }
    fn health(&mut self) -> Result<bool, FlashError> {
        self.0.health()
    }
    fn confirm(&mut self) -> Result<(), FlashError> {
        self.0.confirm()
    }
    fn rollback(&mut self) -> Result<(), FlashError> {
        self.0.rollback()
    }
    fn discard(&mut self) -> Result<(), FlashError> {
        self.0.discard()
    }
}

#[test]
fn real_mutual_tls_and_signed_transfer() {
    let certs = Certs::new();
    let fingerprint = Sha256::digest(certs.cert("client").as_ref()).into();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = certs.server();
    let key = SigningKey::from_bytes((&[7u8; 32]).into()).unwrap();
    let verifying = *key.verifying_key();
    let thread = std::thread::spawn(move || {
        let inv = inventory();
        let mut engine = Engine::new(
            BootFlash(
                FakeFlash {
                    healthy: true,
                    ..Default::default()
                },
                None,
            ),
            128,
            30_000,
        );
        let identity = Identity {
            certificate_sha256: fingerprint,
            board_id: "board-1".into(),
            maintenance: true,
            rights: rights(),
        };
        let issuer = SessionIssuer::default();
        let (socket, _) = listener.accept().unwrap();
        let _ = host::serve(
            socket,
            &server,
            std::slice::from_ref(&identity),
            &issuer,
            &mut engine,
            ReceiverPolicy {
                inventory: &inv,
                key_id: "test",
                key: &verifying,
            },
            Duration::from_secs(10),
            |e| e.complete_health(1).unwrap(),
        );
        engine
    });
    let client = certs.client("client");
    let mut stream = client
        .connect(
            TcpStream::connect(address).unwrap(),
            "localhost",
            Duration::from_secs(10),
        )
        .unwrap();
    let (session, inv) = host::inventory(&mut stream).unwrap();
    let payload = b"signed payload with escaped bytes \x7e\x7d".to_vec();
    let digest: String = Sha256::digest(&payload)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let manifest = serde_json::to_vec(&json!({
        "schema":1,"release":"test","sequence":2,"security_epoch":2,"chip":"esp32c6",
        "cpu":"rv32imc","layout":"ota8-v1","flash_min_bytes":8388608,"profile_id":"full",
        "runtime":"idf53","core":null,"signing_key_id":"test",
        "components":[{"id":"web.resources","version":"1.0.0","build_id":"new",
        "kind":"resource","core_abi_min":1,"core_abi_max":1,"service_abi":1,
        "dependencies":[],"capabilities":["web"],"size":payload.len(),"sha256":digest,"file":"web.bin"}]
    })).unwrap();
    let sig: Signature = key.sign(&manifest);
    let plan = host::plan(
        &inv,
        &manifest,
        &sig.to_bytes(),
        "test",
        &verifying,
        rights(),
        &[],
    )
    .unwrap();
    let mut untouched = std::io::Cursor::new(Vec::<u8>::new());
    let correct = BTreeMap::from([("web.resources".into(), payload.clone())]);
    let corrupt = BTreeMap::from([("web.resources".into(), vec![0; payload.len()])]);
    assert!(host::send(
        &mut untouched,
        session,
        &plan,
        &["web.resources"],
        &correct,
        Duration::from_secs(1)
    )
    .is_err());
    assert!(host::send(
        &mut untouched,
        session,
        &plan,
        &[],
        &corrupt,
        Duration::from_secs(1)
    )
    .is_err());
    assert!(
        untouched.into_inner().is_empty(),
        "invalid plan or source must never send Begin"
    );
    host::send(
        &mut stream,
        session,
        &plan,
        &[],
        &BTreeMap::from([("web.resources".into(), payload.clone())]),
        Duration::from_secs(1),
    )
    .unwrap();
    assert!(!host::confirmed(&plan, &inv));
    drop(stream);
    let engine = thread.join().unwrap();
    assert_eq!(engine.flash().0.active["web.resources"], payload);
}

#[test]
fn tls_name_and_identity_rejected() {
    let certs = Certs::new();
    for name in ["wrong.example", "localhost"] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = certs.server();
        let thread = std::thread::spawn(move || {
            let key = SigningKey::from_bytes((&[7u8; 32]).into()).unwrap();
            let inv = inventory();
            let mut engine = Engine::new(FakeFlash::default(), 128, 1000);
            let identity = Identity {
                certificate_sha256: [0; 32],
                board_id: "board-1".into(),
                maintenance: true,
                rights: rights(),
            };
            let (socket, _) = listener.accept().unwrap();
            host::serve(
                socket,
                &server,
                &[identity],
                &SessionIssuer::default(),
                &mut engine,
                ReceiverPolicy {
                    inventory: &inv,
                    key_id: "test",
                    key: key.verifying_key(),
                },
                Duration::from_secs(5),
                |_| {},
            )
            .is_err()
        });
        let result = certs.client("client").connect(
            TcpStream::connect(address).unwrap(),
            name,
            Duration::from_secs(5),
        );
        if name == "wrong.example" {
            assert!(result.is_err());
        } else if let Ok(mut stream) = result {
            assert!(host::inventory(&mut stream).is_err());
        }
        assert!(thread.join().unwrap());
    }
}

#[test]
fn core_binding_only_after_verified_preflight() {
    let key = SigningKey::from_bytes((&[7u8; 32]).into()).unwrap();
    let payload = b"core image";
    let sha: [u8; 32] = Sha256::digest(payload).into();
    let digest: String = sha.iter().map(|b| format!("{b:02x}")).collect();
    let manifest = serde_json::to_vec(&json!({
        "schema":1,"release":"test","sequence":2,"security_epoch":2,"chip":"esp32c6",
        "cpu":"rv32imc","layout":"ota8-v1","flash_min_bytes":8388608,"profile_id":"full",
        "runtime":"idf53","signing_key_id":"test","components":[],
        "core":{"version":"2.0.0","build_id":"new","abi":1,"service_abi":1,
            "size":payload.len(),"sha256":digest,"file":"core.bin"}
    }))
    .unwrap();
    let signature: Signature = key.sign(&manifest);
    let inv = inventory();
    let plan = host::plan(
        &inv,
        &manifest,
        &signature.to_bytes(),
        "test",
        key.verifying_key(),
        rights(),
        &[],
    )
    .unwrap();
    assert!(!host::confirmed(&plan, &inv));
    let mut fresh = inv.clone();
    fresh.sequence = 2;
    fresh.security_epoch = 2;
    fresh.core_version = "2.0.0".into();
    fresh.core_build_id = "new".into();
    fresh.core_sha256 = sha;
    assert!(host::confirmed(&plan, &fresh));
    fresh.board_id = "other".into();
    assert!(!host::confirmed(&plan, &fresh));
    fresh.board_id = inv.board_id.clone();
    fresh.ota_state = OtaState::PendingVerify;
    assert!(!host::confirmed(&plan, &fresh));
    fresh.ota_state = OtaState::Valid;
    fresh.core_sha256 = [0; 32];
    assert!(!host::confirmed(&plan, &fresh));
    let policy = ReceiverPolicy {
        inventory: &inv,
        key_id: "test",
        key: key.verifying_key(),
    };
    let grant = crab_update::engine::Grant {
        board_id: "board-1",
        session: 1,
        maintenance: true,
        rights: rights(),
    };
    let mut engine = Engine::new(BootFlash(FakeFlash::default(), None), 128, 1000);
    let mut bad = signature.to_bytes().to_vec();
    bad[0] ^= 1;
    assert!(engine.begin(&manifest, &bad, policy, grant, 0).is_err());
    assert!(engine.flash().1.is_none());
    let mut invalid = inv.clone();
    invalid.layout = "wrong".into();
    assert!(engine
        .begin(
            &manifest,
            &signature.to_bytes(),
            ReceiverPolicy {
                inventory: &invalid,
                ..policy
            },
            grant,
            0
        )
        .is_err());
    assert!(engine.flash().1.is_none());
    engine
        .begin(&manifest, &signature.to_bytes(), policy, grant, 0)
        .unwrap();
    assert_eq!(
        engine.flash().1,
        Some(("2.0.0".into(), "new".into(), payload.len() as u32, sha))
    );
}

#[test]
fn untrusted_ca_and_client_eku_are_rejected() {
    let certs = Certs::new();
    for mode in 0..3 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = certs.server();
        let fingerprint = Sha256::digest(certs.cert("client").as_ref()).into();
        let thread = std::thread::spawn(move || {
            let key = SigningKey::from_bytes((&[7u8; 32]).into()).unwrap();
            let inv = inventory();
            let mut engine = Engine::new(FakeFlash::default(), 128, 1000);
            let identity = Identity {
                certificate_sha256: fingerprint,
                board_id: "board-1".into(),
                maintenance: true,
                rights: rights(),
            };
            let (socket, _) = listener.accept().unwrap();
            host::serve(
                socket,
                &server,
                &[identity],
                &SessionIssuer::default(),
                &mut engine,
                ReceiverPolicy {
                    inventory: &inv,
                    key_id: "test",
                    key: key.verifying_key(),
                },
                Duration::from_secs(5),
                |_| {},
            )
            .is_err()
        });
        let socket = TcpStream::connect(address).unwrap();
        let result = if mode == 2 {
            let mut roots = rustls::RootCertStore::empty();
            roots.add(certs.cert("ca")).unwrap();
            let config = rustls::ClientConfig::builder_with_provider(std::sync::Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            socket
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let conn = rustls::ClientConnection::new(
                std::sync::Arc::new(config),
                rustls::pki_types::ServerName::try_from("localhost").unwrap(),
            )
            .unwrap();
            let mut stream = rustls::StreamOwned::new(conn, socket);
            host::inventory(&mut stream)
        } else {
            let client = if mode == 0 {
                ClientTls::new(
                    vec![certs.cert("server")],
                    vec![certs.cert("client")],
                    certs.key("client"),
                )
                .unwrap()
            } else {
                certs.client("server")
            };
            client
                .connect(socket, "localhost", Duration::from_secs(5))
                .and_then(|mut s| host::inventory(&mut s))
        };
        assert!(result.is_err());
        assert!(thread.join().unwrap());
    }
}

#[test]
fn disconnect_aborts_staging() {
    let certs = Certs::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = certs.server();
    let fingerprint = Sha256::digest(certs.cert("client").as_ref()).into();
    let key = SigningKey::from_bytes((&[7u8; 32]).into()).unwrap();
    let verifying = *key.verifying_key();
    let thread = std::thread::spawn(move || {
        let inv = inventory();
        let mut engine = Engine::new(FakeFlash::default(), 128, 1000);
        let identity = Identity {
            certificate_sha256: fingerprint,
            board_id: "board-1".into(),
            maintenance: true,
            rights: rights(),
        };
        let issuer = SessionIssuer::default();
        let (socket, _) = listener.accept().unwrap();
        let _ = host::serve(
            socket,
            &server,
            std::slice::from_ref(&identity),
            &issuer,
            &mut engine,
            ReceiverPolicy {
                inventory: &inv,
                key_id: "test",
                key: &verifying,
            },
            Duration::from_secs(5),
            |_| {},
        );
        let (socket, _) = listener.accept().unwrap();
        let _ = host::serve(
            socket,
            &server,
            &[identity],
            &issuer,
            &mut engine,
            ReceiverPolicy {
                inventory: &inv,
                key_id: "test",
                key: &verifying,
            },
            Duration::from_secs(5),
            |_| {},
        );
        engine
    });
    let client = certs.client("client");
    let mut stream = client
        .connect(
            TcpStream::connect(address).unwrap(),
            "localhost",
            Duration::from_secs(5),
        )
        .unwrap();
    let (session, _) = host::inventory(&mut stream).unwrap();
    let sha: String = Sha256::digest(b"core")
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let manifest = serde_json::to_vec(&json!({
        "schema":1,"release":"test","sequence":2,"security_epoch":2,"chip":"esp32c6",
        "cpu":"rv32imc","layout":"ota8-v1","flash_min_bytes":8388608,"profile_id":"full",
        "runtime":"idf53","signing_key_id":"test","components":[],
        "core":{"version":"2.0.0","build_id":"new","abi":1,"service_abi":1,
            "size":4,"sha256":sha,"file":"core.bin"}
    }))
    .unwrap();
    let sig: Signature = key.sign(&manifest);
    let reply = crab_update::transport::exchange(
        &mut stream,
        &crab_update::transport::Frame::Begin {
            manifest,
            signature: sig.to_bytes().to_vec(),
            selected: vec![],
        },
    )
    .unwrap();
    assert!(
        matches!(reply, crab_update::transport::Frame::Ready { session: s, .. } if s == session)
    );
    drop(stream);
    let mut second = client
        .connect(
            TcpStream::connect(address).unwrap(),
            "localhost",
            Duration::from_secs(5),
        )
        .unwrap();
    let (new_session, _) = host::inventory(&mut second).unwrap();
    assert!(new_session > session);
    let stale = crab_update::transport::exchange(
        &mut second,
        &crab_update::transport::Frame::Status { session },
    )
    .unwrap();
    assert!(matches!(
        stale,
        crab_update::transport::Frame::Error { code: 6 }
    ));
    drop(second);
    let engine = thread.join().unwrap();
    assert_eq!(engine.state(), crab_update::engine::State::Aborted);
    assert!(engine.flash().staged.is_empty());
}

#[test]
fn reconnect_confirms_only_new_healthy_inventory() {
    let certs = Certs::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = certs.server();
    let fingerprint = Sha256::digest(certs.cert("client").as_ref()).into();
    let key = SigningKey::from_bytes((&[7u8; 32]).into()).unwrap();
    let verifying = *key.verifying_key();
    let payload = b"candidate core".to_vec();
    let digest: [u8; 32] = Sha256::digest(&payload).into();
    let thread = std::thread::spawn(move || {
        let issuer = SessionIssuer::default();
        let identity = Identity {
            certificate_sha256: fingerprint,
            board_id: "board-1".into(),
            maintenance: true,
            rights: rights(),
        };
        let mut engine = Engine::new(
            BootFlash(
                FakeFlash {
                    healthy: true,
                    ..Default::default()
                },
                None,
            ),
            128,
            30_000,
        );
        let mut inv = inventory();
        let (socket, _) = listener.accept().unwrap();
        let _ = host::serve(
            socket,
            &server,
            std::slice::from_ref(&identity),
            &issuer,
            &mut engine,
            ReceiverPolicy {
                inventory: &inv,
                key_id: "test",
                key: &verifying,
            },
            Duration::from_secs(5),
            |e| e.complete_health(1).unwrap(),
        );
        assert_eq!(engine.state(), crab_update::engine::State::Success);
        inv.sequence = 2;
        inv.security_epoch = 2;
        inv.core_version = "2.0.0".into();
        inv.core_build_id = "new".into();
        inv.core_sha256 = digest;
        inv.running_slot = Slot::B;
        let (socket, _) = listener.accept().unwrap();
        let _ = host::serve(
            socket,
            &server,
            &[identity],
            &issuer,
            &mut engine,
            ReceiverPolicy {
                inventory: &inv,
                key_id: "test",
                key: &verifying,
            },
            Duration::from_secs(5),
            |_| {},
        );
    });
    let sha: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let manifest = serde_json::to_vec(&json!({
        "schema":1,"release":"test","sequence":2,"security_epoch":2,"chip":"esp32c6",
        "cpu":"rv32imc","layout":"ota8-v1","flash_min_bytes":8388608,"profile_id":"full",
        "runtime":"idf53","signing_key_id":"test","components":[],
        "core":{"version":"2.0.0","build_id":"new","abi":1,"service_abi":1,
            "size":payload.len(),"sha256":sha,"file":"core.bin"}
    }))
    .unwrap();
    let sig: Signature = key.sign(&manifest);
    let client = certs.client("client");
    let mut stream = client
        .connect(
            TcpStream::connect(address).unwrap(),
            "localhost",
            Duration::from_secs(5),
        )
        .unwrap();
    let (session, inv) = host::inventory(&mut stream).unwrap();
    let plan = host::plan(
        &inv,
        &manifest,
        &sig.to_bytes(),
        "test",
        &verifying,
        rights(),
        &[],
    )
    .unwrap();
    host::send_with_reconnect(
        stream,
        &client,
        address,
        "localhost",
        &plan,
        session,
        &[],
        &BTreeMap::from([("core".into(), payload)]),
        Duration::from_secs(5),
    )
    .unwrap();
    thread.join().unwrap();
}
