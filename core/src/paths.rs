//! Where Brisa keeps its data.
//!
//! - Windows: `%APPDATA%\Brisa`
//! - Linux: `~/.local/share/brisa`
//! - macOS: `~/Library/Application Support/Brisa`
//! - Android: the app's own folder, handed in by the app
//!
//! `BRISA_DATA_DIR` overrides it on the desktop (tests, measurements, a
//! second profile). Without the feature `desktop` there is no default at
//! all: who opens Brisa names the folder ([`checked_data_dir`]).

use std::path::{Path, PathBuf};

/// The data folder (not created here).
#[cfg(feature = "desktop")]
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("BRISA_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join(if cfg!(target_os = "linux") {
        "brisa"
    } else {
        "Brisa"
    })
}

/// The database file.
#[cfg(feature = "desktop")]
pub fn database_file() -> PathBuf {
    database_in(&data_dir())
}

/// The database file in `data_dir`.
pub fn database_in(data_dir: &Path) -> PathBuf {
    data_dir.join("brisa.db")
}

/// A data folder handed in from outside: only a full path, so nothing ever
/// lands in whatever folder the process happens to run in.
pub fn checked_data_dir(dir: &str) -> Result<PathBuf, String> {
    let dir = PathBuf::from(dir);
    if dir.is_absolute() {
        Ok(dir)
    } else {
        Err(crate::t!("error.no_data_dir").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datenordner_von_aussen_nur_mit_ganzem_pfad() {
        crate::i18n::pin_thread(crate::i18n::Lang::De);
        let dir = std::env::temp_dir();
        assert_eq!(checked_data_dir(dir.to_str().unwrap()), Ok(dir));
        for bad in ["", ".", "files/brisa"] {
            assert_eq!(
                checked_data_dir(bad).unwrap_err(),
                "Kein Ordner für die Daten angegeben",
                "{bad}"
            );
        }
    }
}
