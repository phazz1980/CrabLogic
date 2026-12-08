//! Edge cases found by the audit: far-off numbers and coordinates, hand placements on sheets
//! that do not exist, module earth, designations that collide, table cells.

use std::path::PathBuf;

use crab_core::{Library, Placed, Project, SheetId};
use crab_schematic::tables::{table_sheets, to_csv, Table};
use crab_schematic::{build_document_unchecked, build_nets, Lang};

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn library() -> Library {
    Library::load(repo_path("library")).unwrap().0
}

fn project(panel: &str) -> Project {
    let mut p = Project::load(repo_path("examples/pump")).unwrap();
    p.panel = toml::from_str(panel).unwrap();
    p
}

const BASE: &str = r#"
supply = "ac230"

[[device]]
id = "X1"
kind = "feed"

[[device]]
id = "Q1"
kind = "breaker"
load = "K1"

[[device]]
id = "K1"
kind = "contactor"
load = "M1"

[[device]]
id = "M1"
kind = "motor"

[[device]]
id = "Q9"
kind = "breaker"
free = true
"#;

fn placed(project: &mut Project, key: &str, sheet: SheetId, x: f32, y: f32) {
    project
        .panel_layout
        .placed
        .insert(key.to_owned(), Placed { sheet, x, y });
}

fn has_symbol(project: &Project, device: &str) -> bool {
    let (doc, _) = build_document_unchecked(project, &library(), Lang::Ru).unwrap();
    doc.sheets.iter().flat_map(|s| s.items.iter()).any(
        |i| matches!(&i.kind, crab_schematic::ItemKind::Symbol { device: d, .. } if d == device),
    )
}

#[test]
fn a_device_on_a_free_sheet_past_the_cap_is_still_drawn() {
    let mut p = project(BASE);
    placed(&mut p, "Q9", SheetId::Free(1_000_000), 100.0, 100.0);
    assert!(has_symbol(&p, "Q9"));
}

#[test]
fn a_device_on_a_power_sheet_the_generator_does_not_make_is_still_drawn() {
    // Nothing is fed, so the generator draws no power sheet.
    let mut p =
        project("supply = \"ac230\"\n[[device]]\nid = \"Q9\"\nkind = \"breaker\"\nfree = true\n");
    placed(&mut p, "Q9", SheetId::Power(3), 100.0, 100.0);
    assert!(has_symbol(&p, "Q9"));
}

#[test]
fn far_off_coordinates_and_line_ends_do_not_break_the_build() {
    let mut p = project(BASE);
    placed(&mut p, "Q9", SheetId::Control(0), 1.0e7, -1.0e7);
    placed(&mut p, "K1/coil", SheetId::Control(0), f32::NAN, 5.0);
    p.panel_layout.set_bus_to(0, Some(usize::MAX));
    build_document_unchecked(&p, &library(), Lang::Ru).unwrap();
}

#[test]
fn a_huge_stored_wire_number_is_renumbered() {
    let mut p = project(BASE);
    let first = build_nets(&p, &library());
    let key = first.wires.iter().find(|w| w.number > 0).unwrap().key();
    p.panel.wire_numbers.insert(key.clone(), u32::MAX);
    let nets = build_nets(&p, &library());
    assert!(nets.wires.iter().all(|w| w.number < 100_001));
    assert!(nets.wires.iter().find(|w| w.key() == key).unwrap().number > 0);
}

const MODULE_400: &str = r#"
supply = "ac400"

[[device]]
id = "X1"
kind = "feed"

[[device]]
id = "Q1"
kind = "breaker"
load = "A1"

[[device]]
id = "A1"
kind = "module"
element = "m"

[[element]]
id = "m"
name = "M"
prefix = "A"
power_phases = 3

[[element.terminal_group]]
kind = "power"
terminals = ["L1", "L2", "L3", "PE"]
"#;

#[test]
fn a_module_with_an_earth_pin_gets_its_earth_wire() {
    let p = project(MODULE_400);
    let nets = build_nets(&p, &library());
    assert!(nets
        .wires
        .iter()
        .any(|w| w.to.device == "A1" && w.to.terminal == "PE"));
    // The earth pin is no phase pin: nothing else lands on it.
    assert_eq!(
        nets.wires
            .iter()
            .filter(|w| w.to.device == "A1" && w.to.terminal == "PE")
            .count(),
        1
    );
}

#[test]
fn feeding_a_module_pairs_pins_by_name_and_leaves_the_earth_to_the_nets() {
    use crab_schematic::feed_module;
    let mut p = project(MODULE_400);
    feed_module(&mut p.panel, "A1", Some("bus")).unwrap();
    let ends: Vec<(&str, &str)> = p
        .panel
        .links
        .iter()
        .map(|l| (l.from.as_str(), l.to.as_str()))
        .collect();
    assert_eq!(
        ends,
        [
            ("A1:L1", "bus:L1"),
            ("A1:L2", "bus:L2"),
            ("A1:L3", "bus:L3")
        ]
    );
    let mut p = project(
        &MODULE_400
            .replace("ac400", "ac230")
            .replace(r#"["L1", "L2", "L3", "PE"]"#, r#"["L", "N", "PE"]"#),
    );
    feed_module(&mut p.panel, "A1", Some("bus")).unwrap();
    let ends: Vec<(&str, &str)> = p
        .panel
        .links
        .iter()
        .map(|l| (l.from.as_str(), l.to.as_str()))
        .collect();
    assert_eq!(ends, [("A1:L", "bus:L"), ("A1:N", "bus:N")]);
    // A PE pin first still goes to no bus.
    let mut p =
        project(&MODULE_400.replace(r#"["L1", "L2", "L3", "PE"]"#, r#"["PE", "L1", "L2", "L3"]"#));
    feed_module(&mut p.panel, "A1", Some("bus")).unwrap();
    assert!(p.panel.links.iter().all(|l| l.from != "A1:PE"));
    assert!(p
        .panel
        .links
        .iter()
        .any(|l| l.from == "A1:L1" && l.to == "bus:L1"));
}

#[test]
fn a_new_designation_never_equals_one_that_is_kept() {
    let p = project(BASE);
    let (doc, _) = build_document_unchecked(&p, &library(), Lang::Ru).unwrap();
    let names = crab_schematic::sheet_designations(&doc, &p.panel);
    let (_, taken) = names.iter().find(|(id, _)| id == "K1").unwrap().clone();
    // A terminal block keeps its id, which is what the contactor would be called.
    let with = format!("{BASE}\n[[device]]\nid = \"{taken}\"\nkind = \"terminal\"\n");
    let p = project(&with);
    let (doc2, _) = build_document_unchecked(&p, &library(), Lang::Ru).unwrap();
    let again = crab_schematic::sheet_designations(&doc2, &p.panel);
    let k1 = &again.iter().find(|(id, _)| id == "K1").unwrap().1;
    assert_ne!(k1, &taken);
    let _ = doc;
    let all: std::collections::HashSet<&str> = again
        .iter()
        .map(|(_, n)| n.as_str())
        .chain(
            p.panel
                .devices
                .iter()
                .filter(|d| d.id == taken)
                .map(|d| d.id.as_str()),
        )
        .collect();
    assert_eq!(all.len(), again.len() + 1);
}

#[test]
fn csv_cells_that_look_like_formulas_become_text() {
    let table = Table {
        title: "t".into(),
        head: vec!["a".into()],
        rows: ["=1+1", "+1", "-A1", "@x", "\tx", "\rx", "plain"]
            .map(|c| vec![c.to_owned()])
            .to_vec(),
        widths: vec![1.0],
        footer: None,
    };
    let csv = to_csv(&table);
    for bad in ["\r\n=", "\r\n+", "\r\n-", "\r\n@", "\r\n\t"] {
        assert!(!csv.contains(bad), "{bad:?} in {csv:?}");
    }
    assert!(csv.contains("'=1+1") && csv.contains("'-A1") && csv.contains("\r\nplain"));
}

#[test]
fn a_long_cell_is_wrapped_on_paper_not_cut() {
    let long = "-Q1, -Q2, -Q3, -Q4, -Q5, -Q6, -Q7, -Q8, -Q9, -Q10, -Q11, -Q12";
    let table = Table {
        title: "t".into(),
        head: vec!["a".into(), "b".into()],
        rows: vec![vec![long.into(), "x".into()]],
        widths: vec![1.0, 8.0],
        footer: None,
    };
    let page = crab_schematic::Page::new(crab_schematic::Format::A3);
    let sheets = table_sheets(&table, &page);
    let body = &sheets[0].body;
    assert!(!body.contains(".."), "{body}");
    assert!(body.contains("Q12"));
}

#[test]
fn the_contact_table_has_the_rows_of_the_conductors_the_contactor_gets() {
    let panel = r#"
supply = "ac400"

[[device]]
id = "X1"
kind = "feed"

[[device]]
id = "Q1"
kind = "breaker"
poles = 1
load = "K1"

[[device]]
id = "K1"
kind = "contactor"
bind = "pump"
load = "M1"

[[device]]
id = "M1"
kind = "motor"
"#;
    let p = project(panel);
    let nets = build_nets(&p, &library());
    let poles = nets.conductors["K1"].len();
    let (doc, _) = build_document_unchecked(&p, &library(), Lang::Ru).unwrap();
    let rows = doc
        .sheets
        .iter()
        .flat_map(|s| s.items.iter())
        .filter(|i| matches!(&i.kind, crab_schematic::ItemKind::Symbol { device, .. } if device == "K1/table"))
        .count();
    assert_eq!(rows, 1, "one table");
    let table_text: Vec<&str> = doc
        .sheets
        .iter()
        .filter(|s| s.items.iter().any(|i| matches!(&i.kind, crab_schematic::ItemKind::Symbol { device, .. } if device == "K1/table")))
        .flat_map(|s| s.body.lines())
        .filter(|l| l.starts_with("T(") && l.contains("12,"))
        .collect();
    // One row per conductor, each with the place of the contacts (`/2.2`); not the default 4.
    let refs = table_text.iter().filter(|l| l.contains("\"/")).count();
    assert_eq!(refs, poles);
    assert_eq!(poles, 1);
}
