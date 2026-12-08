use std::path::Path;
use std::process::ExitCode;

use crab_core::Project;

use super::common::{EXIT_BUILD_FAILED, EXIT_LOAD_FAILED};
use super::link::open_master_port;

/// `[board] host` (`192.168.1.5` or `192.168.1.5:4040`) as an address; other text gives `None`.
fn host_ip(host: &str) -> Option<std::net::Ipv4Addr> {
    host.trim().split(':').next()?.parse().ok()
}

/// `find`: prints the CrabLogic boards found in the local network, or with `--usb` the address
/// the board reports over USB.
pub(crate) fn run_find(
    project: Option<&Path>,
    usb: Option<String>,
    no_sweep: bool,
    timeout_ms: u64,
) -> ExitCode {
    if let Some(port) = usb {
        return match crab_debug::board_report::ip_over_usb(&port) {
            Ok(Some(ip)) => {
                println!("{ip}  (по USB, {port})");
                ExitCode::SUCCESS
            }
            Ok(None) => {
                eprintln!("плата не сообщила адрес: не подключена к сети");
                ExitCode::FAILURE
            }
            Err(message) => {
                eprintln!("ошибка: {message}");
                ExitCode::FAILURE
            }
        };
    }
    let mut remembered = Vec::new();
    if let Some(dir) = project {
        match Project::load(dir) {
            Ok(p) => remembered.extend(p.config.board.host.as_deref().and_then(host_ip)),
            Err(e) => {
                eprintln!("ошибка: {e}");
                return ExitCode::from(EXIT_LOAD_FAILED);
            }
        }
    }
    let found = crab_debug::find::find_levels(
        std::time::Duration::from_millis(timeout_ms),
        &remembered,
        !no_sweep,
    );
    if found.is_empty() {
        eprintln!("платы не найдены.");
        eprintln!("  Проверьте, что плата подключена к той же сети (Wi-Fi или Ethernet).");
        eprintln!(
            "  Брандмауэр Windows может блокировать ответы: разрешите crablogic в частной сети."
        );
        eprintln!("  Другая подсеть и VLAN: введите адрес вручную (--host).");
        eprintln!("  Найти по USB: crablogic find --usb COM5");
        return ExitCode::FAILURE;
    }
    for f in &found {
        println!("{}", find_line(f));
    }
    ExitCode::SUCCESS
}

/// One line of `find`: address, id, chip, master version, hash, key state and name.
fn find_line(f: &crab_debug::find::Found) -> String {
    let Some(b) = &f.board else {
        return format!("{}  порт 4040 открыт (плата не ответила на поиск)", f.ip);
    };
    let hash = b.hash.as_deref().unwrap_or("-");
    let key = if b.has_key {
        "ключ есть"
    } else {
        "ключа нет"
    };
    let mut line = format!(
        "{}  {}  {}  мастер {}  хеш {}  {}",
        f.ip, b.id, b.chip, b.master, hash, key
    );
    if !b.name.is_empty() {
        line.push_str("  ");
        line.push_str(&b.name);
    }
    line
}

/// `netkey`: writes the network key of the project password to the board over USB, or removes it.
pub(crate) fn run_netkey(project_dir: &Path, port: Option<String>, remove: bool) -> ExitCode {
    let failed = |message: String| {
        eprintln!("ошибка: {message}");
        ExitCode::from(EXIT_BUILD_FAILED)
    };
    let password = if remove {
        None
    } else {
        match Project::load(project_dir) {
            Ok(project) => Some(project.config.project.password.clone()),
            Err(e) => {
                eprintln!("ошибка: {e}");
                return ExitCode::from(EXIT_LOAD_FAILED);
            }
        }
    };
    let (mut serial, _) = match open_master_port(port) {
        Ok(opened) => opened,
        Err(message) => return failed(message),
    };
    if let Err(e) =
        crab_build::mcu_module::wait_for_master(&mut serial, std::time::Duration::from_secs(8))
    {
        return failed(e.to_string());
    }
    if let Err(e) = crab_build::net_link::set_net_key(&mut serial, password.as_deref()) {
        return failed(e.to_string());
    }
    if remove {
        println!("ключ для заливки по сети удалён с платы");
    } else {
        println!(
            "ключ для заливки по сети записан на плату (порт 4040 откроется, когда модуль поднимет Wi-Fi или Ethernet)"
        );
    }
    ExitCode::SUCCESS
}

/// `netopen`: opens network logins without a key on the board over USB (`--off` closes them). With
/// a key on the board the key decides, so the flag works only while no key is written.
pub(crate) fn run_netopen(project_dir: &Path, port: Option<String>, off: bool) -> ExitCode {
    let failed = |message: String| {
        eprintln!("ошибка: {message}");
        ExitCode::from(EXIT_BUILD_FAILED)
    };
    let project = match Project::load(project_dir) {
        Ok(project) => project,
        Err(e) => {
            eprintln!("ошибка: {e}");
            return ExitCode::from(EXIT_LOAD_FAILED);
        }
    };
    let (mut serial, _) = match open_master_port(port) {
        Ok(opened) => opened,
        Err(message) => return failed(message),
    };
    if let Err(e) =
        crab_build::mcu_module::wait_for_master(&mut serial, std::time::Duration::from_secs(8))
    {
        return failed(e.to_string());
    }
    if let Err(e) = crab_build::net_link::set_net_open(&mut serial, !off) {
        return failed(e.to_string());
    }
    if off {
        println!("сеть без пароля на плате закрыта");
    } else {
        println!(
            "сеть без пароля на плате открыта: небезопасно, плата принимает вход по сети без пароля"
        );
        if !project.config.project.password.is_empty() {
            println!(
                "у проекта есть пароль: пока на плате записан ключ, сеть открывает ключ, а не этот режим"
            );
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod find_tests {
    use super::*;

    #[test]
    fn host_ip_accepts_port_and_rejects_names() {
        let ip = Some(std::net::Ipv4Addr::new(192, 168, 1, 5));
        assert_eq!(host_ip("192.168.1.5"), ip);
        assert_eq!(host_ip(" 192.168.1.5:4040 "), ip);
        assert_eq!(host_ip("board.local"), None);
    }
}
