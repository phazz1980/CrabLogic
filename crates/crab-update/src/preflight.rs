use crate::manifest::{digest, Manifest, VerifiedManifest};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Installed {
    pub id: String,
    pub build_id: String,
    pub version: String,
    pub sha256: [u8; 32],
    pub core_abi_min: u32,
    pub core_abi_max: u32,
    pub service_abi: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageIdentity {
    pub version: String,
    pub build_id: String,
    pub sha256: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    A,
    B,
    Legacy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OtaState {
    Valid,
    PendingVerify,
    Invalid,
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransactionInfo {
    pub id: u64,
    pub phase: String,
    pub offset: u32,
    pub total: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub board_id: String,
    pub update_v1: bool,
    pub chip: String,
    pub cpu: String,
    pub layout: String,
    pub profile_id: String,
    pub runtime: String,
    pub flash_bytes: u32,
    pub core_version: String,
    pub core_build_id: String,
    pub core_sha256: [u8; 32],
    pub core_abi: u32,
    pub service_abi: u32,
    pub security_epoch: u32,
    pub sequence: u64,
    /// Space in the inactive application slot.
    pub core_slot_bytes: u32,
    pub core_rollback_available: bool,
    /// Free staging bytes after reserving the active and previous generations.
    pub component_staging_bytes: u32,
    pub rollback_reserve_bytes: u32,
    #[serde(deserialize_with = "crate::manifest::bounded_vec::<_, _, 64>")]
    pub allowed_capabilities: Vec<String>,
    pub transport: String,
    /// Additional space needed for metadata and rollback records.
    pub metadata_free_bytes: u32,
    pub metadata_required_bytes: u32,
    #[serde(deserialize_with = "crate::manifest::bounded_vec::<_, _, 64>")]
    pub components: Vec<Installed>,
    pub previous_core: Option<ImageIdentity>,
    #[serde(deserialize_with = "crate::manifest::bounded_vec::<_, _, 64>")]
    pub previous_components: Vec<Installed>,
    pub running_slot: Slot,
    pub ota_state: OtaState,
    pub transaction: Option<TransactionInfo>,
    pub transaction_active: bool,
}

/// Set only by the authenticated management endpoint after authorization.
#[derive(Clone, Copy, Debug)]
pub struct Rights {
    pub authenticated: bool,
    pub core: bool,
    pub components: bool,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PreflightError {
    #[error("Обновление не разрешено")]
    Denied,
    #[error("Плата не поддерживает обновление")]
    Unsupported,
    #[error("Обновление уже выполняется")]
    Busy,
    #[error("Несовместимая платформа или среда")]
    Target,
    #[error("Повтор или понижение уровня безопасности")]
    Replay,
    #[error("Несовместимый ABI")]
    Abi,
    #[error("Запрошенная возможность не разрешена")]
    Capability,
    #[error("Несовпадающие метаданные образа")]
    Identity,
    #[error("Понижение версии ядра запрещено")]
    Downgrade,
    #[error("Недостаточно места для staging или отката")]
    Space,
    #[error("Не выполнена зависимость или обнаружен цикл")]
    Dependency,
    #[error("Неизвестный или повторный идентификатор выбора")]
    Selection,
    #[error("Некорректный inventory")]
    Inventory,
}

impl Inventory {
    /// Decode a bounded inventory received from the authenticated device.
    pub fn decode(bytes: &[u8]) -> Result<Self, PreflightError> {
        if bytes.len() > crate::manifest::MAX_MANIFEST {
            return Err(PreflightError::Inventory);
        }
        let inventory: Self =
            serde_json::from_slice(bytes).map_err(|_| PreflightError::Inventory)?;
        inventory.validate()?;
        Ok(inventory)
    }

    /// Inventory wire v1 is compact serde_json of this struct in declaration order.
    /// The version and purpose are included in the fingerprint domain.
    pub fn wire_v1(&self) -> Result<Vec<u8>, PreflightError> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|_| PreflightError::Inventory)?;
        if bytes.len() > crate::manifest::MAX_MANIFEST {
            return Err(PreflightError::Inventory);
        }
        Ok(bytes)
    }

    pub fn fingerprint_v1(&self) -> Result<[u8; 32], PreflightError> {
        let mut hash = Sha256::new();
        hash.update(b"CrabLogic inventory v1\0");
        hash.update(self.wire_v1()?);
        Ok(hash.finalize().into())
    }

    fn validate(&self) -> Result<(), PreflightError> {
        let valid_version = |s: &str| s.len() <= 64 && Version::parse(s).is_ok();
        let valid_name = crate::manifest::name;
        if ![
            &self.board_id,
            &self.chip,
            &self.cpu,
            &self.layout,
            &self.profile_id,
            &self.runtime,
            &self.core_build_id,
            &self.transport,
        ]
        .iter()
        .all(|s| valid_name(s))
            || !valid_version(&self.core_version)
            || self.core_abi == 0
            || self.service_abi == 0
            || self.components.len() > 64
            || self.previous_components.len() > 64
            || self.allowed_capabilities.len() > 64
            || !self.allowed_capabilities.iter().all(|s| valid_name(s))
            || self.transaction_active != self.transaction.is_some()
        {
            return Err(PreflightError::Inventory);
        }
        if let Some(previous) = &self.previous_core {
            if !valid_version(&previous.version) || !valid_name(&previous.build_id) {
                return Err(PreflightError::Inventory);
            }
        }
        if let Some(t) = &self.transaction {
            if t.id == 0 || !valid_name(&t.phase) || t.offset > t.total {
                return Err(PreflightError::Inventory);
            }
        }
        for components in [&self.components, &self.previous_components] {
            let mut ids = BTreeSet::new();
            for c in components {
                if !valid_name(&c.id)
                    || c.id == "core"
                    || !ids.insert(c.id.as_str())
                    || !valid_name(&c.build_id)
                    || !valid_version(&c.version)
                    || c.core_abi_min == 0
                    || c.core_abi_min > c.core_abi_max
                    || c.service_abi == 0
                {
                    return Err(PreflightError::Inventory);
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKind {
    Core,
    Component,
}

#[derive(Clone, Debug)]
pub struct Action {
    pub id: String,
    pub size: u32,
    pub sha256: [u8; 32],
    pub kind: ActionKind,
}

/// Cannot be constructed or modified outside this module.
pub struct VerifiedPlan {
    verified: VerifiedManifest,
    board_id: String,
    requested: Vec<String>,
    base_sequence: u64,
    base_epoch: u32,
    base_core: [u8; 32],
    base_inventory: [u8; 32],
    actions: Vec<Action>,
}

impl VerifiedPlan {
    pub fn matches_inventory(&self, inventory: &Inventory) -> bool {
        inventory
            .fingerprint_v1()
            .is_ok_and(|hash| hash == self.base_inventory)
    }
    pub fn actions(&self) -> &[Action] {
        &self.actions
    }
    pub fn board_id(&self) -> &str {
        &self.board_id
    }
    /// The exact explicit selection checked by preflight; empty means the whole manifest.
    pub fn requested(&self) -> &[String] {
        &self.requested
    }
    /// Checks that a reported device snapshot is still from the base of this plan.
    pub fn matches_base(&self, board: &str, sequence: u64, epoch: u32, core: &[u8; 32]) -> bool {
        self.board_id == board
            && self.base_sequence == sequence
            && self.base_epoch == epoch
            && &self.base_core == core
    }
    pub fn manifest(&self) -> &Manifest {
        self.verified.manifest()
    }
    pub fn signed_bytes(&self) -> &[u8] {
        self.verified.signed_bytes()
    }
    pub fn signature(&self) -> &[u8] {
        self.verified.signature()
    }
}

pub fn preflight(
    verified: VerifiedManifest,
    inv: &Inventory,
    rights: Rights,
) -> Result<VerifiedPlan, PreflightError> {
    plan_inner(verified, inv, rights, None, None)
}

/// Select requested images and their manifest dependencies. Installed-only
/// dependencies are checked against the final inventory.
pub fn preflight_selected(
    verified: VerifiedManifest,
    inv: &Inventory,
    rights: Rights,
    requested: &[&str],
) -> Result<VerifiedPlan, PreflightError> {
    plan_inner(verified, inv, rights, Some(requested), None)
}

// Only the transient recovery coordinator can use the separate main capacity.
pub(crate) fn transient_main(
    verified: VerifiedManifest,
    inv: &Inventory,
    rights: Rights,
    main_bytes: u32,
) -> Result<VerifiedPlan, PreflightError> {
    plan_inner(verified, inv, rights, Some(&["core"]), Some(main_bytes))
}

fn plan_inner(
    verified: VerifiedManifest,
    inv: &Inventory,
    rights: Rights,
    requested: Option<&[&str]>,
    transient_main_bytes: Option<u32>,
) -> Result<VerifiedPlan, PreflightError> {
    use PreflightError as E;
    let m = verified.manifest();
    let mut selected = BTreeSet::new();
    let requested = match requested {
        Some(requested) => requested,
        None => {
            selected.extend(m.components.iter().map(|c| c.id.as_str()));
            if m.core.is_some() {
                selected.insert("core");
            }
            &[]
        }
    };
    if selected.is_empty() && requested.is_empty() {
        return Err(E::Selection);
    }
    if requested.len() > crate::manifest::MAX_COMPONENTS + 1 {
        return Err(E::Selection);
    }
    for id in requested {
        if !selected.insert(*id)
            || !(((*id == "core") && m.core.is_some()) || m.components.iter().any(|c| c.id == *id))
        {
            return Err(E::Selection);
        }
    }
    loop {
        let mut added = Vec::new();
        for c in &m.components {
            if selected.contains(c.id.as_str()) {
                for dep in &c.dependencies {
                    if let Some(candidate) = m.components.iter().find(|item| item.id == dep.id) {
                        if !selected.contains(candidate.id.as_str()) {
                            added.push(candidate.id.as_str());
                        }
                    }
                }
            }
        }
        if added.is_empty() {
            break;
        }
        selected.extend(added);
    }
    if !rights.authenticated
        || (selected.contains("core") && !rights.core)
        || (selected.iter().any(|id| *id != "core") && !rights.components)
    {
        return Err(E::Denied);
    }
    if !inv.update_v1 {
        return Err(E::Unsupported);
    }
    inv.validate()?;
    if inv.transaction_active || inv.ota_state == OtaState::PendingVerify {
        return Err(E::Busy);
    }
    if inv.running_slot == Slot::Legacy || inv.ota_state != OtaState::Valid {
        return Err(E::Unsupported);
    }
    let minimum = match inv.layout.as_str() {
        "ota8-v1" => 8 * 1024 * 1024,
        "ota16-v1" => 16 * 1024 * 1024,
        "transient4-v1" if transient_main_bytes.is_some() => 4 * 1024 * 1024,
        _ => return Err(E::Unsupported),
    };
    if inv.flash_bytes < minimum || m.flash_min_bytes < minimum {
        return Err(E::Target);
    }
    if m.components
        .iter()
        .filter(|c| selected.contains(c.id.as_str()))
        .flat_map(|c| &c.capabilities)
        .any(|cap| !inv.allowed_capabilities.contains(cap))
    {
        return Err(E::Capability);
    }
    if inv.board_id.is_empty()
        || inv.components.len() > crate::manifest::MAX_COMPONENTS
        || inv.core_abi == 0
        || inv.service_abi == 0
    {
        return Err(E::Inventory);
    }
    if m.chip != inv.chip
        || m.cpu != inv.cpu
        || m.layout != inv.layout
        || m.profile_id != inv.profile_id
        || m.runtime != inv.runtime
        || m.flash_min_bytes > inv.flash_bytes
    {
        return Err(E::Target);
    }
    // Only the transient full-core route may explicitly reinstall the same
    // immutable signed release. Its fresh authority transaction is checked
    // by NextIntent; the release/anti-rollback floor itself never decreases.
    let reinstall = transient_main_bytes.is_some()
        && m.sequence == inv.sequence
        && m.security_epoch == inv.security_epoch
        && m.components.is_empty()
        && m.core.as_ref().is_some_and(|c| {
            digest(&c.sha256).ok() == Some(inv.core_sha256)
                && c.version == inv.core_version && c.build_id == inv.core_build_id
                && c.abi == inv.core_abi && c.service_abi == inv.service_abi
        });
    if m.security_epoch < inv.security_epoch || m.sequence < inv.sequence
        || (m.sequence == inv.sequence && !reinstall) {
        return Err(E::Replay);
    }
    let current_version = Version::parse(&inv.core_version).map_err(|_| E::Inventory)?;
    let mut actions = Vec::new();
    let mut abi = inv.core_abi;
    let mut service_abi = inv.service_abi;
    if let Some(core) = m.core.as_ref().filter(|_| selected.contains("core")) {
        let hash = digest(&core.sha256).map_err(|_| E::Inventory)?;
        if hash != inv.core_sha256 {
            let version = Version::parse(&core.version).map_err(|_| E::Inventory)?;
            if version < current_version {
                return Err(E::Downgrade);
            }
            let fits = transient_main_bytes.map_or_else(
                || core.size <= inv.core_slot_bytes && inv.core_rollback_available,
                |cap| core.size <= cap,
            );
            if !fits {
                return Err(E::Space);
            }
            abi = core.abi;
            service_abi = core.service_abi;
            actions.push(Action {
                id: "core".into(),
                size: core.size,
                sha256: hash,
                kind: ActionKind::Core,
            });
        } else if core.abi != inv.core_abi
            || core.service_abi != inv.service_abi
            || core.version != inv.core_version
            || core.build_id != inv.core_build_id
        {
            return Err(E::Identity);
        } else if let Some(cap) = transient_main_bytes {
            if core.size > cap { return Err(E::Space); }
            // Same bytes, same immutable core metadata: still perform the
            // actual write in the explicit transient upgrade transaction.
            actions.push(Action { id: "core".into(), size: core.size, sha256: hash, kind: ActionKind::Core });
        }
    }

    let mut installed = BTreeMap::new();
    for c in &inv.components {
        let version = Version::parse(&c.version).map_err(|_| E::Inventory)?;
        if c.id == "core"
            || installed.insert(c.id.as_str(), (c, version)).is_some()
            || c.core_abi_min > c.core_abi_max
        {
            return Err(E::Inventory);
        }
    }
    let available: BTreeMap<&str, Version> = installed
        .iter()
        .filter(|(_, (c, _))| {
            c.core_abi_min <= abi && abi <= c.core_abi_max && c.service_abi == service_abi
        })
        .map(|(id, (_, v))| (*id, v.clone()))
        .collect();
    let mut pending = BTreeSet::new();
    let mut bytes = 0u64;
    for c in m
        .components
        .iter()
        .filter(|c| selected.contains(c.id.as_str()))
    {
        if abi < c.core_abi_min || abi > c.core_abi_max || c.service_abi != service_abi {
            return Err(E::Abi);
        }
        let version = Version::parse(&c.version).map_err(|_| E::Inventory)?;
        let hash = digest(&c.sha256).map_err(|_| E::Inventory)?;
        if let Some((old, old_version)) = installed.get(c.id.as_str()) {
            if old.sha256 == hash
                && (old.version != c.version
                    || old.build_id != c.build_id
                    || old.core_abi_min != c.core_abi_min
                    || old.core_abi_max != c.core_abi_max
                    || old.service_abi != c.service_abi)
            {
                return Err(E::Identity);
            }
            let compatible = old.core_abi_min <= abi
                && abi <= old.core_abi_max
                && old.service_abi == service_abi;
            if compatible && (old.sha256 == hash || old_version > &version) {
                continue;
            }
            if old_version > &version {
                return Err(E::Downgrade);
            }
        }
        pending.insert(c.id.as_str());
        let aligned = (u64::from(c.size) + 4095) & !4095;
        bytes = bytes.checked_add(aligned).ok_or(E::Space)?;
    }
    if (bytes > 0
        && bytes + u64::from(inv.rollback_reserve_bytes) > u64::from(inv.component_staging_bytes))
        || inv.metadata_required_bytes > inv.metadata_free_bytes
    {
        return Err(E::Space);
    }
    // Do not leave any installed service incompatible with the new core.
    for id in installed.keys() {
        if !available.contains_key(id) && !pending.contains(id) {
            return Err(E::Abi);
        }
    }
    // Validate dependencies against the final selected versions, then order writes.
    let mut final_versions = available.clone();
    for c in m
        .components
        .iter()
        .filter(|c| selected.contains(c.id.as_str()))
    {
        if pending.contains(c.id.as_str()) {
            final_versions.insert(&c.id, Version::parse(&c.version).map_err(|_| E::Inventory)?);
        }
    }
    for c in m
        .components
        .iter()
        .filter(|c| selected.contains(c.id.as_str()))
    {
        for dep in &c.dependencies {
            let min = Version::parse(&dep.min_version).map_err(|_| E::Dependency)?;
            if !final_versions
                .get(dep.id.as_str())
                .is_some_and(|v| v >= &min)
            {
                return Err(E::Dependency);
            }
        }
    }
    while !pending.is_empty() {
        let ready = m
            .components
            .iter()
            .find(|c| {
                pending.contains(c.id.as_str())
                    && c.dependencies
                        .iter()
                        .all(|d| !pending.contains(d.id.as_str()))
            })
            .ok_or(E::Dependency)?;
        pending.remove(ready.id.as_str());
        actions.push(Action {
            id: ready.id.clone(),
            size: ready.size,
            sha256: digest(&ready.sha256).map_err(|_| E::Inventory)?,
            kind: ActionKind::Component,
        });
    }
    let board_id = inv.board_id.clone();
    Ok(VerifiedPlan {
        verified,
        board_id,
        requested: requested.iter().map(|id| (*id).to_owned()).collect(),
        base_sequence: inv.sequence,
        base_epoch: inv.security_epoch,
        base_core: inv.core_sha256,
        base_inventory: inv.fingerprint_v1()?,
        actions,
    })
}
