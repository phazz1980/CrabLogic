//! Per-module watch lease shared by all transports. No time reads or locks in WAMR.
pub const LEASE_MS: u32 = 2000;

#[derive(Default, Clone, Copy)]
pub struct Watch {
    last: Option<u32>,
    pub ready: bool,
}

impl Watch {
    pub fn renew(&mut self, now: u32) {
        self.last = Some(now);
    }

    /// Called at publication. A lease alone is not a valid snapshot:
    /// wait for the first observed scan to complete successfully.
    pub fn advance(&mut self, now: u32, sampled: bool) -> bool {
        if self.last.is_some_and(|t| now.wrapping_sub(t) < LEASE_MS) {
            self.ready |= sampled;
            true
        } else {
            *self = Self::default();
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lease_survives_missed_polls_wrap_and_rearms_on_reconnect() {
        let mut watch = Watch::default();
        assert!(!watch.advance(0, false));
        watch.renew(u32::MAX - 99);
        assert!(watch.advance(0, false));
        assert!(!watch.ready);
        assert!(watch.advance(1, true));
        assert!(watch.ready);
        watch.renew(151);
        assert!(watch.advance(150 + LEASE_MS, false));
        assert!(watch.ready);
        assert!(!watch.advance(151 + LEASE_MS, true));
        assert!(!watch.ready);
        watch.renew(5000);
        assert!(watch.advance(5000, false));
        assert!(!watch.ready);
    }
}
