//! Check for a newer release of the program on GitHub (the repository is public: no token).

use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use tauri::Emitter;

/// Event with the progress of the archive download: bytes so far and the size, if the server says.
const PROGRESS_EVENT: &str = "update-progress";

#[derive(Clone, Serialize)]
struct DownloadProgress {
    received: u64,
    total: Option<u64>,
}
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
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

/// Downloads of the program come only from the release assets of this repository.
fn download_url_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://github.com/") else {
        return false;
    };
    if rest.contains(['?', '#', '\\', '%', '@']) {
        return false;
    }
    // Exactly <REPO>/releases/download/<tag>/<file>, no empty or dot segments.
    let parts: Vec<&str> = rest.split('/').collect();
    let plain = |p: &str| !p.is_empty() && !p.starts_with('.');
    parts.len() == 6
        && format!("{}/{}", parts[0], parts[1]) == REPO
        && parts[2] == "releases"
        && parts[3] == "download"
        && plain(parts[4])
        && plain(parts[5])
}

/// Upper bound of the archive: a corrupt answer must not fill the disk.
const MAX_ARCHIVE: u64 = 400 * 1024 * 1024;

/// What the window shows about the newest release.
#[derive(Serialize, Debug, PartialEq)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub newer: bool,
    /// The release page (the download is there).
    pub url: String,
    pub notes: Vec<String>,
    /// The archive of the release for "download and install" (none: open the page).
    pub asset_url: Option<String>,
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
    let asset_url = release
        .assets
        .iter()
        .find(|a| {
            a.name.starts_with("CrabLogic-tauri-")
                && a.name.ends_with(".zip")
                && a.size <= MAX_ARCHIVE
                && download_url_ok(&a.browser_download_url)
        })
        .map(|a| a.browser_download_url.clone());
    Ok(UpdateInfo {
        asset_url,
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

/// The folder of the running program, if it is an unpacked release (it carries `library/`):
/// a development build in `target/` is never overwritten.
fn install_dir() -> Result<std::path::PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("нет папки программы")?.to_path_buf();
    if dir.join("library").is_dir() {
        Ok(dir)
    } else {
        Err("обновление по кнопке работает только в распакованной сборке (рядом с программой нет папки library)".into())
    }
}

/// Downloads the archive to `dest`; `progress` gets the bytes so far and the total size, if known.
fn download(
    url: &str,
    dest: &std::path::Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .build();
    let response = agent
        .get(url)
        .set(
            "User-Agent",
            concat!("CrabLogic/", env!("CARGO_PKG_VERSION")),
        )
        .call()
        .map_err(|e| format!("не удалось скачать: {e}"))?;
    let total = response
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());
    let mut file = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut reader = response.into_reader().take(MAX_ARCHIVE + 1);
    let mut buf = vec![0u8; 64 * 1024];
    let mut got = 0u64;
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("загрузка прервана: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        got += n as u64;
        progress(got, total);
    }
    if got > MAX_ARCHIVE {
        return Err("архив больше допустимого размера".into());
    }
    Ok(())
}

/// Unpacks `archive` into `into` (names that leave the folder are refused by `enclosed_name`).
fn unpack(archive: &std::path::Path, into: &std::path::Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("архив не открылся: {e}"))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(format!("недопустимое имя в архиве: {}", entry.name()));
        };
        let out = into.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut f).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Copies `from` over `to`. Every file that exists is first renamed to `*.old` (Windows allows
/// renaming a running exe, not overwriting it); if any step fails, all done steps are undone, so the
/// folder is either fully new or as before. A true atomic swap of a folder with the running exe is
/// not possible on Windows.
fn overlay(from: &std::path::Path, to: &std::path::Path) -> Result<(), String> {
    let mut journal = Vec::new();
    let result = overlay_into(from, to, &mut journal);
    if result.is_err() {
        for (dst, old) in journal.into_iter().rev() {
            let _ = std::fs::remove_file(&dst);
            if let Some(old) = old {
                let _ = std::fs::rename(old, dst);
            }
        }
    }
    result
}

/// Journal of `overlay`: a written file and the backup of the one it replaced.
type Journal = Vec<(std::path::PathBuf, Option<std::path::PathBuf>)>;

fn overlay_into(
    from: &std::path::Path,
    to: &std::path::Path,
    journal: &mut Journal,
) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            overlay_into(&src, &dst, journal)?;
            continue;
        }
        let mut old = None;
        if dst.exists() {
            let mut name = dst.clone().into_os_string();
            name.push(".old");
            let name = std::path::PathBuf::from(name);
            let _ = std::fs::remove_file(&name);
            std::fs::rename(&dst, &name).map_err(|e| format!("{}: {e}", dst.display()))?;
            old = Some(name);
        }
        // Recorded before the copy: a half-written file is removed on rollback.
        journal.push((dst.clone(), old));
        std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    Ok(())
}

/// Removes `*.old` files left by the previous update (best effort).
pub fn clean_old_files() {
    let Ok(dir) = install_dir() else { return };
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.path().extension().is_some_and(|x| x == "old") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// Downloads the release archive, lays it over the program folder and starts the new program;
/// this one exits. Fails with a message and changes nothing if the download or the unpacking fails.
#[tauri::command]
pub async fn install_update(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !download_url_ok(&url) {
        return Err("адрес загрузки не из релизов CrabLogic".into());
    }
    let dir = install_dir()?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_name = exe.file_name().ok_or("нет имени программы")?.to_owned();
    let events = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let work = std::env::temp_dir().join("crablogic-update");
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
        let archive = work.join("release.zip");
        download(&url, &archive, &mut |received, total| {
            let _ = events.emit(PROGRESS_EVENT, DownloadProgress { received, total });
        })?;
        let unpacked = work.join("new");
        unpack(&archive, &unpacked)?;
        if !unpacked.join(&exe_name).is_file() {
            return Err("в архиве нет программы".to_owned());
        }
        overlay(&unpacked, &dir)?;
        let _ = std::fs::remove_dir_all(&work);
        std::process::Command::new(dir.join(&exe_name))
            .current_dir(&dir)
            .spawn()
            .map_err(|e| format!("новая версия не запустилась: {e}"))?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;
    app.exit(0);
    Ok(())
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
    fn download_urls_are_checked() {
        let ok = format!("https://github.com/{REPO}/releases/download/v2.7.0/app.zip");
        assert!(download_url_ok(&ok));
        for bad in [
            format!("https://github.com/{REPO}/releases/download/v2.7.0/../../../evil/x.zip"),
            format!("https://github.com/{REPO}/releases/download/v2.7.0/app.zip?x=1"),
            format!("https://github.com/{REPO}/releases/download/v2.7.0/app.zip#a"),
            format!("https://github.com/{REPO}/releases/download/v2.7.0\\app.zip"),
            format!("https://github.com/{REPO}/releases/download/v1/%2e%2e/a.zip"),
            format!("https://github.com/{REPO}x/releases/download/v1/a.zip"),
            format!("https://github.com@evil.com/{REPO}/releases/download/v1/a.zip"),
            format!("https://github.com/{REPO}/releases/download/v1/a/b.zip"),
            format!("https://github.com/{REPO}/releases/download//a.zip"),
            format!("http://github.com/{REPO}/releases/download/v1/a.zip"),
        ] {
            assert!(!download_url_ok(&bad), "{bad}");
        }
    }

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
    fn only_release_assets_of_the_repository_are_downloaded() {
        assert!(download_url_ok(
            "https://github.com/phazz1980/CrabLogic/releases/download/v2.7.3/a.zip"
        ));
        assert!(!download_url_ok("https://example.com/a.zip"));
        assert!(!download_url_ok(
            "https://github.com/other/CrabLogic/releases/download/v1/a.zip"
        ));
    }

    #[test]
    fn archive_is_unpacked_and_laid_over_the_folder() {
        use std::io::Write;
        let root = std::env::temp_dir().join(format!("crab-upd-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let zip_path = root.join("a.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("app.exe", o).unwrap();
            z.write_all(b"new").unwrap();
            z.start_file("library/b/block.toml", o).unwrap();
            z.write_all(b"blk").unwrap();
            z.finish().unwrap();
        }
        let new = root.join("new");
        unpack(&zip_path, &new).unwrap();
        let dir = root.join("app");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("app.exe"), b"old").unwrap();
        std::fs::write(dir.join("keep.txt"), b"keep").unwrap();
        overlay(&new, &dir).unwrap();
        assert_eq!(std::fs::read(dir.join("app.exe")).unwrap(), b"new");
        assert_eq!(
            std::fs::read(dir.join("library/b/block.toml")).unwrap(),
            b"blk"
        );
        assert_eq!(std::fs::read(dir.join("keep.txt")).unwrap(), b"keep");
        let _ = std::fs::remove_dir_all(&root);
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
