//! Hand wires between sheets and to the supply lines (`specs/panel-palette`, tasks 3 and 4): a wire
//! whose other end is on another sheet breaks off with the place of that end, a wire to a bus ends
//! on the line of the sheet that draws it, or breaks off with the name of the line. The automatic
//! wires that no sheet draws are drawn the same way (task 7a).

use std::collections::HashSet;
use std::path::PathBuf;

use crab_core::{Library, PanelLayout, Project, SheetId};
use crab_schematic::{
    build_document_unchecked, build_nets, control, power, Document, Format, Item, ItemKind, Lang,
    Nets, Op, Page, Sheet, TerminalXrefs, Xrefs,
};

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

/// A sensor on the board (it makes a control sheet) and two contactors that are not in a power
/// chain. Each test adds its links and puts its coils by hand.
const PANEL: &str = r#"
supply = "ac230"

[[device]]
id = "B1"
kind = "sensor"
bind = "sensor"

[[device]]
id = "K1"
kind = "contactor"
free = true

[[device]]
id = "K2"
kind = "contactor"
free = true
"#;

/// The project of the pump example with the panel `panel`, the given links and the coils put by
/// hand (`(key, sheet)`).
fn project_in(panel: &str, links: &str, coils: &[(&str, SheetId)]) -> Project {
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    project.panel = toml::from_str(&format!("{panel}\n{links}")).unwrap();
    project.panel_layout = PanelLayout::default();
    for (key, sheet) in coils {
        project.panel_layout.place(key, *sheet, 300.0, 300.0);
    }
    project
}

/// [`project_in`] with the panel `PANEL`.
fn project(links: &str, coils: &[(&str, SheetId)]) -> Project {
    project_in(PANEL, links, coils)
}

/// A feed, a breaker with its motor (a power sheet), a breaker and a contactor that are not in a
/// power chain (put by hand). `supply` is the supply of the panel.
fn chain(supply: &str) -> String {
    format!(
        r#"
supply = "{supply}"

[[device]]
id = "X1"
kind = "feed"

[[device]]
id = "Q1"
kind = "breaker"
load = "M1"

[[device]]
id = "M1"
kind = "motor"

[[device]]
id = "Q8"
kind = "breaker"
free = true

[[device]]
id = "K1"
kind = "contactor"
free = true
"#
    )
}

fn document(project: &Project) -> Document {
    build_document_unchecked(project, &library(), Lang::Ru)
        .unwrap()
        .0
}

/// The sheet with the document number `number` (the title sheet is 1).
fn sheet(doc: &Document, number: usize) -> &Sheet {
    &doc.sheets[number - 1]
}

/// The document number of the drawing sheet `id`.
fn number_of(doc: &Document, id: SheetId) -> usize {
    doc.sheets
        .iter()
        .position(|s| s.id == Some(id))
        .map(|i| i + 1)
        .unwrap_or_else(|| panic!("no sheet {id:?}"))
}

/// The item of the wire `key` on the sheet, if it is drawn there.
fn wire<'a>(sheet: &'a Sheet, key: &str) -> Option<&'a Item> {
    sheet
        .items
        .iter()
        .find(|i| matches!(&i.kind, ItemKind::Wire { key: k, .. } if k == key))
}

/// The end points of the lines of the wire `key` on the sheet.
fn wire_ends(sheet: &Sheet, key: &str) -> Vec<(f32, f32)> {
    wire(sheet, key)
        .into_iter()
        .flat_map(|item| item.ops.iter().map(|&i| &sheet.ops[i]))
        .filter_map(|op| match op {
            Op::Line { points, .. } => points.last().copied(),
            _ => None,
        })
        .collect()
}

/// Whether the sheet writes the text `text`: a break mark's reference or the name of a line. The
/// texts of a sheet are items of their own (labels the user can move), not parts of the wire.
fn says(sheet: &Sheet, text: &str) -> bool {
    sheet
        .ops
        .iter()
        .any(|op| matches!(op, Op::Text { text: t, .. } if t == text))
}

#[test]
fn a_wire_to_another_sheet_breaks_off_with_the_place_of_its_other_end() {
    let project = project(
        "[[link]]\nfrom = \"K1:A1\"\nto = \"B1:S\"\n",
        &[("K1/coil", SheetId::Free(0))],
    );
    let doc = document(&project);
    let key = "K1:A1>B1:S";
    let free = number_of(&doc, SheetId::Free(0));
    let control = number_of(&doc, SheetId::Control(0));
    // The sensor's terminal is drawn on the control sheet, the coil's on the free one.
    let there = &doc.terminal_at[&("B1".to_owned(), "S".to_owned())];
    let back = &doc.terminal_at[&("K1".to_owned(), "A1".to_owned())];
    assert_eq!(there.sheet, control);
    assert_eq!(back.sheet, free);
    assert!(wire(sheet(&doc, free), key).is_some());
    assert!(wire(sheet(&doc, control), key).is_some());
    assert!(says(sheet(&doc, free), &there.to_string()));
    assert!(says(sheet(&doc, control), &back.to_string()));
}

#[test]
fn a_wire_to_a_bus_ends_on_the_rail_of_the_sheet_that_draws_it() {
    let project = project(
        "[[link]]\nfrom = \"K2:A2\"\nto = \"bus:0V\"\n",
        &[("K2/coil", SheetId::Control(0))],
    );
    let doc = document(&project);
    let key = "K2:A2>bus:0V";
    let on = sheet(&doc, number_of(&doc, SheetId::Control(0)));
    // The `0V` rail stands 180 above the bottom of the body (`ZERO_RAIL_DY`).
    let rail_y = doc.page.y1() - 180.0;
    let ends = wire_ends(on, key);
    assert!(
        ends.iter().any(|&(_, y)| (y - rail_y).abs() < 0.01),
        "{ends:?} must end on the rail at {rail_y}"
    );
    // Only the vertical wire: no stub with a break mark.
    assert_eq!(ends.len(), 1, "{ends:?}");
}

#[test]
fn a_wire_to_a_bus_breaks_off_with_the_name_of_the_line_where_it_is_not_drawn() {
    let project = project(
        "[[link]]\nfrom = \"K1:A2\"\nto = \"bus:0V\"\n",
        &[("K1/coil", SheetId::Free(0))],
    );
    let doc = document(&project);
    let key = "K1:A2>bus:0V";
    let on = sheet(&doc, number_of(&doc, SheetId::Free(0)));
    assert!(wire(on, key).is_some());
    assert!(says(on, "0V"));
    // The line is not drawn here: no place of another sheet is written.
    assert!(!on
        .ops
        .iter()
        .any(|op| matches!(op, Op::Text { text, .. } if text.starts_with('/'))));
}

#[test]
fn the_wire_list_names_a_bus_end_by_its_line() {
    let project = project(
        "[[link]]\nfrom = \"K1:A2\"\nto = \"bus:0V\"\n",
        &[("K1/coil", SheetId::Free(0))],
    );
    let doc = document(&project);
    let row = doc
        .tables
        .wires
        .rows
        .iter()
        .find(|row| row[2] == "K1:A2")
        .expect("the wire is in the list");
    assert_eq!(row[3], "0V");
}

#[test]
fn a_bus_that_no_line_of_the_supply_has_is_no_wire() {
    let project = project(
        "[[link]]\nfrom = \"K1:A2\"\nto = \"bus:X9\"\n",
        &[("K1/coil", SheetId::Free(0))],
    );
    let (doc, nets) = build_document_unchecked(&project, &library(), Lang::Ru).unwrap();
    let key = "K1:A2>bus:X9";
    assert!(nets.wires.iter().all(|w| w.key() != key));
    assert!(doc.sheets.iter().all(|s| wire(s, key).is_none()));
}

/// The end points of the wire `key`: the pairs of points of its lines.
fn wire_segments(sheet: &Sheet, key: &str) -> Vec<((f32, f32), (f32, f32))> {
    wire(sheet, key)
        .into_iter()
        .flat_map(|item| item.ops.iter().map(|&i| &sheet.ops[i]))
        .filter_map(|op| match op {
            Op::Line { points, .. } => Some(points.clone()),
            _ => None,
        })
        .flat_map(|points| points.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>())
        .collect()
}

#[test]
fn a_wire_to_a_terminal_of_the_power_sheet_breaks_off_with_its_place() {
    let project = project_in(
        &chain("ac230"),
        "[[link]]\nfrom = \"K1:A1\"\nto = \"Q1:1\"\n",
        &[("K1/coil", SheetId::Free(0))],
    );
    let doc = document(&project);
    let key = "K1:A1>Q1:1";
    let power = number_of(&doc, SheetId::Power(0));
    let free = number_of(&doc, SheetId::Free(0));
    let there = &doc.terminal_at[&("Q1".to_owned(), "1".to_owned())];
    let back = &doc.terminal_at[&("K1".to_owned(), "A1".to_owned())];
    assert_eq!(there.sheet, power);
    assert_eq!(back.sheet, free);
    assert!(wire(sheet(&doc, power), key).is_some());
    assert!(says(sheet(&doc, free), &there.to_string()));
    assert!(says(sheet(&doc, power), &back.to_string()));
}

#[test]
fn a_wire_to_a_supply_line_ends_on_its_line_with_a_junction() {
    let mut project = project_in(
        &chain("ac400"),
        "[[link]]\nfrom = \"Q8:1\"\nto = \"bus:L1\"\n",
        &[],
    );
    // The lines of the sheet end under the devices of the chain: the breaker stands over the lines
    // (its terminal at x = 200), not beyond their ends.
    project
        .panel_layout
        .place("Q8", SheetId::Power(0), 130.0, 300.0);
    let (doc, nets) = build_document_unchecked(&project, &library(), Lang::Ru).unwrap();
    let key = "Q8:1>bus:L1";
    let on = sheet(&doc, number_of(&doc, SheetId::Power(0)));
    // The vertical wire from the breaker's terminal, down or up to the line.
    let segments = wire_segments(on, key);
    let &(start, end) = segments
        .iter()
        .find(|(a, b)| a.0 == b.0 && a.1 != b.1)
        .unwrap_or_else(|| panic!("no vertical wire in {segments:?}"));
    let (x, y) = end;
    // The line `L1` runs through that point: a horizontal segment at `y` covers `x`.
    let on_line = on.ops.iter().any(|op| match op {
        Op::Line { points, .. } => points.windows(2).any(|w| {
            (w[0].1 - y).abs() < 0.01
                && (w[1].1 - y).abs() < 0.01
                && w[0].0.min(w[1].0) <= x
                && x <= w[0].0.max(w[1].0)
        }),
        _ => false,
    });
    assert!(on_line, "the wire from {start:?} must end on a line at {y}");
    // The junction dot where the wire meets the line.
    assert!(on.ops.iter().any(|op| matches!(
        op,
        Op::Dot { x: dx, y: dy, .. } if (dx - x).abs() < 0.01 && (dy - y).abs() < 0.01
    )));
    // The wire carries the number of the L1 conductor of the feed.
    let line = nets
        .wires
        .iter()
        .find(|w| w.from.device == "X1" && w.from.terminal == "L1")
        .expect("the feed's L1 conductor");
    let hand = nets
        .wires
        .iter()
        .find(|w| w.key() == key)
        .expect("hand wire");
    assert_eq!(hand.number, line.number);
}

#[test]
fn a_wire_to_the_0v_line_has_the_number_of_the_automatic_0v_wires() {
    // The pump's contactor `K1` has its coil wired to the 0 V line by the generator.
    let mut text = std::fs::read_to_string(repo_path("examples/pump/panel.toml")).unwrap();
    text.push_str(
        "\n[[device]]\nid = \"K9\"\nkind = \"contactor\"\nfree = true\n\n\
         [[link]]\nfrom = \"K9:A2\"\nto = \"bus:0V\"\n",
    );
    let project = project_in(&text, "", &[("K9/coil", SheetId::Control(0))]);
    let (_, nets) = build_document_unchecked(&project, &library(), Lang::Ru).unwrap();
    let auto = nets
        .wires
        .iter()
        .find(|w| w.from.device == "K1" && w.from.terminal == "A2")
        .expect("the coil of K1 is wired to 0 V");
    assert_eq!(auto.to.terminal, "0V");
    let hand = nets
        .wires
        .iter()
        .find(|w| w.key() == "K9:A2>bus:0V")
        .expect("the hand wire");
    assert_eq!(hand.number, auto.number);
}

/// The wires that are not hand wires to a supply line, by key and number, sorted.
fn automatic_wires(nets: &Nets) -> Vec<(String, u32)> {
    let mut wires: Vec<(String, u32)> = nets
        .wires
        .iter()
        .filter(|w| w.from.device != "bus" && w.to.device != "bus")
        .map(|w| (w.key(), w.number))
        .collect();
    wires.sort();
    wires
}

/// The symbols of the power sheets with their places.
fn power_symbols(doc: &Document) -> Vec<(usize, String, (f32, f32))> {
    let mut found = Vec::new();
    for (index, sheet) in doc.sheets.iter().enumerate() {
        for item in &sheet.items {
            if let ItemKind::Symbol {
                view: "power",
                device,
                origin,
                ..
            } = &item.kind
            {
                found.push((index, device.clone(), *origin));
            }
        }
    }
    found
}

#[test]
fn a_bus_link_on_a_chained_terminal_leaves_the_chain_as_it_is() {
    let base = project_in(&chain("ac400"), "", &[]);
    let linked = project_in(
        &chain("ac400"),
        "[[link]]\nfrom = \"Q1:1\"\nto = \"bus:L1\"\n",
        &[],
    );
    let (base_doc, base_nets) = build_document_unchecked(&base, &library(), Lang::Ru).unwrap();
    let (doc, nets) = build_document_unchecked(&linked, &library(), Lang::Ru).unwrap();
    // The automatic wires keep their numbers, the feed's L1 wire to the breaker among them.
    assert_eq!(automatic_wires(&base_nets), automatic_wires(&nets));
    // The devices of the chain stand where they stood.
    assert_eq!(power_symbols(&base_doc), power_symbols(&doc));
    // The hand wire joins the same potential: the number of the L1 conductor of the feed.
    let feed = nets
        .wires
        .iter()
        .find(|w| w.from.device == "X1" && w.from.terminal == "L1")
        .expect("the feed's L1 conductor");
    let hand = nets
        .wires
        .iter()
        .find(|w| w.key() == "Q1:1>bus:L1")
        .expect("the hand wire");
    assert_eq!(hand.number, feed.number);
}

/// The example pump with the coil of `K1` put by hand on `sheet` (or not put by hand). Its
/// auxiliary contact `Q1_1` in series with the coil is left out, so that the wire into `A1` is the
/// one from the channel (the series case has its own test).
fn pump_with_coil(sheet: Option<SheetId>) -> Project {
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    project.panel.devices.retain(|d| d.id != "Q1_1");
    if let Some(sheet) = sheet {
        project.panel_layout.place("K1/coil", sheet, 300.0, 300.0);
    }
    project
}

fn document_and_nets(project: &Project) -> (Document, Nets) {
    build_document_unchecked(project, &library(), Lang::Ru).unwrap()
}

/// The key of the wire that has `device:terminal` at one of its ends.
fn wire_key_at(nets: &Nets, device: &str, terminal: &str) -> String {
    nets.wires
        .iter()
        .find(|w| {
            (w.from.device == device && w.from.terminal == terminal)
                || (w.to.device == device && w.to.terminal == terminal)
        })
        .map(|w| w.key())
        .unwrap_or_else(|| panic!("no wire at {device}:{terminal}"))
}

/// How many wire items with the key `key` the document draws, on all the sheets.
fn wire_items(doc: &Document, key: &str) -> usize {
    doc.sheets
        .iter()
        .flat_map(|s| &s.items)
        .filter(|i| matches!(&i.kind, ItemKind::Wire { key: k, .. } if k == key))
        .count()
}

#[test]
fn a_coil_put_by_hand_on_a_free_sheet_is_wired_to_the_channel_and_the_zero_rail_both_ways() {
    let (_, plain) = document_and_nets(&pump_with_coil(None));
    let (doc, nets) = document_and_nets(&pump_with_coil(Some(SheetId::Free(0))));
    let control_no = number_of(&doc, SheetId::Control(0));
    let free_no = number_of(&doc, SheetId::Free(0));
    let (control, free) = (sheet(&doc, control_no), sheet(&doc, free_no));
    // One coil of K1: the hand one. The ladder draws no coil of its own.
    let coils = doc
        .sheets
        .iter()
        .flat_map(|s| &s.items)
        .filter(|i| i.device() == Some("K1/coil"))
        .count();
    assert_eq!(coils, 1);
    assert!(!doc.sheets.iter().flat_map(|s| &s.items).any(|i| matches!(
        &i.kind,
        ItemKind::Symbol { view: "control", device, .. } if device == "K1"
    )));
    // The wire from the channel to A1: a stub on the control sheet and on the free sheet, each
    // with the place of the other end.
    let key = wire_key_at(&nets, "K1", "A1");
    let (channel, _) = key.split_once('>').unwrap();
    assert!(channel.starts_with("A1:"), "{key}");
    let (chan_device, chan_terminal) = channel.split_once(':').unwrap();
    assert_eq!(wire_items(&doc, &key), 2);
    assert!(wire(control, &key).is_some());
    assert!(wire(free, &key).is_some());
    let coil_at = doc.terminal_at[&("K1".to_owned(), "A1".to_owned())].clone();
    let channel_at = doc.terminal_at[&(chan_device.to_owned(), chan_terminal.to_owned())].clone();
    assert_eq!(coil_at.sheet, free_no);
    assert_eq!(channel_at.sheet, control_no);
    assert!(says(control, &coil_at.to_string()));
    assert!(says(free, &channel_at.to_string()));
    // A2 to 0V: a labelled `0V` break on the free sheet, drawn once.
    let ground = wire_key_at(&nets, "K1", "A2");
    assert!(wire(free, &ground).is_some());
    assert!(says(free, "0V"));
    assert_eq!(wire_items(&doc, &ground), 1);
    // The numbers do not depend on where the coil is.
    assert_eq!(nets.wire_numbers(), plain.wire_numbers());
}

#[test]
fn a_coil_put_by_hand_on_the_control_sheet_is_one_routed_wire_there() {
    let (doc, nets) = document_and_nets(&pump_with_coil(Some(SheetId::Control(0))));
    let control_no = number_of(&doc, SheetId::Control(0));
    let key = wire_key_at(&nets, "K1", "A1");
    // Both ends are on the control sheet: one wire, drawn there, no break.
    assert_eq!(wire_items(&doc, &key), 1);
    assert!(wire(sheet(&doc, control_no), &key).is_some());
    assert_eq!(
        doc.terminal_at[&("K1".to_owned(), "A1".to_owned())].sheet,
        control_no
    );
}

#[test]
fn the_generator_draws_every_wire_of_the_pump_example() {
    let project = Project::load(repo_path("examples/pump")).unwrap();
    let nets = build_nets(&project, &library());
    let page = Page::new(Format::default());
    let (none, no_terminals) = (Xrefs::new(), TerminalXrefs::new());
    let (power, power_at, _, _) = power::power_sheets(
        &project.panel,
        &project.panel_layout,
        &nets,
        Lang::Ru,
        2,
        &none,
        &no_terminals,
        None,
        &page,
    )
    .unwrap();
    let (control, _, _) = control::control_sheets(
        &project,
        &nets,
        Lang::Ru,
        2 + power.len(),
        &power_at,
        &none,
        &no_terminals,
        None,
        &page,
    );
    // The wires the generator draws on the sheets; the general path has nothing to add to them.
    let drawn: HashSet<String> = power
        .iter()
        .chain(&control)
        .flat_map(|s| &s.items)
        .filter_map(|i| match &i.kind {
            ItemKind::Wire { key, .. } => Some(key.clone()),
            _ => None,
        })
        .collect();
    for wire in nets
        .wires
        .iter()
        .filter(|w| !nets.manual.contains(&w.key()))
    {
        assert!(drawn.contains(&wire.key()), "{} is not drawn", wire.key());
    }
}

#[test]
fn a_contact_in_series_with_a_coil_put_by_hand_is_wired_to_it_on_both_sheets() {
    // The auxiliary contact `Q1_1` stays in series with `K1`: its wire into `A1` is drawn on the
    // control sheet (the contact is there) and on the free sheet (the coil is there).
    let (doc, nets) = document_and_nets(&Project {
        panel_layout: pump_with_coil(Some(SheetId::Free(0))).panel_layout,
        ..Project::load(repo_path("examples/pump")).unwrap()
    });
    let key = wire_key_at(&nets, "K1", "A1");
    assert!(key.starts_with("Q1_1:"), "{key}");
    assert_eq!(wire_items(&doc, &key), 2);
    let control = sheet(&doc, number_of(&doc, SheetId::Control(0)));
    let free = sheet(&doc, number_of(&doc, SheetId::Free(0)));
    assert!(wire(control, &key).is_some());
    assert!(wire(free, &key).is_some());
    assert_eq!(
        doc.sheets
            .iter()
            .flat_map(|s| &s.items)
            .filter(|i| i.device() == Some("K1/coil"))
            .count(),
        1
    );
}

#[test]
fn a_wire_from_a_contact_to_a_supply_line_ends_on_the_line_not_in_a_reference() {
    let panel = format!(
        "{}\n[[device]]\nid = \"S5\"\nkind = \"aux\"\nfree = true\npins = \"13-14\"\n",
        chain("ac400")
    );
    let mut project = project_in(&panel, "[[link]]\nfrom = \"S5:13\"\nto = \"bus:L1\"\n", &[]);
    // Far right of the lines: only a carried line reaches the wire.
    project
        .panel_layout
        .place("S5", SheetId::Power(0), 600.0, 300.0);
    let (doc, _) = build_document_unchecked(&project, &library(), Lang::Ru).unwrap();
    let on = sheet(&doc, number_of(&doc, SheetId::Power(0)));
    let segments = wire_segments(on, "S5:13>bus:L1");
    let &(_, (x, y)) = segments
        .iter()
        .find(|(a, b)| a.0 == b.0 && a.1 != b.1)
        .unwrap_or_else(|| panic!("no vertical wire in {segments:?}"));
    // A reference is a short stub in the air: the wire must end on a line that covers its x.
    let on_line = on.ops.iter().any(|op| match op {
        Op::Line { points, .. } => points.windows(2).any(|w| {
            (w[0].1 - y).abs() < 0.01
                && (w[1].1 - y).abs() < 0.01
                && w[0].0.min(w[1].0) <= x
                && x <= w[0].0.max(w[1].0)
        }),
        _ => false,
    });
    assert!(on_line, "the wire must end on a line, it ends at {x},{y}");
}

/// Whether the axis-aligned segment `p`-`q` runs through the inside of the rectangle `r`.
fn runs_through(p: (f32, f32), q: (f32, f32), r: &crab_schematic::hit::Bounds) -> bool {
    let (x1, y1) = r.max();
    p.0.min(q.0) < x1 && p.0.max(q.0) > r.x && p.1.min(q.1) < y1 && p.1.max(q.1) > r.y
}

#[test]
fn a_hand_wire_does_not_run_through_the_symbols_of_its_sheet() {
    let mut project = project_in(
        &chain("ac400"),
        "[[link]]\nfrom = \"K1:A2\"\nto = \"M1:L1\"\n",
        &[],
    );
    project
        .panel_layout
        .place("K1/coil", SheetId::Power(0), 500.0, 150.0);
    let (doc, _) = build_document_unchecked(&project, &library(), Lang::Ru).unwrap();
    let on = sheet(&doc, number_of(&doc, SheetId::Power(0)));
    let segments = wire_segments(on, "K1:A2>M1:L1");
    assert!(segments.len() >= 3, "no wire on the sheet: {segments:?}");
    let symbols: Vec<_> = on
        .items
        .iter()
        .filter(|i| matches!(i.kind, ItemKind::Symbol { .. }))
        .filter_map(|i| crab_schematic::hit::item_bounds(on, i))
        .map(|b| b.expand(-2.0))
        .collect();
    // The first and the last segment leave the terminals, which may lie inside the box of their
    // own symbol (with its label): only the way between them must stay clear.
    let inner = &segments[1..segments.len() - 1];
    for &(p, q) in inner {
        for r in &symbols {
            assert!(!runs_through(p, q, r), "{p:?}-{q:?} runs through {r:?}");
        }
    }
}

/// A wire bent at a point goes through it, and every segment of it stays horizontal or vertical.
#[test]
fn a_coil_wire_bent_at_a_point_passes_it_and_stays_orthogonal() {
    let mut project = project_in(
        &chain("ac400"),
        "[[link]]
from = \"K1:A2\"
to = \"M1:L1\"
",
        &[],
    );
    // The coil stands below the load: `A2` leaves downwards, the load is above it.
    project
        .panel_layout
        .place("K1/coil", SheetId::Power(0), 545.0, 385.0);
    let key = "K1:A2>M1:L1";
    let (doc, _) = build_document_unchecked(&project, &library(), Lang::Ru).unwrap();
    let start = wire_segments(sheet(&doc, number_of(&doc, SheetId::Power(0))), key)[0].0;
    // A point to the left of the coil, below its terminal.
    let point = (start.0 - 30.0, start.1 + 40.0);
    project.panel_layout.add_wire_point(key, 0, point);
    let (doc, _) = build_document_unchecked(&project, &library(), Lang::Ru).unwrap();
    let on = sheet(&doc, number_of(&doc, SheetId::Power(0)));
    let segments = wire_segments(on, key);
    assert!(
        segments.iter().any(|(a, b)| *a == point || *b == point),
        "the wire does not pass {point:?}: {segments:?}"
    );
    for (a, b) in &segments {
        assert!(a.0 == b.0 || a.1 == b.1, "not orthogonal: {a:?} {b:?}");
    }
}
