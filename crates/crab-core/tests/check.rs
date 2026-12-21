use std::path::PathBuf;

use crab_core::{check, DiagKind, Library, Logic, Project, Report};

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

fn check_src(src: &str) -> Report {
    let logic: Logic = toml::from_str(src).unwrap();
    check(&logic, &library(), None)
}

fn error_messages(report: &Report) -> Vec<String> {
    report.errors().map(|d| d.message.clone()).collect()
}

/// Asserts that exactly one error is reported and it contains `needle`.
fn assert_single_error(src: &str, needle: &str) {
    let report = check_src(src);
    let errors = error_messages(&report);
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(errors[0].contains(needle), "{errors:#?}");
}

const INPUT: &str = r#"
[[block]]
id = "button"
type = "digital_in"
pin = 13
"#;

const LAMP: &str = r#"
[[block]]
id = "lamp"
type = "digital_out"
pin = 2
"#;

#[test]
fn pump_example_is_valid() {
    let p = Project::load(repo_path("examples/pump")).unwrap();
    let report = check(&p.logic, &library(), Some(&p.layout));
    assert!(report.diagnostics.is_empty(), "{:#?}", report.diagnostics);
    let order: Vec<&str> = report
        .order
        .iter()
        .map(|&i| p.logic.blocks[i].id.as_str())
        .collect();
    assert_eq!(order, ["sensor", "pressure", "low", "delay", "pump"]);
}

#[test]
fn order_follows_links_not_declaration() {
    let src = format!("{LAMP}{INPUT}\n[[link]]\nfrom = \"button.out\"\nto = \"lamp.in\"\n");
    let report = check_src(&src);
    assert!(!report.has_errors(), "{:#?}", report.diagnostics);
    assert_eq!(report.order, [1, 0]);
}

#[test]
fn unknown_block_type() {
    assert_single_error(
        "[[block]]\nid = \"x\"\ntype = \"no_such_block\"\n",
        "неизвестный тип «no_such_block»",
    );
}

#[test]
fn duplicate_and_invalid_ids() {
    let src = format!("{INPUT}{INPUT}");
    assert_single_error(&src, "встречается дважды");
    assert_single_error(
        "[[block]]\nid = \"1 st\"\ntype = \"digital_in\"\npin = 1\n",
        "недопустимый id",
    );
}

#[test]
fn param_errors() {
    assert_single_error(
        "[[block]]\nid = \"b\"\ntype = \"digital_in\"\n",
        "не задан параметр «pin»",
    );
    assert_single_error(
        "[[block]]\nid = \"b\"\ntype = \"digital_in\"\npin = \"13\"\n",
        "ожидается номер вывода",
    );
    assert_single_error(
        "[[block]]\nid = \"b\"\ntype = \"digital_in\"\npin = -1\n",
        "не может быть отрицательным",
    );
    assert_single_error(
        "[[block]]\nid = \"b\"\ntype = \"digital_in\"\npin = 1\nspeed = 5\n",
        "нет параметра «speed»",
    );
}

#[test]
fn bad_duration() {
    let src = format!(
        "{INPUT}\n[[block]]\nid = \"t\"\ntype = \"timer_on\"\ntime = \"5 лет\"\n\
         [[link]]\nfrom = \"button.out\"\nto = \"t.in\"\n"
    );
    assert_single_error(&src, "ожидается время");
}

#[test]
fn link_to_missing_block() {
    let src = format!("{LAMP}\n[[link]]\nfrom = \"ghost.out\"\nto = \"lamp.in\"\n");
    assert_single_error(&src, "нет блока «ghost»");
}

#[test]
fn link_to_missing_port() {
    let src = format!("{INPUT}{LAMP}\n[[link]]\nfrom = \"button.value\"\nto = \"lamp.in\"\n");
    assert_single_error(&src, "нет порта «value»");
}

#[test]
fn link_in_wrong_direction() {
    // Both ends are wrong, and lamp.in is left without a source.
    let src = format!("{INPUT}{LAMP}\n[[link]]\nfrom = \"lamp.in\"\nto = \"button.out\"\n");
    let errors = error_messages(&check_src(&src));
    assert!(errors.iter().any(|e| e.contains("это вход")), "{errors:#?}");
    assert!(
        errors.iter().any(|e| e.contains("это выход")),
        "{errors:#?}"
    );
    assert!(
        errors.iter().any(|e| e.contains("ничего не подано")),
        "{errors:#?}"
    );
}

#[test]
fn incompatible_types() {
    // analog_in.out is int, digital_out.in is bool.
    let src = format!(
        "[[block]]\nid = \"adc\"\ntype = \"analog_in\"\npin = 34\n{LAMP}\
         [[link]]\nfrom = \"adc.out\"\nto = \"lamp.in\"\n"
    );
    assert_single_error(&src, "не подходит ко входу bool");
}

#[test]
fn int_feeds_float() {
    let src = r#"
        [[block]]
        id = "adc"
        type = "analog_in"
        pin = 34

        [[block]]
        id = "low"
        type = "compare"
        op = 2

        [block.const]
        b = 0.0

        [[link]]
        from = "adc.out"
        to = "low.a"
    "#;
    let report = check_src(src);
    assert!(!report.has_errors(), "{:#?}", report.diagnostics);
}

#[test]
fn input_without_source() {
    assert_single_error(LAMP, "на вход «in» ничего не подано");
}

#[test]
fn two_sources_for_one_input() {
    let src = format!(
        "{INPUT}\n[[block]]\nid = \"button2\"\ntype = \"digital_in\"\npin = 14\n{LAMP}\
         [[link]]\nfrom = \"button.out\"\nto = \"lamp.in\"\n\
         [[link]]\nfrom = \"button2.out\"\nto = \"lamp.in\"\n"
    );
    assert_single_error(&src, "уже подан «button.out»");
}

// Loops need bool→bool blocks without memory, which the library does not have yet;
// they are tested with synthetic blocks in `check.rs`.

#[test]
fn layout_with_unknown_block_is_warning() {
    let mut p = Project::load(repo_path("examples/pump")).unwrap();
    p.layout.blocks.insert(
        "ghost".into(),
        crab_core::BlockPos {
            sheet: 1,
            x: 0,
            y: 0,
        },
    );
    let report = check(&p.logic, &library(), Some(&p.layout));
    assert!(!report.has_errors());
    assert_eq!(report.diagnostics.len(), 1);
    assert!(report.diagnostics[0].message.contains("«ghost»"));
}

#[test]
fn optional_inputs_may_stay_unconnected() {
    // generator.en defaults to true, counter.down and counter.reset to false.
    let src = r#"
        [[block]]
        id = "blink"
        type = "generator"

        [[block]]
        id = "n"
        type = "counter"

        [[link]]
        from = "blink.out"
        to = "n.up"
    "#;
    let report = check_src(src);
    assert!(!report.has_errors(), "{:#?}", report.diagnostics);
}

#[test]
fn duration_min_is_checked_in_ms() {
    let src = "[[block]]\nid = \"g\"\ntype = \"generator\"\ntime_on = \"0ms\"\n";
    assert_single_error(src, "меньше допустимого 1");
}

const VARS: &str = r#"
[[var]]
name = "t"
type = "float"

[[var]]
name = "on"
type = "bool"
init = true
"#;

#[test]
fn variables_order_writes_before_reads() {
    let src = format!(
        "{VARS}\n[[block]]\nid = \"r\"\ntype = \"var_get\"\nvar = \"t\"\n\
         [[block]]\nid = \"hot\"\ntype = \"compare\"\nop = 4\n[block.const]\nb = 30.0\n\
         [[block]]\nid = \"on_r\"\ntype = \"var_get\"\nvar = \"on\"\n\
         [[block]]\nid = \"adc\"\ntype = \"analog_in\"\npin = 34\n\
         [[block]]\nid = \"w\"\ntype = \"var_set\"\nvar = \"t\"\n\
         [[link]]\nfrom = \"r.out\"\nto = \"hot.a\"\n\
         [[link]]\nfrom = \"adc.out\"\nto = \"w.in\"\n"
    );
    let logic: Logic = toml::from_str(&src).unwrap();
    let report = check(&logic, &library(), None);
    assert!(!report.has_errors(), "{:#?}", report.diagnostics);
    let pos = |id: &str| {
        let i = logic.blocks.iter().position(|b| b.id == id).unwrap();
        report.order.iter().position(|&o| o == i).unwrap()
    };
    assert!(pos("w") < pos("r"), "write must run before read");
    assert!(report.diagnostics.is_empty(), "{:#?}", report.diagnostics);
}

#[test]
fn variable_errors() {
    assert_single_error(
        "[[block]]\nid = \"r\"\ntype = \"var_get\"\nvar = \"nope\"\n",
        "нет переменной «nope»",
    );
    let two_writers = format!(
        "{VARS}\n[[block]]\nid = \"a\"\ntype = \"digital_in\"\npin = 1\n\
         [[block]]\nid = \"w1\"\ntype = \"var_set\"\nvar = \"on\"\n\
         [[block]]\nid = \"w2\"\ntype = \"var_set\"\nvar = \"on\"\n\
         [[block]]\nid = \"r\"\ntype = \"var_get\"\nvar = \"t\"\n\
         [[link]]\nfrom = \"a.out\"\nto = \"w1.in\"\n\
         [[link]]\nfrom = \"a.out\"\nto = \"w2.in\"\n"
    );
    assert_single_error(&two_writers, "уже записывается блоком «w1»");
    // A bool variable cannot be written from an int output.
    let mismatch = format!(
        "{VARS}\n[[block]]\nid = \"adc\"\ntype = \"analog_in\"\npin = 34\n\
         [[block]]\nid = \"w\"\ntype = \"var_set\"\nvar = \"on\"\n\
         [[block]]\nid = \"r\"\ntype = \"var_get\"\nvar = \"t\"\n\
         [[link]]\nfrom = \"adc.out\"\nto = \"w.in\"\n"
    );
    assert_single_error(&mismatch, "не подходит ко входу bool");
}

#[test]
fn unused_variable_is_warning() {
    let report = check_src(VARS);
    assert!(!report.has_errors());
    assert_eq!(report.diagnostics.len(), 2, "{:#?}", report.diagnostics);
}

#[test]
fn loop_through_variable_is_allowed() {
    // n = n + 1 every scan: the read takes the previous value.
    let src = r#"
        [[var]]
        name = "n"
        type = "float"

        [[block]]
        id = "r"
        type = "var_get"
        var = "n"

        [[block]]
        id = "one"
        type = "constant"
        value = 1.0

        [[block]]
        id = "inc"
        type = "add"

        [[block]]
        id = "w"
        type = "var_set"
        var = "n"

        [[link]]
        from = "r.out"
        to = "inc.a"

        [[link]]
        from = "one.out"
        to = "inc.b"

        [[link]]
        from = "inc.out"
        to = "w.in"
    "#;
    let report = check_src(src);
    assert!(!report.has_errors(), "{:#?}", report.diagnostics);
    // A float counter is reported, an int one is not.
    let warned = |r: &crab_core::Report| {
        r.diagnostics
            .iter()
            .any(|d| d.kind == DiagKind::FloatCounter)
    };
    assert!(warned(&report), "{:#?}", report.diagnostics);
    assert!(!warned(&check_src(
        &src.replace("float", "int").replace("1.0", "1")
    )));
}

#[test]
fn sheets_swap_and_delete() {
    let mut p = Project::load(repo_path("examples/pump")).unwrap();
    let id = p.logic.blocks[0].id.clone();
    let before = p.layout.blocks[&id].sheet;
    p.swap_sheets(before, 7);
    assert_eq!(p.layout.blocks[&id].sheet, 7);
    p.delete_sheet(7).unwrap();
    assert!(!p.layout.blocks.contains_key(&id));
    assert!(p.logic.block(&id).is_none());
    assert!(p
        .logic
        .links
        .iter()
        .all(|l| l.from.block != id && l.to.block != id));
}

#[test]
fn disabled_sheet_is_left_out_of_the_check() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    let id = project.logic.blocks[0].id.clone();
    project.logic.blocks[0].kind = "no_such_block".into();
    assert!(!crab_core::check_project(&project, &lib)
        .diagnostics
        .is_empty());
    let sheet = project.layout.blocks[&id].sheet;
    project.layout.sheets.push(crab_core::SheetInfo {
        number: sheet,
        disabled: true,
        ..Default::default()
    });
    let rest = project.without_disabled();
    assert!(!rest.logic.blocks.iter().any(|b| b.id == id));
    assert!(rest
        .logic
        .links
        .iter()
        .all(|l| l.from.block != id && l.to.block != id));
}

const EXPANDER: &str = r#"
[[expander]]
id = "relays"
chip = "pcf8574"
address = 0x20
"#;

fn with_expander(blocks: &str) -> String {
    format!("{EXPANDER}{blocks}")
}

#[test]
fn block_on_expander_pin_is_valid_and_takes_no_gpio() {
    // pin 4 on the chip and pin 4 on the board are different things
    let src = with_expander(
        r#"
[[block]]
id = "a"
type = "digital_out"
const = { in = true }
expander = "relays"
pin = 4

[[block]]
id = "b"
type = "digital_out"
const = { in = true }
pin = 4
"#,
    );
    let report = check_src(&src);
    assert!(report.diagnostics.is_empty(), "{:#?}", report.diagnostics);
}

#[test]
fn expander_pin_taken_twice() {
    let src = with_expander(
        r#"
[[block]]
id = "a"
type = "digital_out"
const = { in = true }
expander = "relays"
pin = 3

[[block]]
id = "b"
type = "digital_in"
expander = "relays"
pin = 3
"#,
    );
    assert_single_error(&src, "уже занят блоком «a»");
}

#[test]
fn expander_pin_out_of_range() {
    let src = with_expander(
        r#"
[[block]]
id = "a"
type = "digital_out"
const = { in = true }
expander = "relays"
pin = 8
"#,
    );
    assert_single_error(&src, "нет вывода P8");
}

#[test]
fn unknown_expander_and_unsupported_block() {
    assert_single_error(
        r#"
[[block]]
id = "a"
type = "digital_out"
const = { in = true }
expander = "nope"
pin = 1
"#,
        "расширитель «nope» не найден",
    );
    assert_single_error(
        &with_expander(
            r#"
[[block]]
id = "a"
type = "analog_in"
expander = "relays"
pin = 1
"#,
        ),
        "не может стоять на выводе расширителя",
    );
}

#[test]
fn expander_address_clash() {
    let src = format!(
        "{EXPANDER}{}",
        r#"
[[expander]]
id = "second"
chip = "pcf8574"
address = 0x20
"#
    );
    assert_single_error(&src, "уже занят расширителем «relays»");
}

/// Kincony-like board: PCF8574 at 0x24 behind the device "relays"; the board brings out
/// P0 and P2 (outputs, K1 and K2) and P1 (an input, X1) only.
fn board_with_expander_pins() -> Library {
    use crab_core::boards::{BoardExpanderPinDef, BoardInfo, DeviceDef};
    use crab_core::{BoardDef, Boards, ParamValue, PinFunction, UserBoard};
    let device = DeviceDef {
        id: "relays".into(),
        kind: "pcf8574_out".into(),
        name: "Реле".into(),
        description: String::new(),
        channels: Vec::new(),
        params: [("address".to_owned(), ParamValue::Int(0x24))].into(),
    };
    let pin = |pin, name: &str, f| BoardExpanderPinDef {
        device: "relays".into(),
        pin,
        name: name.into(),
        note: String::new(),
        functions: Some(vec![f]),
    };
    let def = BoardDef {
        info: BoardInfo {
            id: "mine".into(),
            name: "Моя плата".into(),
            chip: "esp32".into(),
            fqbn: "esp32:esp32:esp32".into(),
            version: 1,
            options: Default::default(),
        },
        pins: Vec::new(),
        expander_pins: vec![
            pin(0, "K1", PinFunction::Dout),
            pin(1, "X1", PinFunction::Din),
            pin(2, "K2", PinFunction::Dout),
        ],
        devices: vec![device],
    };
    def.validate(None).unwrap();
    let mut boards = Boards::default();
    boards.insert(UserBoard {
        def,
        dir: Default::default(),
    });
    let mut lib = library();
    lib.set_boards(boards);
    lib
}

fn board_project(blocks: &str) -> Project {
    let src =
        format!("[[expander]]\nid = \"relays\"\nchip = \"pcf8574\"\naddress = 0x24\n{blocks}");
    Project {
        panel: Default::default(),
        panel_layout: Default::default(),
        dashboard: None,
        path: Default::default(),
        config: toml::from_str(
            "[project]\nname = \"p\"\n[board]\nmodel = \"mine\"\nfqbn = \"esp32:esp32:esp32\"\n",
        )
        .unwrap(),
        logic: toml::from_str(&src).unwrap(),
        layout: Default::default(),
    }
}

#[test]
fn expander_pins_of_the_board_follow_its_functions() {
    let lib = board_with_expander_pins();
    let project = board_project(
        r#"
[[block]]
id = "k1"
type = "digital_out"
const = { in = true }
expander = "relays"
pin = 0

[[block]]
id = "x1"
type = "digital_in"
expander = "relays"
pin = 1

[[block]]
id = "wrong"
type = "digital_in"
expander = "relays"
pin = 2

[[block]]
id = "missing"
type = "digital_out"
const = { in = true }
expander = "relays"
pin = 5
"#,
    );
    let messages: Vec<String> = crab_core::check_project(&project, &lib)
        .errors()
        .map(|d| d.message.clone())
        .collect();
    assert_eq!(
        messages,
        [
            "блок «wrong»: вывод P2 расширителя «relays» не работает как цифровой вход у Моя плата",
            "блок «missing»: вывод P5 расширителя «relays» не выведен на плате у Моя плата",
        ]
    );
    // Another chip address is not the board's expander: the board has no say there.
    let mut other = project.clone();
    other.logic.expanders[0].address = 0x25;
    assert!(crab_core::check_project(&other, &lib)
        .errors()
        .next()
        .is_none());
}

#[test]
fn tag_copy_errors() {
    let copy = |tag: &str, kind: &str| {
        format!("{INPUT}\n[[block]]\nid = \"copy\"\ntype = \"{kind}\"\ntag = \"{tag}\"\n")
    };
    assert_single_error(&copy("nobody", "digital_in"), "нет тега «nobody»");
    let errors = error_messages(&check_src(&copy("button", "digital_out")));
    assert!(
        errors
            .iter()
            .any(|e| e.contains("не совпадает с типом тега")),
        "{errors:#?}"
    );
    let chain = format!(
        "{}\n[[block]]\nid = \"copy2\"\ntype = \"digital_in\"\ntag = \"copy\"\n",
        copy("button", "digital_in")
    );
    assert_single_error(&chain, "сам копия");
    let not_tag = "[[block]]\nid = \"n\"\ntype = \"not\"\n\n[[block]]\nid = \"copy\"\ntype = \"not\"\ntag = \"n\"\n";
    let errors = error_messages(&check_src(not_tag));
    assert!(
        errors.iter().any(|e| e.contains("нет вывода платы")),
        "{errors:#?}"
    );
}

#[test]
fn input_copy_runs_after_tag() {
    let src = format!("[[block]]\nid = \"copy\"\ntype = \"digital_in\"\ntag = \"button\"\n{INPUT}");
    let logic: Logic = toml::from_str(&src).unwrap();
    let report = check(&logic, &library(), None);
    assert!(report.errors().next().is_none());
    let order: Vec<&str> = report
        .order
        .iter()
        .map(|&i| logic.blocks[i].id.as_str())
        .collect();
    assert_eq!(order, ["button", "copy"]);
}

#[test]
fn unused_tag_waits_in_tree() {
    let lib = library();
    let mut p = crab_core::Project::load(repo_path("examples/tag_copies")).unwrap();
    assert!(p.unused_tags(&lib).is_empty());
    // Taking every image of the lamp off the sheets leaves an unused output
    // without an "empty input" error.
    p.take_off_board("lamp_2").unwrap();
    p.take_off_board("lamp").unwrap();
    assert!(p.logic.block("lamp").is_some());
    assert_eq!(p.unused_tags(&lib), ["lamp"]);
    let report = crab_core::check_project(&p, &lib);
    let errors = error_messages(&report);
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn switch_inputs_share_one_type() {
    // A string and a number on the data inputs of a mux.
    let mixed = r#"
[[block]]
id = "pick"
type = "mux"
const = { sel = 1, a = "текст", b = 5 }
"#;
    assert_single_error(mixed, "разные типы");

    // `int` and `float` meet as `float`; a bool goes through a switch to a lamp.
    let fine = format!(
        r#"{INPUT}{LAMP}
[[block]]
id = "pick"
type = "mux"
const = {{ sel = 1, a = 2, b = 2.5 }}

[[block]]
id = "led_src"
type = "switch"
const = {{ a = false }}

[[link]]
from = "button.out"
to   = "led_src.sel"

[[link]]
from = "button.out"
to   = "led_src.b"

[[link]]
from = "led_src.out"
to   = "lamp.in"
"#
    );
    let report = check_src(&fine);
    assert!(!report.has_errors(), "{:#?}", error_messages(&report));
}

#[test]
fn same_output_keeps_its_real_type() {
    // A switch of strings cannot feed a lamp.
    let src = format!(
        r#"{LAMP}
[[block]]
id = "pick"
type = "switch"
const = {{ sel = true, a = "да", b = "нет" }}

[[link]]
from = "pick.out"
to   = "lamp.in"
"#
    );
    assert_single_error(&src, "нужен блок преобразования");
}

fn write_project(dir: &std::path::Path, logic: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("project.toml"),
        "[project]\nname = \"t\"\n\n[board]\nfqbn = \"esp32:esp32:esp32\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("logic.toml"), logic).unwrap();
}

#[test]
fn external_tags_follow_the_source_project() {
    use crab_core::modbus_tags::{check_externals, load_published, stored_path};

    let root = std::env::temp_dir().join(format!("crab-exttags-{}", std::process::id()));
    let (slave, master) = (root.join("slave"), root.join("master"));
    let slave_logic = "[[block]]
id = \"panel\"
type = \"modbus_tcp_slave\"
                       [[block]]
id = \"level\"
type = \"modbus_tag\"
                       device = \"panel\"
table = \"holding\"
kind = \"float\"
reg = 4
";
    write_project(&slave, slave_logic);
    write_project(&master, "");

    let mut project = Project::load(&master).unwrap();
    let tags = load_published(&slave).unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(stored_path(&root, &slave), "slave");
    let report = project.logic.import_tags("../slave", &tags);
    assert_eq!(report.added, ["level"]);

    let mut r = Report::default();
    check_externals(&project, &mut r);
    assert!(r.errors().next().is_none(), "{:?}", r.diagnostics);

    // The type changes in the source: the master reports an error.
    write_project(&slave, &slave_logic.replace("float", "int"));
    let mut r = Report::default();
    check_externals(&project, &mut r);
    assert!(r.errors().any(|d| d.kind == DiagKind::ExternalTag));

    // The tag is gone: an error too.
    write_project(&slave, "");
    let mut r = Report::default();
    check_externals(&project, &mut r);
    assert!(r.errors().any(|d| d.kind == DiagKind::ExternalTag));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn mqtt_topic_becomes_a_block_once() {
    use crab_core::BlockPos;

    let root = std::env::temp_dir().join(format!("crab-mqtttag-{}", std::process::id()));
    write_project(&root, "");
    let mut project = Project::load(&root).unwrap();
    let lib = library();
    let pos = BlockPos {
        sheet: 1,
        x: 0,
        y: 0,
    };
    let id = project
        .add_mqtt_topic(&lib, "home/set", true, "float", pos)
        .unwrap()
        .unwrap();
    let block = project.logic.block(&id).unwrap();
    assert_eq!(block.kind, "mqtt_subscribe");
    assert_eq!(project.logic.mqtt_topics()[0].kind, "float");
    // The same topic again is skipped; as a publication it is a different block.
    assert!(project
        .add_mqtt_topic(&lib, "home/set", true, "float", pos)
        .unwrap()
        .is_none());
    assert!(project
        .add_mqtt_topic(&lib, "home/set", false, "string", pos)
        .unwrap()
        .is_some());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn mqtt_settings_switch_wifi_on() {
    use crab_core::{BlockPos, ParamValue};

    let root = std::env::temp_dir().join(format!("crab-mqttset-{}", std::process::id()));
    write_project(&root, "");
    let mut project = Project::load(&root).unwrap();
    let lib = library();
    let pos = BlockPos {
        sheet: 1,
        x: 0,
        y: 0,
    };
    let mut settings = std::collections::BTreeMap::new();
    settings.insert("broker".to_owned(), ParamValue::Text("mqtt.home".into()));
    settings.insert("port".to_owned(), ParamValue::Int(1884));
    project.import_mqtt_settings(&lib, &settings, pos).unwrap();
    let got = project.logic.mqtt_settings().unwrap();
    assert_eq!(
        got.get("broker"),
        Some(&ParamValue::Text("mqtt.home".into()))
    );
    assert!(project.logic.blocks.iter().any(|b| b.kind == "wifi"));
    // Access-point-only Wi-Fi becomes a client; a second run adds nothing.
    let wid = project
        .logic
        .blocks
        .iter()
        .find(|b| b.kind == "wifi")
        .unwrap()
        .id
        .clone();
    project
        .set_param(&lib, &wid, "wifi_mode", Some(ParamValue::Int(1)))
        .unwrap();
    project.import_mqtt_settings(&lib, &settings, pos).unwrap();
    assert_eq!(
        project.logic.block(&wid).unwrap().params.get("wifi_mode"),
        Some(&ParamValue::Int(0))
    );
    assert_eq!(
        project
            .logic
            .blocks
            .iter()
            .filter(|b| b.kind == "mqtt")
            .count(),
        1
    );
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn lan8720_pins_chip_and_clock() {
    use crab_core::{ParamValue, Severity};
    let lib = library();
    let mut project = Project::load(repo_path("examples/eth_lan8720")).unwrap();
    let report = crab_core::check_project(&project, &lib);
    assert!(
        report.errors().next().is_none(),
        "{:#?}",
        report.diagnostics
    );
    // The module's oscillator on GPIO0 with no power pin: no warning for a preset...
    let clock_warning = |r: &crab_core::Report| {
        r.diagnostics
            .iter()
            .any(|d| d.severity == Severity::Warning && d.message.contains("GPIO0"))
    };
    assert!(!clock_warning(&report), "{:#?}", report.diagnostics);
    // ...but a warning for the own pins with the same clock.
    let eth = project.logic.blocks.iter_mut().find(|b| b.id == "eth");
    eth.unwrap()
        .params
        .insert("preset".into(), ParamValue::Text("custom".into()));
    assert!(clock_warning(&crab_core::check_project(&project, &lib)));

    // RMII pins are taken: a relay on RXD1 (GPIO26) conflicts.
    let relay = project.logic.blocks.iter_mut().find(|b| b.id == "relay");
    relay
        .unwrap()
        .params
        .insert("pin".into(), ParamValue::Int(26));
    let errors: Vec<_> = crab_core::check_project(&project, &lib)
        .errors()
        .map(|d| d.kind)
        .collect();
    assert_eq!(errors, [DiagKind::PinBusy]);

    // W5500 by default: the same pin is free again.
    let eth = project
        .logic
        .blocks
        .iter_mut()
        .find(|b| b.id == "eth")
        .unwrap();
    eth.params.remove("chip");
    assert!(crab_core::check_project(&project, &lib)
        .errors()
        .next()
        .is_none());

    // No EMAC on ESP32-C3; WT32-ETH01 has a power pin, so no clock warning.
    let eth = project
        .logic
        .blocks
        .iter_mut()
        .find(|b| b.id == "eth")
        .unwrap();
    eth.params
        .insert("chip".into(), ParamValue::Text("lan8720".into()));
    eth.params
        .insert("preset".into(), ParamValue::Text("wt32_eth01".into()));
    project.logic.blocks.retain(|b| b.id != "relay");
    project.config.board.fqbn = "esp32:esp32:esp32c3".into();
    let report = crab_core::check_project(&project, &lib);
    let errors: Vec<_> = report.errors().map(|d| d.message.clone()).collect();
    assert!(errors.iter().any(|m| m.contains("EMAC")), "{errors:#?}");
    assert!(!report
        .diagnostics
        .iter()
        .any(|d| d.message.contains("генератор 50 МГц")));
}

/// The hidden fixed pins of `library/ethernet/block.toml` are the pins `Lan8720` takes.
#[test]
fn lan8720_block_pins_match_presets() {
    use crab_core::lan8720::Lan8720;
    use crab_core::ParamValue;
    let lib = library();
    let text = |s: &str| ParamValue::Text(s.into());
    let mut cases = vec![];
    for preset in ["module", "wt32_eth01", "olimex_poe"] {
        cases.push(vec![("preset", text(preset))]);
    }
    for clock in 0..4 {
        cases.push(vec![
            ("preset", text("custom")),
            ("clock", ParamValue::Int(clock)),
            ("mdc", ParamValue::Int(4)),
            (
                "power_pin",
                ParamValue::Int(if clock == 0 { 5 } else { -1 }),
            ),
        ]);
    }
    for case in cases {
        let mut logic = Logic::default();
        let mut block: crab_core::Block =
            toml::from_str("id = \"eth\"\ntype = \"ethernet\"\nchip = \"lan8720\"").unwrap();
        for (k, v) in &case {
            block.params.insert((*k).into(), v.clone());
        }
        let phy = Lan8720::from_params(&block.params).unwrap();
        logic.blocks.push(block);
        let mut pins: Vec<i64> = crab_core::pins::pin_uses(&logic, &lib)
            .iter()
            .map(|u| u.gpio)
            .collect();
        pins.sort_unstable();
        assert_eq!(pins, phy.pins(), "{case:?}");
    }
}

/// MQTT and the web page of a project whose Wi-Fi, Ethernet and GSM are all off stay in the project
/// but are not built or checked; one provider that is on brings them back.
#[test]
fn network_blocks_are_left_out_while_every_provider_is_off() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/mqtt")).unwrap();
    assert!(!project.network_off());
    let with = project.without_disabled();
    assert!(with.logic.blocks.iter().any(|b| b.kind == "mqtt"));
    assert!(!check_project_kinds(&project, &lib).contains(&DiagKind::NetworkOff));

    // Wi-Fi is switched off: its block is gone, the network blocks stay but are not built.
    project.logic.blocks.retain(|b| b.kind != "wifi");
    assert!(project.network_off());
    let kept = project.network_blocks().len();
    assert!(kept >= 3, "{kept}");
    assert!(project
        .logic
        .blocks
        .iter()
        .any(|b| b.kind.starts_with("mqtt")));
    let built = project.without_disabled();
    assert!(!built
        .logic
        .blocks
        .iter()
        .any(|b| b.kind.starts_with("mqtt")));
    // The links of the left-out blocks are gone too, so nothing dangles.
    for l in &built.logic.links {
        assert!(built.logic.block(&l.from.block).is_some());
        assert!(built.logic.block(&l.to.block).is_some());
    }
    let report = crab_core::check_project(&project, &lib);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagKind::NetworkOff && d.severity == crab_core::Severity::Warning),
        "{:?}",
        report.diagnostics
    );

    // Ethernet alone is enough.
    let mut eth = project.logic.blocks[0].clone();
    eth.id = "lan".into();
    eth.kind = "ethernet".into();
    eth.params.clear();
    project.logic.blocks.push(eth);
    assert!(!project.network_off());
    assert!(project
        .without_disabled()
        .logic
        .blocks
        .iter()
        .any(|b| b.kind.starts_with("mqtt")));
}

/// The «Часы» block (type `ntp`) is a network block: with no Wi-Fi and no Ethernet it is left out
/// (`network-off`); with one provider it must find the block its «Сеть» parameter names (`ntp-net`).
#[test]
fn ntp_clock_needs_the_network_block_it_names() {
    let lib = library();
    let mut project = Project::load(repo_path("examples/ntp")).unwrap();
    assert!(!check_project_kinds(&project, &lib).contains(&DiagKind::NtpNet));

    // Ethernet added, the clock still names Wi-Fi (the default): the Wi-Fi block is missing.
    let eth: crab_core::Block =
        toml::from_str("id = \"lan\"\ntype = \"ethernet\"\nchip = \"lan8720\"").unwrap();
    project.logic.blocks.retain(|b| b.kind != "wifi");
    project.logic.blocks.push(eth);
    assert!(check_project_kinds(&project, &lib).contains(&DiagKind::NtpNet));

    // The clock takes Ethernet: the warning is gone.
    let clock = project
        .logic
        .blocks
        .iter_mut()
        .find(|b| b.kind == "ntp")
        .unwrap();
    clock
        .params
        .insert("net".into(), crab_core::ParamValue::Text("ethernet".into()));
    assert!(!check_project_kinds(&project, &lib).contains(&DiagKind::NtpNet));

    // No network block at all: the clock is left out and the network warning says so.
    project.logic.blocks.retain(|b| b.kind != "ethernet");
    let kinds = check_project_kinds(&project, &lib);
    assert!(kinds.contains(&DiagKind::NetworkOff), "{kinds:?}");
    assert!(!kinds.contains(&DiagKind::NtpNet), "{kinds:?}");
}

fn check_project_kinds(project: &Project, lib: &Library) -> Vec<DiagKind> {
    crab_core::check_project(project, lib)
        .diagnostics
        .iter()
        .map(|d| d.kind)
        .collect()
}

#[test]
fn the_old_go_input_of_struct_pack_becomes_en_on_load() {
    let dir = std::env::temp_dir().join(format!("crab-go-en-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("project.toml"),
        "[project]\nname = \"t\"\n\n[board]\nfqbn = \"esp32:esp32:esp32\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("logic.toml"),
        "[[struct]]\nname = \"s\"\n\n[[struct.field]]\nname = \"a\"\ntype = \"int\"\n\n\
         [[block]]\nid = \"b\"\ntype = \"digital_in\"\npin = 4\n\n\
         [[block]]\nid = \"p\"\ntype = \"struct_pack\"\nstruct = \"s\"\n\n\
         [[link]]\nfrom = \"b.out\"\nto = \"p.go\"\n",
    )
    .unwrap();
    let project = crab_core::Project::load(&dir).unwrap();
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(project.logic.links[0].to.port, "en");
}

// «Выполнить после» (specs/canvas-rules, task 10).

const TWO_FREE: &str = r#"
[[block]]
id = "first"
type = "not"
[block.const]
in = true

[[block]]
id = "second"
type = "not"
[block.const]
in = true
"#;

fn ids(report: &Report, logic: &Logic) -> Vec<String> {
    report
        .order
        .iter()
        .map(|&i| logic.blocks[i].id.clone())
        .collect()
}

#[test]
fn order_link_puts_a_block_after_another() {
    let src = format!(
        "{TWO_FREE}
[[order]]
after = \"second\"
before = \"first\"
"
    );
    let src = src.replace(
        "after = \"second\"
before = \"first\"",
        "after = \"first\"
before = \"second\"",
    );
    let logic: Logic = toml::from_str(&src).unwrap();
    assert_eq!(logic.order.len(), 1);
    let report = check(&logic, &library(), None);
    assert!(!report.has_errors(), "{:#?}", report.diagnostics);
    assert_eq!(ids(&report, &logic), ["second", "first"]);
}

#[test]
fn order_links_in_a_circle_are_an_error() {
    let src = format!(
        "{TWO_FREE}
[[order]]
after = \"first\"
before = \"second\"

[[order]]
after = \"second\"
before = \"first\"
"
    );
    assert_single_error(&src, "цикл порядка выполнения");
}

#[test]
fn order_link_to_a_missing_block_is_an_error() {
    let src = format!(
        "{TWO_FREE}
[[order]]
after = \"first\"
before = \"ghost\"
"
    );
    assert_single_error(&src, "ghost");
}

#[test]
fn logic_without_order_links_saves_without_them() {
    let logic: Logic = toml::from_str(TWO_FREE).unwrap();
    assert!(!toml::to_string(&logic).unwrap().contains("order"));
}

#[test]
fn removing_a_block_removes_its_order_links() {
    let mut p = Project::load(repo_path("examples/pump")).unwrap();
    p.logic.order.push(crab_core::OrderLink {
        after: "pump".into(),
        before: "delay".into(),
    });
    p.remove_block("delay").unwrap();
    assert!(p.logic.order.is_empty());
}

// Ambiguous order (specs/canvas-rules, task 11).

const TWO_TAG_WRITERS: &str = r#"
[[block]]
id = "lamp"
type = "digital_out"
pin = 2
[block.const]
in = true

[[block]]
id = "lamp_b"
type = "digital_out"
tag = "lamp"
[block.const]
in = false
"#;

fn ambiguous(report: &Report) -> Vec<String> {
    report
        .diagnostics
        .iter()
        .filter(|d| d.kind == DiagKind::OrderAmbiguous)
        .map(|d| d.message.clone())
        .collect()
}

#[test]
fn two_writes_into_one_tag_with_no_order_are_a_warning() {
    let report = check_src(TWO_TAG_WRITERS);
    let found = ambiguous(&report);
    assert_eq!(found.len(), 1, "{:#?}", report.diagnostics);
    assert!(found[0].contains("lamp") && found[0].contains("выполнить после"));
    let ordered = format!(
        "{TWO_TAG_WRITERS}
[[order]]
after = \"lamp_b\"
before = \"lamp\"
"
    );
    assert!(ambiguous(&check_src(&ordered)).is_empty());
}

#[test]
fn two_writes_into_one_array_with_no_order_are_a_warning() {
    let src = r#"
[[array]]
name = "buf"
type = "int"
len = 4

[[block]]
id = "w1"
type = "array_set"
array = "buf"
[block.const]
index = 0
value = 1
en = true

[[block]]
id = "w2"
type = "array_set"
array = "buf"
[block.const]
index = 1
value = 2
en = true
"#;
    let report = check_src(src);
    assert_eq!(ambiguous(&report).len(), 1, "{:#?}", report.diagnostics);
    let ordered = format!(
        "{src}
[[order]]
after = \"w2\"
before = \"w1\"
"
    );
    assert!(ambiguous(&check_src(&ordered)).is_empty());
}

#[test]
fn an_input_fed_by_a_left_out_widget_says_why() {
    let lib = Library::load(repo_path("library")).unwrap().0;
    let mut project = Project::load(repo_path("examples/pump")).unwrap();
    let pos = project.free_position(1);
    let switch = project.add_block(&lib, "web_switch", pos).unwrap();
    let not = project.add_block(&lib, "not", pos).unwrap();
    project
        .connect(
            &lib,
            crab_core::PortRef::new(&switch, "out"),
            crab_core::PortRef::new(&not, "in"),
        )
        .unwrap();
    let said = |p: &Project| {
        crab_core::check_project(p, &lib)
            .diagnostics
            .into_iter()
            .find(|d| d.kind == DiagKind::InputEmpty && d.block.as_deref() == Some(not.as_str()))
            .map(|d| d.message)
    };
    assert!(project.network_off());
    assert!(said(&project).unwrap().contains("нет сети"));
    let pos = project.free_position(1);
    project.add_block(&lib, "wifi", pos).unwrap();
    assert_eq!(said(&project), None);
}

#[test]
fn sparkplug_duplicate_metric_names_report_both_sheets() {
    let mut project = Project::load(repo_path("examples/sparkplug")).unwrap();
    // Two default names are a duplicate too, even when omitted from the project.
    for block in &mut project.logic.blocks {
        if block.kind == "sparkplug_metric" {
            block.params.remove("name");
        }
    }
    project.layout.blocks.get_mut("m_hot").unwrap().sheet = 2;
    project.layout.sheets = toml::from_str::<crab_core::Layout>(
        "[[sheet]]\nnumber = 1\nname = 'Котельная'\n\
         [[sheet]]\nnumber = 2\nname = 'Склад'\n",
    )
    .unwrap()
    .sheets;
    let lib = library();
    let report = crab_core::check_project(&project, &lib);
    let errors: Vec<_> = report
        .errors()
        .filter(|d| d.kind == DiagKind::SparkplugMetricName)
        .collect();
    assert_eq!(errors.len(), 1, "{:#?}", report.diagnostics);
    assert_eq!(errors[0].block.as_deref(), Some("m_hot"));
    for expected in [
        "«metric»",
        "«m_temp»",
        "лист 1 «Котельная»",
        "«m_hot»",
        "лист 2 «Склад»",
    ] {
        assert!(errors[0].message.contains(expected), "{:#?}", errors[0]);
    }

    // A disabled sheet never participates in either the project check or code generation.
    project.layout.sheets[1].disabled = true;
    assert!(!crab_core::check_project(&project, &lib)
        .errors()
        .any(|d| d.kind == DiagKind::SparkplugMetricName));
}

#[test]
fn sparkplug_metric_names_are_case_and_space_sensitive() {
    let report = check_src(
        r#"
        [[block]]
        id = "a"
        type = "sparkplug_metric"
        name = "Температура"
        [block.const]
        value = 1
        [[block]]
        id = "b"
        type = "sparkplug_metric"
        name = "температура"
        [block.const]
        value = 2
        [[block]]
        id = "c"
        type = "sparkplug_metric"
        name = "Температура "
        [block.const]
        value = 3
    "#,
    );
    assert!(!report.has_errors(), "{:#?}", report.diagnostics);
}

#[test]
fn multiple_variable_writers_each_need_change_detection_or_enable() {
    for (first, second, error) in [
        ("write_on_change = true", "write_on_change = true", None),
        ("write_enable = true", "write_enable = true", None),
        ("write_on_change = true", "write_enable = true", None),
        ("write_enable = true", "write_on_change = true", None),
        ("", "write_enable = true", Some("w1")),
        ("write_enable = true", "", Some("w2")),
        ("write_on_change = false", "write_enable = true", Some("w1")),
    ] {
        let src = format!(
            r#"
[[var]]
name = "status"
type = "bool"
[[block]]
id = "reader"
type = "var_get"
var = "status"
[[block]]
id = "w1"
type = "var_set"
var = "status"
{first}
const = {{ in = false }}
[[block]]
id = "w2"
type = "var_set"
var = "status"
{second}
const = {{ in = true }}
"#
        );
        let report = check_src(&src);
        if let Some(block) = error {
            let errors: Vec<_> = report.errors().collect();
            assert_eq!(errors.len(), 1, "{first} / {second}: {errors:?}");
            assert_eq!(errors[0].kind, DiagKind::VariableWriters);
            assert_eq!(errors[0].block.as_deref(), Some(block));
        } else {
            assert!(!report.has_errors(), "{:?}", report.diagnostics);
            assert_eq!(report.order, [1, 2, 0], "read sees both writers");
        }
    }
}
