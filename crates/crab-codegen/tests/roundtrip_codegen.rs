use std::path::Path;

use crab_codegen::{prepare, Program};
use crab_core::{Library, Project};

#[test]
fn interleaved_web_blocks_compile_identically_before_and_after_save() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (lib, _) = Library::load(root.join("library")).unwrap();
    let in_memory = Project::load(root.join("examples/web_wasm")).unwrap();
    let archive = in_memory.archive_bytes(&[]).unwrap();
    let reloaded = Project::from_archive_bytes(&archive, &in_memory.path).unwrap();
    assert_ne!(
        in_memory
            .logic
            .blocks
            .iter()
            .map(|b| &b.id)
            .collect::<Vec<_>>(),
        reloaded
            .logic
            .blocks
            .iter()
            .map(|b| &b.id)
            .collect::<Vec<_>>(),
        "fixture must have web blocks before ordinary blocks"
    );
    for watch in [false, true] {
        let compile = |project: &Project| {
            let prepared = prepare(project, &lib);
            let mut program = Program::build(&prepared, &lib).unwrap();
            program.auto_group_for_board(watch).unwrap();
            program
                .sheets()
                .into_iter()
                .map(|sheet| {
                    let m = program.wasm_module_with(sheet, watch).unwrap();
                    (m.name, m.wasm, m.wasm_aot, m.watched, m.watched_texts)
                })
                .collect::<Vec<_>>()
        };
        let before = compile(&in_memory);
        let after = compile(&reloaded);
        assert!(
            before == after,
            "WASM/AOT and watch maps differ after save, watch={watch}"
        );
    }
}
