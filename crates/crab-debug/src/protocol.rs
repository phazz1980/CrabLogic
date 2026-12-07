//! Stats of the master firmware: cycle times, memory and flash wear, parsed from its text lines.

/// Cycle time figures of the board, decoded from `STATS`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    /// Scans since the previous report.
    pub cycles: u32,
    /// Time of the logic in the last scan, µs.
    pub last_us: u32,
    /// Longest logic time since start or reset, µs.
    pub max_us: u32,
    /// Average logic time since the previous report, µs.
    pub avg_us: u32,
    /// Longest time between two `loop()` starts (logic + debugging + system), µs.
    pub period_max_us: u32,
    pub free_heap: u32,
    /// Event messages the modules of the master lost on the internal bus (full queues); 0 for USB debugging.
    pub bus_lost: u32,
    pub sheets: Vec<SheetStats>,
    /// Last and longest pass of the background task (core 0), µs; none without one.
    pub background: Option<BackgroundStats>,
    /// Heap and stacks of the master firmware (its `stats` answer); none for USB debugging.
    pub memory: Option<MasterMemory>,
    /// Cycle timing of the master (`cycle` line of `list`); none for an older master.
    pub cycle: Option<CycleStats>,
}

/// `cycle period=<µs> steps=<n> gap=<µs> over=<n> late50=<n> late100=<n>` line of the master.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CycleStats {
    /// Target period between step starts, µs.
    pub period_us: u32,
    pub steps: u32,
    /// Longest pause between two step starts, µs.
    pub gap_us: u32,
    /// Steps that did not finish before the next start.
    pub over: u32,
    /// Steps started more than 50 / 100 µs late.
    pub late50: u32,
    pub late100: u32,
}

impl CycleStats {
    /// Reads the part of the line after `cycle `; unknown words are ignored.
    pub fn parse(rest: &str) -> Self {
        let mut c = CycleStats::default();
        for word in rest.split_whitespace() {
            let Some((key, value)) = word.split_once('=') else {
                continue;
            };
            let v = value.parse().unwrap_or(0);
            match key {
                "period" => c.period_us = v,
                "steps" => c.steps = v,
                "gap" => c.gap_us = v,
                "over" => c.over = v,
                "late50" => c.late50 = v,
                "late100" => c.late100 = v,
                _ => {}
            }
        }
        c
    }
}

/// Flash (NVS) wear figures of the master: `nvs writes=<total> hour=<last hour> used=<n> free=<n>`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NvsStats {
    /// Writes since power on.
    pub writes: u32,
    /// Writes in the last hour.
    pub hour: u32,
    /// Entries in use and free entries; `None` when the master does not tell.
    pub used: Option<u32>,
    pub free: Option<u32>,
}

/// Hourly writes above this are shown as a warning (flash wears out).
pub const NVS_HOUR_WARN: u32 = 60;

impl NvsStats {
    /// Reads one line of the `info` answer; `None` if it is not the `nvs` line.
    pub fn parse(line: &str) -> Option<Self> {
        let rest = line.trim().strip_prefix("nvs ")?;
        let mut s = NvsStats::default();
        let (mut got_writes, mut got_hour) = (false, false);
        for word in rest.split_whitespace() {
            let Some((key, value)) = word.split_once('=') else {
                continue;
            };
            let Ok(v) = value.parse::<u32>() else {
                continue;
            };
            match key {
                "writes" => (s.writes, got_writes) = (v, true),
                "hour" => (s.hour, got_hour) = (v, true),
                "used" => s.used = Some(v),
                "free" => s.free = Some(v),
                _ => {}
            }
        }
        (got_writes && got_hour).then_some(s)
    }

    /// Too many writes in the last hour.
    pub fn too_frequent(&self) -> bool {
        self.hour > NVS_HOUR_WARN
    }
}

/// Memory figures the master reports in `stats`: what is left of the heap and of each stack.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MasterMemory {
    /// Largest free block of the heap, bytes.
    pub largest: u32,
    /// Least free heap since the start, bytes.
    pub min_free: u32,
    /// Stack never used since the start, bytes, per task (`loop`, `hardware`, `wdt`, modules).
    pub stacks: Vec<(String, u32)>,
    pub modules: Vec<ModuleMemory>,
}

/// What one module of the master takes from the heap.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleMemory {
    pub name: String,
    /// WASM memory of the module, bytes.
    pub mem: u32,
    /// Code compiled by wasm3, bytes.
    pub code: u32,
    /// The module itself, bytes.
    pub wasm: u32,
    /// `mode=` of the Rust master: `Some(true)` for an accelerated (AOT) module, `Some(false)` for
    /// one run by the interpreter; `None` for a master that does not tell (the C++ one).
    pub accelerated: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackgroundStats {
    pub last_us: u32,
    pub max_us: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SheetStats {
    pub sheet: u32,
    pub last_us: u32,
    pub max_us: u32,
}

#[cfg(test)]
mod tests {
    #[test]
    fn cycle_line_parses_and_ignores_unknown_words() {
        let c = super::CycleStats::parse(
            "period=1000 steps=12 gap=1090 over=1 late50=4 late100=2 x=9 junk",
        );
        assert_eq!(
            (c.period_us, c.steps, c.gap_us, c.over, c.late50, c.late100),
            (1000, 12, 1090, 1, 4, 2)
        );
        assert_eq!(
            super::CycleStats::parse("period=bad"),
            super::CycleStats::default()
        );
    }
}

#[cfg(test)]
mod nvs_tests {
    use super::*;

    #[test]
    fn parses_nvs_line() {
        let s = NvsStats::parse("nvs writes=12 hour=3 used=50 free=450").unwrap();
        assert_eq!(
            (s.writes, s.hour, s.used, s.free),
            (12, 3, Some(50), Some(450))
        );
        assert!(!s.too_frequent());
        let s = NvsStats::parse("nvs writes=500 hour=61").unwrap();
        assert_eq!((s.used, s.free), (None, None));
        assert!(s.too_frequent());
        assert!(NvsStats::parse("crabmod=1/2").is_none());
        assert!(NvsStats::parse("nvs writes=x hour=1").is_none());
    }
}
