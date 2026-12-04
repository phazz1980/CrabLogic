use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use crab_build::mcu_module::{read_project_copy, wait_for_master_info};
use crab_core::{protect, Project};

use super::common::EXIT_BUILD_FAILED;
use super::link::{open_link, LinkSpec};

/// Refuses to replace an existing file unless `force` is set.
fn check_output(output: &Path, force: bool) -> Result<(), String> {
    if output.exists() && !force {
        return Err(format!(
            "файл уже есть: {} (используйте --force)",
            output.display()
        ));
    }
    Ok(())
}

/// Reads the project copy from the master and saves it as `output`. Returns the copy size in bytes.
pub(crate) fn pull_to_file<P: Read + Write>(
    link: &mut P,
    password: &str,
    output: &Path,
    force: bool,
) -> Result<usize, String> {
    check_output(output, force)?;
    let bytes = read_project_copy(link).map_err(|e| e.to_string())?;
    // Clearer than the core message, which does not say which option to use.
    if password.is_empty() && protect::is_sealed(&bytes) {
        return Err("проект на плате защищён паролем: укажите --password".into());
    }
    let project = Project::from_board_copy(&bytes, password, output).map_err(|e| e.to_string())?;
    project.save().map_err(|e| e.to_string())?;
    Ok(bytes.len())
}

/// `crablogic pull`: reads the project copy from the board and saves it as a project file.
pub(crate) fn run_pull(
    output: &Path,
    port: Option<String>,
    host: Option<String>,
    password: &str,
    force: bool,
) -> ExitCode {
    let failed = |message: String| {
        eprintln!("ошибка: {message}");
        ExitCode::from(EXIT_BUILD_FAILED)
    };
    if port.is_some() && host.is_some() {
        return failed("укажите что-то одно: --port или --host".into());
    }
    if host.is_some() && password.is_empty() {
        return failed("для --host нужен --password".into());
    }
    // Refuse before the board is touched.
    if let Err(message) = check_output(output, force) {
        return failed(message);
    }
    let spec = LinkSpec {
        port,
        host,
        password: password.to_owned(),
    };
    let (mut link, _) = match open_link(spec) {
        Ok(opened) => opened,
        Err(message) => return failed(message),
    };
    if let Err(e) = wait_for_master_info(&mut link, Duration::from_secs(8)) {
        return failed(e.to_string());
    }
    match pull_to_file(&mut link, password, output, force) {
        Ok(bytes) => {
            println!(
                "Проект прочитан с платы ({bytes} байт копии) и сохранён: {}",
                output.display()
            );
            ExitCode::SUCCESS
        }
        Err(message) => failed(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crab_build::mcu_module::crc32;
    use std::collections::VecDeque;
    use std::io;
    use std::path::PathBuf;

    /// A master that answers `proj info` and `proj read` like the firmware, and counts the bytes
    /// it was sent.
    struct FakeMaster {
        copy: Option<Vec<u8>>,
        out: VecDeque<u8>,
        line: Vec<u8>,
        received: usize,
    }

    impl FakeMaster {
        fn new(copy: Option<Vec<u8>>) -> Self {
            FakeMaster {
                copy,
                out: VecDeque::new(),
                line: Vec::new(),
                received: 0,
            }
        }

        fn answer(&mut self, line: &str) {
            let text = match (line.split_whitespace().nth(1), &self.copy) {
                (Some("info"), None) => "proj none\nok\n".to_owned(),
                (Some("info"), Some(c)) => {
                    format!("proj len={} crc={:08x}\nok\n", c.len(), crc32(c))
                }
                (Some("read"), Some(c)) => {
                    let at: usize = line.split_whitespace().nth(2).unwrap().parse().unwrap();
                    let piece = &c[at..(at + 512).min(c.len())];
                    let hex: String = piece.iter().map(|b| format!("{b:02x}")).collect();
                    format!("proj {at} {hex} {:08x}\nok\n", crc32(piece))
                }
                _ => "err no project\n".to_owned(),
            };
            self.out.extend(text.into_bytes());
        }
    }

    impl Read for FakeMaster {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.out.pop_front() {
                Some(b) => {
                    buf[0] = b;
                    Ok(1)
                }
                None => Err(io::ErrorKind::TimedOut.into()),
            }
        }
    }

    impl Write for FakeMaster {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.received += data.len();
            self.line.extend_from_slice(data);
            while let Some(end) = self.line.iter().position(|b| *b == b'\n') {
                let line = String::from_utf8(self.line.drain(..=end).collect()).unwrap();
                self.answer(line.trim());
            }
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn example_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/pump")
    }

    /// The copy the board would hold for the example project with `password` (empty: plain).
    fn example_copy(password: &str) -> Vec<u8> {
        let mut project = Project::load(example_dir()).unwrap();
        project.config.project.password = password.into();
        project.board_copy().unwrap()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("crab-pull-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn plain_copy_is_saved_as_a_project_file() {
        let dir = scratch("plain");
        let output = dir.join("pump.crab");
        let copy = example_copy("");
        let mut master = FakeMaster::new(Some(copy.clone()));
        assert_eq!(
            pull_to_file(&mut master, "", &output, false).unwrap(),
            copy.len()
        );
        let original = Project::load(example_dir())
            .unwrap()
            .archive_bytes(&[])
            .unwrap();
        let saved = Project::load(&output).unwrap().archive_bytes(&[]).unwrap();
        assert_eq!(saved, original);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sealed_copy_needs_the_right_password() {
        let dir = scratch("sealed");
        let output = dir.join("pump.crab");
        let copy = example_copy("secret");

        let err =
            pull_to_file(&mut FakeMaster::new(Some(copy.clone())), "", &output, false).unwrap_err();
        assert!(err.contains("--password"), "{err}");

        let err = pull_to_file(
            &mut FakeMaster::new(Some(copy.clone())),
            "wrong",
            &output,
            false,
        )
        .unwrap_err();
        assert!(err.contains("неверный пароль"), "{err}");
        assert!(!output.exists());

        pull_to_file(&mut FakeMaster::new(Some(copy)), "secret", &output, false).unwrap();
        let saved = Project::load(&output).unwrap();
        assert_eq!(saved.config.project.password, "secret");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn board_without_a_copy_says_so() {
        let dir = scratch("none");
        let output = dir.join("pump.crab");
        let err = pull_to_file(&mut FakeMaster::new(None), "", &output, false).unwrap_err();
        assert!(err.contains("нет копии проекта"), "{err}");
        assert!(!output.exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn existing_file_is_refused_without_force_before_the_board_is_touched() {
        let dir = scratch("exists");
        let output = dir.join("pump.crab");
        std::fs::write(&output, "old").unwrap();

        let mut master = FakeMaster::new(Some(example_copy("")));
        let err = pull_to_file(&mut master, "", &output, false).unwrap_err();
        assert!(err.contains("файл уже есть"), "{err}");
        assert!(err.contains("--force"), "{err}");
        assert_eq!(master.received, 0);
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "old");

        pull_to_file(&mut master, "", &output, true).unwrap();
        assert!(Project::load(&output).is_ok());
        std::fs::remove_dir_all(&dir).ok();
    }
}
