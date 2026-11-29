//! The terminals of a module come from its element (`specs/panel-elements`, task 2).

use crab_core::Panel;
use crab_schematic::nets::terminals_of;

const PANEL: &str = r#"
[[device]]
id = "A1"
kind = "module"
element = "thermo2"

[[element]]
id = "thermo2"
name = "Терморегулятор 2 канала"
prefix = "A"

[[element.terminal_group]]
caption = "Питание"
kind = "power"
terminals = ["L", "N"]

[[element.terminal_group]]
caption = "RS-485"
kind = "bus"
terminals = ["A", "B", "GND"]
"#;

#[test]
fn the_wires_of_a_module_are_drawn_to_the_terminals_of_its_element() {
    let panel: Panel = toml::from_str(PANEL).unwrap();
    let a1 = panel.device("A1").unwrap();
    assert_eq!(terminals_of(&panel, a1), ["L", "N", "A", "B", "GND"]);
    // A module whose element is gone has no terminals, but nothing breaks.
    let mut lost = a1.clone();
    lost.element = "gone".into();
    assert!(terminals_of(&panel, &lost).is_empty());
}

#[test]
fn modules_are_named_by_their_element_in_the_bill_with_their_data() {
    let mut project = crab_core::Project::load(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump"),
    )
    .unwrap();
    project.panel = toml::from_str(&format!(
        "{PANEL}\n[device.data]\narticle = \"ТРМ-202\"\n\n[[device]]\nid = \"A2\"\nkind = \"module\"\nelement = \"thermo2\"\n[device.data]\narticle = \"ТРМ-202\"\n"
    ))
    .unwrap();
    let bom = crab_schematic::tables::bom_table(&project, crab_schematic::Lang::Ru);
    let row = &bom.rows[0];
    assert_eq!(row[2], "Терморегулятор 2 канала");
    assert_eq!(row[3], "article: ТРМ-202");
    assert_eq!(row[1], "-A1, -A2");
}

#[test]
fn wires_between_modules_are_numbered_and_listed() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (lib, errors) = crab_core::Library::load(root.join("library")).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let mut project = crab_core::Project::load(root.join("examples/pump")).unwrap();
    project.panel = toml::from_str(&format!(
        "{PANEL}\n[[device]]\nid = \"A2\"\nkind = \"module\"\nelement = \"thermo2\"\n\n[[link]]\nfrom = \"A1:A\"\nto = \"A2:A\"\n\n[[link]]\nfrom = \"A1:B\"\nto = \"A2:B\"\n"
    ))
    .unwrap();
    let nets = crab_schematic::build_nets(&project, &lib);
    let ours: Vec<_> = nets
        .wires
        .iter()
        .filter(|w| w.from.device == "A1" && w.to.device == "A2")
        .collect();
    assert_eq!(ours.len(), 2);
    assert!(ours.iter().all(|w| w.number > 0));
    assert_ne!(ours[0].number, ours[1].number);
    let table = crab_schematic::tables::wires_table(&nets, crab_schematic::Lang::Ru);
    assert!(table.rows.iter().any(|r| r.join(" ").contains("A1:A")));
    // The numbers stay when the project is built again from the stored ones.
    nets.store(&mut project.panel);
    let again = crab_schematic::build_nets(&project, &lib);
    assert_eq!(again.wire_numbers(), nets.wire_numbers());
}

#[test]
fn the_example_element_has_a_drawing_that_shows_in_its_preview() {
    let lib = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library");
    let (elements, errors) = crab_core::panel_element::load_elements(&lib);
    assert!(errors.is_empty(), "{errors:?}");
    let thermo = elements.iter().find(|e| e.id == "thermo2").unwrap();
    assert!(!thermo.svg.is_empty());
    assert!(crab_schematic::check_svg(&thermo.svg).is_ok());
    let plain = crab_core::panel_element::ElementDef {
        svg: String::new(),
        ..thermo.clone()
    };
    let with = crab_schematic::element_preview(thermo);
    let without = crab_schematic::element_preview(&plain);
    assert!(with.ops.len() > without.ops.len());
}

const FED: &str = r#"
[[device]]
id = "K1"
kind = "contactor"

[[device]]
id = "K2"
kind = "relay"

[[device]]
id = "K2_1"
kind = "aux"
of = "K2"

[[device]]
id = "A1"
kind = "module"
element = "thermo2"

[[element]]
id = "thermo2"
name = "T"
prefix = "A"

[[element.terminal_group]]
caption = "Питание"
kind = "power"
terminals = ["L", "N"]
"#;

#[test]
fn a_module_is_fed_from_a_contact_or_a_contactor_through_hand_wires() {
    use crab_schematic::{feed_module, module_feeder};
    let mut panel: Panel = toml::from_str(FED).unwrap();
    // A contact gives the phase, the neutral comes from its bus.
    feed_module(&mut panel, "A1", Some("K2_1")).unwrap();
    let ends: Vec<(&str, &str)> = panel
        .links
        .iter()
        .map(|l| (l.from.as_str(), l.to.as_str()))
        .collect();
    assert_eq!(ends, [("A1:L", "K2_1:14"), ("A1:N", "bus:N")]);
    assert_eq!(module_feeder(&panel, "A1").as_deref(), Some("K2_1"));
    // Another source replaces the wires, none takes them away.
    feed_module(&mut panel, "A1", Some("K1")).unwrap();
    assert_eq!(panel.links.len(), 2);
    assert_eq!(panel.links[0].to, "K1:2");
    assert_eq!(module_feeder(&panel, "A1").as_deref(), Some("K1"));
    feed_module(&mut panel, "A1", None).unwrap();
    assert!(panel.links.is_empty() && module_feeder(&panel, "A1").is_none());
    // A module, a missing device and a module without a supply terminal are refused.
    assert!(feed_module(&mut panel, "A1", Some("A1")).is_err());
    assert!(feed_module(&mut panel, "A9", None).is_err());
}

#[test]
fn a_module_may_be_fed_straight_from_the_supply_lines() {
    use crab_schematic::{feed_module, module_feeder};
    let mut panel: Panel = toml::from_str(FED).unwrap();
    feed_module(&mut panel, "A1", Some("bus")).unwrap();
    let ends: Vec<(&str, &str)> = panel
        .links
        .iter()
        .map(|l| (l.from.as_str(), l.to.as_str()))
        .collect();
    assert_eq!(ends, [("A1:L", "bus:L"), ("A1:N", "bus:N")]);
    assert_eq!(module_feeder(&panel, "A1").as_deref(), Some("bus"));
}

#[test]
fn a_wire_marked_zero_is_not_numbered_and_does_not_spend_a_number() {
    use crab_core::{Library, Project};
    let panel: Panel = toml::from_str(
        r#"
[[device]]
id = "A1"
kind = "module"
element = "m"

[[device]]
id = "A2"
kind = "module"
element = "m"

[[link]]
from = "A1:A"
to = "A2:A"

[[link]]
from = "A1:B"
to = "A2:B"

[wire_numbers]
"A1:A>A2:A" = 0

[[element]]
id = "m"
name = "M"
prefix = "A"

[[element.terminal_group]]
kind = "bus"
terminals = ["A", "B"]
"#,
    )
    .unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (lib, _) = Library::load(root.join("library")).unwrap();
    let mut project = Project::load(root.join("examples/pump")).unwrap();
    project.panel = panel;
    let nets = crab_schematic::build_nets(&project, &lib);
    let number_of = |key: &str| nets.wires.iter().find(|w| w.key() == key).unwrap().number;
    assert_eq!(number_of("A1:A>A2:A"), 0);
    assert!(number_of("A1:B>A2:B") > 0);
    // It is not in the wire list either.
    let table = crab_schematic::tables::wires_table(&nets, crab_schematic::Lang::Ru);
    assert_eq!(
        table.rows.len(),
        nets.wires.iter().filter(|w| w.number > 0).count()
    );
    assert!(table.rows.iter().all(|r| r[0] != "0"));
}
