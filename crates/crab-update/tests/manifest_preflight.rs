use crab_update::manifest::{verify_payload, Error, VerifiedManifest};
use crab_update::preflight::{preflight, ActionKind, Inventory, PreflightError, Rights};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn key() -> SigningKey {
    SigningKey::from_slice(&[7; 32]).unwrap()
}

fn component(id: &str) -> Value {
    json!({
        "id": id, "version": "2.0.0", "build_id": "build-2",
        "kind": "resource", "core_abi_min": 5, "core_abi_max": 5, "service_abi": 3,
        "dependencies": [], "capabilities": ["web"], "size": 100,
        "sha256": "11".repeat(32), "file": format!("{id}.bin")
    })
}

fn document() -> Value {
    json!({
        "schema": 1, "release": "test", "sequence": 2, "security_epoch": 1,
        "chip": "esp32c6", "cpu": "rv32imc-c6", "layout": "ota8-v1",
        "flash_min_bytes": 8388608, "profile_id": "full", "runtime": "idf-5.3",
        "core": null, "components": [component("web")], "signing_key_id": "test-key"
    })
}

fn sign(bytes: &[u8]) -> Vec<u8> {
    let sig: Signature = key().sign(bytes);
    sig.to_bytes().to_vec()
}

fn verified(bytes: &[u8]) -> Result<VerifiedManifest, Error> {
    VerifiedManifest::verify(bytes, &sign(bytes), "test-key", key().verifying_key())
}

fn inventory() -> Inventory {
    Inventory {
        board_id: "board-1".into(),
        update_v1: true,
        chip: "esp32c6".into(),
        cpu: "rv32imc-c6".into(),
        layout: "ota8-v1".into(),
        profile_id: "full".into(),
        runtime: "idf-5.3".into(),
        flash_bytes: 8388608,
        core_version: "1.0.0".into(),
        core_build_id: "build-1".into(),
        core_sha256: [0; 32],
        core_abi: 5,
        service_abi: 3,
        security_epoch: 1,
        sequence: 1,
        core_slot_bytes: 2621440,
        core_rollback_available: true,
        component_staging_bytes: 8192,
        rollback_reserve_bytes: 4096,
        allowed_capabilities: vec!["web".into()],
        transport: "usb".into(),
        metadata_free_bytes: 4096,
        metadata_required_bytes: 4096,
        components: vec![],
        previous_core: None,
        previous_components: vec![],
        running_slot: crab_update::preflight::Slot::A,
        ota_state: crab_update::preflight::OtaState::Valid,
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

fn plan(
    v: Value,
    inv: &Inventory,
    rights: Rights,
) -> Result<crab_update::preflight::VerifiedPlan, PreflightError> {
    let bytes = serde_json::to_vec(&v).unwrap();
    preflight(verified(&bytes).unwrap(), inv, rights)
}

#[test]
fn signature_covers_exact_bytes_and_key_id() {
    let bytes = serde_json::to_vec(&document()).unwrap();
    let signature = sign(&bytes);
    assert!(
        VerifiedManifest::verify(&bytes, &signature, "test-key", key().verifying_key()).is_ok()
    );
    let mut changed = bytes.clone();
    changed.push(b' ');
    assert!(
        VerifiedManifest::verify(&changed, &signature, "test-key", key().verifying_key()).is_err()
    );
    assert!(VerifiedManifest::verify(&bytes, &signature, "other", key().verifying_key()).is_err());
    let other = SigningKey::from_slice(&[8; 32]).unwrap();
    assert!(
        VerifiedManifest::verify(&bytes, &signature, "test-key", other.verifying_key()).is_err()
    );
}

#[test]
fn strict_schema_rejects_duplicates_unknown_traversal_and_limits() {
    let mut v = document();
    v["extra"] = json!(1);
    assert!(verified(&serde_json::to_vec(&v).unwrap()).is_err());
    let raw = String::from_utf8(serde_json::to_vec(&document()).unwrap()).unwrap();
    let duplicate = raw.replacen("\"schema\":1", "\"schema\":1,\"schema\":1", 1);
    assert_ne!(duplicate, raw);
    assert!(verified(duplicate.as_bytes()).is_err());
    let mut v = document();
    v["components"][0]["file"] = json!("../bad.bin");
    assert!(verified(&serde_json::to_vec(&v).unwrap()).is_err());
    let mut v = document();
    v["components"] = json!(vec![component("web"); 65]);
    assert!(verified(&serde_json::to_vec(&v).unwrap()).is_err());
    assert!(matches!(verified(&vec![b' '; 65537]), Err(Error::TooLarge)));
}

#[test]
fn target_rights_replay_and_space_are_checked() {
    let inv = inventory();
    let p = plan(document(), &inv, rights()).unwrap();
    assert_eq!(p.board_id(), "board-1");
    assert_eq!(p.actions()[0].kind, ActionKind::Component);
    let mut denied = rights();
    denied.authenticated = false;
    assert!(matches!(
        plan(document(), &inv, denied),
        Err(PreflightError::Denied)
    ));
    let mut i = inv.clone();
    i.sequence = 2;
    assert!(matches!(
        plan(document(), &i, rights()),
        Err(PreflightError::Replay)
    ));
    let mut i = inv.clone();
    i.layout = "legacy4".into();
    assert!(matches!(
        plan(document(), &i, rights()),
        Err(PreflightError::Unsupported)
    ));
    let mut i = inv.clone();
    i.flash_bytes = 4194304;
    assert!(matches!(
        plan(document(), &i, rights()),
        Err(PreflightError::Target)
    ));
    let mut i = inv.clone();
    i.component_staging_bytes = 8191;
    assert!(matches!(
        plan(document(), &i, rights()),
        Err(PreflightError::Space)
    ));
    let mut i = inv.clone();
    i.allowed_capabilities.clear();
    assert!(matches!(
        plan(document(), &i, rights()),
        Err(PreflightError::Capability)
    ));
    let mut i = inv.clone();
    i.service_abi = 4;
    assert!(matches!(
        plan(document(), &i, rights()),
        Err(PreflightError::Abi)
    ));
}

#[test]
fn dependencies_are_ordered_and_cycles_rejected() {
    let mut v = document();
    let mut a = component("a");
    a["dependencies"] = json!([{"id":"b", "min_version":"2.0.0"}]);
    v["components"] = json!([a, component("b")]);
    let mut inv = inventory();
    inv.component_staging_bytes = 12288;
    let p = plan(v.clone(), &inv, rights()).unwrap();
    assert_eq!(
        p.actions()
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        ["b", "a"]
    );
    v["components"][1]["dependencies"] = json!([{"id":"a", "min_version":"2.0.0"}]);
    assert!(matches!(
        plan(v, &inv, rights()),
        Err(PreflightError::Dependency)
    ));
}

#[test]
fn payload_is_streamed_and_exact() {
    let data = b"payload";
    let hash: [u8; 32] = Sha256::digest(data).into();
    assert!(verify_payload(&data[..], 7, &hash).is_ok());
    assert!(verify_payload(&data[..], 6, &hash).is_err());
    assert!(verify_payload(&data[..], 8, &hash).is_err());
    assert!(verify_payload(&data[..], 7, &[0; 32]).is_err());
}

#[test]
fn matching_digest_skips_only_consistent_compatible_images() {
    use crab_update::preflight::Installed;
    let mut inv = inventory();
    inv.components.push(Installed {
        id: "web".into(),
        build_id: "build-2".into(),
        version: "2.0.0".into(),
        sha256: [0x11; 32],
        core_abi_min: 5,
        core_abi_max: 5,
        service_abi: 3,
    });
    assert!(plan(document(), &inv, rights())
        .unwrap()
        .actions()
        .is_empty());
    inv.components[0].build_id = "different".into();
    assert!(matches!(
        plan(document(), &inv, rights()),
        Err(PreflightError::Identity)
    ));
    inv.components[0].build_id = "build-2".into();
    inv.components[0].version = "3.0.0".into();
    inv.components[0].sha256 = [0x22; 32];
    assert!(plan(document(), &inv, rights())
        .unwrap()
        .actions()
        .is_empty());
    inv.components[0].core_abi_max = 4;
    assert!(plan(document(), &inv, rights()).is_err());
}

#[test]
fn core_change_requires_rollback_and_compatible_components() {
    let mut v = document();
    v["core"] = json!({"version":"2.0.0", "build_id":"new-core", "abi":6,
        "service_abi":3, "size":1000, "sha256":"33".repeat(32), "file":"core.bin"});
    v["components"][0]["core_abi_max"] = json!(6);
    let mut inv = inventory();
    inv.core_rollback_available = false;
    assert!(matches!(
        plan(v.clone(), &inv, rights()),
        Err(PreflightError::Space)
    ));
    inv.core_rollback_available = true;
    v["components"][0]["core_abi_max"] = json!(5);
    assert!(matches!(
        plan(v.clone(), &inv, rights()),
        Err(PreflightError::Abi)
    ));
    v["components"][0]["core_abi_max"] = json!(6);
    let p = plan(v, &inv, rights()).unwrap();
    assert_eq!(p.actions()[0].kind, ActionKind::Core);
    assert_eq!(p.actions()[1].kind, ActionKind::Component);
}

#[test]
fn explicit_selection_closes_dependencies_and_checks_rights() {
    use crab_update::preflight::preflight_selected;
    let mut v = document();
    let mut a = component("a");
    a["dependencies"] = json!([{"id":"b", "min_version":"2.0.0"}]);
    v["components"] = json!([a, component("b"), component("other")]);
    let bytes = serde_json::to_vec(&v).unwrap();
    let mut inv = inventory();
    inv.component_staging_bytes = 12288;
    let p = preflight_selected(verified(&bytes).unwrap(), &inv, rights(), &["a"]).unwrap();
    assert_eq!(
        p.actions()
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>(),
        ["b", "a"]
    );
    assert!(matches!(
        preflight_selected(verified(&bytes).unwrap(), &inv, rights(), &["missing"]),
        Err(PreflightError::Selection)
    ));
    assert!(matches!(
        preflight_selected(verified(&bytes).unwrap(), &inv, rights(), &["a", "a"]),
        Err(PreflightError::Selection)
    ));
    let denied = Rights {
        authenticated: true,
        core: true,
        components: false,
    };
    assert!(matches!(
        preflight_selected(verified(&bytes).unwrap(), &inv, denied, &["a"]),
        Err(PreflightError::Denied)
    ));
}

#[test]
fn inventory_roundtrip_and_invalid_state_are_rejected() {
    use crab_update::preflight::{OtaState, Slot};
    let inv = inventory();
    let bytes = serde_json::to_vec(&inv).unwrap();
    let restored = Inventory::decode(&bytes).unwrap();
    assert_eq!(restored.board_id, inv.board_id);
    let mut doc: Value = serde_json::from_slice(&bytes).unwrap();
    doc["unexpected"] = json!(true);
    assert!(Inventory::decode(&serde_json::to_vec(&doc).unwrap()).is_err());
    let mut inv = inv;
    inv.ota_state = OtaState::PendingVerify;
    assert!(matches!(
        plan(document(), &inv, rights()),
        Err(PreflightError::Busy)
    ));
    inv.ota_state = OtaState::Valid;
    inv.running_slot = Slot::Legacy;
    assert!(matches!(
        plan(document(), &inv, rights()),
        Err(PreflightError::Unsupported)
    ));
    inv.running_slot = Slot::A;
    inv.transaction_active = true;
    assert!(matches!(
        plan(document(), &inv, rights()),
        Err(PreflightError::Inventory)
    ));
}
