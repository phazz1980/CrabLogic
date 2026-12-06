//! Check for a newer release of the program on GitHub (the repository is public: no token).

use serde::{Deserialize, Serialize};
use std::time::Duration;

const REPO: &str = "phazz1980/CrabLogic";
/// Items of the release notes handed to the window and characters per item.
const MAX_NOTES: usize = 8;
const NOTE_CHARS: usize = 160;

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
}

/// What the window shows about the newest release.
#[derive(Serialize, Debug, PartialEq)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub newer: bool,
    /// The release page (the download is there).
    pub url: String,
    pub notes: Vec<String>,
}

/// `v2.7.1` / `2.7.1` as numbers; anything else (a suffix, fewer parts) is not a version.
fn parse_version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.trim().trim_start_matches('v').split('.');
    let mut out = [0; 3];
    for slot in &mut out {
        *slot = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

fn is_newer(latest: &str, current: &str) -> bool {
    matches!((parse_version(latest), parse_version(current)), (Some(l), Some(c)) if l > c)
}

/// Bullet items of the notes without the markdown marks, shortened.
fn notes_of(body: &str) -> Vec<String> {
    body.lines()
        .filter_map(|l| l.trim().strip_prefix("- "))
        .map(|l| l.replace(['*', '`'], ""))
        .map(|l| {
            let mut s: String = l.chars().take(NOTE_CHARS).collect();
            if l.chars().count() > NOTE_CHARS {
                s.push('…');
            }
            s
        })
        .take(MAX_NOTES)
        .collect()
}

fn fetch() -> Result<UpdateInfo, String> {
    let current = env!("CARGO_PKG_VERSION").to_owned();
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .build();
    let release: ApiRelease = agent
        .get(&format!(
            "https://api.github.com/repos/{REPO}/releases/latest"
        ))
        .set("Accept", "application/vnd.github+json")
        .set(
            "User-Agent",
            concat!("CrabLogic/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => "релизов в репозитории пока нет".to_owned(),
            ureq::Error::Status(403 | 429, _) => {
                "GitHub временно ограничил запросы, попробуйте позже".to_owned()
            }
            ureq::Error::Status(code, _) => format!("GitHub ответил кодом {code}"),
            e => format!("нет связи с GitHub: {e}"),
        })?
        .into_json()
        .map_err(|e| format!("ответ GitHub не прочитан: {e}"))?;
    let latest = release.tag_name.trim_start_matches('v').to_owned();
    Ok(UpdateInfo {
        newer: is_newer(&latest, &current),
        url: format!(
            "https://github.com/{REPO}/releases/tag/{}",
            release.tag_name
        ),
        notes: notes_of(release.body.as_deref().unwrap_or("")),
        current,
        latest,
    })
}

/// Asks GitHub for the newest release and compares it with the running version.
#[tauri::command]
pub async fn check_update() -> Result<UpdateInfo, String> {
    tauri::async_runtime::spawn_blocking(fetch)
        .await
        .map_err(|e| e.to_string())?
}

/// Opens the release page of the program in the system browser.
#[tauri::command]
pub fn open_release_page(tag: Option<String>) -> Result<(), String> {
    let tag = tag.unwrap_or_default();
    // Only a plain version tag goes into the address.
    let url = if !tag.is_empty()
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        format!("https://github.com/{REPO}/releases/tag/{tag}")
    } else {
        format!("https://github.com/{REPO}/releases/latest")
    };
    crate::preview::open(&url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_numbers() {
        assert!(is_newer("2.7.1", "2.7.0"));
        assert!(is_newer("v2.10.0", "2.9.9"));
        assert!(!is_newer("2.7.0", "2.7.0"));
        assert!(!is_newer("2.6.9", "2.7.0"));
        assert!(!is_newer("2.8", "2.7.0"));
        assert!(!is_newer("2.8.0-beta", "2.7.0"));
    }

    /// Asks the real GitHub: `cargo test -p crab-tauri -- --ignored live_check`.
    #[test]
    #[ignore = "needs the network"]
    fn live_check() {
        let info = fetch().expect("release info");
        assert!(parse_version(&info.latest).is_some(), "{info:?}");
        assert!(info.url.starts_with("https://github.com/"));
        println!("{info:?}");
    }

    #[test]
    fn notes_are_plain_short_items() {
        let body = "- **Первое.** Текст `код`.\n\nне пункт\n- Второе\n";
        assert_eq!(notes_of(body), vec!["Первое. Текст код.", "Второе"]);
        let long = format!("- {}", "я".repeat(300));
        let n = notes_of(&long);
        assert_eq!(n[0].chars().count(), NOTE_CHARS + 1);
        assert!(n[0].ends_with('…'));
    }
}
