//! Plaintext-lab additional boot defence: the first sector of ota_1 is NEVER
//! part of the module pool. This is not a custom bootloader or proof of ESP
//! hardware safety. Trusted platform obtains real bootloader config/partition
//! identity, authenticated fresh boot reports, journal and flash readback.
use crate::{
    preflight::{OtaState, Slot},
    recovery::{
        Backup, Evidence, Journal, Layout, Phase, Plan, Proof, Transaction, RECOVERY_BYTES,
    },
};
use std::ops::Range;
use thiserror::Error;

pub const HEADER_SECTOR: u32 = 4096;
pub const LEASE_BYTES: u32 = RECOVERY_BYTES - HEADER_SECTOR;
pub const PERMANENT_OVERHEAD_BYTES: u32 = 40 * 1024 + HEADER_SECTOR;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Geometry {
    pub layout: Layout,
    pub permanent_base: u32,
    pub permanent_bytes: u32,
}
impl Geometry {
    /// Matches the isolated, SDK-validated candidate CSVs exactly.
    pub fn for_chip(chip: &str) -> Option<Self> {
        let (main_bytes, recovery_offset, permanent_base, permanent_bytes) = match chip {
            "esp32c6" => (0x260000, 0x270000, 0x33a000, 0xa5000),
            "esp32c3" => (0x200000, 0x210000, 0x2da000, 0x116000),
            _ => return None,
        };
        Some(Self {
            layout: Layout {
                main_offset: 0x10000,
                main_bytes,
                recovery_offset,
                recovery_bytes: RECOVERY_BYTES,
            },
            permanent_base,
            permanent_bytes,
        })
    }
    pub fn idle_capacity(self) -> u32 {
        self.permanent_bytes + LEASE_BYTES
    }
}

/// Trusted platform evidence about the running board, not client flags.
/// This conservative prototype refuses encrypted flash rather than treating
/// raw erased ff as bootloader-visible plaintext. Do not disable encryption
/// to make a product use this optional defence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Target {
    pub geometry: Geometry,
    pub exact_bootloader_verified: bool,
    pub exact_partition_table_verified: bool,
    pub flash_encryption_enabled: bool,
    pub skip_validate_always: bool,
    pub skip_validate_on_power_on: bool,
    pub skip_validate_in_deep_sleep: bool,
    pub exclusive_storage_lock: bool,
    pub outputs_inhibited: bool,
}
impl Target {
    fn validate(self, plan: &Plan, require_inhibit: bool) -> Result<(), Error> {
        if Geometry::for_chip(plan.chip()) != Some(self.geometry)
            || self.geometry.layout != plan.layout()
            || !self.exact_bootloader_verified
            || !self.exact_partition_table_verified
            || self.flash_encryption_enabled
            || self.skip_validate_always
            || self.skip_validate_on_power_on
            || self.skip_validate_in_deep_sleep
            || !self.exclusive_storage_lock
            || (require_inhibit && !self.outputs_inhibited)
        {
            return Err(Error::Target);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MainObservation {
    pub tx: Transaction,
    pub revision: u32,
    pub running: Slot,
    /// Real CRC-valid active otadata entry, not get_boot_partition fallback.
    pub active_selected: Option<Slot>,
    pub ota_state: OtaState,
    pub healthy: bool,
    pub sha256: [u8; 32],
    pub boot_id: u64,
    pub sequence: u64,
    pub security_epoch: u32,
    /// Independently durably read-back backup; not required once complete.
    pub backup: Option<Backup>,
}

#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum Error {
    #[error("unsupported or unverified plaintext boot target")]
    Target,
    #[error("stale transaction, phase, boot or selection evidence")]
    State,
    #[error("ota_1 header sector is not entirely erased")]
    Header,
    #[error("extent outside one region, invalid alignment, or forbidden operation")]
    Extent,
}

fn validate_main(
    j: &Journal,
    plan: &Plan,
    obs: MainObservation,
    old: bool,
    backup_required: bool,
) -> Result<(), Error> {
    if !j.matches(plan)
        || obs.tx != j.tx()
        || obs.revision != j.revision()
        || obs.running != Slot::A
        || obs.active_selected != Some(Slot::A)
        || obs.ota_state != OtaState::Valid
        || !obs.healthy
        || obs.boot_id == 0
        || obs.boot_id < j.boot_id()
        || (old && obs.boot_id == j.boot_id())
        || (backup_required && obs.backup != Some(j.backup()))
        || if old {
            !plan.matches_old_main(obs.sequence, obs.security_epoch, &obs.sha256)
        } else {
            obs.sha256 != plan.main_image().sha256
                || obs.sequence != plan.sequence()
                || obs.security_epoch != plan.security_epoch()
        }
    {
        return Err(Error::State);
    }
    Ok(())
}
fn header_erased(bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() != HEADER_SECTOR as usize || bytes.iter().any(|b| *b != 0xff) {
        return Err(Error::Header);
    }
    Ok(())
}

/// Capability to erase exactly the separate first ota_1 sector after a
/// confirmed healthy main and durable sequence/epoch/backup evidence. No
/// other write is allowed by this model. Device must maintain exclusive lock
/// and reacquire fresh observations after an interrupted erase or reboot.
pub struct InvalidateHeader {
    tx: Transaction,
    revision: u32,
    geometry: Geometry,
    old_main: bool,
    boot_id: u64,
}
impl InvalidateHeader {
    pub fn authorize(
        j: &Journal,
        plan: &Plan,
        target: Target,
        obs: MainObservation,
    ) -> Result<Self, Error> {
        target.validate(plan, true)?;
        let old_main = match j.phase() {
            Phase::MainConfirmed => false,
            Phase::BackupDurable
            | Phase::RecoveryOwned
            | Phase::RecoveryStaged
            | Phase::RecoveryReady => true,
            _ => return Err(Error::State),
        };
        validate_main(j, plan, obs, old_main, true)?;
        Ok(Self {
            tx: j.tx(),
            revision: j.revision(),
            geometry: target.geometry,
            old_main,
            boot_id: obs.boot_id,
        })
    }
    pub fn erase_range(&self) -> Range<u32> {
        let start = self.geometry.layout.recovery_offset;
        start..start + HEADER_SECTOR
    }
    /// Fresh post-erase proof: actual bootloader-visible plaintext all ff,
    /// current main still healthy and selected, same durable phase and backup.
    /// Caller then commits Handoff through Journal::next/Store::advance; no
    /// module write or lease can occur until Restore or Complete is durable.
    pub fn finish(
        self,
        j: &Journal,
        plan: &Plan,
        target: Target,
        obs: MainObservation,
        header: &[u8],
    ) -> Result<Proof<Evidence>, Error> {
        let authorized = Self::authorize(j, plan, target, obs)?;
        if authorized.tx != self.tx
            || authorized.revision != self.revision
            || authorized.geometry != self.geometry
            || authorized.old_main != self.old_main
            || obs.boot_id < self.boot_id
        {
            return Err(Error::State);
        }
        header_erased(header)?;
        let value = if self.old_main {
            Evidence::OldMainHandoff {
                sha256: obs.sha256,
                backup: j.backup(),
            }
        } else {
            Evidence::HandoffDurable {
                main: plan.main_image(),
                backup: j.backup(),
                boot_id: obs.boot_id,
                running: obs.running,
                selected: obs.active_selected.ok_or(Error::State)?,
                confirmed: obs.healthy,
                sequence: obs.sequence,
                security_epoch: obs.security_epoch,
            }
        };
        Ok(Proof {
            tx: self.tx,
            revision: self.revision,
            value,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Region {
    Permanent,
    Leased,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    Read,
    Write,
    Erase,
    MapXip,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Owner {
    Restore,
    Storage,
    /// Quiesced old main in Prepared: read only, never map or write.
    Snapshot,
}

/// Durable Restore/Complete/Aborted may mount these regions; Prepared
/// permits only a read-only quiesced backup snapshot.
/// Every operation must present current durable record and live boot ID;
/// platform owns lifetime/locking, nor can a Rust value prove hardware guard.
pub struct Lease {
    tx: Transaction,
    revision: u32,
    boot_id: u64,
    phase: Phase,
    geometry: Geometry,
    owner: Owner,
}
impl Lease {
    pub fn open(
        j: &Journal,
        plan: &Plan,
        target: Target,
        obs: MainObservation,
        header: &[u8],
    ) -> Result<Self, Error> {
        let (old, owner) = match j.phase() {
            Phase::Prepared => (true, Owner::Snapshot),
            Phase::Restoring => (false, Owner::Restore),
            Phase::AbortRestoring => (true, Owner::Restore),
            Phase::Complete => (false, Owner::Storage),
            Phase::Aborted => (true, Owner::Storage),
            _ => return Err(Error::State),
        };
        target.validate(plan, owner != Owner::Storage)?;
        validate_main(j, plan, obs, old, owner == Owner::Restore)?;
        header_erased(header)?;
        Ok(Self {
            tx: j.tx(),
            revision: j.revision(),
            boot_id: obs.boot_id,
            phase: j.phase(),
            geometry: target.geometry,
            owner,
        })
    }
    /// Internal compact signed Complete descriptor path. Caller is the
    /// signature verifier, not a wire request. Local checkpoint deliberately
    /// does not promise anti-rollback against whole-flash replacement.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_local_complete(
        j: &Journal,
        geometry: Geometry,
        target: Target,
        obs: MainObservation,
        image: crate::recovery::Image,
        actual_bytes: u32,
        sequence: u64,
        epoch: u32,
        header: &[u8],
    ) -> Result<Self, Error> {
        if j.phase() != Phase::Complete
            || target.geometry != geometry
            || Geometry::for_chip("esp32c6") != Some(geometry)
            || !target.exact_bootloader_verified
            || !target.exact_partition_table_verified
            || target.flash_encryption_enabled
            || target.skip_validate_always
            || target.skip_validate_on_power_on
            || target.skip_validate_in_deep_sleep
            || !target.exclusive_storage_lock
        {
            return Err(Error::Target);
        }
        if obs.tx != j.tx()
            || obs.revision != j.revision()
            || obs.running != Slot::A
            || obs.active_selected != Some(Slot::A)
            || obs.ota_state != OtaState::Valid
            || !obs.healthy
            || obs.boot_id == 0
            || obs.boot_id < j.boot_id()
            || obs.sha256 != image.sha256
            || actual_bytes != image.bytes
            || image.bytes == 0
            || image.bytes > geometry.layout.main_bytes
            || obs.sequence != sequence
            || obs.security_epoch != epoch
        {
            return Err(Error::State);
        }
        header_erased(header)?;
        Ok(Self {
            tx: j.tx(),
            revision: j.revision(),
            boot_id: obs.boot_id,
            phase: Phase::Complete,
            geometry,
            owner: Owner::Storage,
        })
    }

    pub fn owner(&self) -> Owner {
        self.owner
    }

    /// Offsets are relative to the actual physical partition, not a fabricated
    /// combined region. Leased offset begins at 4096, so both program and erase
    /// paths are unable to reach the guard sector. One extent cannot span pools.
    /// AOT image payload must be 16-byte aligned (current CRBM header is 256B).
    /// MMU may map wider read-only pages: never expose arbitrary page pointers,
    /// use checked slices and separately review WAMR memory isolation.
    pub fn extent(
        &self,
        j: &Journal,
        current_boot_id: u64,
        region: Region,
        at: u32,
        len: u32,
        access: Access,
    ) -> Result<Range<u32>, Error> {
        if j.tx() != self.tx
            || j.revision() != self.revision
            || j.phase() != self.phase
            || current_boot_id != self.boot_id
        {
            return Err(Error::State);
        }
        let (base, min, end) = match region {
            Region::Permanent => (
                self.geometry.permanent_base,
                0,
                self.geometry.permanent_bytes,
            ),
            Region::Leased => (
                self.geometry.layout.recovery_offset,
                HEADER_SECTOR,
                self.geometry.layout.recovery_bytes,
            ),
        };
        let limit = at.checked_add(len).ok_or(Error::Extent)?;
        let start = base.checked_add(at).ok_or(Error::Extent)?;
        if len == 0
            || (self.owner == Owner::Snapshot && access != Access::Read)
            || at < min
            || limit > end
            || (access == Access::Erase
                && (start & (HEADER_SECTOR - 1) != 0 || len & (HEADER_SECTOR - 1) != 0))
            || (access == Access::MapXip && (self.owner != Owner::Storage || start & 15 != 0))
        {
            return Err(Error::Extent);
        }
        Ok(start..base.checked_add(limit).ok_or(Error::Extent)?)
    }
}
