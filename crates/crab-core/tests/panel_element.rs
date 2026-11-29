//! Modules made from the elements of the user (`specs/panel-elements`, task 2): the element is
//! kept in the panel of the project, with the devices made from it.

use std::path::PathBuf;

use crab_core::panel_element::{ElementDef, GroupKind, Side};
use crab_core::{DeviceKind, Panel, Project};

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

const PANEL: &str = r#"
[[device]]
id = "A1"
kind = "module"
element = "thermo2"

[device.data]
article = "ТРМ-202"

[[element]]
id = "thermo2"
name = "Терморегулятор 2 канала"
prefix = "A"

[[element.fields]]
name = "article"
caption = "Артикул"

[[element.terminal_group]]
caption = "Питание"
kind = "power"
side = "top"
terminals = ["L", "N"]

[[element.terminal_group]]
caption = "RS-485"
kind = "bus"
side = "bottom"
terminals = ["A", "B", "GND"]
"#;

#[test]
fn a_module_and_its_element_are_read_from_the_panel_file() {
    let panel: Panel = toml::from_str(PANEL).unwrap();
    let a1 = panel.device("A1").unwrap();
    assert_eq!(a1.kind, DeviceKind::Module);
    assert_eq!(a1.element, "thermo2");
    assert_eq!(a1.data["article"], "ТРМ-202");
    let element: &ElementDef = panel.element("thermo2").unwrap();
    element.validate().unwrap();
    assert_eq!(element.groups[1].kind, GroupKind::Bus);
    assert_eq!(element.groups[1].side, Side::Bottom);
    assert!(panel.element("nothing").is_none());
}

#[test]
fn the_element_travels_with_the_project() {
    let dir = std::env::temp_dir().join(format!("crab-module-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    project.panel = toml::from_str(PANEL).unwrap();
    project.path = dir.join("module.crab");
    project.save().unwrap();

    let back = Project::load(&project.path).unwrap();
    assert_eq!(back.panel, project.panel);
    let a1 = back.panel.device("A1").unwrap();
    assert_eq!(a1.data["article"], "ТРМ-202");
    assert_eq!(
        back.panel.element("thermo2").unwrap().terminals().count(),
        5
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

fn messages(extra: &str) -> Vec<String> {
    let (lib, errors) = crab_core::Library::load(repo_path("library")).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    project.panel = toml::from_str(&format!("{PANEL}\n{extra}")).unwrap();
    crab_core::check_panel(&project, &lib)
        .errors()
        .map(|d| d.message.clone())
        .filter(|m| !m.contains("без устройства в щите") && !m.contains("не привязано"))
        .collect()
}

const SECOND: &str = r#"
[[device]]
id = "A2"
kind = "module"
element = "thermo2"
"#;

#[test]
fn good_wires_of_modules_pass_the_check() {
    let ok = format!(
        "{SECOND}\n[[link]]\nfrom = \"A1:A\"\nto = \"A2:A\"\n[[link]]\nfrom = \"A1:B\"\nto = \"A2:B\"\n[[link]]\nfrom = \"A1:L\"\nto = \"A2:L\"\n"
    );
    assert_eq!(messages(&ok), Vec::<String>::new());
}

#[test]
fn a_bus_terminal_goes_only_to_the_same_bus_terminal() {
    let crossed = format!("{SECOND}\n[[link]]\nfrom = \"A1:A\"\nto = \"A2:B\"\n");
    let m = messages(&crossed);
    assert!(m.iter().any(|m| m.contains("одноимённым")), "{m:?}");
    let to_power = format!("{SECOND}\n[[link]]\nfrom = \"A1:A\"\nto = \"A2:L\"\n");
    let m = messages(&to_power);
    assert!(m.iter().any(|m| m.contains("одноимённым")), "{m:?}");
}

#[test]
fn a_wire_to_a_terminal_the_element_does_not_have_is_an_error() {
    let m = messages("[[link]]\nfrom = \"A1:Q\"\nto = \"A1:N\"\n");
    assert!(m.iter().any(|m| m.contains("нет вывода «Q»")), "{m:?}");
}

#[test]
fn a_module_needs_its_element() {
    let m = messages("[[device]]\nid = \"A3\"\nkind = \"module\"\n");
    assert!(m.iter().any(|m| m.contains("не выбран элемент")), "{m:?}");
    let m = messages("[[device]]\nid = \"A3\"\nkind = \"module\"\nelement = \"gone\"\n");
    assert!(m.iter().any(|m| m.contains("нет в проекте")), "{m:?}");
}

#[test]
fn the_example_element_of_the_library_is_read_and_the_blocks_library_still_loads() {
    let (found, problems) = crab_core::panel_element::load_elements(&repo_path("library"));
    assert!(problems.is_empty(), "{problems:?}");
    let thermo = found.iter().find(|e| e.id == "thermo2").expect("thermo2");
    assert_eq!(thermo.groups.len(), 4);
    assert_eq!(thermo.terminals().count(), 2 + 4 + 3 + 6);
    // The folder `library/panel` is not a block: the library of blocks reads without errors.
    let (_lib, errors) = crab_core::Library::load(repo_path("library")).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn a_module_has_contacts_of_its_own_like_a_relay() {
    let contact = "
[[device]]
id = \"A1_1\"
kind = \"aux\"
of = \"A1\"
";
    let found = messages(contact);
    assert!(
        !found.iter().any(|m| m.contains("не бывает доп. контактов")),
        "{found:?}"
    );
}
