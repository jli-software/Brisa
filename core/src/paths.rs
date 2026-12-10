//! Where Brisa keeps its data.
//!
//! - Windows: `%APPDATA%\Brisa`
//! - Linux: `~/.local/share/brisa`
//! - macOS: `~/Library/Application Support/Brisa`
//!
//! `BRISA_DATA_DIR` overrides it (tests, measurements, a second profile).

use std::path::PathBuf;

/// The data folder (not created here).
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
pub fn database_file() -> PathBuf {
    data_dir().join("brisa.db")
}
