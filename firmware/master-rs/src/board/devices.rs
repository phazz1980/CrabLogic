//! The hardware of the ESP32-C3 or the classic ESP32 as modules see it: digital, analog and PWM pins,
//! the clock, driver buses and the network; the imports not done yet answer 0.

use super::analog;
use super::bus::Bus;
use super::{eth, modbus, mqtt, net, pcf, reboot, retain, sparkplug, uart, web};
use crab_kernel::abi::id;
use crab_kernel::host::{Devices, Mem, Val};
use crab_kernel::lease::{Fault, Hal, PinUse};
use esp_idf_svc::sys;
use std::sync::atomic::{AtomicU32, Ordering};

#[cfg(all(chip = "esp32c6", not(feature = "zigbee-rs")))]
extern "C" {
    fn crab_zigbee_call(command: i32, value: i32, sensor_mask: i32, bounds: i32) -> i32;
    fn crab_zigbee_close_pairing();
}

#[cfg(chip = "esp32c6")]
fn zigbee_call(command: i32, value: i32, sensor_mask: i32, bounds: i32) -> i32 {
    static HAS_PARTITIONS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let ready = *HAS_PARTITIONS.get_or_init(|| {
        [c"zb_storage", c"zb_fct"].into_iter().all(|name| {
            // SAFETY: the partition names are valid nul-terminated strings.
            !unsafe {
                sys::esp_partition_find_first(
                    sys::esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
                    sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_ANY,
                    name.as_ptr(),
                )
            }
            .is_null()
        })
    });
    if !ready {
        return if command == 3 {
            sys::ESP_ERR_NOT_FOUND as i32
        } else {
            0
        };
    }
    #[cfg(feature = "zigbee-rs")]
    {
        super::zigbee_rs::call(command, value, sensor_mask, bounds)
    }
    #[cfg(not(feature = "zigbee-rs"))]
    // SAFETY: the shim accepts integers and communicates with the Zigbee task by atomics.
    unsafe {
        crab_zigbee_call(command, value, sensor_mask, bounds)
    }
}

/// Pins a module may drive on the C3: 11–17 are the SPI flash, 18–19 the USB console.
#[cfg(chip = "esp32c3")]
fn usable(pin: u8) -> bool {
    matches!(pin, 0..=10 | 20 | 21)
}

/// Pins a module may read on the C3: the same as it may drive.
#[cfg(chip = "esp32c3")]
fn readable(pin: u8) -> bool {
    usable(pin)
}

#[cfg(chip = "esp32c6")]
fn usable(pin: u8) -> bool {
    matches!(pin, 0..=11 | 14..=23)
}

#[cfg(chip = "esp32c6")]
fn readable(pin: u8) -> bool {
    usable(pin)
}

/// Pins a module may drive on the ESP32: 1 and 3 are the console (UART0), 6–11 the SPI flash,
/// 34–39 are inputs only.
#[cfg(chip = "esp32")]
fn usable(pin: u8) -> bool {
    matches!(pin, 0 | 2 | 4 | 5 | 12..=19 | 21..=23 | 25..=27 | 32 | 33)
}

/// Pins a module may read on the ESP32: the outputs and the input-only 34–39.
#[cfg(chip = "esp32")]
fn readable(pin: u8) -> bool {
    usable(pin) || (34..=39).contains(&pin)
}

/// Pins a module may drive on the ESP32-S3: 19–20 are USB, 26–32 SPI flash, 33–37 octal PSRAM.
#[cfg(chip = "esp32s3")]
fn usable(pin: u8) -> bool {
    matches!(pin, 0..=18 | 21 | 38..=48)
}

/// Pins a module may read on the ESP32-S3: the same as it may drive.
#[cfg(chip = "esp32s3")]
fn readable(pin: u8) -> bool {
    usable(pin)
}

/// Pins already set up as outputs, bit per pin: the setup is done once, not at every write.
/// `gpio_reset_pin` logs a line to the console (on the ESP32 the same UART0 the protocol uses) and
/// takes milliseconds; at every write it made a blink step 5 ms long.
/// Two words: the ESP32 has no 64-bit atomics.
static OUTPUTS: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

#[link_section = ".iram1.crab_write_pin"]
fn write_pin(pin: u8, high: bool) {
    if !usable(pin) {
        return;
    }
    let (word, bit) = (&OUTPUTS[usize::from(pin / 32)], 1u32 << (pin % 32));
    // SAFETY: the pin number was checked; the calls only change this pin.
    unsafe {
        if word.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
            // Some ESP32/ESP32-S3 pins (12–15 / 39–42 are JTAG) boot with another function: take them
            // as GPIO (a DAC channel on the classic ESP32 is freed first).
            #[cfg(chip = "esp32")]
            analog::dac_release(pin);
            #[cfg(any(chip = "esp32", chip = "esp32s3"))]
            sys::gpio_reset_pin(pin as i32);
            sys::gpio_set_direction(pin as i32, sys::gpio_mode_t_GPIO_MODE_OUTPUT);
        }
        sys::gpio_set_level(pin as i32, high as u32);
    }
}

/// Pins already set up as inputs (bit per pin), as for [`OUTPUTS`].
static INPUTS: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

/// Bit 8 of the pin number of `gpio_read` asks for the internal pull-up.
const PULLUP: i32 = 0x100;

/// Level of `pin`; the first read sets it up as an input (with the pull-up if asked), unless a
/// module drives it: then the level it is driven to is read, as `digitalRead` does.
#[link_section = ".iram1.crab_read_pin"]
fn read_pin(pin: u8, pullup: bool) -> i32 {
    if !readable(pin) {
        return 0;
    }
    let (word, bit) = (usize::from(pin / 32), 1u32 << (pin % 32));
    let output = OUTPUTS[word].load(Ordering::Relaxed) & bit != 0;
    // SAFETY: the pin number was checked; the calls only change this pin.
    unsafe {
        if !output && INPUTS[word].fetch_or(bit, Ordering::Relaxed) & bit == 0 {
            #[cfg(any(chip = "esp32", chip = "esp32s3"))]
            sys::gpio_reset_pin(pin as i32);
            sys::gpio_set_direction(pin as i32, sys::gpio_mode_t_GPIO_MODE_INPUT);
            let pull = if pullup {
                sys::gpio_pull_mode_t_GPIO_PULLUP_ONLY
            } else {
                sys::gpio_pull_mode_t_GPIO_FLOATING
            };
            sys::gpio_set_pull_mode(pin as i32, pull);
        }
        sys::gpio_get_level(pin as i32)
    }
}

/// The pin is set up again at the next write (a driver block reconfigured it through `crab.bus`).
pub fn forget_output(pin: i32) {
    if (0..64).contains(&pin) {
        OUTPUTS[pin as usize / 32].fetch_and(!(1u32 << (pin % 32)), Ordering::Relaxed);
        INPUTS[pin as usize / 32].fetch_and(!(1u32 << (pin % 32)), Ordering::Relaxed);
    }
}

#[link_section = ".iram1.crab_millis"]
pub fn millis() -> i32 {
    // SAFETY: no arguments, no state.
    (unsafe { sys::esp_timer_get_time() } / 1000) as i32
}

/// Time since boot that does not wrap (`millis` is the 32-bit clock modules see).
pub fn uptime_ms() -> u64 {
    // SAFETY: no arguments, no state.
    (unsafe { sys::esp_timer_get_time() } / 1000) as u64
}

/// The levels the pins are driven to (GPIO_OUT_REG), bit per pin: what an output is set to,
/// whatever is connected to it. On the ESP32 only pins 0–31 (32 and 33 are in GPIO_OUT1_REG).
pub fn out_register() -> u32 {
    #[cfg(any(chip = "esp32c3", chip = "esp32s3"))]
    const GPIO_OUT_REG: *const u32 = 0x6000_4004 as *const u32;
    #[cfg(chip = "esp32c6")]
    const GPIO_OUT_REG: *const u32 = 0x6009_1004 as *const u32;
    #[cfg(chip = "esp32")]
    const GPIO_OUT_REG: *const u32 = 0x3FF4_4004 as *const u32;
    // SAFETY: a readable register of the chip; reading has no side effects.
    unsafe { GPIO_OUT_REG.read_volatile() }
}

/// Puts outputs into their safe state when a lease ends.
#[derive(Debug, Clone, Copy, Default)]
pub struct BoardHal;

impl Hal for BoardHal {
    fn safe(&self, pin: u8, use_: PinUse, fault: Fault) {
        if use_ == PinUse::Dac {
            // 0 V or the set value; the channel stays set up and driven.
            #[cfg(chip = "esp32")]
            analog::dac_write(
                pin,
                match fault {
                    Fault::Value(code) => code,
                    _ => 0,
                },
            );
            return;
        }
        let high = fault == Fault::High;
        if use_ == PinUse::Pwm && analog::pwm_safe(pin, high) {
            return;
        }
        write_pin(pin, high);
    }

    fn leased(&self, pin: u8, use_: PinUse, fault: Fault) {
        super::watchdog::leased(pin, use_, fault);
    }

    fn ended(&self, pin: u8) {
        super::watchdog::ended(pin);
    }
}

/// The devices of one module: its claims and open buses (`crab.bus`) live and die with it.
#[derive(Debug, Default)]
pub struct BoardDevices {
    bus: Bus,
    sparkplug_owner: u32,
    #[cfg(chip = "esp32c6")]
    owns_zigbee_window: bool,
}

impl Drop for BoardDevices {
    fn drop(&mut self) {
        sparkplug::release(&mut self.sparkplug_owner);
        #[cfg(chip = "esp32c6")]
        self.stop_zigbee_pairing();
    }
}

impl Devices for BoardDevices {
    type Hal = BoardHal;

    fn hal(&self) -> BoardHal {
        BoardHal
    }

    // The frequent calls in IRAM with the step: from flash their speed depended on how a build
    // happened to lay code out in the small flash cache (2x on the ESP32). The rest (19 KB with
    // everything inlined) stays in flash.
    #[link_section = ".iram1.crab_devices_call"]
    fn call(&mut self, import: usize, args: &[Val], mem: Mem<'_>) -> Option<Val> {
        let a = |i: usize| args.get(i).map_or(0, |v| v.i());
        match import {
            id::GPIO_WRITE => {
                write_pin((a(0) & 0xFF) as u8, a(1) != 0);
                None
            }
            id::GPIO_READ => Some(Val::I32(read_pin((a(0) & 0xFF) as u8, a(0) & PULLUP != 0))),
            id::MILLIS => Some(Val::I32(millis())),
            _ => self.call_rest(import, args, mem),
        }
    }
    fn fault(&mut self) {
        self.bus.release_outputs();
        sparkplug::release(&mut self.sparkplug_owner);
        #[cfg(chip = "esp32c6")]
        self.stop_zigbee_pairing();
    }
}

impl BoardDevices {
    #[cfg(chip = "esp32c6")]
    fn stop_zigbee_pairing(&mut self) {
        if std::mem::take(&mut self.owns_zigbee_window) {
            #[cfg(feature = "zigbee-rs")]
            super::zigbee_rs::close_pairing();
            #[cfg(not(feature = "zigbee-rs"))]
            // SAFETY: the shim only closes the window under its lock; it does not call the SDK.
            unsafe { crab_zigbee_close_pairing() };
        }
    }

    /// The calls of [`Devices::call`] that are not on its fast path.
    #[inline(never)]
    fn call_rest(&mut self, import: usize, args: &[Val], mem: Mem<'_>) -> Option<Val> {
        let a = |i: usize| args.get(i).map_or(0, |v| v.i());
        match import {
            id::ADC_READ => {
                let pin = (a(0) & 0xFF) as u8;
                Some(Val::I32(if readable(pin) {
                    analog::adc_read(pin)
                } else {
                    0
                }))
            }
            id::PWM_WRITE => {
                let pin = (a(0) & 0xFF) as u8;
                if usable(pin) {
                    // LEDC takes the pin over: a later `gpio_write` sets it up again.
                    forget_output(i32::from(pin));
                    #[cfg(chip = "esp32")]
                    analog::dac_release(pin);
                    analog::pwm_write(pin, a(1));
                }
                None
            }
            id::DAC_WRITE => {
                // The classic ESP32 only: C3 and S3 have no DAC (their modules never pass `dac`).
                #[cfg(chip = "esp32")]
                {
                    let pin = (a(0) & 0xFF) as u8;
                    // The DAC takes the pin over (once): a later `gpio_write` or `pwm_write` frees it.
                    if !analog::dac_active(pin) {
                        forget_output(i32::from(pin));
                        analog::pwm_safe(pin, false);
                    }
                    analog::dac_write(pin, a(1).clamp(0, 255) as u8);
                }
                None
            }
            id::BUS => {
                let mut mem = mem;
                Some(Val::I32(self.bus.call(
                    a(0),
                    [a(1), a(2), a(3), a(4)],
                    &mut mem,
                )))
            }
            id::PCF_READ => Some(Val::I32(pcf::read(a(0), a(1), a(2)))),
            id::PCF_WRITE => Some(Val::I32(pcf::write(a(0), a(1)))),
            id::UART => {
                let mut mem = mem;
                Some(Val::I32(uart::call(a(0), a(1), a(2), a(3), &mut mem)))
            }
            id::RETAIN => Some(Val::I32(retain::retain(a(0), a(1), a(2)))),
            id::RESTART => {
                let mut mem = mem;
                Some(Val::I32(reboot::call(a(0), a(1), a(2), &mut mem)))
            }
            id::MODBUS => Some(Val::I32(modbus::call(a(0), a(1), a(2), a(3), a(4)))),
            id::RETAIN_TEXT => {
                let mut mem = mem;
                Some(Val::I32(retain::retain_text(
                    a(0),
                    a(1),
                    a(2),
                    a(3),
                    &mut mem,
                )))
            }
            id::NET => {
                let mut mem = mem;
                let op = a(0);
                Some(Val::I32(if (6..=8).contains(&op) {
                    eth::call(op, a(1), a(2), a(3), &mut mem)
                } else if (9..=16).contains(&op) {
                    mqtt::call(op, a(1), a(2), a(3), a(4), &mut mem)
                } else if (17..=24).contains(&op) {
                    web::call(op, a(1), a(2), a(3), a(4), &mut mem)
                } else if (30..=33).contains(&op)
                    || (36..=37).contains(&op)
                    || op == crab_kernel::sparkplug::WRITE_STRING
                {
                    sparkplug::call(&mut self.sparkplug_owner, op, a(1), a(2), a(3), &mut mem)
                } else if op == 34 {
                    #[cfg(chip = "esp32c6")]
                    {
                        if matches!(a(1), 0 | 18) {
                            self.owns_zigbee_window = true;
                        }
                        zigbee_call(a(1), a(2), a(3), a(4))
                    }
                    #[cfg(not(chip = "esp32c6"))]
                    {
                        0
                    }
                } else {
                    net::call(op, a(1), a(2), a(3), &mut mem)
                }))
            }
            _ => None,
        }
    }
}
