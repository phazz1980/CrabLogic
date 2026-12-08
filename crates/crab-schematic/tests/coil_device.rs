//! Main contacts on the coil of another device (`specs/panel-coil-device`): a contactor with `of`.

use std::path::PathBuf;

use crab_core::{Library, Panel, Project};
use crab_schematic::nets::terminals_of;
use crab_schematic::{build_document_unchecked, build_nets, Lang, BOARD};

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

/// K1 has the coil (bound to `pump`) and its own main contacts; K2 is the main contacts of the
/// coil of K1 and feeds the second motor.
const PANEL: &str = r#"
supply = "ac230"
[[device]]
id = "X1"
kind = "feed"
load = "Q1"
[[device]]
id = "Q1"
kind = "breaker"
load = "K1"
[[device]]
id = "K1"
kind = "contactor"
bind = "pump"
load = "M1"
[[device]]
id = "K2"
kind = "contactor"
of = "K1"
from = "Q1"
load = "M2"
[[device]]
id = "M1"
kind = "motor"
[[device]]
id = "M2"
kind = "motor"
[[device]]
id = "B1"
kind = "sensor"
bind = "sensor.out"
"#;

#[test]
fn contacts_of_another_coil_have_no_coil_of_their_own() {
    let project = pump(PANEL);
    let nets = build_nets(&project, &library());
    // Only the coil of K1 is on a terminal of the board; nothing drives K2.
    assert!(nets.board_terminals.iter().all(|t| t.device != "K2"));
    assert!(nets.board_terminals.iter().any(|t| t.device == "K1"));
    assert!(nets.wires.iter().all(|w| {
        !(w.from.device == "K2" && w.from.terminal.starts_with('A'))
            && !(w.to.device == "K2" && w.to.terminal.starts_with('A'))
    }));
    assert!(nets.wires.iter().any(|w| w.from.device == BOARD));
    // K2 has the poles only, no `A1`/`A2`.
    let panel = &project.panel;
    let terminals = terminals_of(panel, panel.device("K2").unwrap());
    assert!(
        !terminals.iter().any(|t| t.starts_with('A')),
        "{terminals:?}"
    );
    assert!(terminals.contains(&"1".to_owned()));
    let own = terminals_of(panel, panel.device("K1").unwrap());
    assert!(own.contains(&"A1".to_owned()) && own.contains(&"A2".to_owned()));
}

#[test]
fn the_symbol_is_drawn_and_refers_to_the_coil_of_the_target() {
    let (doc, _) = build_document_unchecked(&pump(PANEL), &library(), Lang::Ru).unwrap();
    // The power symbol is there; the coil is drawn once, under K1 only.
    let k2 = doc.power_at.get("K2").expect("K2 on a power sheet");
    assert!(!doc.coil_at.contains_key("K2"));
    let coil = doc.coil_at.get("K1").expect("coil of K1").to_string();
    let body = &doc.sheets[k2.sheet - 1].body;
    // The reference under both K1 and K2 is the place of the coil of K1.
    let refs = body.matches(&format!("\"{coil}\"")).count();
    assert!(refs >= 2, "{refs} refs to {coil}");
}

#[test]
fn a_contactor_without_of_still_has_its_own_coil() {
    let project = pump(&PANEL.replace("of = \"K1\"\n", ""));
    let (doc, _) = build_document_unchecked(&project, &library(), Lang::Ru).unwrap();
    // With an empty `of` K2 is a plain contactor again (the check asks for its binding).
    assert!(!doc.coil_at.contains_key("K2"));
    assert!(doc.power_at.contains_key("K2"));
    assert!(project
        .panel
        .has_own_coil(project.panel.device("K2").unwrap()));
}

/// The contact table under a coil is a symbol of its own (`K1/table`) that the offset of the
/// layout moves, like the coil.
#[test]
fn the_contact_table_moves_by_its_own_offset() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    let origin = |project: &Project| {
        let (doc, _) = build_document_unchecked(project, &lib, Lang::Ru).unwrap();
        doc.sheets
            .iter()
            .flat_map(|s| s.items.iter())
            .find_map(|i| match &i.kind {
                crab_schematic::ItemKind::Symbol { device, origin, .. } if device == "K1/table" => {
                    Some(*origin)
                }
                _ => None,
            })
    };
    let before = origin(&project).expect("table of K1 drawn");
    project
        .panel_layout
        .set_shift("control:K1/table", 40.0, 20.0);
    let after = origin(&project).unwrap();
    assert_eq!((after.0 - before.0, after.1 - before.1), (40.0, 20.0));
}

/// A worked-out wire the user deleted (`panel.cut`) is left out of the nets.
#[test]
fn a_cut_wire_leaves_the_nets() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    let wires = build_nets(&project, &lib).wires;
    let key = wires.first().expect("pump has wires").key();
    project.panel.cut.push(key.clone());
    let after = build_nets(&project, &lib).wires;
    assert_eq!(after.len(), wires.len() - 1);
    assert!(after.iter().all(|w| w.key() != key));
}

/// A wire turned into a break is a line again when turned back, and keeps its bend points.
#[test]
fn a_broken_wire_flag_does_not_lose_the_points() {
    let mut layout = crab_core::PanelLayout::default();
    layout.add_wire_point("A:1>B:2", 0, (10.0, 20.0));
    layout.set_broken("A:1>B:2", true);
    assert!(layout.is_broken("A:1>B:2"));
    assert_eq!(layout.wire_points("A:1>B:2"), &[(10.0, 20.0)]);
    layout.set_broken("A:1>B:2", false);
    assert!(!layout.is_broken("A:1>B:2"));
    assert_eq!(layout.wire_points("A:1>B:2"), &[(10.0, 20.0)]);
}

/// A deleted wire of the power chain is not drawn on the power sheet either.
#[test]
fn a_cut_wire_is_not_drawn_on_the_power_sheet() {
    let lib = library();
    let project = Project::load(repo_path("examples/pump")).unwrap();
    let drawn = |project: &Project| -> Vec<String> {
        let (doc, _) = build_document_unchecked(project, &lib, Lang::Ru).unwrap();
        doc.sheets
            .iter()
            .filter(|s| matches!(s.id, Some(crab_core::SheetId::Power(_))))
            .flat_map(|s| s.items.iter())
            .filter_map(|i| match &i.kind {
                crab_schematic::ItemKind::Wire { key, .. } => Some(key.clone()),
                _ => None,
            })
            .collect()
    };
    let before = drawn(&project);
    assert!(!before.is_empty());
    for key in before {
        let mut cut = project.clone();
        cut.panel.cut.push(key.clone());
        let after = drawn(&cut);
        assert!(!after.contains(&key), "{key} still drawn: {after:?}");
    }
}

/// A motor and a terminal block put on a sheet by hand are drawn with their own symbols, with the
/// conductors and the earth as terminals to wire.
#[test]
fn a_hand_placed_motor_and_terminal_block_take_their_shape() {
    let lib = library();
    for (source, id) in [("M1", "M9"), ("X2", "X9")] {
        let mut project = Project::load(repo_path("examples/pump")).unwrap();
        // A new device that no chain draws: connected to nothing yet.
        let mut device = project.panel.device(source).unwrap().clone();
        device.id = id.to_owned();
        device.load.clear();
        device.free = true;
        project.panel.devices.push(device);
        project
            .panel_layout
            .place(id, crab_core::SheetId::Control(0), 300.0, 300.0);
        let (doc, _) = build_document_unchecked(&project, &lib, Lang::Ru).unwrap();
        let sheet = doc
            .sheets
            .iter()
            .find(|s| s.id == Some(crab_core::SheetId::Control(0)))
            .unwrap();
        let ports: Vec<String> = sheet
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                crab_schematic::ItemKind::Symbol { device, ports, .. } if device == id => {
                    Some(ports.iter().map(|p| p.name.clone()).collect::<Vec<_>>())
                }
                _ => None,
            })
            .flatten()
            .collect();
        for name in ["L", "N", "PE"] {
            assert!(ports.iter().any(|p| p == name), "{id}: {name} in {ports:?}");
        }
    }
}

/// A terminal block that continues another goes on with its numbers; the earth terminal is
/// optional.
#[test]
fn a_terminal_block_continues_another_and_may_lack_the_earth() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    let mut next = project.panel.device("X2").unwrap().clone();
    next.id = "X9".to_owned();
    next.load.clear();
    next.of = "X2".to_owned();
    project.panel.devices.push(next);
    let panel = &project.panel;
    // L, N and PE of X2 come before the first terminal of X9.
    assert_eq!(panel.terminal_offset(panel.device("X9").unwrap()), 3);
    assert_eq!(panel.terminal_offset(panel.device("X2").unwrap()), 0);
    assert!(terminals_of(panel, panel.device("X9").unwrap()).contains(&"PE".to_owned()));

    for d in &mut project.panel.devices {
        if d.id == "X2" {
            d.no_pe = true;
        }
    }
    let panel = &project.panel;
    assert!(!terminals_of(panel, panel.device("X2").unwrap()).contains(&"PE".to_owned()));
    assert_eq!(panel.terminal_offset(panel.device("X9").unwrap()), 2);
    // No earth wire to or from X2.
    let nets = build_nets(&project, &lib);
    assert!(nets
        .wires
        .iter()
        .all(|w| !(w.to.device == "X2" && w.to.terminal == "PE")));
}

/// Keys of the wires of `nets` that are not the hand ones.
fn automatic(nets: &crab_schematic::Nets) -> Vec<String> {
    nets.wires
        .iter()
        .map(|w| w.key())
        .filter(|k| !nets.manual.contains(k))
        .collect()
}

#[test]
fn a_coil_wired_to_the_poles_of_its_own_contactor_keeps_the_automatic_wires() {
    let before = automatic(&build_nets(&pump(PANEL), &library()));
    for (from, to) in [("K1:A1", "K1:1"), ("K1:A2", "K1:2"), ("K1:A1", "K1:4")] {
        let text = format!("{PANEL}\n[[link]]\nfrom = \"{from}\"\nto = \"{to}\"\n");
        let nets = build_nets(&pump(&text), &library());
        let after = automatic(&nets);
        // The wire the hand wire replaces at the coil terminal is the only one that goes.
        let lost: Vec<_> = before
            .iter()
            .filter(|k| !after.contains(k) && !k.contains(":A"))
            .collect();
        assert!(lost.is_empty(), "{from}>{to} lost {lost:?}");
        assert!(nets.manual.contains(&format!("{from}>{to}")));
    }
}

#[test]
fn a_coil_wired_to_a_breaker_pole_keeps_the_wire_that_feeds_it() {
    let before = automatic(&build_nets(&pump(PANEL), &library()));
    for pole in ["1", "2", "3", "4"] {
        // Drawn from the coil or from the pole: the same.
        for (from, to) in [
            ("K1:A1".to_owned(), format!("Q1:{pole}")),
            (format!("Q1:{pole}"), "K1:A1".to_owned()),
        ] {
            let text = format!(
                "{PANEL}
[[link]]
from = \"{from}\"
to = \"{to}\"
"
            );
            let after = automatic(&build_nets(&pump(&text), &library()));
            // The coil's own board wire is the one replaced, nothing else.
            let lost: Vec<_> = before
                .iter()
                .filter(|k| !after.contains(k) && !k.contains(":A"))
                .collect();
            assert!(lost.is_empty(), "{from}>{to} lost {lost:?}");
        }
    }
}

#[test]
fn a_coil_wired_to_a_load_keeps_the_wire_that_feeds_that_terminal() {
    let before = automatic(&build_nets(&pump(PANEL), &library()));
    let nets = build_nets(&pump(PANEL), &library());
    let fed: Vec<&str> = nets
        .wires
        .iter()
        .filter(|w| w.to.device == "M1")
        .map(|w| w.to.terminal.as_str())
        .collect();
    assert!(!fed.is_empty());
    for terminal in fed {
        let text = format!(
            "{PANEL}
[[link]]
from = \"K1:A2\"
to = \"M1:{terminal}\"
"
        );
        let after = automatic(&build_nets(&pump(&text), &library()));
        let lost: Vec<_> = before
            .iter()
            .filter(|k| !after.contains(k) && !k.contains(":A"))
            .collect();
        assert!(lost.is_empty(), "M1:{terminal} lost {lost:?}");
    }
}
