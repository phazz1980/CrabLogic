//! One-way admission barrier for an update/shutdown. Closing the gate
//! rejects new operations; a proof of drain is possible only after all
//! already admitted operations have returned. It never reopens in this
//! boot: failure must not restart the old modules behind the coordinator.
use core::sync::atomic::{AtomicUsize, Ordering};

const CLOSED: usize = 1 << (usize::BITS - 1);
pub struct Gate(AtomicUsize);
pub struct Admission<'a>(&'a Gate);

impl Gate {
    pub const fn new() -> Self {
        Self(AtomicUsize::new(0))
    }
    pub fn enter(&self) -> Option<Admission<'_>> {
        let mut state = self.0.load(Ordering::Acquire);
        loop {
            if state & CLOSED != 0 || state == CLOSED - 1 {
                return None;
            }
            match self.0.compare_exchange_weak(
                state,
                state + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Admission(self)),
                Err(actual) => state = actual,
            }
        }
    }
    pub fn close(&self) {
        self.0.fetch_or(CLOSED, Ordering::AcqRel);
    }
    pub fn closed(&self) -> bool {
        self.0.load(Ordering::Acquire) & CLOSED != 0
    }
    pub fn drained(&self) -> bool {
        self.0.load(Ordering::Acquire) == CLOSED
    }
}
impl Default for Gate {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for Admission<'_> {
    fn drop(&mut self) {
        self.0 .0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Exclusive bounded management network lease. A held but expired lease
/// still rejects module configuration changes until the owner releases it.
/// One atomic timestamp avoids a torn flag/start observation in the worker.
pub struct ManagementLease(core::sync::atomic::AtomicU32);
pub struct ManagementGuard<'a>(&'a ManagementLease);
impl ManagementLease {
    pub const MAX_MS: u32 = 300_000;
    const EXPIRED: u32 = u32::MAX;
    pub const fn new() -> Self {
        Self(core::sync::atomic::AtomicU32::new(0))
    }
    pub fn acquire(&self, now: u32, initial_link_ready: bool) -> Option<ManagementGuard<'_>> {
        if !initial_link_ready {
            return None;
        }
        let encoded = now.saturating_add(1).min(Self::EXPIRED - 1);
        self.0
            .compare_exchange(0, encoded, Ordering::AcqRel, Ordering::Acquire)
            .ok()?;
        Some(ManagementGuard(self))
    }
    pub fn held(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }
    pub fn active(&self, now: u32) -> bool {
        let encoded = self.0.load(Ordering::Acquire);
        if encoded == 0 || encoded == Self::EXPIRED {
            return false;
        }
        if now.wrapping_sub(encoded - 1) <= Self::MAX_MS {
            return true;
        }
        let _ =
            self.0
                .compare_exchange(encoded, Self::EXPIRED, Ordering::AcqRel, Ordering::Acquire);
        false
    }
}
impl Default for ManagementLease {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for ManagementGuard<'_> {
    fn drop(&mut self) {
        self.0 .0.store(0, Ordering::Release);
    }
}
impl ManagementGuard<'_> {
    pub fn active(&self, now: u32) -> bool {
        self.0.active(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn management_lease_bounded_exclusive_and_wrap_safe() {
        let lease = ManagementLease::new();
        assert!(lease.acquire(1, false).is_none());
        let start = u32::MAX - 1000;
        let guard = lease.acquire(start, true).unwrap();
        assert!(lease.acquire(start, true).is_none());
        assert!(guard.active(start.wrapping_add(10_001)));
        assert!(guard.active(start.wrapping_add(ManagementLease::MAX_MS)));
        assert!(!guard.active(start.wrapping_add(ManagementLease::MAX_MS + 1)));
        assert!(!guard.active(start));
        assert!(lease.held());
        drop(guard);
        assert!(!lease.held());
        assert!(!lease.active(start));
        let g = lease.acquire(u32::MAX, true).unwrap();
        assert!(g.active(0));
    }
    #[test]
    fn close_rejects_new_work_and_waits_for_every_admitted_op() {
        let gate = Gate::new();
        assert!(!gate.drained());
        let first = gate.enter().unwrap();
        let second = gate.enter().unwrap();
        gate.close();
        assert!(gate.closed());
        assert!(gate.enter().is_none());
        assert!(!gate.drained());
        drop(first);
        assert!(!gate.drained());
        gate.close();
        drop(second);
        assert!(gate.drained());
        assert!(gate.enter().is_none());
    }
    #[test]
    fn concurrent_admission_cannot_appear_after_drain() {
        let gate = Gate::new();
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                while let Some(admission) = gate.enter() {
                    std::thread::yield_now();
                    drop(admission);
                }
            });
            gate.close();
            while !gate.drained() {
                std::thread::yield_now();
            }
            for _ in 0..100 {
                assert!(gate.enter().is_none());
            }
            worker.join().unwrap();
        });
    }
}
