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

#[cfg(test)]
mod tests {
    use super::*;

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
