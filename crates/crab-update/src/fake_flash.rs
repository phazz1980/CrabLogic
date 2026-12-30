use crate::engine::{Flash, FlashError};
use std::collections::BTreeMap;

/// Host model. Faults occur before the numbered operation, starting at one.
#[derive(Default)]
pub struct FakeFlash {
    pub active: BTreeMap<String, Vec<u8>>,
    pub previous: BTreeMap<String, Vec<u8>>,
    pub staged: BTreeMap<String, Vec<u8>>,
    pub operations: usize,
    pub fail_at: Option<usize>,
    pub partial_write_at: Option<usize>,
    pub corrupt_read_at: Option<u32>,
    pub healthy: bool,
    pub pending: bool,
    pub booted: bool,
    pub candidate: Option<(u64, u32)>,
    pub confirmed: Option<(u64, u32)>,
}
impl FakeFlash {
    fn step(&mut self) -> Result<(), FlashError> {
        self.operations += 1;
        if self.fail_at == Some(self.operations) {
            Err(FlashError::Io)
        } else {
            Ok(())
        }
    }
    /// First boot enters the candidate; a second unconfirmed boot rolls it back.
    pub fn reboot(&mut self) {
        self.staged.clear();
        if self.pending && self.booted {
            self.active = self.previous.clone();
            self.pending = false;
            self.candidate = None;
        } else if self.pending {
            self.booted = true;
        }
    }
}
impl Flash for FakeFlash {
    fn confirmed(&mut self) -> Result<Option<(u64, u32)>, FlashError> {
        self.step()?;
        Ok(self.confirmed)
    }
    fn begin(&mut self, id: &str, size: u32) -> Result<(), FlashError> {
        self.step()?;
        if self.pending || self.staged.contains_key(id) {
            return Err(FlashError::Busy);
        }
        self.staged.insert(id.to_owned(), vec![0xff; size as usize]);
        Ok(())
    }
    fn write(&mut self, id: &str, offset: u32, data: &[u8]) -> Result<(), FlashError> {
        self.step()?;
        let dest = self.staged.get_mut(id).ok_or(FlashError::Invalid)?;
        let start = offset as usize;
        let end = start.checked_add(data.len()).ok_or(FlashError::Invalid)?;
        if self.partial_write_at == Some(self.operations) {
            let n = data.len().div_ceil(2);
            dest.get_mut(start..start + n)
                .ok_or(FlashError::Invalid)?
                .copy_from_slice(&data[..n]);
            return Err(FlashError::Io);
        }
        dest.get_mut(start..end)
            .ok_or(FlashError::Invalid)?
            .copy_from_slice(data);
        Ok(())
    }
    fn read(&mut self, id: &str, offset: u32, out: &mut [u8]) -> Result<(), FlashError> {
        self.step()?;
        let src = self.staged.get(id).ok_or(FlashError::Invalid)?;
        let start = offset as usize;
        let end = start.checked_add(out.len()).ok_or(FlashError::Invalid)?;
        out.copy_from_slice(src.get(start..end).ok_or(FlashError::Invalid)?);
        if let Some(pos) = self.corrupt_read_at {
            if pos >= offset && (pos as usize) < end {
                out[(pos - offset) as usize] ^= 1;
            }
        }
        Ok(())
    }
    fn finish(&mut self, id: &str) -> Result<(), FlashError> {
        self.step()?;
        if self.staged.contains_key(id) {
            Ok(())
        } else {
            Err(FlashError::Invalid)
        }
    }
    fn activate(&mut self, sequence: u64, security_epoch: u32) -> Result<(), FlashError> {
        self.step()?;
        if self.staged.is_empty() || self.pending {
            return Err(FlashError::Invalid);
        }
        self.previous = self.active.clone();
        self.active.extend(self.staged.clone());
        self.pending = true;
        self.booted = false;
        self.candidate = Some((sequence, security_epoch));
        Ok(())
    }
    fn pending(&mut self) -> Result<Option<(u64, u32)>, FlashError> {
        self.step()?;
        Ok(if self.pending { self.candidate } else { None })
    }
    fn health(&mut self) -> Result<bool, FlashError> {
        self.step()?;
        Ok(self.pending && self.booted && self.healthy)
    }
    fn confirm(&mut self) -> Result<(), FlashError> {
        self.step()?;
        if !self.pending {
            return Err(FlashError::Invalid);
        }
        self.pending = false;
        self.confirmed = self.candidate.take();
        self.staged.clear();
        Ok(())
    }
    fn rollback(&mut self) -> Result<(), FlashError> {
        self.step()?;
        if !self.pending {
            return Err(FlashError::Invalid);
        }
        self.active = self.previous.clone();
        self.pending = false;
        self.candidate = None;
        self.staged.clear();
        Ok(())
    }
    fn discard(&mut self) -> Result<(), FlashError> {
        self.step()?;
        if self.pending {
            return Err(FlashError::Busy);
        }
        self.staged.clear();
        Ok(())
    }
}
