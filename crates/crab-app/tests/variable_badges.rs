use crab_app::view::logic_view;
use crab_core::{Library, Project};
use std::path::Path;

#[test]
fn variable_badges_are_per_variable_and_per_writer_without_moving_ports() {
    let (lib, _) =
        Library::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../library")).unwrap();
    let project = Project::from_sources(
        "badges",
        "[project]\nname = \"badges\"\n[board]\nfqbn = \"esp32:esp32:esp32\"",
        r#"
[[var]]
name = "saved"
type = "bool"
retain = true
[[var]]
name = "plain"
type = "bool"
[[block]]
id = "read"
type = "var_get"
var = "saved"
[[block]]
id = "both"
type = "var_set"
var = "saved"
write_on_change = true
write_enable = true
[[block]]
id = "delta"
type = "var_set"
var = "plain"
write_on_change = true
[[block]]
id = "normal"
type = "var_get"
var = "plain"
"#,
        r#"
[block.read]
x = 100.0
y = 100.0
[block.both]
x = 100.0
y = 200.0
[block.delta]
x = 100.0
y = 300.0
[block.normal]
x = 100.0
y = 400.0
"#,
    )
    .unwrap();
    let view = logic_view(&project, &lib);
    for (id, retained, changed) in [
        ("read", true, false),
        ("both", true, true),
        ("delta", false, true),
        ("normal", false, false),
    ] {
        let b = view.blocks.iter().find(|b| b.id == id).unwrap();
        assert_eq!((b.retained, b.write_on_change), (retained, changed));
        assert_eq!(b.h, if id == "both" { 40.0 } else { 20.0 });
    }
}
