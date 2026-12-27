//! Fixed-size single-sheet profile. Only the I/O task sorts completed windows.

pub const N: usize = 256;
pub const FIELDS: [&str; 7] = [
    "gap_us",
    "step_us",
    "wamr_us",
    "imports",
    "scan_us",
    "publish_us",
    "between_us",
];

pub struct Window {
    rows: [[u32; FIELDS.len()]; N],
    used: usize,
    previous: Option<(u64, u32, u32)>,
    state: &'static str,
}

impl Window {
    pub const IDLE: Self = Self {
        rows: [[0; FIELDS.len()]; N],
        used: 0,
        previous: None,
        state: "idle",
    };

    pub fn start(&mut self) {
        self.used = 0;
        self.previous = None;
        self.state = "sampling";
    }

    pub fn state(&self) -> &'static str {
        self.state
    }

    /// One successful step of a single module. A missed sample, swap, or pause
    /// invalidates the window instead of silently biasing the distribution.
    pub fn record(&mut self, now: u64, layout: u32, step: Option<u32>, data: [u32; 6]) {
        if self.state != "sampling" {
            return;
        }
        let Some(step) = step else {
            self.state = "need-one-running-module";
            return;
        };
        let Some((last, version, prev)) = self.previous.replace((now, layout, step)) else {
            return;
        };
        if layout != version || step != prev.wrapping_add(1) {
            self.state = "interrupted";
            return;
        }
        let row = &mut self.rows[self.used];
        row[0] = now.saturating_sub(last).min(u32::MAX as u64) as u32;
        row[1..].copy_from_slice(&data);
        self.used += 1;
        if self.used == N {
            self.state = "ready";
        }
    }

    /// Nearest rank. Sort each column independently, only after sampling.
    /// No recursion or scratch array on the 4 KiB I/O task stack.
    pub fn summary(&mut self, column: usize) -> Option<[u32; 4]> {
        if self.used != N || column >= FIELDS.len() {
            return None;
        }
        for i in 1..N {
            let value = self.rows[i][column];
            let mut j = i;
            while j > 0 && self.rows[j - 1][column] > value {
                self.rows[j][column] = self.rows[j - 1][column];
                j -= 1;
            }
            self.rows[j][column] = value;
        }
        Some([0, N / 2 - 1, (95 * N).div_ceil(100) - 1, N - 1].map(|i| self.rows[i][column]))
    }

    pub fn elapsed_us(&self) -> u64 {
        self.rows[..self.used].iter().map(|r| u64::from(r[0])).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_window_has_exact_ranks_and_elapsed_time() {
        let mut w = Window::IDLE;
        w.start();
        for i in 0..=N as u32 {
            w.record(
                u64::from(i) * 1000,
                7,
                Some(i.wrapping_sub(1)),
                [257 - i; 6],
            );
        }
        assert_eq!(w.state(), "ready");
        assert_eq!(w.summary(1), Some([1, 128, 244, 256]));
        assert_eq!(w.summary(0), Some([1000; 4]));
        assert_eq!(w.elapsed_us(), 256000);
        w.start();
        assert_eq!(w.summary(1), None);
        assert_eq!(w.elapsed_us(), 0);
    }

    #[test]
    fn rejects_gaps_swaps_and_missing_steps() {
        for (layout, step) in [(2, Some(11)), (1, Some(12)), (1, None)] {
            let mut w = Window::IDLE;
            w.start();
            w.record(0, 1, Some(10), [0; 6]);
            w.record(1010, layout, step, [0; 6]);
            assert_ne!(w.state(), "sampling");
            assert_eq!(w.summary(0), None);
        }
    }
}
