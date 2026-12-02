//! Reconnect and rebind of the electrical panel (`specs/panel-editor`, task 1).

use std::path::PathBuf;

use crab_core::{
    bind_contacts, check_panel, copy_devices, migrate_relay_loads, reassign_contact, rebind_device,
    rewire, Block, ContactForm, DeviceKind, Library, Panel, ParamValue, Project, SheetId, WireEnd,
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

/// The pump example with a panel built from `src`.
fn pump_with(src: &str) -> Project {
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    project.panel = toml::from_str::<Panel>(src).unwrap();
    project
}

fn panel(src: &str) -> Panel {
    toml::from_str(src).unwrap()
}

fn load_of<'a>(panel: &'a Panel, id: &str) -> &'a str {
    &panel.device(id).unwrap().load
}

fn bind_of<'a>(panel: &'a Panel, id: &str) -> &'a str {
    &panel.device(id).unwrap().bind
}

fn errors(project: &Project) -> Vec<String> {
    check_panel(project, &library())
        .errors()
        .map(|d| d.message.clone())
        .collect()
}

/// Q1 feeds K1, K1 feeds M1; Q2 is free; X1 is the feed; B1, BT1, L1, T1 are not in the power
/// graph (sensor, button, load, terminal).
const CHAIN: &str = r#"
[[device]]
id = "X1"
kind = "feed"

[[device]]
id = "Q1"
kind = "breaker"
load = "K1"

[[device]]
id = "Q2"
kind = "breaker"

[[device]]
id = "K1"
kind = "contactor"
bind = "pump"
load = "M1"

[[device]]
id = "M1"
kind = "motor"

[[device]]
id = "B1"
kind = "sensor"
bind = "sensor.out"

[[device]]
id = "BT1"
kind = "button"

[[device]]
id = "L1"
kind = "load"

[[device]]
id = "T1"
kind = "terminal"
"#;

#[test]
fn reconnect_moves_the_feeder_and_releases_the_old_one() {
    let mut p = panel(CHAIN);
    p.reconnect_power("K1", Some("Q2")).unwrap();
    assert_eq!(load_of(&p, "Q1"), "");
    assert_eq!(load_of(&p, "Q2"), "K1");
    assert_eq!(load_of(&p, "K1"), "M1");
}

#[test]
fn reconnect_replaces_the_load_of_the_new_parent() {
    let mut p = panel(CHAIN);
    p.devices.iter_mut().find(|d| d.id == "Q2").unwrap().load = "L1".into();
    p.reconnect_power("K1", Some("Q2")).unwrap();
    assert_eq!(load_of(&p, "Q2"), "K1");
    assert_eq!(load_of(&p, "Q1"), "");
    assert_eq!(load_of(&p, "K1"), "M1");
}

#[test]
fn reconnect_to_none_leaves_the_device_without_a_feeder() {
    let mut p = panel(CHAIN);
    p.reconnect_power("K1", None).unwrap();
    assert!(p.devices.iter().all(|d| d.load != "K1"));
    assert_eq!(load_of(&p, "K1"), "M1");
}

#[test]
fn reconnect_from_a_feed_leaves_the_device_without_a_feeder() {
    let mut p = panel(CHAIN);
    p.reconnect_power("K1", Some("X1")).unwrap();
    assert!(p.devices.iter().all(|d| d.load != "K1"));
    assert_eq!(load_of(&p, "Q1"), "");
    assert_eq!(load_of(&p, "K1"), "M1");
}

#[test]
fn disconnect_power_frees_device_and_clears_links() {
    let mut p = panel(CHAIN);
    p.disconnect_power("K1").unwrap();
    assert_eq!(load_of(&p, "Q1"), "");
    assert_eq!(load_of(&p, "K1"), "");
    assert!(p.device("K1").unwrap().free);
    assert!(p.disconnect_power("nope").is_err());

    p.feed_from("K1", Some("Q1")).unwrap();
    assert!(!p.device("K1").unwrap().free);
    assert_eq!(load_of(&p, "Q1"), "K1");
}

#[test]
fn reconnect_refuses_a_loop_and_changes_nothing() {
    // Q1 feeds K1, which feeds K2.
    let base = panel(
        r#"
[[device]]
id = "Q1"
kind = "breaker"
load = "K1"

[[device]]
id = "K1"
kind = "contactor"
load = "K2"

[[device]]
id = "K2"
kind = "contactor"
"#,
    );
    for (device, parent) in [("Q1", "K2"), ("Q1", "K1"), ("K1", "K2")] {
        let mut p = base.clone();
        let err = p.reconnect_power(device, Some(parent)).unwrap_err();
        assert!(err.contains("замкнулась бы"), "{device} {parent}: {err}");
        assert_eq!(p, base, "{device} {parent}");
    }
}

#[test]
fn reconnect_to_the_same_parent_changes_nothing() {
    let mut p = panel(CHAIN);
    let before = p.clone();
    p.reconnect_power("K1", Some("Q1")).unwrap();
    assert_eq!(p, before);
}

#[test]
fn reconnect_refusals_change_nothing() {
    let cases = [
        ("nope", Some("Q2"), "нет устройства «nope»"),
        ("K1", Some("nope"), "нет устройства «nope»"),
        ("K1", Some("K1"), "не может питать само себя"),
        // Kinds that are never fed by a device.
        ("B1", Some("Q2"), "датчик не питается"),
        ("BT1", Some("Q2"), "кнопка не питается"),
        // Kinds that cannot feed.
        ("Q2", Some("B1"), "датчик не может питать"),
        ("Q2", Some("BT1"), "кнопка не может питать"),
        ("Q2", Some("M1"), "двигатель не может питать"),
        ("Q2", Some("L1"), "нагрузка не может питать"),
    ];
    for (device, parent, message) in cases {
        let mut p = panel(CHAIN);
        let before = p.clone();
        let err = p.reconnect_power(device, parent).unwrap_err();
        assert!(err.contains(message), "{device} {parent:?}: {err}");
        assert_eq!(p, before, "{device} {parent:?}");
    }
}

#[test]
fn bind_and_clear_a_device() {
    let mut project = pump_with(CHAIN);
    rebind_device(&mut project, &library(), "Q2", None).unwrap();
    rebind_device(&mut project, &library(), "K1", None).unwrap();
    assert_eq!(bind_of(&project.panel, "K1"), "");
    rebind_device(&mut project, &library(), "K1", Some("pump")).unwrap();
    assert_eq!(bind_of(&project.panel, "K1"), "pump");
    // The device that already has the tag may keep it.
    rebind_device(&mut project, &library(), "K1", Some("pump")).unwrap();
    assert_eq!(bind_of(&project.panel, "K1"), "pump");
}

#[test]
fn sensor_takes_a_port_of_its_input() {
    let mut project = pump_with(CHAIN);
    rebind_device(&mut project, &library(), "B1", Some("sensor")).unwrap();
    assert_eq!(bind_of(&project.panel, "B1"), "sensor");
    rebind_device(&mut project, &library(), "B1", Some("sensor.out")).unwrap();
    assert_eq!(bind_of(&project.panel, "B1"), "sensor.out");
}

#[test]
fn rebind_refusals_change_nothing() {
    let mut project = pump_with(&format!(
        "{CHAIN}\n[[device]]\nid = \"K2\"\nkind = \"relay\"\n"
    ));
    let cases: [(&str, Option<&str>, &str); 8] = [
        ("Z9", Some("pump"), "нет устройства «Z9»"),
        ("K1", Some("nowhere"), "нет входа или выхода «nowhere»"),
        // Devices the schema does not drive.
        ("Q2", Some("pump"), "автомат не привязывается"),
        ("M1", Some("pump"), "двигатель не привязывается"),
        // Direction: a coil on an input, a sensor on an output.
        ("K2", Some("sensor"), "реле привязывается к выходу платы"),
        ("B1", Some("pump"), "датчик привязывается к входу платы"),
        // A coil or a button needs a digital signal: `sensor` is analog.
        ("BT1", Some("sensor"), "дискретному сигналу"),
        // One device per tag: K1 already has `pump`.
        ("K2", Some("pump"), "уже привязан к -K1"),
    ];
    for (device, tag, message) in cases {
        let before = project.panel.clone();
        let err = rebind_device(&mut project, &library(), device, tag).unwrap_err();
        assert!(err.contains(message), "{device} {tag:?}: {err}");
        assert_eq!(project.panel, before, "{device} {tag:?}");
    }
}

/// A panel with no mistakes: the breaker Q1 feeds the contactor K1 of the pump, which feeds M1,
/// and the sensor B1 is on the input of the pump example.
const SENSIBLE: &str = r#"
[[device]]
id = "Q1"
kind = "breaker"
load = "K1"

[[device]]
id = "Q2"
kind = "breaker"

[[device]]
id = "K1"
kind = "contactor"
bind = "pump"
load = "M1"

[[device]]
id = "M1"
kind = "motor"

[[device]]
id = "B1"
kind = "sensor"
bind = "sensor.out"
"#;

#[test]
fn a_bound_device_still_passes_the_panel_check() {
    let mut project = pump_with(SENSIBLE);
    assert!(errors(&project).is_empty(), "{:?}", errors(&project));
    rebind_device(&mut project, &library(), "K1", None).unwrap();
    rebind_device(&mut project, &library(), "K1", Some("pump")).unwrap();
    assert!(errors(&project).is_empty(), "{:?}", errors(&project));
}

#[test]
fn reconnect_keeps_the_panel_checked() {
    let mut project = pump_with(SENSIBLE);
    project.panel.reconnect_power("K1", Some("Q2")).unwrap();
    assert_eq!(load_of(&project.panel, "Q2"), "K1");
    assert_eq!(load_of(&project.panel, "Q1"), "");
    assert!(errors(&project).is_empty(), "{:?}", errors(&project));
    project.panel.reconnect_power("K1", None).unwrap();
    assert!(errors(&project).is_empty(), "{:?}", errors(&project));
}

/// `CHAIN` with a relay K2 on a branch of Q1 (`from`), a free breaker Q3, and a hand-drawn wire
/// Q1:2 to K1:1 with its number.
fn wired(extra: &str) -> Project {
    let src = format!(
        r#"{CHAIN}
[[device]]
id = "K2"
kind = "relay"
from = "Q1"

[[device]]
id = "Q3"
kind = "breaker"

[[link]]
from = "Q1:2"
to = "K1:1"

[wire_numbers]
"Q1:2>K1:1" = 3
{extra}
"#
    );
    pump_with(&src)
}

/// A second digital output of the project, on the board terminal `IO27`.
fn with_second_output(project: &mut Project) {
    project.logic.blocks.push(Block {
        id: "pump2".into(),
        kind: "digital_out".into(),
        params: [("pin".to_owned(), ParamValue::Int(27))]
            .into_iter()
            .collect(),
        ..Default::default()
    });
}

#[test]
fn rewire_moves_the_end_of_a_hand_wire() {
    let mut project = wired("");
    rewire(&mut project, &library(), "Q1:2>K1:1", WireEnd::To, "M1:L1").unwrap();
    assert_eq!(project.panel.links.len(), 1);
    assert_eq!(project.panel.links[0].from, "Q1:2");
    assert_eq!(project.panel.links[0].to, "M1:L1");
    assert!(!project.panel.wire_numbers.contains_key("Q1:2>K1:1"));

    rewire(
        &mut project,
        &library(),
        "Q1:2>M1:L1",
        WireEnd::From,
        "Q3:2",
    )
    .unwrap();
    assert_eq!(project.panel.links[0].from, "Q3:2");
}

#[test]
fn rewire_refuses_a_hand_wire_that_already_exists() {
    let mut project = wired("");
    project
        .panel
        .links
        .push(toml::from_str("from = \"Q1:2\"\nto = \"M1:L1\"").unwrap());
    let before = project.clone();
    let err = rewire(&mut project, &library(), "Q1:2>K1:1", WireEnd::To, "M1:L1").unwrap_err();
    assert!(err.contains("такой провод уже есть"), "{err}");
    assert_eq!(project, before);
}

#[test]
fn rewire_moves_the_downstream_end_of_a_load_link() {
    // Q1 feeds K1 by `load`; the wire goes to the new breaker Q2 instead.
    let mut project = pump_with(CHAIN);
    rewire(&mut project, &library(), "Q1:2>K1:1", WireEnd::To, "Q2:1").unwrap();
    assert_eq!(load_of(&project.panel, "Q1"), "Q2");
    assert_eq!(load_of(&project.panel, "Q2"), "");
    assert!(project.panel.devices.iter().all(|d| d.load != "K1"));
    assert_eq!(project.panel.device("K1").unwrap().from, "");
    assert_eq!(load_of(&project.panel, "K1"), "M1");
}

#[test]
fn rewire_moves_the_upstream_end_of_a_load_link() {
    // K1 is now fed by Q2, and Q1 feeds nothing.
    let mut project = pump_with(CHAIN);
    rewire(&mut project, &library(), "Q1:2>K1:1", WireEnd::From, "Q2:2").unwrap();
    assert_eq!(load_of(&project.panel, "Q2"), "K1");
    assert_eq!(load_of(&project.panel, "Q1"), "");
    assert_eq!(load_of(&project.panel, "K1"), "M1");
}

#[test]
fn rewire_moves_the_end_of_a_branch() {
    // K2 is a branch of Q1 (`from`); its end moves to Q2.
    let mut project = wired("");
    rewire(&mut project, &library(), "Q1:4>K2:1", WireEnd::To, "Q2:1").unwrap();
    assert_eq!(project.panel.device("Q2").unwrap().from, "Q1");
    assert_eq!(project.panel.device("K2").unwrap().from, "");
    assert_eq!(load_of(&project.panel, "Q1"), "K1");

    // And the feed of the branch is changed from the other end.
    rewire(&mut project, &library(), "Q1:4>Q2:1", WireEnd::From, "Q3:4").unwrap();
    assert_eq!(project.panel.device("Q2").unwrap().from, "Q3");
}

#[test]
fn rewire_to_another_terminal_of_the_same_device_keeps_the_feed() {
    // The end of the branch Q1 → K2 goes to another terminal of K2: K2 is still fed by Q1.
    let mut project = wired("");
    rewire(&mut project, &library(), "Q1:4>K2:1", WireEnd::To, "K2:3").unwrap();
    assert_eq!(project.panel.device("K2").unwrap().from, "Q1");
    let mut project = pump_with(CHAIN);
    rewire(&mut project, &library(), "Q1:2>K1:1", WireEnd::To, "K1:3").unwrap();
    assert_eq!(load_of(&project.panel, "Q1"), "K1");
}

#[test]
fn rewire_refuses_an_earth_wire_and_a_loop() {
    let mut project = pump_with(CHAIN);
    let before = project.clone();
    // The earth wire between K1 and M1 is not the power chain.
    assert!(rewire(&mut project, &library(), "K1:pe>M1:pe", WireEnd::To, "Q2:1").is_err());
    // Q1 fed by itself, and Q1 fed by K1 that it feeds.
    assert!(rewire(&mut project, &library(), "Q1:2>K1:1", WireEnd::To, "Q1:1").is_err());
    assert!(rewire(&mut project, &library(), "K1:2>M1:1", WireEnd::To, "Q1:1").is_err());
    assert_eq!(project.panel, before.panel);
}

#[test]
fn rewire_moves_the_board_end_to_another_tag() {
    let mut project = pump_with(CHAIN);
    with_second_output(&mut project);
    rewire(
        &mut project,
        &library(),
        "A1:IO26>K1:A1",
        WireEnd::From,
        "A1:IO27",
    )
    .unwrap();
    assert_eq!(bind_of(&project.panel, "K1"), "pump2");
}

#[test]
fn rewire_refuses_a_board_terminal_without_a_tag() {
    let mut project = pump_with(CHAIN);
    let before = project.clone();
    let err = rewire(
        &mut project,
        &library(),
        "A1:IO26>K1:A1",
        WireEnd::From,
        "A1:IO5",
    )
    .unwrap_err();
    assert!(
        err.contains("к выводу IO5 не привязан тег проекта"),
        "{err}"
    );
    assert_eq!(project, before);
}

#[test]
fn rewire_moves_the_device_end_of_a_board_wire() {
    // K1 gives up `pump`, and the relay K2 takes it.
    let mut project = wired("");
    rewire(
        &mut project,
        &library(),
        "A1:IO26>K1:A1",
        WireEnd::To,
        "K2:A1",
    )
    .unwrap();
    assert_eq!(bind_of(&project.panel, "K1"), "");
    assert_eq!(bind_of(&project.panel, "K2"), "pump");
}

#[test]
fn rewire_refuses_a_wire_the_generator_draws() {
    // Q2 and M1 are not linked in the panel: the wire is made by the generator.
    let mut project = pump_with(CHAIN);
    let before = project.clone();
    let err = rewire(&mut project, &library(), "Q2:2>M1:L1", WireEnd::To, "L1:1").unwrap_err();
    assert!(
        err.contains("-Q2 — -M1: этот провод строит генератор"),
        "{err}"
    );
    assert_eq!(project, before);
}

#[test]
fn rewire_refusals_change_nothing() {
    let cases: [(&str, WireEnd, &str, &str); 7] = [
        ("Q1:2", WireEnd::To, "Q1:2", "неверный провод «Q1:2»"),
        (
            "Q1:2>K1:1",
            WireEnd::To,
            "Q1:2",
            "не может начинаться и кончаться на одном выводе",
        ),
        (
            "Q1:2>K1:1",
            WireEnd::To,
            "Z9:1",
            "-Z9: нет такого устройства в панели",
        ),
        ("Q1:2>K1:1", WireEnd::To, "K1", "неверный вывод «K1»"),
        // The board end of a wire moves only to another terminal of the board.
        (
            "A1:IO26>K1:A1",
            WireEnd::From,
            "K1:2",
            "к выводу платы провод можно подключить только",
        ),
        (
            "A1:IO26>K1:A1",
            WireEnd::From,
            "A1:IO5",
            "к выводу IO5 не привязан тег проекта",
        ),
        // A motor takes no tag of the board.
        (
            "A1:IO26>K1:A1",
            WireEnd::To,
            "M1:L1",
            "двигатель не привязывается",
        ),
    ];
    for (key, end, target, message) in cases {
        let mut project = wired("");
        let before = project.clone();
        let err = rewire(&mut project, &library(), key, end, target).unwrap_err();
        assert!(err.contains(message), "{key} {end:?} {target}: {err}");
        assert_eq!(project, before, "{key} {end:?} {target}");
    }
}

#[test]
fn a_terminal_is_connected_to_a_line_or_a_contact_and_back_to_the_generator() {
    use crab_core::connect_terminal;
    let mut panel = pump_with(CHAIN).panel;
    connect_terminal(&mut panel, "K1:A1", Some("bus:L1")).unwrap();
    assert_eq!(panel.links.len(), 1);
    // A new target replaces the old hand wire on the same terminal.
    connect_terminal(&mut panel, "K1:A1", Some("Q2:1")).unwrap();
    assert_eq!(
        panel.links.iter().map(|l| l.key()).collect::<Vec<_>>(),
        ["K1:A1>Q2:1"]
    );
    // None gives the terminal back to the generator.
    connect_terminal(&mut panel, "K1:A1", None).unwrap();
    assert!(panel.links.is_empty());
    assert!(connect_terminal(&mut panel, "K1:A1", Some("K1:A1")).is_err());
    assert!(connect_terminal(&mut panel, "K1", Some("bus:L1")).is_err());
}

#[test]
fn a_free_contact_takes_a_relay_and_its_first_free_designation_but_not_a_contactor() {
    let mut project = pump_with(
        r#"
[[device]]
id = "K2"
kind = "relay"

[[device]]
id = "K3"
kind = "contactor"

[[device]]
id = "K_1"
kind = "aux"
form = "changeover"
"#,
    );
    // A contactor is contacts, not a device with auxiliary contacts.
    assert!(reassign_contact(&mut project, "K_1", "K3").is_err());
    let new = reassign_contact(&mut project, "K_1", "K2").unwrap();
    assert_eq!(new, "K2_1");
    let contact = project.panel.device("K2_1").unwrap();
    assert_eq!(contact.of, "K2");
    assert_eq!(contact.form, ContactForm::Changeover);
    assert!(project.panel.device("K_1").is_none());
}

#[test]
fn a_moved_contact_gets_the_next_free_designation_and_its_links_and_numbers_follow() {
    let mut project = pump_with(
        r#"
[[device]]
id = "K1"
kind = "relay"

[[device]]
id = "K1_2"
kind = "aux"
of = "K1"
form = "changeover"

[[device]]
id = "K2"
kind = "relay"

[[device]]
id = "K2_1"
kind = "aux"
of = "K2"

[[link]]
from = "K1_2:13"
to = "bus:L1"

[wire_numbers]
"K1_2:13>bus:L1" = 7
"#,
    );
    project
        .panel_layout
        .place("K1_2", SheetId::Control(0), 10.0, 20.0);
    let new = reassign_contact(&mut project, "K1_2", "K2").unwrap();
    assert_eq!(new, "K2_2");
    assert!(project.panel.device("K1_2").is_none());
    let contact = project.panel.device("K2_2").unwrap();
    assert_eq!(contact.of, "K2");
    assert_eq!(contact.form, ContactForm::Changeover);
    assert_eq!(project.panel.links[0].from, "K2_2:13");
    assert_eq!(project.panel.wire_numbers.get("K2_2:13>bus:L1"), Some(&7));
    assert!(!project.panel.wire_numbers.contains_key("K1_2:13>bus:L1"));
    assert!(project.panel_layout.placed.contains_key("K2_2"));
    assert!(!project.panel_layout.placed.contains_key("K1_2"));
}

#[test]
fn a_changeover_contact_stays_changeover_on_a_relay() {
    let mut project = pump_with(
        r#"
[[device]]
id = "K1"
kind = "relay"

[[device]]
id = "K2"
kind = "relay"

[[device]]
id = "K1_1"
kind = "aux"
of = "K1"
form = "changeover"
"#,
    );
    assert_eq!(
        reassign_contact(&mut project, "K1_1", "K2").unwrap(),
        "K2_1"
    );
    assert_eq!(
        project.panel.device("K2_1").unwrap().form,
        ContactForm::Changeover
    );
}

#[test]
fn a_contact_moves_to_and_from_a_breaker_and_a_refused_move_changes_nothing() {
    let mut project = pump_with(
        r#"
[[device]]
id = "Q1"
kind = "breaker"

[[device]]
id = "Q1_1"
kind = "aux"
of = "Q1"

[[device]]
id = "K1"
kind = "relay"

[[device]]
id = "K_1"
kind = "aux"
"#,
    );
    let before = project.panel.clone();
    assert!(reassign_contact(&mut project, "K_1", "M9").is_err());
    assert!(reassign_contact(&mut project, "K1", "K1").is_err());
    assert_eq!(project.panel, before);
    // The same owner: nothing changes.
    assert_eq!(
        reassign_contact(&mut project, "Q1_1", "Q1").unwrap(),
        "Q1_1"
    );
    // A breaker is an owner like a relay: a free contact takes it, its own contact may leave it.
    assert_eq!(reassign_contact(&mut project, "K_1", "Q1").unwrap(), "Q1_2");
    assert_eq!(
        reassign_contact(&mut project, "Q1_1", "K1").unwrap(),
        "K1_1"
    );
}

#[test]
fn a_contact_that_switches_a_load_moves_only_to_a_relay_and_leaves_its_own_coil_circuit() {
    let mut project = pump_with(
        r#"
[[device]]
id = "K1"
kind = "relay"

[[device]]
id = "K2"
kind = "contactor"

[[device]]
id = "K3"
kind = "relay"

[[device]]
id = "K1_1"
kind = "aux"
of = "K1"
load = "E1"

[[device]]
id = "E1"
kind = "load"

[[device]]
id = "K_1"
kind = "aux"
series = "K3"
"#,
    );
    let before = project.panel.clone();
    // A contact that switches a load is a relay contact: not to a contactor, not free.
    assert!(reassign_contact(&mut project, "K1_1", "K2").is_err());
    assert!(reassign_contact(&mut project, "K1_1", "").is_err());
    assert_eq!(project.panel, before);
    let moved = reassign_contact(&mut project, "K1_1", "K3").unwrap();
    assert_eq!(project.panel.device(&moved).unwrap().load, "E1");
    // A contact given to the coil it stood in series with leaves that circuit.
    let own = reassign_contact(&mut project, "K_1", "K3").unwrap();
    assert_eq!(project.panel.device(&own).unwrap().series, "");
}

const LINE_PANEL: &str = r#"
supply = "ac400"
[[device]]
id = "X1"
kind = "feed"
load = "Q2"
[[device]]
id = "Q2"
kind = "breaker"
load = "K1"
[[device]]
id = "K1"
kind = "contactor"
load = "M1"
[[device]]
id = "K2"
kind = "contactor"
from = "Q2"
[[device]]
id = "M1"
kind = "motor"
"#;

/// A supply line on the output of a device takes over what the device fed (spec power-line).
#[test]
fn a_line_takes_over_the_load_of_its_device() {
    let mut p = panel(LINE_PANEL);
    let id = p.add_line("Q2").unwrap();
    assert_eq!(id, "W1");
    assert_eq!(load_of(&p, "Q2"), "W1");
    assert_eq!(load_of(&p, "W1"), "K1");
    assert_eq!(p.device("W1").unwrap().of, "Q2");
    // The device on a branch of Q2 hangs on the line now.
    assert_eq!(p.device("K2").unwrap().from, "W1");
    // A second line on the same device, or a line on a motor, is refused.
    assert!(p.add_line("Q2").unwrap_err().contains("уже стоит"));
    assert!(p.add_line("M1").is_err());
    assert_eq!(p, {
        let mut same = panel(LINE_PANEL);
        same.add_line("Q2").unwrap();
        same
    });
}

#[test]
fn removing_a_line_gives_its_load_back_and_removing_its_device_takes_it_along() {
    let mut p = panel(LINE_PANEL);
    p.add_line("Q2").unwrap();
    let mut gone = p.clone();
    gone.remove("W1");
    assert_eq!(load_of(&gone, "Q2"), "K1");
    assert_eq!(gone.device("K2").unwrap().from, "Q2");
    assert!(gone.device("W1").is_none());
    p.remove("Q2");
    assert!(p.device("W1").is_none());
    assert_eq!(load_of(&p, "X1"), "");
}

#[test]
fn a_free_contact_may_take_a_module_and_keeps_its_changeover_form() {
    let mut project = pump_with(
        r#"
[[device]]
id = "A1"
kind = "module"

[[device]]
id = "K_1"
kind = "aux"
form = "changeover"
"#,
    );
    let new = reassign_contact(&mut project, "K_1", "A1").unwrap();
    assert_eq!(new, "A1_1");
    let contact = project.panel.device("A1_1").unwrap();
    assert_eq!(
        (contact.of.as_str(), contact.form),
        ("A1", ContactForm::Changeover)
    );
    assert!(project.panel.is_relay_contact(contact));
}

const RELAY_PANEL: &str = r#"
supply = "ac230"
[[device]]
id = "X1"
kind = "feed"
load = "K2"
[[device]]
id = "K2"
kind = "relay"
free = true
load = "E1"
[[device]]
id = "KM"
kind = "contactor"
of = "K2"
[[device]]
id = "E1"
kind = "load"
"#;

#[test]
fn bind_contacts_renames_moves_the_load_and_layout_keys() {
    let mut project = pump_with(RELAY_PANEL);
    project
        .panel_layout
        .place("KM", SheetId::Power(0), 1.0, 2.0);
    let id = bind_contacts(&mut project, "KM", "K2").unwrap();
    assert_eq!(id, "K2.1");
    assert_eq!(load_of(&project.panel, "K2.1"), "E1");
    assert_eq!(load_of(&project.panel, "K2"), "");
    assert_eq!(project.panel.device("K2.1").unwrap().of, "K2");
    assert!(project.panel.device("KM").is_none());
    assert!(project.panel_layout.placed.contains_key("K2.1"));
    assert!(!project.panel_layout.placed.contains_key("KM"));
    // Idempotent.
    assert_eq!(bind_contacts(&mut project, "K2.1", "K2").unwrap(), "K2.1");
}

#[test]
fn bind_contacts_takes_the_first_free_number_and_unbinds() {
    let mut project = pump_with(RELAY_PANEL);
    project.panel.devices.push(
        toml::from_str::<Panel>("supply = \"ac230\"\n[[device]]\nid = \"K2.1\"\nkind = \"load\"\n")
            .unwrap()
            .devices
            .remove(0),
    );
    assert_eq!(bind_contacts(&mut project, "KM", "K2").unwrap(), "K2.2");
    assert_eq!(bind_contacts(&mut project, "K2.2", "").unwrap(), "K2.2");
    assert_eq!(project.panel.device("K2.2").unwrap().of, "");
}

#[test]
fn bind_contacts_errors() {
    let mut project = pump_with(RELAY_PANEL);
    assert!(bind_contacts(&mut project, "E1", "K2").is_err());
    assert!(bind_contacts(&mut project, "KM", "NOPE").is_err());
    assert!(bind_contacts(&mut project, "KM", "KM").is_err());
}

#[test]
fn a_relay_cannot_feed_and_a_load_on_it_is_a_warning() {
    let mut project = pump_with(RELAY_PANEL);
    let e = project.panel.branch_power("E1", Some("K2")).unwrap_err();
    assert!(e.contains("катушка реле"), "{e}");
    let e = project.panel.reconnect_power("E1", Some("K2")).unwrap_err();
    assert!(e.contains("катушка реле"), "{e}");
    let report = check_panel(&project, &library());
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.message.contains("нагрузка подключена к катушке")));
}

#[test]
fn migration_moves_the_relay_load_to_the_contacts_once() {
    let mut project = pump_with(RELAY_PANEL);
    migrate_relay_loads(&mut project);
    assert_eq!(load_of(&project.panel, "K2.1"), "E1");
    assert_eq!(load_of(&project.panel, "K2"), "");
    let once = toml::to_string(&project.panel).unwrap();
    migrate_relay_loads(&mut project);
    assert_eq!(toml::to_string(&project.panel).unwrap(), once);
}

fn pump() -> Project {
    Project::load(repo_path("examples/pump")).unwrap()
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|id| id.to_string()).collect()
}

#[test]
fn copies_take_free_designations_one_after_another() {
    let mut project = pump();
    let before = project.panel.devices.len();
    let first = copy_devices(&mut project, &ids(&["K1"]), (0.0, 0.0), None).unwrap();
    let second = copy_devices(&mut project, &ids(&["K1"]), (0.0, 0.0), None).unwrap();
    assert_eq!(first.len(), 1);
    assert_ne!(first[0], "K1");
    assert_ne!(first[0], second[0]);
    assert!(project.panel.device(&first[0]).is_some());
    assert!(project.panel.device(&second[0]).is_some());
    assert_eq!(project.panel.devices.len(), before + 2);
}

#[test]
fn a_copy_of_a_device_named_by_its_sheet_takes_the_next_one_of_the_target_sheet() {
    let mut project = pump();
    let mut q = project.panel.device("K1").unwrap().clone();
    q.id = "Q2.3".to_owned();
    project.panel.devices.push(q);
    let same = crab_core::copy_devices_on(&mut project, &ids(&["Q2.3"]), (0.0, 0.0), None, Some(2));
    assert_eq!(same.unwrap(), ["Q2.4"]);
    let other =
        crab_core::copy_devices_on(&mut project, &ids(&["Q2.3"]), (0.0, 0.0), None, Some(5));
    assert_eq!(other.unwrap(), ["Q5.1"]);
}

#[test]
fn a_copy_keeps_its_values_and_drops_its_links() {
    let mut project = pump();
    let original = project
        .panel
        .devices
        .iter_mut()
        .find(|d| d.id == "K1")
        .unwrap();
    original.load = "M1".to_owned();
    original.bind = "pump.run".to_owned();
    original.from = "Q1".to_owned();
    original.main = true;
    original.series = "K9".to_owned();
    let original = project.panel.device("K1").unwrap().clone();

    let new_id = copy_devices(&mut project, &ids(&["K1"]), (0.0, 0.0), None).unwrap()[0].clone();
    let copy = project.panel.device(&new_id).unwrap();
    assert_eq!(copy.kind, original.kind);
    assert_eq!(copy.rating, original.rating);
    assert_eq!(copy.part, original.part);
    assert_eq!(copy.poles, original.poles);
    assert_eq!(copy.form, original.form);
    assert!(copy.free);
    assert!(copy.load.is_empty() && copy.bind.is_empty());
    assert!(copy.from.is_empty() && copy.via.is_empty());
    assert!(copy.series.is_empty() && !copy.main);
    // The original is untouched.
    assert_eq!(project.panel.device("K1").unwrap(), &original);
}

#[test]
fn an_auxiliary_contact_keeps_its_owner_and_gets_a_new_number() {
    let mut project = pump();
    let form = project.panel.device("Q1_1").unwrap().form;
    let new_id = copy_devices(&mut project, &ids(&["Q1_1"]), (0.0, 0.0), None).unwrap()[0].clone();
    assert_ne!(new_id, "Q1_1");
    let copy = project.panel.device(&new_id).unwrap();
    assert_eq!(copy.kind, DeviceKind::Aux);
    assert_eq!(copy.of, "Q1");
    assert_eq!(copy.form, form);
    assert!(copy.free);
}

#[test]
fn a_copy_goes_to_its_original_place_moved_by_the_shift() {
    let mut project = pump();
    project
        .panel_layout
        .place("K1", SheetId::Control(0), 50.0, 100.0);
    let new_id = copy_devices(&mut project, &ids(&["K1"]), (20.0, 30.0), None).unwrap()[0].clone();
    let placed = project.panel_layout.placed[&new_id];
    assert_eq!(placed.sheet, SheetId::Control(0));
    assert_eq!((placed.x, placed.y), (70.0, 130.0));
}

#[test]
fn a_copy_onto_another_sheet_keeps_the_original_place() {
    let mut project = pump();
    project
        .panel_layout
        .place("K1", SheetId::Control(0), 50.0, 100.0);
    let new_id = copy_devices(
        &mut project,
        &ids(&["K1"]),
        (20.0, 30.0),
        Some(SheetId::Control(1)),
    )
    .unwrap()[0]
        .clone();
    let placed = project.panel_layout.placed[&new_id];
    assert_eq!(placed.sheet, SheetId::Control(1));
    assert_eq!((placed.x, placed.y), (50.0, 100.0));
}

#[test]
fn a_device_the_generator_draws_gets_no_place() {
    let mut project = pump();
    project.panel_layout.placed.remove("K1");
    let new_id = copy_devices(&mut project, &ids(&["K1"]), (0.0, 0.0), None).unwrap()[0].clone();
    assert!(project.panel.device(&new_id).is_some());
    assert!(!project.panel_layout.placed.contains_key(&new_id));
}

#[test]
fn a_line_is_skipped_and_an_unknown_id_changes_nothing() {
    let mut project = pump();
    let mut line = project.panel.device("K1").unwrap().clone();
    line.id = "W1".to_owned();
    line.kind = DeviceKind::Line;
    project.panel.devices.push(line);
    let copies = copy_devices(&mut project, &ids(&["W1"]), (0.0, 0.0), None).unwrap();
    assert!(copies.is_empty());

    let before = toml::to_string(&project.panel).unwrap();
    let e = copy_devices(&mut project, &ids(&["K1", "нет"]), (0.0, 0.0), None).unwrap_err();
    assert!(e.contains("нет"), "{e}");
    assert_eq!(toml::to_string(&project.panel).unwrap(), before);
}
