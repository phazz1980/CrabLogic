//! A saved project opens byte for byte (specs/canvas-rules): saving what was opened gives the
//! same archive.

use std::path::PathBuf;

use crab_core::Project;

fn examples() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| crab_core::project::is_project(p))
        .collect();
    all.sort();
    all
}

#[test]
fn examples_save_identical() {
    let all = examples();
    assert!(all.len() > 10, "examples not found");
    for dir in all {
        let first = Project::load(&dir).unwrap().archive_bytes(&[]).unwrap();
        let opened = Project::from_archive_bytes(&first, dir.join("p.crab")).unwrap();
        let second = opened.archive_bytes(&[]).unwrap();
        assert!(
            first == second,
            "{} changes on open and save",
            dir.display()
        );
        let again = opened.archive_bytes(&[]).unwrap();
        assert!(second == again, "{} saves differently twice", dir.display());
    }
}

#[test]
fn board_copy_round_trips_on_every_example() {
    for dir in examples() {
        let project = Project::load(&dir).unwrap();
        let copy = project.board_copy().unwrap();
        let back =
            Project::from_board_copy(&copy, &project.config.project.password, dir.join("p.crab"))
                .unwrap();
        assert!(
            project.archive_bytes(&[]).unwrap() == back.archive_bytes(&[]).unwrap(),
            "{} changes through the board copy",
            dir.display()
        );
    }
}

#[test]
fn board_copy_is_sealed_with_the_project_password() {
    let mut project = Project::load(examples().first().unwrap()).unwrap();
    project.config.project.password = "secret".into();
    let copy = project.board_copy().unwrap();
    assert!(crab_core::protect::is_sealed(&copy));
    let path = PathBuf::from("p.crab");

    let back = Project::from_board_copy(&copy, "secret", &path).unwrap();
    assert!(project.archive_bytes(&[]).unwrap() == back.archive_bytes(&[]).unwrap());

    let missing = Project::from_board_copy(&copy, "", &path).unwrap_err();
    assert!(missing.to_string().contains("защищён паролем"));
    let wrong = Project::from_board_copy(&copy, "nope", &path).unwrap_err();
    assert!(wrong.to_string().contains("неверный пароль"));
}

#[test]
fn board_copy_has_no_picture_of_the_boards() {
    let project = Project::load(examples().first().unwrap()).unwrap();
    let copy = project.board_copy().unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(copy)).unwrap();
    assert!(zip.by_name(crab_core::project::BOARDS_PDF).is_err());
}

#[test]
fn foreign_bytes_are_not_a_board_copy() {
    let err = Project::from_board_copy(b"hello", "", "p.crab").unwrap_err();
    assert!(err.to_string().contains("нет проекта"));
}
