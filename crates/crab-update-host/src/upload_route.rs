//! One-button upload routing, not authorization to write flash. Caller must
//! supply the live authenticated capability/partition observation. Signed
//! preflight and operation grants still run after route selection.
use crab_update::{
    manifest::digest,
    preflight::{Inventory, OtaState, Slot},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Compatibility {
    Compatible,
    MissingRequiredCapability,
    ForceUpdate,
    Unknown,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Route {
    LogicOnly,
    DirectAb,
    Transient4,
    InitialUsbSetup,
    ResumeExisting,
    Reject,
}
#[derive(Clone, Copy, Debug)]
pub struct BootEvidence {
    pub authenticated: bool,
    pub transaction: Option<crab_update::recovery::Transaction>,
    pub table_sha256: [u8; 32],
    pub bootloader_sha256: [u8; 32],
    pub validated_rollback: bool,
    pub flash_encrypted: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct ImageSizes {
    pub main: u32,
    pub temporary: Option<u32>,
}
const C6_TABLE: &str = "4e8b0392660de795ecbd6add2bdcb8a071319d60b19d308e7d7b50feF229bf7c";
const C6_BOOT: &str = "2666f6445da681c5ff8161e155fa6513157e1f17062eeb90bd29ed82848700d0";
const C3_8_TABLE: &str = "aa3c1d9730bf0ad2349f7d2eb92896196e13e3a93918026acad012e58c9a764f";
const C3_8_BOOT: &str = "8318b083185be37775440d6a330994aabe33889c657a4d83d4f293a1013bdd74";
const C3_16_TABLE: &str = "dabc5f8c310d14b01034fd99978328879715987a3238800ffa464dcafead55a9";
const C3_16_BOOT: &str = "97463bf7a768f87cec323765bafc71f73a1d8c20b8373d56b46f4a1c96075a69";
fn exact(e: BootEvidence, table: &str, boot: &str) -> bool {
    digest(table).ok() == Some(e.table_sha256) && digest(boot).ok() == Some(e.bootloader_sha256)
}
/// A legacy factory-only stock release is intentionally not an OTA target.
/// Its compatible logic upload remains valid; a necessary firmware upgrade
/// must go through a separately verified initial USB setup/migration. Exact
/// currently implemented layouts only, not a heuristic based on flash size.
pub fn select(
    compatibility: Compatibility,
    inventory: Option<&Inventory>,
    evidence: Option<BootEvidence>,
    sizes: ImageSizes,
) -> Route {
    // Never start normal upload while authenticated authority reports a
    // pending transaction; recovery must finish before touching logic.
    if inventory.is_some_and(|i| i.transaction_active || i.transaction.is_some()) {
        return Route::ResumeExisting;
    }
    match compatibility {
        Compatibility::Compatible => return Route::LogicOnly,
        Compatibility::Unknown => return Route::Reject,
        Compatibility::MissingRequiredCapability | Compatibility::ForceUpdate => {}
    }
    let (Some(i), Some(e)) = (inventory, evidence) else {
        return Route::InitialUsbSetup;
    };
    if !e.authenticated || !i.update_v1 {
        return Route::InitialUsbSetup;
    }
    if i.ota_state != OtaState::Valid || sizes.main == 0 {
        return Route::Reject;
    }
    let ab_slot = match (i.chip.as_str(), i.layout.as_str(), i.flash_bytes) {
        ("esp32c3", "ota8-v1", 0x800000) if exact(e, C3_8_TABLE, C3_8_BOOT) => Some(0x280000),
        ("esp32c3", "ota16-v1", 0x1000000) if exact(e, C3_16_TABLE, C3_16_BOOT) => Some(0x300000),
        _ => None,
    };
    if let Some(slot) = ab_slot {
        return if e.validated_rollback
            && i.core_rollback_available
            && i.core_slot_bytes == slot
            && sizes.main <= slot
            && matches!(i.running_slot, Slot::A | Slot::B)
        {
            Route::DirectAb
        } else {
            Route::Reject
        };
    }
    if i.chip == "esp32c6"
        && i.layout == "transient4-v1"
        && i.flash_bytes == 0x400000
        && exact(e, C6_TABLE, C6_BOOT)
    {
        return if e.validated_rollback
            && !e.flash_encrypted
            && !i.core_rollback_available
            && i.core_slot_bytes == 0xc0000
            && i.running_slot == Slot::A
            && sizes.main <= 0x260000
            && sizes.temporary.is_some_and(|n| n > 0 && n <= 0xc0000)
        {
            Route::Transient4
        } else {
            Route::Reject
        };
    }
    Route::InitialUsbSetup
}

#[cfg(test)]
mod tests {
    use super::*;
    fn inventory(chip: &str, layout: &str, flash: u32, slot: u32, rollback: bool) -> Inventory {
        Inventory {
            board_id: "test-board".into(),
            update_v1: true,
            chip: chip.into(),
            cpu: "rv32imc".into(),
            layout: layout.into(),
            profile_id: "full".into(),
            runtime: "idf53".into(),
            flash_bytes: flash,
            core_version: "1.0.0".into(),
            core_build_id: "old".into(),
            core_sha256: [1; 32],
            core_abi: 1,
            service_abi: 1,
            security_epoch: 1,
            sequence: 1,
            core_slot_bytes: slot,
            core_rollback_available: rollback,
            component_staging_bytes: 0,
            rollback_reserve_bytes: 0,
            allowed_capabilities: vec![],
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
    fn evidence(table: &str, boot: &str) -> BootEvidence {
        BootEvidence {
            authenticated: true,
            transaction: None,
            table_sha256: digest(table).unwrap(),
            bootloader_sha256: digest(boot).unwrap(),
            validated_rollback: true,
            flash_encrypted: false,
        }
    }
    #[test]
    fn exact_routes_and_legacy_no_automatic_write() {
        let sizes = ImageSizes {
            main: 0x250000,
            temporary: Some(766688),
        };
        let incompatible = Compatibility::MissingRequiredCapability;
        let mut legacy = inventory("esp32c6", "factory", 0x400000, 0, false);
        legacy.running_slot = Slot::Legacy;
        assert_eq!(
            select(Compatibility::Compatible, Some(&legacy), None, sizes),
            Route::LogicOnly
        );
        assert_eq!(
            select(incompatible, Some(&legacy), None, sizes),
            Route::InitialUsbSetup
        );
        assert_eq!(
            select(Compatibility::Unknown, None, None, sizes),
            Route::Reject
        );
        let c6 = inventory("esp32c6", "transient4-v1", 0x400000, 0xc0000, false);
        let e = evidence(C6_TABLE, C6_BOOT);
        assert_eq!(
            select(incompatible, Some(&c6), Some(e), sizes),
            Route::Transient4
        );
        assert_eq!(select(Compatibility::ForceUpdate, Some(&c6), Some(e), sizes), Route::Transient4);
        assert_eq!(select(Compatibility::ForceUpdate, Some(&c6), None, sizes), Route::InitialUsbSetup);
        assert_eq!(select(Compatibility::ForceUpdate, Some(&c6), Some(BootEvidence { authenticated: false, ..e }), sizes), Route::InitialUsbSetup);
        assert_eq!(
            select(
                incompatible,
                Some(&c6),
                Some(BootEvidence {
                    table_sha256: [9; 32],
                    ..e
                }),
                sizes
            ),
            Route::InitialUsbSetup
        );
        assert_eq!(
            select(
                incompatible,
                Some(&c6),
                Some(BootEvidence {
                    flash_encrypted: true,
                    ..e
                }),
                sizes
            ),
            Route::Reject
        );
        assert_eq!(
            select(
                incompatible,
                Some(&c6),
                Some(e),
                ImageSizes {
                    temporary: Some(0xc0001),
                    ..sizes
                }
            ),
            Route::Reject
        );
        for (layout, flash, slot, table, boot) in [
            ("ota8-v1", 0x800000, 0x280000, C3_8_TABLE, C3_8_BOOT),
            ("ota16-v1", 0x1000000, 0x300000, C3_16_TABLE, C3_16_BOOT),
        ] {
            let mut inv = inventory("esp32c3", layout, flash, slot, true);
            let evidence = evidence(table, boot);
            assert_eq!(
                select(incompatible, Some(&inv), Some(evidence), sizes),
                Route::DirectAb
            );
            assert_eq!(
                select(
                    incompatible,
                    Some(&inv),
                    Some(evidence),
                    ImageSizes {
                        main: slot + 1,
                        ..sizes
                    }
                ),
                Route::Reject
            );
            inv.transaction_active = true;
            assert_eq!(
                select(Compatibility::Compatible, Some(&inv), Some(evidence), sizes),
                Route::ResumeExisting
            );
        }
        let other = inventory("esp32s3", "ota16-v1", 0x1000000, 0x300000, true);
        assert_eq!(
            select(
                incompatible,
                Some(&other),
                Some(evidence(C3_16_TABLE, C3_16_BOOT)),
                sizes
            ),
            Route::InitialUsbSetup
        );
    }
}
