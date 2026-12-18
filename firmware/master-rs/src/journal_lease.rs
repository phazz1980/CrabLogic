//! An opt-in diagnostic capture expires even if the editor disappears.

const LEASE_MS: u32 = 3_000;

/// Zero is reserved for a closed window. The counter wraps without shortening a live lease.
pub fn active(now: u32, last_refresh: u32) -> bool {
    last_refresh != 0 && now.wrapping_sub(last_refresh) < LEASE_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_expired_and_wrapping_leases() {
        assert!(!active(1, 0));
        assert!(active(3_000, 1));
        assert!(!active(3_001, 1));
        assert!(active(1, u32::MAX));
        assert!(!active(3_001, u32::MAX));
    }
}
