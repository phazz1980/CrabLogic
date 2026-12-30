use crab_update::engine::{Engine, Grant, ReceiverPolicy, State};
use crab_update::fake_flash::FakeFlash;
use crab_update::preflight::{Inventory, Rights};

use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use serde_json::json;
use sha2::{Digest, Sha256};

fn inventory() -> Inventory {
    Inventory {
        board_id: "test-board".into(),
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
        transport: "mqtt".into(),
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
        board_id: "test-board",
        session: 42,
        maintenance: true,
        rights: Rights {
            authenticated: true,
            core: true,
            components: true,
        },
    }
}

#[test]
fn fragments_replay_and_authorization() {
    use crab_update::mqtt::{packet, Receiver};
    use crab_update::transport::Frame;
    let inv = inventory();
    let vk = *key().verifying_key();
    let policy = ReceiverPolicy {
        inventory: &inv,
        key_id: "test",
        key: &vk,
    };
    let (manifest, signature) = manifest(b"test");
    let mut engine = Engine::new(FakeFlash::default(), 4, 100);
    let mut receiver = Receiver::new("test-board", [9; 16]).unwrap();
    let cmd = receiver.topics().cmd.clone();
    let challenge = [3; 32];
    let request = crab_update::mqtt::inventory_request(42, [9; 16], challenge).unwrap();
    let device_key = SigningKey::from_bytes((&[8u8; 32]).into()).unwrap();
    receiver
        .inventory_response(&request, grant(), &inv, &device_key)
        .unwrap();
    let bytes = packet(
        42,
        crab_update::mqtt::begin_nonce([9; 16], challenge, inv.fingerprint_v1().unwrap()),
        &Frame::Begin {
            manifest,
            signature,
            selected: vec![],
        },
    )
    .unwrap();
    let n = bytes.len();
    assert!(receiver
        .fragment(
            &cmd,
            &bytes[..10],
            0,
            n,
            false,
            1,
            &mut engine,
            policy,
            grant(),
            0
        )
        .unwrap()
        .is_none());
    assert!(receiver
        .fragment(
            &cmd,
            &bytes[10..],
            10,
            n,
            false,
            1,
            &mut engine,
            policy,
            grant(),
            0
        )
        .unwrap()
        .is_some());
    assert_eq!(engine.state(), State::Receiving);
    assert!(receiver
        .fragment(&cmd, &bytes, 0, n, true, 1, &mut engine, policy, grant(), 1)
        .is_err());
    assert!(receiver
        .fragment(
            &cmd,
            &bytes,
            0,
            n,
            false,
            0,
            &mut engine,
            policy,
            grant(),
            1
        )
        .is_err());
    assert!(receiver
        .fragment(
            &cmd,
            &bytes,
            0,
            n,
            false,
            1,
            &mut engine,
            policy,
            grant(),
            1
        )
        .unwrap()
        .is_some());
    let wrong = packet(42, [8; 16], &Frame::Status { session: 42 }).unwrap();
    assert!(receiver
        .fragment(
            &cmd,
            &wrong,
            0,
            wrong.len(),
            false,
            1,
            &mut engine,
            policy,
            grant(),
            1
        )
        .is_err());
    assert!(receiver
        .fragment(
            &cmd,
            &bytes[..10],
            5,
            n,
            false,
            1,
            &mut engine,
            policy,
            grant(),
            1
        )
        .is_err());
    engine.tick(100).unwrap_err();
    assert!(receiver
        .fragment(
            &cmd,
            &bytes,
            0,
            n,
            false,
            1,
            &mut engine,
            policy,
            grant(),
            101
        )
        .unwrap()
        .is_some());
}

#[test]
fn signed_inventory_rejects_replay_tampering_and_changed_base() {
    use crab_update::mqtt::{begin_nonce, inventory_request, packet, InventoryAssembler, Receiver};
    use crab_update::transport::Frame;
    let mut inv = inventory();
    for i in 0..32 {
        inv.components.push(crab_update::preflight::Installed {
            id: format!("service.{i}"),
            build_id: format!("build.{i}"),
            version: "1.0.0".into(),
            sha256: [i as u8; 32],
            core_abi_min: 1,
            core_abi_max: 1,
            service_abi: 1,
        });
    }
    let device = SigningKey::from_bytes((&[8u8; 32]).into()).unwrap();
    let challenge = [3; 32];
    let mut receiver = Receiver::new("test-board", [9; 16]).unwrap();
    let request = inventory_request(42, [9; 16], challenge).unwrap();
    let chunks = receiver
        .inventory_response(&request, grant(), &inv, &device)
        .unwrap();
    assert!(chunks.len() > 1);
    let assembler = || {
        InventoryAssembler::new(
            42,
            [9; 16],
            challenge,
            "test-board",
            *device.verifying_key(),
        )
        .unwrap()
    };
    let mut a = assembler();
    assert!(a.push(&chunks[1]).unwrap().is_none());
    assert!(a.push(&chunks[1]).unwrap().is_none());
    let mut result = None;
    for c in chunks.iter().rev() {
        if let Some(i) = a.push(c).unwrap() {
            result = Some(i);
        }
    }
    assert_eq!(result.unwrap().components.len(), 32);
    let mut bad = chunks[0].clone();
    bad[100] ^= 1;
    assert!(assembler().push(&bad).is_err());
    let mut bad = chunks[0].clone();
    bad[164] ^= 1;
    let mut a = assembler();
    assert!(a.push(&bad).unwrap().is_none());
    for c in &chunks[1..chunks.len() - 1] {
        a.push(c).unwrap();
    }
    assert!(a.push(chunks.last().unwrap()).is_err());
    let mut wrong_challenge =
        InventoryAssembler::new(42, [9; 16], [4; 32], "test-board", *device.verifying_key())
            .unwrap();
    assert!(wrong_challenge.push(&chunks[0]).is_err());
    let mut wrong_key =
        InventoryAssembler::new(42, [9; 16], challenge, "test-board", *key().verifying_key())
            .unwrap();
    assert!(wrong_key.push(&chunks[0]).is_err());
    let mut wrong_board = InventoryAssembler::new(
        42,
        [9; 16],
        challenge,
        "other-board",
        *device.verifying_key(),
    )
    .unwrap();
    for c in &chunks[..chunks.len() - 1] {
        wrong_board.push(c).unwrap();
    }
    assert!(wrong_board.push(chunks.last().unwrap()).is_err());
    let (manifest, signature) = manifest(b"test");
    let bytes = packet(
        42,
        begin_nonce([9; 16], challenge, inv.fingerprint_v1().unwrap()),
        &Frame::Begin {
            manifest,
            signature,
            selected: vec![],
        },
    )
    .unwrap();
    inv.component_staging_bytes -= 1;
    let vk = *key().verifying_key();
    let policy = ReceiverPolicy {
        inventory: &inv,
        key_id: "test",
        key: &vk,
    };
    let mut engine = Engine::new(FakeFlash::default(), 4, 100);
    let cmd = receiver.topics().cmd.clone();
    assert!(receiver
        .fragment(
            &cmd,
            &bytes,
            0,
            bytes.len(),
            false,
            1,
            &mut engine,
            policy,
            grant(),
            0
        )
        .is_err());
    assert_eq!(engine.state(), State::Idle);
    // Replaying the same request against changed inventory must not make the
    // previously issued Begin valid again.
    receiver
        .inventory_response(&request, grant(), &inv, &device)
        .unwrap();
    assert!(receiver
        .fragment(
            &cmd,
            &bytes,
            0,
            bytes.len(),
            false,
            1,
            &mut engine,
            policy,
            grant(),
            1
        )
        .is_err());
    assert_eq!(engine.state(), State::Idle);
}
