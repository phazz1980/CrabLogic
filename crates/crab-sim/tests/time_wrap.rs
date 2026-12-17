//! The u32 millisecond clock wraps after 49.7 days: TON must stay on and `restart` must stay armed.

mod support;

use crab_codegen::Program;
use crab_core::{Library, Project};
use crab_sim::mcu::{Manifest, McuModule};

const PROJECT: &str = "[project]\nname = \"w\"\n\n[board]\nfqbn = \"esp32:esp32:esp32\"\n";

fn load(logic: &str, lib: &Library) -> McuModule {
    let project = Project::from_sources("w", PROJECT, logic, "").unwrap();
    let built = Program::build(&project, lib)
        .unwrap()
        .wasm_module(1)
        .unwrap();
    let manifest = Manifest::parse(&built.manifest).unwrap();
    McuModule::load(&built.wasm, &manifest, 0).unwrap()
}

fn level(m: &McuModule, pin: i32) -> i32 {
    m.io().gpio_out.get(&pin).copied().unwrap_or(0)
}

#[test]
fn timer_on_stays_on_after_the_clock_wraps() {
    let mut m = load(
        r#"
[[block]]
id = "btn"
type = "digital_in"
pin = 4
[[block]]
id = "ton"
type = "timer_on"
time = "1s"
[[block]]
id = "o"
type = "digital_out"
pin = 5
[[link]]
from = "btn.out"
to = "ton.in"
[[link]]
from = "ton.out"
to = "o.in"
"#,
        &support::library(),
    );
    m.io_mut().gpio_in.insert(4, 1);
    m.step(10).unwrap();
    assert_eq!(level(&m, 5), 0);
    m.step(1000).unwrap();
    assert_eq!(level(&m, 5), 1);
    // elapsed wraps through 2^32 and past 0..PT: the output must not drop
    m.step(u32::MAX - 1010).unwrap();
    for _ in 0..5 {
        m.step(300).unwrap();
        assert_eq!(level(&m, 5), 1);
    }
    // the input falling resets it
    m.io_mut().gpio_in.insert(4, 0);
    m.step(10).unwrap();
    assert_eq!(level(&m, 5), 0);
}

#[test]
fn restart_stays_armed_after_the_clock_wraps() {
    // The block was removed from the public catalogue, but the WASM restart ABI remains.
    let mut lib = support::library();
    assert!(lib.get("restart").is_none());
    let fixture = include_str!("fixtures/legacy_restart/restart/block.toml");
    let (legacy, errors) = Library::from_sources([("restart", fixture)]);
    assert!(errors.is_empty(), "{errors:?}");
    lib.insert(legacy.get("restart").unwrap().clone());
    let mut m = load(
        r#"
[[block]]
id = "btn"
type = "digital_in"
pin = 4
[[block]]
id = "rst"
type = "restart"
delay = "500ms"
guard = "10s"
[[block]]
id = "blk"
type = "digital_out"
pin = 18
[[link]]
from = "btn.out"
to = "rst.go"
[[link]]
from = "rst.blocked"
to = "blk.in"
"#,
        &lib,
    );
    m.step(11_000).unwrap();
    assert_eq!(level(&m, 18), 0, "armed");
    // clock wraps to a few ms: the guard must not come back
    m.step(u32::MAX - 11_000 + 100).unwrap();
    assert_eq!(level(&m, 18), 0, "still armed after the wrap");
    m.io_mut().gpio_in.insert(4, 1);
    m.step(50).unwrap();
    assert_eq!(m.io().restart_request, Some(500));
}
