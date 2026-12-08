//! Safe file helpers: atomic file writes, folder replacement, bounded archive reads.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Largest unpacked size of one archive entry.
pub const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
/// Most entries an archive may hold.
pub const MAX_ENTRIES: usize = 5000;

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

/// Refuses an archive with too many entries.
pub fn check_entry_count(count: usize) -> io::Result<()> {
    check_entry_count_with(count, MAX_ENTRIES)
}

fn check_entry_count_with(count: usize, max: usize) -> io::Result<()> {
    if count > max {
        return Err(invalid(format!("в архиве больше {max} файлов")));
    }
    Ok(())
}

/// Reads one archive entry, refusing one that unpacks to more than 64 MiB.
pub fn read_entry(entry: &mut impl Read, name: &str) -> io::Result<Vec<u8>> {
    read_entry_limited(entry, name, MAX_ENTRY_BYTES)
}

fn read_entry_limited(entry: &mut impl Read, name: &str, limit: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    entry.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(invalid(format!(
            "запись «{name}» в архиве больше {} МБ",
            limit / (1024 * 1024)
        )));
    }
    Ok(data)
}

/// `read_entry` as text.
pub fn read_entry_text(entry: &mut impl Read, name: &str) -> io::Result<String> {
    String::from_utf8(read_entry(entry, name)?)
        .map_err(|_| invalid(format!("запись «{name}» в архиве не в UTF-8")))
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.file_name().unwrap_or_default().to_owned();
    name.push(suffix);
    path.with_file_name(name)
}

/// Writes `data` to `path` through a uniquely named temporary file next to it: flushed to
/// disk, then renamed over the target, so a crash never leaves a half-written file.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let tmp = sibling(
        path,
        &format!(
            ".{}.{}.tmp",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ),
    );
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(data)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Replaces the folder `dir`: `fill` writes the new content into `<dir>.new`, the old folder
/// moves to `<dir>.bak` and is removed after the new one is in place. On failure the old
/// folder stays (or is put back).
pub fn replace_dir(
    dir: &Path,
    fill: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let new = sibling(dir, ".new");
    let bak = sibling(dir, ".bak");
    let err = |e: io::Error| format!("{}: {e}", dir.display());
    // A crash between the two renames leaves only `.bak`: that is the old folder.
    if !dir.exists() && bak.exists() {
        let _ = fs::rename(&bak, dir);
    }
    let _ = fs::remove_dir_all(&new);
    let _ = fs::remove_dir_all(&bak);
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(err)?;
    }
    let staged = fs::create_dir_all(&new)
        .map_err(err)
        .and_then(|()| fill(&new));
    if let Err(e) = staged {
        let _ = fs::remove_dir_all(&new);
        return Err(e);
    }
    let had_old = dir.exists();
    if had_old {
        if let Err(e) = fs::rename(dir, &bak) {
            let _ = fs::remove_dir_all(&new);
            return Err(err(e));
        }
    }
    if let Err(e) = fs::rename(&new, dir) {
        if had_old {
            let _ = fs::rename(&bak, dir);
        }
        let _ = fs::remove_dir_all(&new);
        return Err(err(e));
    }
    let _ = fs::remove_dir_all(&bak);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("crab_fsutil_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn atomic_write_replaces_and_leaves_no_tmp() {
        let dir = temp("atomic");
        let file = dir.join("a.toml");
        write_atomic(&file, b"one").unwrap();
        write_atomic(&file, b"two").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"two");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn replace_dir_swaps_and_cleans_up() {
        let root = temp("replace");
        let dir = root.join("blk");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("old.txt"), "x").unwrap();
        replace_dir(&dir, |d| {
            fs::write(d.join("new.txt"), "y").map_err(|e| e.to_string())
        })
        .unwrap();
        assert!(dir.join("new.txt").is_file() && !dir.join("old.txt").exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        // A failed fill keeps the old folder.
        assert!(replace_dir(&dir, |_| Err("boom".into())).is_err());
        assert!(dir.join("new.txt").is_file());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn oversized_entry_and_archive_are_refused() {
        assert!(read_entry_limited(&mut &[0u8; 10][..], "a", 10).is_ok());
        let e = read_entry_limited(&mut &[0u8; 11][..], "a", 10).unwrap_err();
        assert!(e.to_string().contains("больше"));
        assert!(check_entry_count_with(3, 3).is_ok());
        assert!(check_entry_count_with(4, 3).is_err());
    }
}
