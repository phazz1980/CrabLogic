//! [`Context`] over a project file on disk: used by the MCP server and usable
//! without the editor. The project is re-read before each command so changes
//! saved by the editor are seen, and saved after each edit.

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use crab_codegen::Program;
use crab_core::{Library, LocalValues, Project};

use crate::Context;

pub struct FolderContext {
    lib_dir: PathBuf,
    project: Project,
    lib: Library,
}

impl FolderContext {
    /// Opens a project file, or a folder holding one (see [`Project::load`]).
    /// User blocks the project brings and the library lacks are loaded from a session
    /// folder; the user library is not touched.
    pub fn open(path: &Path, lib_dir: &Path) -> Result<Self, String> {
        let mut ctx = Self {
            lib_dir: lib_dir.to_owned(),
            project: Project::load(path).map_err(|e| e.to_string())?,
            lib: Library::default(),
        };
        ctx.load_library().map_err(|e| e.to_string())?;
        Ok(ctx)
    }

    /// Session folder of the project's own blocks for this process.
    fn session() -> std::path::PathBuf {
        std::env::temp_dir()
            .join("crablogic_mcp_blocks")
            .join(std::process::id().to_string())
    }

    fn load_library(&mut self) -> crab_core::Result<Vec<crab_core::Error>> {
        let (mut lib, mut errors) = Library::load_with_user(&self.lib_dir)?;
        let (_, more) =
            crab_core::packed::add_project_blocks(&self.project.path, &Self::session(), &mut lib);
        errors.extend(more);
        self.lib = lib;
        Ok(errors)
    }

    /// Re-reads the project from disk (call before each command).
    pub fn refresh(&mut self) -> Result<(), String> {
        // A converted old-format folder has no file until the first edit.
        if self.project.path.is_file() {
            self.project = Project::load(&self.project.path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

impl Context for FolderContext {
    fn project(&self) -> &Project {
        &self.project
    }

    fn library(&self) -> &Library {
        &self.lib
    }

    fn library_dir(&self) -> PathBuf {
        crab_core::user_library_dir(&self.lib_dir)
    }

    fn edit(
        &mut self,
        edit: &mut dyn FnMut(&mut Project) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut changed = self.project.clone();
        edit(&mut changed)?;
        // A password set by AI goes to the program, not into the project file.
        let mut store = LocalValues::open_default().map_err(|e| e.to_string())?;
        if changed.take_local(&self.lib, &mut store) {
            store.save().map_err(|e| e.to_string())?;
        }
        if let Some(warning) =
            crab_pdf::save_project(&changed, &self.lib).map_err(|e| e.to_string())?
        {
            eprintln!("{warning}");
        }
        self.project = changed;
        Ok(())
    }

    fn upload_modules(&mut self, port: Option<String>, debug: bool) -> Result<String, String> {
        upload_project(&self.project, port, debug)
    }

    fn live_values(&mut self) -> Result<Vec<(String, String, bool)>, String> {
        read_live_values(&self.project, &self.lib)
    }

    fn reload_library(&mut self) -> Result<(), String> {
        let errors = self.load_library().map_err(|e| e.to_string())?;
        match errors.first() {
            Some(e) => Err(e.to_string()),
            None => Ok(()),
        }
    }
}

/// Reads the live values of the board of `project` over its debugging link (a few seconds at most).
/// One `(name, value, forced)` per entry of the debug table; `—` for a value not received yet.
pub fn read_live_values(
    project: &Project,
    lib: &Library,
) -> Result<Vec<(String, String, bool)>, String> {
    let link = crab_build::project_link(&project.config.board)?;
    let store = LocalValues::open_default().map_err(|e| e.to_string())?;
    let prepared = crab_codegen::prepare(&project.with_local(lib, &store), lib);
    let mut program = Program::build(&prepared, lib).map_err(|e| e.to_string())?;
    program
        .auto_group_for_board(true)
        .map_err(|e| e.to_string())?;
    let table = crab_codegen::debug::debug_table(&program);
    let modules = crab_build::debug_modules(&program, &table, &prepared.work_dir())?;
    let connector = match link {
        crab_build::Chosen::Serial(port) => crab_debug::transport::serial(&port),
        crab_build::Chosen::Net(host) => {
            let password = &project.config.project.password;
            if password.is_empty() {
                return Err(
                    "плата задана адресом по сети, но у проекта нет пароля ([project] password)"
                        .into(),
                );
            }
            crab_debug::transport::tcp(&host, password)
        }
    };
    let session = crab_debug::MasterSession::start(table.clone(), modules, connector, || {});
    // Wait for a full set of values or give up after a few seconds.
    let mut live = session.snapshot();
    for _ in 0..50 {
        thread::sleep(Duration::from_millis(100));
        live = session.snapshot();
        if live.schema_matches == Some(false)
            || (live.schema_matches == Some(true) && live.values.iter().all(Option::is_some))
        {
            break;
        }
    }
    session.stop();
    if live.schema_matches != Some(true) {
        return Err(format!("нет живых значений: {}", live.status));
    }
    Ok(table
        .entries
        .iter()
        .zip(live.values.iter().zip(&live.forced))
        .map(|(e, (v, f))| {
            let name = match &e.source {
                crab_debug::Source::Output(p) => p.to_string(),
                crab_debug::Source::Var(v) => format!("var {v}"),
                crab_debug::Source::Array { name, index } => format!("array {name}[{index}]"),
            };
            (
                name,
                v.map_or("—".to_owned(), |v| v.to_string()),
                f.is_some(),
            )
        })
        .collect())
}

/// The board address when `port` is a network one (`tcp:` prefix, or a dot as in `192.168.1.5`),
/// `None` for a serial port like `COM3`.
pub(crate) fn network_address(port: &str) -> Option<&str> {
    let port = port.trim();
    if let Some(host) = port.strip_prefix("tcp:") {
        return Some(host.trim());
    }
    if port.starts_with("mqtt:") { return Some(port); }
    (port.contains('.') && !port.contains(['/', '\\'])).then_some(port)
}

/// Keeps a console window from flashing up when the editor (a window program) starts the
/// command line.
fn quiet(command: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

/// The model may name only the link saved in the project: a port or address taken from data it
/// read (a prompt injection) must not reach another controller. `None` lets the command line
/// choose by the project.
pub(crate) fn project_port(
    project: &Project,
    port: Option<&str>,
) -> Result<Option<String>, String> {
    let Some(port) = port.map(str::trim).filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    let board = &project.config.board;
    fn saved(v: &Option<String>) -> Option<&str> {
        v.as_deref().map(str::trim).filter(|v| !v.is_empty())
    }
    if saved(&board.port).is_some_and(|p| p.eq_ignore_ascii_case(port)) {
        return Ok(Some(port.to_owned()));
    }
    if let Some(host) = saved(&board.host) {
        if port == host || network_address(port) == Some(host) {
            return Ok(Some(format!("tcp:{host}")));
        }
    }
    Err(format!(
        "адрес платы берётся из проекта: «{port}» не совпадает с портом или адресом в настройках платы; вызовите заливку без port"
    ))
}

/// A command of the program that does not see the keys of the AI services.
fn cli_command(cli: PathBuf) -> std::process::Command {
    let mut command = std::process::Command::new(cli);
    quiet(&mut command);
    for key in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "OPENAI_API_KEY",
        "CRAB_AI_KEY",
    ] {
        command.env_remove(key);
    }
    command
}

/// The command line of the program, found next to this executable.
fn cli_program() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "crablogic.exe"
    } else {
        "crablogic"
    };
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(exe_name)))
        .filter(|p| p.is_file())
}

/// The last lines of the command output (stdout then stderr); an error when the command failed.
fn cli_result(output: std::process::Output) -> Result<String, String> {
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let lines: Vec<&str> = text.lines().collect();
    let tail = lines[lines.len().saturating_sub(15)..].join("\n");
    if output.status.success() {
        Ok(tail)
    } else {
        Err(tail)
    }
}

/// Uploads the modules of `project` through the command line of the program (`crablogic gen-wasm
/// --upload`, found next to this executable): it owns the whole upload (planning, AOT, replacing
/// the modules in place). Returns the tail of its output. The command line reads the project file,
/// so the project must be saved.
pub fn upload_project(
    project: &Project,
    port: Option<String>,
    debug: bool,
) -> Result<String, String> {
    upload_project_with_library(project, port, debug, None)
}

/// Uploads with the same block library as the editor, bypassing the CLI search order.
pub fn upload_project_with_library(
    project: &Project,
    port: Option<String>,
    debug: bool,
    library: Option<&Path>,
) -> Result<String, String> {
    upload_project_impl(project, port, debug, false, false, library, None)
}

/// Desktop upload: compile first, update the master if needed, and stream progress.
pub fn upload_project_progress(
    project: &Project,
    port: Option<String>,
    debug: bool,
    force_master: bool,
    prepare_ota: bool,
    library: Option<&Path>,
    progress: &mut dyn FnMut(&str),
) -> Result<String, String> {
    upload_project_impl(project, port, debug, force_master, prepare_ota, library, Some(progress))
}

fn upload_project_impl(
    project: &Project,
    port: Option<String>,
    debug: bool,
    force_master: bool,
    prepare_ota: bool,
    library: Option<&Path>,
    progress: Option<&mut dyn FnMut(&str)>,
) -> Result<String, String> {
    let cli = cli_program().ok_or(
        "рядом с программой нет crablogic: залейте модули командой crablogic gen-wasm --upload",
    )?;
    let mut command = cli_command(cli);
    if let Some(library) = library {
        command.arg("--library").arg(library);
    }
    command.arg("gen-wasm").arg(&project.path).arg("--upload");
    if debug {
        command.arg("--watch");
    }
    // Without an explicit port the command line chooses by the project: USB, else the network.
    if let Some(port) = port {
        match network_address(&port) {
            Some(host) => command.arg("--host").arg(host),
            None => command.arg("--port").arg(port),
        };
    }
    if let Some(progress) = progress {
        command.arg("--update-master");
        if force_master { command.arg("--force-master"); }
        if prepare_ota { command.arg("--prepare-ota"); }
        return stream_upload(command, progress);
    }
    cli_result(command.output().map_err(|e| e.to_string())?)
}

fn stream_upload(
    mut command: std::process::Command,
    progress: &mut dyn FnMut(&str),
) -> Result<String, String> {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().expect("piped");
    let stderr = child.stderr.take().expect("piped");
    let append = |tail: &mut std::collections::VecDeque<String>, line: String| {
        if tail.len() == 15 {
            tail.pop_front();
        }
        tail.push_back(line);
    };
    let stderr = std::thread::spawn(move || {
        let mut tail = std::collections::VecDeque::new();
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            append(&mut tail, line);
        }
        tail
    });
    let mut tail = std::collections::VecDeque::new();
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if line.starts_with("@crab-progress ") || line.starts_with("@crab-bytes ") {
            progress(&line);
        } else {
            append(&mut tail, line);
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    for line in stderr.join().unwrap_or_default() {
        append(&mut tail, line);
    }
    let text = tail.into_iter().collect::<Vec<_>>().join("\n");
    if status.success() {
        Ok(text)
    } else {
        Err(text)
    }
}

/// Arguments of `crablogic pull`: the output file (always replaced: the save dialog asked),
/// and the link (a network address or a serial port, none for the only USB port). The password
/// goes in `CRAB_PASSWORD`, not on the command line where other programs can read it.
fn pull_args(output: &Path, link: Option<&str>) -> Vec<String> {
    let mut args = vec![
        "pull".to_owned(),
        output.to_string_lossy().into_owned(),
        "--force".to_owned(),
    ];
    if let Some(link) = link.map(str::trim).filter(|l| !l.is_empty()) {
        match network_address(link) {
            Some(host) => args.extend(["--host".to_owned(), host.to_owned()]),
            None => args.extend(["--port".to_owned(), link.to_owned()]),
        }
    }
    args
}

/// Reads the project copy stored on the board and saves it as `output` through the command line
/// of the program. `link` is a serial port, a network address, or `None` for the only USB port.
/// An encrypted copy needs `password`; on failure the error is the text of the command line.
pub fn pull_project(output: &Path, link: Option<String>, password: &str) -> Result<String, String> {
    let link = link.as_deref().map(str::trim).filter(|l| !l.is_empty());
    // The command line needs the password with a network address; refuse before starting it.
    if link.and_then(network_address).is_some() && password.is_empty() {
        return Err("для сети нужен пароль проекта: укажите --password".into());
    }
    let cli =
        cli_program().ok_or("рядом с программой нет crablogic: проект с платы не прочитать")?;
    let mut command = cli_command(cli);
    command.args(pull_args(output, link));
    if !password.is_empty() {
        command.env("CRAB_PASSWORD", password);
    }
    cli_result(command.output().map_err(|e| e.to_string())?)
}

#[cfg(test)]
mod net_tests {
    use super::network_address;

    #[test]
    fn network_ports_are_told_from_serial_ones() {
        assert_eq!(network_address("192.168.1.5"), Some("192.168.1.5"));
        assert_eq!(network_address("tcp:board"), Some("board"));
        assert_eq!(network_address("COM3"), None);
        assert_eq!(network_address("/dev/ttyUSB0"), None);
    }
}

#[cfg(test)]
mod pull_tests {
    use super::{pull_args, pull_project};
    use std::path::Path;

    fn args(link: Option<&str>) -> Vec<String> {
        pull_args(Path::new("D:/proj/с платы.crab"), link)
    }

    #[test]
    fn serial_link_is_a_port_argument() {
        assert_eq!(
            args(Some("COM5")),
            ["pull", "D:/proj/с платы.crab", "--force", "--port", "COM5"]
        );
    }

    #[test]
    fn tcp_link_is_a_host_argument() {
        assert_eq!(
            args(Some("tcp:board")),
            ["pull", "D:/proj/с платы.crab", "--force", "--host", "board"]
        );
    }

    #[test]
    fn bare_ip_is_a_host_argument() {
        assert_eq!(
            args(Some("192.168.1.5")),
            [
                "pull",
                "D:/proj/с платы.crab",
                "--force",
                "--host",
                "192.168.1.5"
            ]
        );
    }

    #[test]
    fn no_link_and_no_password_is_only_the_output() {
        assert_eq!(args(None), ["pull", "D:/proj/с платы.crab", "--force"]);
        assert_eq!(
            args(Some("  ")),
            ["pull", "D:/proj/с платы.crab", "--force"]
        );
    }

    #[test]
    fn output_path_with_spaces_stays_one_argument() {
        let all = args(None);
        assert_eq!(all[1], "D:/proj/с платы.crab");
    }

    #[test]
    fn network_without_password_is_refused_before_the_cli_starts() {
        let err = pull_project(Path::new("out.crab"), Some("tcp:board".into()), "").unwrap_err();
        assert_eq!(err, "для сети нужен пароль проекта: укажите --password");
        let err = pull_project(Path::new("out.crab"), Some("192.168.1.5".into()), "").unwrap_err();
        assert_eq!(err, "для сети нужен пароль проекта: укажите --password");
    }
}
