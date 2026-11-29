//! The shared I2C bus of the project reaches the blocks and expanders on it before the build.

use std::path::{Path, PathBuf};

use crab_codegen::prepare;
use crab_core::{Library, ParamValue, Project};

fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

#[test]
fn the_project_bus_reaches_displays_and_expanders() {
    let (lib, errors) = Library::load(repo("library")).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let board = "[project]\nname = \"t\"\n\n[board]\nfqbn = \"esp32:esp32:esp32\"\n\n[i2c]\nsda = 21\nscl = 22\n";
    let logic = "[[block]]\nid = \"screen\"\ntype = \"oled\"\nsda = 4\nscl = 5\n\n\
                 [[expander]]\nid = \"relays\"\nchip = \"pcf8574\"\naddress = 32\n";
    let project = Project::from_sources("t", board, logic, "").unwrap();
    let prepared = prepare(&project, &lib);
    let screen = prepared.logic.block("screen").unwrap();
    assert_eq!(screen.params.get("sda"), Some(&ParamValue::Int(21)));
    assert_eq!(screen.params.get("scl"), Some(&ParamValue::Int(22)));
    let relays = &prepared.logic.expanders[0];
    assert_eq!((relays.sda, relays.scl), (21, 22));
    // The file itself is not changed: the bus is applied to a copy for the build.
    assert_eq!(
        project.logic.block("screen").unwrap().params.get("sda"),
        Some(&ParamValue::Int(4))
    );
}
