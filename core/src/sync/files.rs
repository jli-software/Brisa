//! Files in the sync folder: read with a size limit, write atomically,
//! find the cloud's conflict copies, tidy up.
//!
//! Atomic writes go through `.~<name>.<pid>.tmp` in the same folder, then a
//! rename over the target: kDrive (`*.~*`), Nextcloud (`]*.~*`), Dropbox
//! (`.~` at the start) and OneDrive (`.tmp`) never upload such a file.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Largest `einstellungen.toml` / `quellen.toml` Brisa reads.
pub const MAX_DOC_BYTES: u64 = 1 << 20;
/// Largest file of a device (read status, AI results) Brisa reads.
pub const MAX_LOG_BYTES: u64 = 20 << 20;

/// Size in a message: „1.3 MB“.
fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// The file's name for messages.
pub fn name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string())
}

/// Reads a text file of at most `max` bytes; `Ok(None)` if it is missing.
pub fn read_limited(path: &Path, max: u64) -> Result<Option<String>, String> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(crate::t!("file.unreadable", file = name(path), error = e)),
    };
    if meta.len() > max {
        return Err(crate::t!(
            "file.too_large",
            file = name(path),
            size = megabytes(meta.len()),
            max = megabytes(max)
        ));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| crate::t!("file.unreadable", file = name(path), error = e))?;
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| crate::t!("file.not_text", file = name(path)))
}

/// The temporary file next to `path` that no cloud client uploads.
pub fn temp_path(path: &Path) -> PathBuf {
    let dir = path.parent().unwrap_or(Path::new("."));
    dir.join(format!(".~{}.{}.tmp", name(path), std::process::id()))
}

/// Writes `text` to `path` so that nobody ever sees half a file: first a
/// temporary file next to it, then a rename over the target.
pub fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = temp_path(path);
    let written = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    })();
    if let Err(e) = written.and_then(|()| std::fs::rename(&tmp, path)) {
        let _ = std::fs::remove_file(&tmp);
        return Err(crate::t!("file.unwritable", file = name(path), error = e));
    }
    Ok(())
}

/// Appends lines to a file of this device (read status, AI results).
pub fn append(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| crate::t!("file.unwritable", file = name(path), error = e))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_data())
        .map_err(|e| crate::t!("file.unwritable", file = name(path), error = e))
}

/// Last change of a file as Unix seconds.
pub fn modified(path: &Path) -> Option<i64> {
    let time = std::fs::metadata(path).ok()?.modified().ok()?;
    let secs = time.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    i64::try_from(secs).ok()
}

/// Conflict copies of `file` (e.g. `quellen.toml`) in `dir`, oldest first.
///
/// The folder belongs to Brisa, so every other `quellen….toml` is one:
/// kDrive `quellen_conflict_20261211_143012_aB3dE5fG7h.toml`, Nextcloud
/// `quellen (conflicted copy 2026-12-11 143012).toml`, Dropbox
/// `quellen (Name's conflicted copy 2026-12-11).toml` (German „in Konflikt
/// stehende Kopie“), OneDrive `quellen-RECHNER.toml`.
pub fn conflict_copies(dir: &Path, file: &str) -> Vec<PathBuf> {
    let Some((stem, ext)) = file.rsplit_once('.') else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(i64, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            let rest = n.strip_prefix(stem)?;
            let middle = rest.strip_suffix(&format!(".{ext}"))?;
            let first = middle.chars().next()?;
            (!first.is_alphanumeric() && n != file).then(|| e.path())
        })
        .map(|p| (modified(&p).unwrap_or(0), p))
        .collect();
    found.sort();
    found.into_iter().map(|(_, p)| p).collect()
}

/// Where merged conflict copies go: `Brisa/konflikte/`.
pub fn conflicts_dir(root: &Path) -> PathBuf {
    root.join("konflikte")
}

/// Moves a merged conflict copy into `konflikte/` (never deletes it).
pub fn move_to_conflicts(root: &Path, path: &Path, now: i64) -> Result<PathBuf, String> {
    let dir = conflicts_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let day = chrono::DateTime::from_timestamp(now, 0)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let base = format!("{day} {}", name(path));
    let mut target = dir.join(&base);
    let mut n = 2;
    while target.exists() {
        target = dir.join(format!("{n} {base}"));
        n += 1;
    }
    std::fs::rename(path, &target)
        .map_err(|e| crate::t!("file.unmovable", file = name(path), error = e))?;
    Ok(target)
}

/// Deletes files in `dir` last changed before `before` (and, `tmp_only`,
/// only Brisa's own temporary files). Returns how many.
pub fn delete_older(dir: &Path, before: i64, tmp_only: bool) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut n = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let n_ = name(&path);
        if tmp_only && !(n_.starts_with(".~") && n_.ends_with(".tmp")) {
            continue;
        }
        if modified(&path).is_some_and(|m| m < before) && std::fs::remove_file(&path).is_ok() {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomar_schreiben_ohne_reste() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("quellen.toml");
        write_atomic(&path, "eins").unwrap();
        write_atomic(&path, "zwei").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "zwei");
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(names, ["quellen.toml"]);
        assert!(name(&temp_path(&path)).starts_with(".~quellen.toml."));
        assert!(name(&temp_path(&path)).ends_with(".tmp"));
    }

    #[test]
    fn zu_gross_und_kein_text() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.toml");
        assert_eq!(read_limited(&path, 10).unwrap(), None);
        std::fs::write(&path, "a".repeat(20)).unwrap();
        assert!(read_limited(&path, 10).unwrap_err().contains("zu gross"));
        std::fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        assert!(
            read_limited(&path, 10)
                .unwrap_err()
                .contains("keine Textdatei")
        );
    }

    #[test]
    fn konfliktkopien_der_clouds() {
        let dir = tempfile::tempdir().unwrap();
        for n in [
            "quellen.toml",
            "quellen_conflict_20261211_143012_aB3dE5fG7h.toml",
            "quellen (conflicted copy 2026-12-11 143012).toml",
            "quellen (Jonas's conflicted copy 2026-12-11).toml",
            "quellen (Jonas in Konflikt stehende Kopie 2026-12-11).toml",
            "quellen-MACMINI.toml",
            ".~quellen.toml.123.tmp",
            "quellenliste.toml",
            "einstellungen.toml",
            "quellen (conflicted copy).txt",
        ] {
            std::fs::write(dir.path().join(n), "").unwrap();
        }
        let mut found: Vec<String> = conflict_copies(dir.path(), "quellen.toml")
            .iter()
            .map(|p| name(p))
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                "quellen (Jonas in Konflikt stehende Kopie 2026-12-11).toml",
                "quellen (Jonas's conflicted copy 2026-12-11).toml",
                "quellen (conflicted copy 2026-12-11 143012).toml",
                "quellen-MACMINI.toml",
                "quellen_conflict_20261211_143012_aB3dE5fG7h.toml",
            ]
        );
        let first = dir.path().join("quellen-MACMINI.toml");
        let moved = move_to_conflicts(dir.path(), &first, 1_765_000_000).unwrap();
        assert!(moved.starts_with(conflicts_dir(dir.path())));
        assert!(!first.exists());
    }
}
