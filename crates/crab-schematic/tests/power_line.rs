//! Supply line on the output of a switching device (`specs/power-line`): data, checks, conductors.

use std::path::PathBuf;

use crab_core::{check_panel, Library, Panel, Project, Severity};
use crab_schematic::build_nets;

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

fn library() -> Library {
    let (lib, errors) = Library::load(repo_path("library")).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    lib
}

fn pump(panel: &str) -> Project {
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    project.panel = toml::from_str::<Panel>(panel).unwrap();
    project
}

/// The breaker Q2 (one pole) has a line W1; the load M1 hangs on the line.
const ONE_POLE: &str = r#"
supply = "ac400"
[[device]]
id = "X1"
kind = "feed"
load = "Q1"
[[device]]
id = "Q1"
kind = "breaker"
poles = 4
load = "Q2"
[[device]]
id = "Q2"
kind = "breaker"
poles = 1
[[device]]
id = "W1"
kind = "line"
of = "Q2"
load = "M1"
[[device]]
id = "M1"
kind = "motor"
"#;

fn errors(project: &Project, lib: &Library) -> Vec<String> {
    check_panel(project, lib)
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.message.clone())
        .collect()
}

#[test]
fn a_line_survives_a_round_trip() {
    let project = pump(ONE_POLE);
    let text = toml::to_string(&project.panel).unwrap();
    assert!(text.contains("kind = \"line\""));
    let back: Panel = toml::from_str(&text).unwrap();
    assert_eq!(back.device("W1").unwrap().of, "Q2");
}

#[test]
fn a_correct_line_has_no_errors() {
    let lib = library();
    // The tags of the example have no devices here; only what concerns the line matters.
    let found: Vec<String> = errors(&pump(ONE_POLE), &lib)
        .into_iter()
        .filter(|e| e.contains("W1") || e.contains("линия"))
        .collect();
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn a_line_needs_a_switching_device() {
    let lib = library();
    let bad = ONE_POLE.replace("of = \"Q2\"", "of = \"M1\"");
    assert!(errors(&pump(&bad), &lib)
        .iter()
        .any(|e| e.contains("линии не бывает")));
    let none = ONE_POLE.replace("of = \"Q2\"\n", "");
    assert!(errors(&pump(&none), &lib)
        .iter()
        .any(|e| e.contains("не задан аппарат")));
}

#[test]
fn a_device_has_one_line() {
    let lib = library();
    let two = format!("{ONE_POLE}\n[[device]]\nid = \"W2\"\nkind = \"line\"\nof = \"Q2\"\n");
    assert!(errors(&pump(&two), &lib)
        .iter()
        .any(|e| e.contains("уже стоит линия")));
}

#[test]
fn names_of_a_line_are_different() {
    let lib = library();
    let bad = ONE_POLE.replace("of = \"Q2\"", "of = \"Q2\"\nnames = [\"A\", \"A\"]");
    assert!(errors(&pump(&bad), &lib)
        .iter()
        .any(|e| e.contains("повторяется")));
}

#[test]
fn one_pole_gives_one_line_and_the_load_hangs_on_it() {
    let lib = library();
    let project = pump(ONE_POLE);
    let nets = build_nets(&project, &lib);
    assert_eq!(nets.conductors["W1"], ["L1"]);
    // The motor takes the phase of the line, with the neutral and the earth as a load does.
    assert!(nets.conductors["M1"].contains(&"L1".to_owned()));
    // The breaker feeds the line, and the motor hangs on the line, not on the breaker.
    assert!(nets
        .wires
        .iter()
        .any(|w| w.from.device == "Q2" && w.to.device == "W1"));
    assert!(nets
        .wires
        .iter()
        .any(|w| w.from.device == "W1" && w.to.device == "M1"));
    assert!(!nets
        .wires
        .iter()
        .any(|w| w.from.device == "Q2" && w.to.device == "M1"));
}

#[test]
fn default_names_follow_the_conductors() {
    let project = pump(ONE_POLE);
    let line = project.panel.device("W1").unwrap();
    let names = project
        .panel
        .line_names(line, &["L1".to_owned(), "N".to_owned()]);
    assert_eq!(names, ["L1.1", "N.1"]);
    let mut own = line.clone();
    own.names = vec!["Fan".to_owned()];
    assert_eq!(
        project
            .panel
            .line_names(&own, &["L1".to_owned(), "N".to_owned()]),
        ["Fan", "N.1"]
    );
}

#[test]
fn the_sheets_build_with_a_line() {
    // Not drawn yet (task 5); the sheets must not fail because of it.
    let (doc, _) = crab_schematic::build_document_unchecked(
        &pump(ONE_POLE),
        &library(),
        crab_schematic::Lang::Ru,
    )
    .unwrap();
    assert!(!doc.sheets.is_empty());
}

/// A feed put on a sheet by hand is short pins, one for each conductor, not a box.
#[test]
fn a_feed_put_by_hand_is_drawn_as_pins() {
    use crab_core::SheetId;
    use crab_schematic::{ItemKind, Op};
    let mut project = pump(ONE_POLE);
    project
        .panel_layout
        .place("X1", SheetId::Control(0), 200.0, 200.0);
    let (doc, _) =
        crab_schematic::build_document_unchecked(&project, &library(), crab_schematic::Lang::Ru)
            .unwrap();
    let (sheet, item) = doc
        .sheets
        .iter()
        .find_map(|s| {
            s.items
                .iter()
                .find(|i| matches!(&i.kind, ItemKind::Symbol { device, view: "control", .. } if device == "X1"))
                .map(|i| (s, i))
        })
        .expect("X1 drawn by hand");
    let ItemKind::Symbol { ports, .. } = &item.kind else {
        unreachable!()
    };
    let names: Vec<&str> = ports.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["L1", "L2", "L3", "N", "PE"]);
    assert!(item
        .ops
        .iter()
        .all(|&o| !matches!(sheet.ops[o], Op::Rect { .. })));
}

fn buses(panel: &str) -> usize {
    let (doc, _) = crab_schematic::build_document_unchecked(
        &pump(panel),
        &library(),
        crab_schematic::Lang::Ru,
    )
    .unwrap();
    doc.sheets
        .iter()
        .flat_map(|s| s.items.iter())
        .filter(|i| matches!(i.kind, crab_schematic::ItemKind::Bus { .. }))
        .count()
}

/// The lines stop at the device across them when nothing hangs on the buses.
#[test]
fn the_lines_stop_at_the_last_device_when_nothing_hangs_on_the_buses() {
    let alone = r#"
supply = "ac400"
[[device]]
id = "X1"
kind = "feed"
load = "Q2"
[[device]]
id = "Q2"
kind = "breaker"
poles = 4
"#;
    assert_eq!(buses(alone), 0);
    // A load under it hangs on the buses.
    let with_load = format!(
        "{}\n[[device]]\nid = \"M1\"\nkind = \"motor\"\n",
        alone.replace("poles = 4", "poles = 4\nload = \"M1\"")
    );
    assert!(buses(&with_load) > 0);
}

/// The line is drawn on the power sheet with the names of its conductors, and the load under it
/// is drawn too.
#[test]
fn the_line_and_what_hangs_on_it_are_drawn() {
    use crab_schematic::{ItemKind, Op};
    let project = pump(ONE_POLE);
    let (doc, _) =
        crab_schematic::build_document_unchecked(&project, &library(), crab_schematic::Lang::Ru)
            .unwrap();
    let symbols: Vec<&str> = doc
        .sheets
        .iter()
        .flat_map(|s| s.items.iter())
        .filter_map(|i| match &i.kind {
            ItemKind::Symbol {
                device,
                view: "power",
                ..
            } => Some(device.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        symbols.contains(&"W1") && symbols.contains(&"M1"),
        "{symbols:?}"
    );
    // The name of its conductor stands on the sheet.
    let named = doc.sheets.iter().any(|s| {
        s.ops
            .iter()
            .any(|op| matches!(op, Op::Text { text, .. } if text == "L1.1"))
    });
    assert!(named);
}

/// A line put on a sheet by hand is drawn as buses with a supply pin at the top and a pin of the
/// bus at the bottom for each conductor, not as a box.
#[test]
fn a_line_put_by_hand_is_drawn_with_two_pins_for_each_conductor() {
    use crab_core::SheetId;
    use crab_schematic::{ItemKind, Op};
    // Q2 is not connected yet, so the sheets do not draw its line: it is put by hand.
    let loose = ONE_POLE
        .replace(
            "poles = 4
load = \"Q2\"",
            "poles = 4",
        )
        .replace(
            "poles = 1
",
            "poles = 1
free = true
",
        );
    let mut project = pump(&loose);
    project
        .panel_layout
        .place("W1", SheetId::Control(0), 200.0, 200.0);
    let (doc, _) =
        crab_schematic::build_document_unchecked(&project, &library(), crab_schematic::Lang::Ru)
            .unwrap();
    let (sheet, item) = doc
        .sheets
        .iter()
        .find_map(|s| {
            s.items
                .iter()
                .find(|i| matches!(&i.kind, ItemKind::Symbol { device, view: "control", .. } if device == "W1"))
                .map(|i| (s, i))
        })
        .expect("W1 drawn by hand");
    let ItemKind::Symbol { ports, .. } = &item.kind else {
        unreachable!()
    };
    let names: Vec<&str> = ports.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["L1_in", "L1"]);
    assert!(item
        .ops
        .iter()
        .all(|&o| !matches!(sheet.ops[o], Op::Rect { .. })));
}

/// The ports of the symbol of `device` on the power sheet.
fn power_ports(project: &Project, device: &str) -> Vec<crab_schematic::Port> {
    use crab_schematic::ItemKind;
    let (doc, _) =
        crab_schematic::build_document_unchecked(project, &library(), crab_schematic::Lang::Ru)
            .unwrap();
    doc.sheets
        .iter()
        .flat_map(|s| s.items.iter())
        .find_map(|i| match &i.kind {
            ItemKind::Symbol {
                device: d,
                view: "power",
                ports,
                ..
            } if d == device => Some(ports.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{device} on the power sheet"))
}

fn port_at(ports: &[crab_schematic::Port], name: &str) -> (f32, f32) {
    let p = ports.iter().find(|p| p.name == name).unwrap();
    (p.x, p.y)
}

/// The line rises right of its device into a row of its own up in the stack, and what hangs on it
/// stands right of the riser and drops from that row (tasks 10–11).
#[test]
fn a_line_rises_into_its_row_and_its_load_drops_from_it() {
    let project = pump(ONE_POLE);
    let line = power_ports(&project, "W1");
    let (inx, iny) = port_at(&line, "in:0");
    let (rx, ry) = port_at(&line, "out:0");
    assert!(rx > inx, "the riser is right of the device: {rx} vs {inx}");
    assert!(ry < iny, "the row is above the device: {ry} vs {iny}");
    let motor = power_ports(&project, "M1");
    let (mx, my) = port_at(&motor, "in:0");
    assert!(mx > rx, "the load stands right of the riser: {mx} vs {rx}");
    assert!(my > ry);
}

/// Two lines: the one to the left takes the upper row, so the riser of the other one does not
/// cross it (task 10).
#[test]
fn the_left_line_takes_the_upper_row() {
    // Q3 hangs on the feed next to Q1 and has a line of its own.
    let two = format!(
        "{ONE_POLE}\n[[device]]\nid = \"Q3\"\nkind = \"breaker\"\nfrom = \"X1\"\npoles = 1\nload = \"W2\"\n[[device]]\nid = \"W2\"\nkind = \"line\"\nof = \"Q3\"\nload = \"M2\"\n[[device]]\nid = \"M2\"\nkind = \"motor\"\n"
    );
    let project = pump(&two);
    let (x1, y1) = port_at(&power_ports(&project, "W1"), "out:0");
    let (x2, y2) = port_at(&power_ports(&project, "W2"), "out:0");
    let ((_, upper), (_, lower)) = if x1 < x2 {
        ((x1, y1), (x2, y2))
    } else {
        ((x2, y2), (x1, y1))
    };
    assert!(upper < lower, "{upper} {lower}");
}

/// A device moved into the way of the riser: the line is cut at its device with a reference to
/// its row, and the row starts right of the column with a reference back (task 12).
#[test]
fn a_line_with_its_way_up_taken_is_cut_with_a_reference() {
    use crab_core::symbol_key;
    use crab_schematic::Op;
    let mut project = pump(ONE_POLE);
    let (rx, _) = port_at(&power_ports(&project, "W1"), "out:0");
    let (mx, _) = port_at(&power_ports(&project, "M1"), "in:0");
    project
        .panel_layout
        .set_shift(&symbol_key("power", "M1"), rx - mx, 0.0);
    let (doc, _) =
        crab_schematic::build_document_unchecked(&project, &library(), crab_schematic::Lang::Ru)
            .unwrap();
    let texts: Vec<&str> = doc
        .sheets
        .iter()
        .flat_map(|s| s.ops.iter())
        .filter_map(|op| match op {
            Op::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t.starts_with("L1.1 /")), "{texts:?}");
    // The target sheet starts the row like a bus: the reference alone before the line, the name
    // above its start.
    assert!(
        texts.iter().any(|t| t.starts_with('/') && !t.contains(' ')),
        "{texts:?}"
    );
    assert!(
        texts.iter().filter(|t| **t == "L1.1").count() >= 2,
        "{texts:?}"
    );
}

/// The breaker Q1 of the example marked as the main device.
fn with_main() -> String {
    ONE_POLE.replace(
        "poles = 4\nload = \"Q2\"",
        "poles = 4\nmain = true\nload = \"Q2\"",
    )
}

/// The main device is a protection device on the feed, one in the panel, and no line stands on it.
#[test]
fn the_main_device_is_checked() {
    let lib = library();
    let found: Vec<String> = errors(&pump(&with_main()), &lib)
        .into_iter()
        .filter(|e| e.contains("вводной"))
        .collect();
    assert!(found.is_empty(), "{found:?}");
    // Two of them.
    let two = with_main().replace("poles = 1\n", "poles = 1\nmain = true\n");
    assert!(errors(&pump(&two), &lib)
        .iter()
        .any(|e| e.contains("вводной аппарат один")));
    // Not on the feed.
    let off = ONE_POLE.replace("poles = 1\n", "poles = 1\nmain = true\n");
    assert!(errors(&pump(&off), &lib)
        .iter()
        .any(|e| e.contains("питаться прямо от ввода")));
    // Not a protection device.
    let motor = ONE_POLE.replace("kind = \"motor\"", "kind = \"motor\"\nmain = true");
    assert!(errors(&pump(&motor), &lib)
        .iter()
        .any(|e| e.contains("вводным бывает")));
    // A line on its output.
    let line = with_main().replace("of = \"Q2\"", "of = \"Q1\"");
    assert!(errors(&pump(&line), &lib)
        .iter()
        .any(|e| e.contains("у вводного шины продолжаются сами")));
}

/// A line is not put on the main device.
#[test]
fn no_line_is_put_on_the_main_device() {
    let mut panel = pump(&with_main()).panel;
    panel
        .devices
        .retain(|d| d.kind != crab_core::DeviceKind::Line);
    let err = panel.add_line("Q1").unwrap_err();
    assert!(err.contains("вводной"), "{err}");
}

/// The marked device stands across the lines at the entry, the rest hangs on the buses.
#[test]
fn the_main_device_stands_across_the_lines() {
    let project = pump(&with_main());
    let (_, q1) = port_at_y(&project, "Q1");
    let (_, q2) = port_at_y(&project, "Q2");
    // Across the lines it is near the lower edge; the other one stands higher in its column.
    assert!(q1 > q2, "{q1} {q2}");
}

fn port_at_y(project: &Project, device: &str) -> (f32, f32) {
    port_at(&power_ports(project, device), "in:0")
}

/// The lines go on from a lone main device up and right, not stop at it.
#[test]
fn the_lines_go_on_from_a_lone_main_device() {
    let alone = r#"
supply = "ac400"
[[device]]
id = "X1"
kind = "feed"
[[device]]
id = "Q2"
kind = "breaker"
poles = 3
main = true
"#;
    assert!(buses(alone) > 0);
    assert!(errors(&pump(alone), &library())
        .iter()
        .all(|e| !e.contains("питаться прямо от ввода")));
}

/// The symbol of a line is only the conductors at its device: its rows and risers are no part of
/// it, so it does not cover the devices around (they stay clickable).
#[test]
fn the_symbol_of_a_line_does_not_cover_its_rows() {
    use crab_schematic::{ItemKind, Op};
    let project = pump(ONE_POLE);
    let (doc, _) =
        crab_schematic::build_document_unchecked(&project, &library(), crab_schematic::Lang::Ru)
            .unwrap();
    let (sheet, item) = doc
        .sheets
        .iter()
        .find_map(|s| {
            s.items
                .iter()
                .find(|i| matches!(&i.kind, ItemKind::Symbol { device, view: "power", .. } if device == "W1"))
                .map(|i| (s, i))
        })
        .expect("W1 on the power sheet");
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for &o in &item.ops {
        if let Op::Line { points, .. } = &sheet.ops[o] {
            for (x, _) in points {
                lo = lo.min(*x);
                hi = hi.max(*x);
            }
        }
    }
    // One pole: the symbol is a stub; it never reaches across the column.
    assert!(hi - lo < 40.0, "{lo} {hi}");
}

/// The rows of a line carried on to another sheet by hand: the first sheet ends them with a
/// reference, the other starts them again with the name of the conductor.
#[test]
fn the_rows_of_a_line_can_be_carried_to_another_sheet() {
    use crab_core::SheetId;
    use crab_schematic::Op;
    let mut project = pump(ONE_POLE);
    let lib = library();
    let first = {
        let (doc, _) =
            crab_schematic::build_document_unchecked(&project, &lib, crab_schematic::Lang::Ru)
                .unwrap();
        doc.sheets
            .iter()
            .position(|s| s.id == Some(SheetId::Power(0)))
            .unwrap()
            + 1
    };
    project.panel_layout.set_line_to("W1", Some(first + 1));
    let (doc, _) =
        crab_schematic::build_document_unchecked(&project, &lib, crab_schematic::Lang::Ru).unwrap();
    let named = |s: &crab_schematic::Sheet| {
        s.ops
            .iter()
            .filter(|op| matches!(op, Op::Text { text, .. } if text.ends_with("L1.1")))
            .count()
    };
    let power: Vec<_> = doc
        .sheets
        .iter()
        .filter(|s| matches!(s.id, Some(SheetId::Power(_))))
        .collect();
    assert!(power.len() >= 2);
    assert_eq!(named(power[0]), 1);
    assert_eq!(
        named(power[1]),
        2,
        "the start with the back reference and the end"
    );
    let onward = power[0].ops.iter().any(
        |op| matches!(op, Op::Text { text, .. } if text.starts_with('/') && text.contains(&format!("{}.", first + 1))),
    );
    assert!(onward, "the end of the rows names the other sheet");
}

fn power_sheets(project: &Project) -> Vec<crab_schematic::Sheet> {
    let (doc, _) =
        crab_schematic::build_document_unchecked(project, &library(), crab_schematic::Lang::Ru)
            .unwrap();
    doc.sheets
        .into_iter()
        .filter(|s| matches!(s.id, Some(crab_core::SheetId::Power(_))))
        .collect()
}

fn first_power_number(project: &Project) -> usize {
    let (doc, _) =
        crab_schematic::build_document_unchecked(project, &library(), crab_schematic::Lang::Ru)
            .unwrap();
    doc.sheets
        .iter()
        .position(|s| s.id == Some(crab_core::SheetId::Power(0)))
        .unwrap()
        + 1
}

/// A phase carried on to another sheet takes the neutral with it.
#[test]
fn a_phase_carried_on_takes_the_neutral() {
    use crab_schematic::ItemKind;
    let mut project = pump(ONE_POLE);
    let first = first_power_number(&project);
    project.panel_layout.set_bus_line_to(0, 0, Some(first + 1));
    let sheets = power_sheets(&project);
    let buses: Vec<usize> = sheets[1]
        .items
        .iter()
        .filter_map(|i| match i.kind {
            ItemKind::Bus { k, .. } => Some(k),
            _ => None,
        })
        .collect();
    assert!(buses.contains(&0), "{buses:?}");
    assert!(buses.contains(&3), "N comes along: {buses:?}");
    assert!(!buses.contains(&1), "{buses:?}");
}

/// The rows of a line move up and down by hand.
#[test]
fn the_rows_of_a_line_move_up_and_down() {
    use crab_schematic::Op;
    let row_y = |project: &Project| {
        power_sheets(project)[0]
            .ops
            .iter()
            .find_map(|op| match op {
                Op::Text { text, y, .. } if text == "L1.1" => Some(*y),
                _ => None,
            })
            .unwrap()
    };
    let mut project = pump(ONE_POLE);
    let before = row_y(&project);
    project
        .panel_layout
        .set_shift(&crab_schematic::power::rows_key("W1", 0), 0.0, 50.0);
    assert!((row_y(&project) - before - 50.0).abs() < 0.5);
}

/// A marked main device stays across the entering lines in column 1 even when it branches to
/// multiple downstream breakers or when another circuit hangs directly on the feed.
#[test]
fn main_device_stays_in_column_one_with_branches_and_multiple_feed_chains() {
    let panel = r#"
supply = "ac400"

[[device]]
id = "X1"
kind = "feed"
load = "Q1"

[[device]]
id = "Q1"
kind = "breaker"
poles = 3
main = true
load = "Q2"

[[device]]
id = "Q2"
kind = "breaker"
poles = 3

[[device]]
id = "Q3"
kind = "breaker"
poles = 3
from = "Q1"

[[device]]
id = "Q4"
kind = "breaker"
poles = 3
"#;
    let project = pump(panel);
    let (q1_x, q1_y) = port_at_y(&project, "Q1");
    let (q2_x, q2_y) = port_at_y(&project, "Q2");
    let (q3_x, q3_y) = port_at_y(&project, "Q3");
    let (q4_x, q4_y) = port_at_y(&project, "Q4");
    assert!(
        q1_y > q2_y && q1_y > q3_y && q1_y > q4_y,
        "{q1_y} {q2_y} {q3_y} {q4_y}"
    );
    assert!(
        q1_x < q2_x && q1_x < q3_x && q1_x < q4_x,
        "{q1_x} {q2_x} {q3_x} {q4_x}"
    );
}
