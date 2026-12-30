//! NST1001 pulse-output temperature sensor. The master PCNT counts every
//! falling edge. The WASM driver only reads snapshots and validates frame gaps:
//! no bit-banging, reset pulse, delay or waiting for the conversion.
//!
//! Datasheet Rev 1.12: N=1..3201, temperature=(N-801)/16 °C,
//! pulse period 5..11 us, conversion 16..35 ms, frame 32..70 ms.

#![cfg_attr(not(test), no_std)]

const MAX_COUNT: u32 = 3201;
const MIN_PULSE_US: u32 = 5;
const MAX_PULSE_US: u32 = 11;
const MAX_DATA_US: u32 = 35_000;
const MIN_FRAME_US: u32 = 32_000;
const MAX_FRAME_US: u32 = 70_000;
// Bound the whole interval between reads (including any preemption inside
// the read), not just nominal dt_ms. With a 16 ms guaranteed conversion gap,
// 4 ms to see the last pulse + 5 ms quiet + 4 ms to observe quiet leaves >3 ms
// before a new burst. A late observation invalidates the entire frame.
const MAX_SAMPLE_US: u32 = 4_000;
const QUIET_US: u32 = 5_000;
// The last pulse of a frame can be followed by up to 70 ms of silence.
const SILENCE_TIMEOUT_US: u32 = 100_000;
// Different burst lengths can shift accepted end-of-frame times by up to
// 35 ms relative to first-pulse cadence. Allow margin beyond 70+35 ms.
const VALID_TIMEOUT_US: u32 = 125_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
enum Fault {
    // 0=valid, 1=initial sync (defined in the glue).
    NoPcnt = 2,
    NoCounter = 3,
    LateScan = 4,
    BadFrame = 5,
    NoReading = 6,
    CounterRead = 7,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Event {
    None,
    Good(u32),
    Fault(Fault),
}

fn temp(count: u32) -> f32 {
    // Exactly representable units of 1/16 °C, no f64 conversion.
    (count as i32 - 801) as f32 * 0.0625
}

/// Time bounds of a pulse based on two monotonic samples, with wrapping
/// micros() arithmetic. Every observation interval must be short, so these
/// bounds are at most MAX_SAMPLE_US wide.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    lo: u32,
    hi: u32,
}

impl Bounds {
    /// Is the duration between two uncertain timestamps consistent with the
    /// requested range? If the sample brackets overlap the lower bound is 0.
    fn plausible(self, later: Self, min: u32, max: u32) -> bool {
        let upper = later.hi.wrapping_sub(self.lo);
        let lower = later
            .lo
            .wrapping_sub(self.lo)
            .saturating_sub(self.hi.wrapping_sub(self.lo));
        upper >= min && lower <= max
    }
}

#[derive(Clone, Copy, Debug)]
struct Sample {
    before: u32,
    after: u32,
    count: u32,
}

#[derive(Clone, Copy, Debug)]
struct Burst {
    count: u32,
    first: Bounds,
    last: Bounds,
}

impl Burst {
    fn plausible(self) -> bool {
        if !(1..=MAX_COUNT).contains(&self.count) {
            return false;
        }
        let gaps = self.count - 1;
        self.first.plausible(
            self.last,
            gaps * MIN_PULSE_US,
            (gaps * MAX_PULSE_US).min(MAX_DATA_US),
        )
    }
}

struct Decoder {
    prev: Option<Sample>,
    last_change: u32,
    synced: bool,
    burst: Option<Burst>,
    // First pulse of the previous complete plausible burst. Require two
    // complete frames with a plausible start-to-start interval before ok.
    prior_start: Option<Bounds>,
    last_good: Option<u32>,
}

impl Decoder {
    const fn new() -> Self {
        Self {
            prev: None,
            last_change: 0,
            synced: false,
            burst: None,
            prior_start: None,
            last_good: None,
        }
    }

    fn reseed(&mut self, now: Sample) {
        *self = Self::new();
        self.prev = Some(now);
        self.last_change = now.after;
    }

    fn reject(&mut self, now: Sample, reason: Fault) -> Event {
        self.reseed(now);
        Event::Fault(reason)
    }

    fn observe(&mut self, before: u32, count: i32, after: u32, dt_ms: i32) -> Event {
        // Count values are signed wrapping. Reject negatives (including
        // in-band host errors); glue clears the owned counter and resyncs.
        if count < 0 {
            *self = Self::new();
            return Event::Fault(Fault::CounterRead);
        }
        let now = Sample {
            before,
            after,
            count: count as u32,
        };
        // dt_ms additionally catches a gap comparable to the entire wrapping
        // period of the 32-bit micros() clock. The exact short interval
        // check below includes all work before/after this driver ran.
        if !(0..=4).contains(&dt_ms) || after.wrapping_sub(before) > MAX_SAMPLE_US {
            return self.reject(now, Fault::LateScan);
        }
        let Some(prev) = self.prev.replace(now) else {
            self.last_change = after;
            return Event::None;
        };
        let interval = after.wrapping_sub(prev.before);
        if interval > MAX_SAMPLE_US {
            return self.reject(now, Fault::LateScan);
        }
        let Some(delta) = now.count.checked_sub(prev.count) else {
            // Counter reset/wrap or a failed register read. Discard partial
            // data; never treat it as a valid temperature.
            return self.reject(now, Fault::CounterRead);
        };
        if delta > interval / MIN_PULSE_US + 1 {
            return self.reject(now, Fault::BadFrame);
        }
        if delta != 0 {
            self.last_change = after;
            if self.synced {
                let edge = Bounds {
                    lo: prev.before,
                    hi: after,
                };
                let burst = self.burst.get_or_insert(Burst {
                    count: 0,
                    first: edge,
                    last: edge,
                });
                burst.count += delta;
                burst.last = edge;
                if burst.count > MAX_COUNT
                    || after.wrapping_sub(burst.first.lo) > MAX_DATA_US + MAX_SAMPLE_US * 2
                {
                    return self.reject(now, Fault::BadFrame);
                }
            }
        } else if before.wrapping_sub(self.last_change) >= QUIET_US {
            // The first complete quiet interval synchronizes the receiver.
            // Anything seen since init / a bad sample could have been partial.
            self.synced = true;
            if let Some(burst) = self.burst.take() {
                if !burst.plausible() {
                    self.prior_start = None;
                    self.last_good = None;
                    return Event::Fault(Fault::BadFrame);
                }
                let previous = self.prior_start.replace(burst.first);
                if let Some(previous) = previous {
                    if !previous.plausible(burst.first, MIN_FRAME_US, MAX_FRAME_US) {
                        // This complete burst can be the first candidate of
                        // a fresh sequence; don't publish it yet.
                        self.last_good = None;
                        return Event::Fault(Fault::BadFrame);
                    }
                    self.last_good = Some(after);
                    return Event::Good(burst.count);
                }
            }
        }
        if after.wrapping_sub(self.last_change) >= SILENCE_TIMEOUT_US {
            self.prior_start = None;
            self.last_good = None;
            return Event::Fault(Fault::NoReading);
        }
        if self
            .last_good
            .is_some_and(|last| after.wrapping_sub(last) >= VALID_TIMEOUT_US)
        {
            return self.reject(now, Fault::NoReading);
        }
        Event::None
    }
}

#[cfg(target_arch = "wasm32")]
mod glue {
    use super::*;

    #[link(wasm_import_module = "crab")]
    extern "C" {
        fn param_i(index: i32) -> i32;
        fn output_i(index: i32, value: i32);
        fn output_f(index: i32, value: f32);
    }

    #[link(wasm_import_module = "bus")]
    extern "C" {
        fn micros() -> i32;
        fn count_kind() -> i32;
        fn count_open(pin_a: i32, pin_b: i32, mode: i32, filter_us: i32) -> i32;
        fn count_read(n: i32) -> i32;
        fn count_clear(n: i32) -> i32;
    }

    const P_PIN: i32 = 0;
    const O_TEMP: i32 = 0;
    const O_OK: i32 = 1;
    const O_NEW: i32 = 2;
    const O_ERROR: i32 = 3;
    const WAITING: i32 = 1;
    const HARDWARE_PCNT: i32 = 1;
    const FALLING: i32 = 1;
    // The sensor's shortest specified low level is 1.3 us. Use the existing
    // PCNT 1 us glitch filter, not a software filter or edge-time interrupt.
    const FILTER_US: i32 = 1;

    static mut DECODER: Decoder = Decoder::new();
    static mut COUNTER: i32 = -1;
    static mut NEW: bool = false;
    static mut ERROR: i32 = WAITING;

    // Output only on a status change. The temperature stays at its last
    // accepted value on any fault; ok is true exactly when error==0.
    unsafe fn status(error: i32) {
        if ERROR != error {
            ERROR = error;
            output_i(O_ERROR, error);
            output_i(O_OK, i32::from(error == 0));
        }
    }

    #[no_mangle]
    pub extern "C" fn init() {
        unsafe {
            DECODER = Decoder::new();
            COUNTER = -1;
            NEW = false;
            ERROR = WAITING;
            output_f(O_TEMP, 0.0);
            output_i(O_OK, 0);
            output_i(O_NEW, 0);
            output_i(O_ERROR, WAITING);
            if count_kind() != HARDWARE_PCNT {
                // ESP32-C3 GPIO ISR counting is not guaranteed at 189 kHz.
                status(Fault::NoPcnt as i32);
                return;
            }
            // One exclusive input pin, one hardware unit. Allocation is
            // deliberately only at init, never inside the logic scan.
            COUNTER = count_open(param_i(P_PIN), -1, FALLING, FILTER_US);
            if COUNTER < 0 {
                status(Fault::NoCounter as i32);
            }
        }
    }

    #[no_mangle]
    pub extern "C" fn step(dt_ms: i32) {
        unsafe {
            if NEW {
                NEW = false;
                output_i(O_NEW, 0);
            }
            if COUNTER < 0 {
                return;
            }
            let before = micros() as u32;
            let count = count_read(COUNTER);
            let after = micros() as u32;
            let decoder = &mut *core::ptr::addr_of_mut!(DECODER);
            let event = decoder.observe(before, count, after, dt_ms);
            if count < 0 {
                // An in-band negative value may also be signed wrap. Clear
                // only our counter, and never trust that partial frame.
                count_clear(COUNTER);
            }
            match event {
                Event::None => {}
                Event::Good(n) => {
                    output_f(O_TEMP, temp(n));
                    status(0);
                    output_i(O_NEW, 1);
                    NEW = true;
                }
                Event::Fault(reason) => status(reason as i32),
            }
        }
    }

    #[panic_handler]
    fn panic(_: &core::panic::PanicInfo) -> ! {
        loop {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Harness {
        decoder: Decoder,
        now: u32,
        count: i32,
        good: Vec<u32>,
        faults: Vec<Fault>,
    }

    impl Harness {
        fn new(start: u32) -> Self {
            Self {
                decoder: Decoder::new(),
                now: start,
                count: 0,
                good: Vec::new(),
                faults: Vec::new(),
            }
        }

        fn sample(&mut self, at: u32, dc: i32) {
            self.count += dc;
            let dt = at.wrapping_sub(self.now).div_ceil(1000) as i32;
            self.now = at;
            match self
                .decoder
                .observe(at, self.count, at.wrapping_add(10), dt)
            {
                Event::Good(n) => self.good.push(n),
                Event::Fault(reason) => self.faults.push(reason),
                Event::None => {}
            }
        }

        /// Feed an exact pulse train with arbitrary polling phase. All
        /// timestamps passed to Decoder use wrapping microseconds.
        fn frames(
            &mut self,
            start: u32,
            period: u32,
            counts: &[u32],
            pulse: u32,
            end: u32,
            step: u32,
        ) {
            let mut last = 0;
            let mut at = 0;
            while at <= end {
                let mut n = 0;
                for (i, &count) in counts.iter().enumerate() {
                    let first = 17_331 + i as u32 * period;
                    if at >= first {
                        n += ((at - first) / pulse + 1).min(count);
                    }
                }
                self.sample(start.wrapping_add(at), (n - last) as i32);
                last = n;
                at += step;
            }
        }
    }

    #[test]
    fn status_codes_match_block_contract() {
        assert_eq!(Fault::NoPcnt as i32, 2);
        assert_eq!(Fault::NoCounter as i32, 3);
        assert_eq!(Fault::LateScan as i32, 4);
        assert_eq!(Fault::BadFrame as i32, 5);
        assert_eq!(Fault::NoReading as i32, 6);
        assert_eq!(Fault::CounterRead as i32, 7);
    }

    #[test]
    fn valid_reading_times_out_when_sensor_stops() {
        let mut h = Harness::new(0);
        h.frames(0, 50_000, &[801, 801], 8, 205_000, 1000);
        assert_eq!(h.good, [801]);
        assert!(h.faults.contains(&Fault::NoReading));
    }

    #[test]
    fn formula_at_extremes_and_fractional_resolution() {
        assert_eq!(temp(1), -50.0);
        assert_eq!(temp(801), 0.0);
        assert_eq!(temp(802), 0.0625);
        assert_eq!(temp(3201), 150.0);
    }

    #[test]
    fn complete_min_max_and_zero_frames_with_hardware_counting() {
        let mut h = Harness::new(0);
        h.frames(0, 50_000, &[1, 3201, 801, 802], 8, 205_000, 1000);
        // Initial frame only establishes cadence; even a 1-pulse frame is
        // detected by the hardware counter without sampling its level.
        assert_eq!(h.good, [3201, 801, 802]);
        assert!(h.faults.is_empty(), "{:?}", h.faults);

        let mut h = Harness::new(0);
        h.frames(0, 32_000, &[801, 1, 1, 1], 5, 135_000, 2000);
        assert_eq!(h.good, [1, 1, 1]);
        assert!(h.faults.is_empty(), "{:?}", h.faults);
    }

    #[test]
    fn micros_wrap_and_slowest_allowed_observation_window() {
        let start = u32::MAX - 20_000;
        let mut h = Harness::new(start);
        h.frames(start, 70_000, &[3201, 3201, 1], 10, 205_000, 3900);
        assert_eq!(h.good, [3201, 1]);
        assert!(h.faults.is_empty(), "{:?}", h.faults);
    }

    #[test]
    fn starts_mid_burst_and_discards_partial_before_sync() {
        let mut h = Harness::new(0);
        h.sample(0, 100); // already in the first burst at module start
        h.sample(1000, 100);
        for at in (2000..=10_000).step_by(1000) {
            h.sample(at, 0);
        }
        assert!(h.good.is_empty());
        // The next two valid one-pulse frames are 50ms apart.
        for at in (11_000..=110_000).step_by(1000) {
            h.sample(at, i32::from(at == 40_000 || at == 90_000));
        }
        assert_eq!(h.good, [1]);
    }

    #[test]
    fn late_sample_discards_frame_and_requires_fresh_cadence() {
        let mut h = Harness::new(0);
        for at in (0..=110_000).step_by(1000) {
            h.sample(at, i32::from(at == 20_000 || at == 70_000));
        }
        assert_eq!(h.good, [1]);
        h.sample(120_000, 17); // no information about quiet gaps
        assert_eq!(h.faults.last(), Some(&Fault::LateScan));
        for at in (121_000..=235_000).step_by(1000) {
            h.sample(
                at,
                i32::from(at == 130_000 || at == 180_000 || at == 230_000),
            );
        }
        assert_eq!(h.good, [1, 1]);
    }

    #[test]
    fn long_counter_read_and_long_dt_fail_even_if_counts_look_good() {
        let mut d = Decoder::new();
        assert_eq!(d.observe(0, 0, 10, 1), Event::None);
        assert_eq!(d.observe(1000, 1, 6000, 1), Event::Fault(Fault::LateScan));
        assert_eq!(
            d.observe(7000, 1, 7010, 5000),
            Event::Fault(Fault::LateScan)
        );
    }

    #[test]
    fn silent_invalid_or_overflowed_counts_never_produce_a_temperature() {
        let mut h = Harness::new(0);
        h.frames(0, 50_000, &[0, 0, 0], 8, 200_000, 1000);
        assert!(h.good.is_empty());
        assert!(h.faults.contains(&Fault::NoReading));

        let mut h = Harness::new(0);
        h.frames(0, 50_000, &[3202, 3202], 8, 130_000, 1000);
        assert!(h.good.is_empty());
        assert!(h.faults.contains(&Fault::BadFrame));

        let mut d = Decoder::new();
        assert_eq!(d.observe(0, 0, 10, 1), Event::None);
        assert_eq!(
            d.observe(1000, -1, 1010, 1),
            Event::Fault(Fault::CounterRead)
        );
        assert_eq!(d.observe(2000, 0, 2010, 1), Event::None);
        assert_eq!(d.observe(3000, 300, 3010, 1), Event::Fault(Fault::BadFrame));
    }

    #[test]
    fn timing_rules_reject_impossible_pulse_span_and_frame_cadence() {
        let mut h = Harness::new(0);
        h.frames(0, 50_000, &[801, 801], 20, 120_000, 1000);
        assert!(h.good.is_empty());
        assert!(h.faults.contains(&Fault::BadFrame));

        let mut h = Harness::new(0);
        h.frames(0, 20_000, &[1, 1, 1, 1], 8, 100_000, 1000);
        assert!(h.good.is_empty());
        assert!(h.faults.contains(&Fault::BadFrame));
    }
}
