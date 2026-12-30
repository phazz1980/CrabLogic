use crab_update::manifest::VerifiedManifest;
use crab_update::preflight::{preflight, Inventory, OtaState, Rights, Slot};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use serde_json::json;

// Geometry matches management/stage.mjs and the ota8/ota16 partition tables.
fn inventory(layout: &str, capacity: u32, slot: u32) -> Inventory {
    Inventory {
        board_id: "c3-test".into(),
        update_v1: true,
        chip: "esp32c3".into(),
        cpu: "rv32imc".into(),
        layout: layout.into(),
        profile_id: "management".into(),
        runtime: "wamr".into(),
        flash_bytes: capacity,
        core_version: "1.0.0".into(),
        core_build_id: "old".into(),
        core_sha256: [0; 32],
        core_abi: 1,
        service_abi: 1,
        security_epoch: 1,
        sequence: 1,
        core_slot_bytes: slot,
        core_rollback_available: true,
        component_staging_bytes: 0,
        rollback_reserve_bytes: 0,
        allowed_capabilities: vec![],
        transport: "direct".into(),
        metadata_free_bytes: 0,
        metadata_required_bytes: 0,
        components: vec![],
        previous_core: None,
        previous_components: vec![],
        running_slot: Slot::A,
        ota_state: OtaState::Valid,
        transaction: None,
        transaction_active: false,
    }
}

fn check(inv: &Inventory, target: &str, size: u32, min_flash: u32) -> bool {
    let key = SigningKey::from_bytes((&[7u8; 32]).into()).unwrap();
    let bytes = serde_json::to_vec(&json!({
        "schema":1,"release":"test","sequence":2,"security_epoch":2,"chip":"esp32c3",
        "cpu":"rv32imc","layout":target,"flash_min_bytes":min_flash,"profile_id":"management",
        "runtime":"wamr","signing_key_id":"test","components":[],
        "core":{"version":"2.0.0","build_id":"new","abi":1,"service_abi":1,
            "size":size,"sha256":"11".repeat(32),"file":"core.bin"}
    }))
    .unwrap();
    let signature: Signature = key.sign(&bytes);
    let verified =
        VerifiedManifest::verify(&bytes, &signature.to_bytes(), "test", key.verifying_key())
            .unwrap();
    preflight(
        verified,
        inv,
        Rights {
            authenticated: true,
            core: true,
            components: false,
        },
    )
    .is_ok()
}

#[test]
fn c3_ota_profiles_enforce_real_slot_and_target_limits() {
    for (name, capacity, slot) in [
        ("ota8-v1", 0x800000, 0x280000),
        ("ota16-v1", 0x1000000, 0x300000),
    ] {
        let inv = inventory(name, capacity, slot);
        assert!(check(&inv, name, 1_729_280, capacity));
        assert!(check(&inv, name, slot, capacity));
        assert!(!check(&inv, name, slot + 1, capacity));
        assert!(!check(&inv, name, 1024, capacity + 1));
        let other = if name == "ota8-v1" {
            "ota16-v1"
        } else {
            "ota8-v1"
        };
        assert!(!check(&inv, other, 1024, capacity));
    }
}
