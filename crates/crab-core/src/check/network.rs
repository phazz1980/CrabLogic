//! Network key: a Wi-Fi or Ethernet block needs the project password, which the board checks,
//! or an explicit open network (`[project] open_network`).

use super::*;

/// Block types that bring a network connection to the board.
const NETWORK_KINDS: [&str; 2] = ["wifi", "ethernet"];

pub(super) fn check_network_key(project: &Project, report: &mut Report) {
    let info = &project.config.project;
    let has_network = project
        .logic
        .blocks
        .iter()
        .any(|b| NETWORK_KINDS.contains(&b.kind.as_str()));
    if !has_network || !info.password.is_empty() {
        return;
    }
    let message = if info.open_network {
        "Сеть открыта без пароля: любой в сети сможет управлять платой — это небезопасно"
    } else {
        "Сеть включена, но ключа нет: пароль проекта не задан, плата не примет сетевое подключение. Задайте пароль в настройках проекта или включите «Разрешить сеть без пароля»"
    };
    report.push(
        DiagKind::NetworkKey,
        Severity::Warning,
        None,
        None,
        message.to_owned(),
    );
}

/// The «Часы» block (type `ntp`) takes time through the block its «Сеть» parameter names: Wi-Fi
/// (`net = "wifi"`, the default) or Ethernet. Without that block the time never comes.
/// A project with no network block at all is reported by `network-off` instead.
pub(super) fn check_ntp_source(project: &Project, report: &mut Report) {
    for block in project.logic.blocks.iter().filter(|b| b.kind == "ntp") {
        let ethernet =
            matches!(block.params.get("net"), Some(crate::ParamValue::Text(t)) if t == "ethernet");
        let (kind, name) = if ethernet {
            ("ethernet", "«Ethernet»")
        } else {
            ("wifi", "«Wi-Fi клиент»")
        };
        if project.logic.blocks.iter().any(|b| b.kind == kind) || project.network_off() {
            continue;
        }
        report.push(
            DiagKind::NtpNet,
            Severity::Warning,
            Some(block.id.as_str()),
            None,
            format!(
                "блок «{}» берёт время через {name}, а такого блока в проекте нет: добавьте его или выберите другую сеть в параметре «Сеть»",
                block.id
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_blocks(blocks: &str) -> Project {
        Project {
            panel: Default::default(),
            panel_layout: Default::default(),
            dashboard: None,
            path: Default::default(),
            config: toml::from_str(
                "[project]\nname = \"p\"\n[board]\nfqbn = \"esp32:esp32:esp32\"\n",
            )
            .unwrap(),
            logic: toml::from_str(blocks).unwrap(),
            layout: Default::default(),
        }
    }

    fn ntp_messages(blocks: &str) -> Vec<String> {
        let mut report = Report::default();
        check_ntp_source(&with_blocks(blocks), &mut report);
        report
            .diagnostics
            .into_iter()
            .filter(|d| d.kind == DiagKind::NtpNet)
            .map(|d| d.message)
            .collect()
    }

    #[test]
    fn clock_needs_the_block_it_takes_time_through() {
        let wifi = "[[block]]\nid = \"w\"\ntype = \"wifi\"\n";
        let eth = "[[block]]\nid = \"e\"\ntype = \"ethernet\"\n";
        let clock = "[[block]]\nid = \"clock\"\ntype = \"ntp\"\n";
        let clock_eth = "[[block]]\nid = \"clock\"\ntype = \"ntp\"\nnet = \"ethernet\"\n";
        assert!(ntp_messages(&format!("{wifi}{clock}")).is_empty());
        assert!(ntp_messages(&format!("{eth}{clock_eth}")).is_empty());
        // Ethernet alone, the clock still on Wi-Fi (the default).
        let m = ntp_messages(&format!("{eth}{clock}"));
        assert_eq!(m.len(), 1);
        assert!(
            m[0].contains("«Wi-Fi клиент»") && m[0].contains("«clock»"),
            "{m:?}"
        );
        // Wi-Fi alone, the clock set to Ethernet.
        let m = ntp_messages(&format!("{wifi}{clock_eth}"));
        assert_eq!(m.len(), 1);
        assert!(m[0].contains("«Ethernet»"), "{m:?}");
        // No network block at all: `network-off` says it, not this check.
        assert!(ntp_messages(clock).is_empty());
    }

    fn project(password: &str, open: bool, kinds: &[&str]) -> Project {
        let mut src = String::from("[project]\nname = \"p\"\n");
        if !password.is_empty() {
            src += &format!("password = \"{password}\"\n");
        }
        if open {
            src += "open_network = true\n";
        }
        src += "[board]\nfqbn = \"esp32:esp32:esp32\"\n";
        let mut blocks = String::new();
        for (i, k) in kinds.iter().enumerate() {
            blocks += &format!("[[block]]\nid = \"b{i}\"\ntype = \"{k}\"\n");
        }
        Project {
            panel: Default::default(),
            panel_layout: Default::default(),
            dashboard: None,
            path: Default::default(),
            config: toml::from_str(&src).unwrap(),
            logic: toml::from_str(&blocks).unwrap(),
            layout: Default::default(),
        }
    }

    fn messages(project: &Project) -> Vec<String> {
        let mut report = Report::default();
        check_network_key(project, &mut report);
        report
            .diagnostics
            .into_iter()
            .filter(|d| d.kind == DiagKind::NetworkKey && d.severity == Severity::Warning)
            .map(|d| d.message)
            .collect()
    }

    #[test]
    fn no_key_and_closed_warns() {
        let m = messages(&project("", false, &["wifi"]));
        assert_eq!(m.len(), 1);
        assert!(m[0].starts_with("Сеть включена, но ключа нет"));
        assert_eq!(messages(&project("", false, &["ethernet"])).len(), 1);
    }

    #[test]
    fn no_key_and_open_warns_unsafe() {
        let m = messages(&project("", true, &["wifi"]));
        assert_eq!(m.len(), 1);
        assert!(m[0].starts_with("Сеть открыта без пароля"));
    }

    #[test]
    fn password_set_is_silent() {
        assert!(messages(&project("secret123", false, &["wifi"])).is_empty());
        assert!(messages(&project("secret123", true, &["ethernet"])).is_empty());
    }

    #[test]
    fn no_network_blocks_is_silent() {
        assert!(messages(&project("", false, &["and", "mqtt"])).is_empty());
        assert!(messages(&project("", true, &[])).is_empty());
    }
}
