//! The AI key in the system keyring (Windows: Credential Manager, macOS:
//! Keychain, Linux: Secret Service such as gnome-keyring or KeePassXC; entry
//! „Brisa“). Never in `settings.toml`, the database, a log or a message:
//! errors name only the kind of failure.

use std::sync::Mutex;

/// Service name in the keyring.
pub const SERVICE: &str = "Brisa";
/// Account of the Anthropic key.
pub const ANTHROPIC_ACCOUNT: &str = "anthropic-api-key";

/// The keyring by its name on this system, for the settings.
pub fn keyring_name() -> &'static str {
    if cfg!(target_os = "windows") {
        crate::t!("keyring.in_windows")
    } else if cfg!(target_os = "macos") {
        crate::t!("keyring.in_macos")
    } else {
        crate::t!("keyring.in_linux")
    }
}

/// What the user can do when there is no keyring. On Linux the Secret
/// Service is often missing (sway, a bare window manager).
pub fn no_keyring() -> &'static str {
    if cfg!(any(target_os = "windows", target_os = "macos")) {
        crate::t!("keyring.unreachable")
    } else {
        crate::t!("keyring.missing_linux")
    }
}

/// Where the key lives: the system keyring, in tests a memory.
pub trait KeyStore: Send + Sync {
    /// Whether there is a keyring at all; `Err` explains what is missing
    /// ([`no_keyring`]).
    fn available(&self) -> Result<(), String> {
        Ok(())
    }
    /// The stored key; `None` if there is none.
    fn get(&self) -> Result<Option<String>, String>;
    fn set(&self, key: &str) -> Result<(), String>;
    /// Removes the key; no key is not an error.
    fn delete(&self) -> Result<(), String>;
}

/// The system keyring.
#[cfg(feature = "desktop")]
pub struct SystemKeyStore;

#[cfg(feature = "desktop")]
impl SystemKeyStore {
    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, ANTHROPIC_ACCOUNT).map_err(describe)
    }
}

#[cfg(feature = "desktop")]
impl KeyStore for SystemKeyStore {
    fn available(&self) -> Result<(), String> {
        // Connects to the platform store once (Linux: D-Bus), then remembers.
        keyring::Entry::store_status()
            .as_ref()
            .map(|_| ())
            .map_err(|_| no_keyring().to_string())
    }

    fn get(&self) -> Result<Option<String>, String> {
        match Self::entry()?.get_password() {
            Ok(key) => Ok(Some(key).filter(|k| !k.trim().is_empty())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(describe(e)),
        }
    }

    fn set(&self, key: &str) -> Result<(), String> {
        Self::entry()?.set_password(key).map_err(describe)
    }

    fn delete(&self) -> Result<(), String> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(describe(e)),
        }
    }
}

/// The kind of keyring error, never its contents.
#[cfg(feature = "desktop")]
fn describe(error: keyring::Error) -> String {
    let kind = match error {
        keyring::Error::NoStorageAccess(_) => crate::t!("keyring.no_access"),
        keyring::Error::PlatformFailure(_) => crate::t!("keyring.system_error"),
        keyring::Error::NoDefaultStore => crate::t!("keyring.unavailable"),
        keyring::Error::BadEncoding(_) => crate::t!("keyring.bad_entry"),
        _ => crate::t!("keyring.error"),
    };
    crate::t!("keyring.problem", kind = kind)
}

/// A key store in memory (tests, screenshots).
#[derive(Default)]
pub struct MemoryKeyStore {
    key: Mutex<Option<String>>,
    /// Behaves like a system without a keyring.
    missing: bool,
}

impl MemoryKeyStore {
    pub fn with(key: &str) -> Self {
        Self {
            key: Mutex::new(Some(key.to_string())),
            missing: false,
        }
    }

    /// No keyring on this system (Linux without Secret Service).
    pub fn missing() -> Self {
        Self {
            key: Mutex::new(None),
            missing: true,
        }
    }

    fn check(&self) -> Result<(), String> {
        self.available()
            .map_err(|_| crate::t!("keyring.problem", kind = crate::t!("keyring.unavailable")))
    }
}

impl KeyStore for MemoryKeyStore {
    fn available(&self) -> Result<(), String> {
        if self.missing {
            Err(no_keyring().to_string())
        } else {
            Ok(())
        }
    }

    fn get(&self) -> Result<Option<String>, String> {
        self.check()?;
        Ok(self.key.lock().map_err(|_| "Speicher")?.clone())
    }

    fn set(&self, key: &str) -> Result<(), String> {
        self.check()?;
        *self.key.lock().map_err(|_| "Speicher")? = Some(key.to_string());
        Ok(())
    }

    fn delete(&self) -> Result<(), String> {
        self.check()?;
        *self.key.lock().map_err(|_| "Speicher")? = None;
        Ok(())
    }
}

/// Checks a key typed into the settings. `Err` says what is wrong without
/// repeating the key.
pub fn check_key(key: &str) -> Result<String, &'static str> {
    let key = key.trim();
    if key.is_empty() {
        return Err(crate::t!("key.empty"));
    }
    if key.len() < 20 || key.len() > 400 {
        return Err(crate::t!("key.length"));
    }
    if !key.chars().all(|c| c.is_ascii_graphic()) {
        return Err(crate::t!("key.characters"));
    }
    if !key.starts_with("sk-ant-") {
        return Err(crate::t!("key.prefix"));
    }
    Ok(key.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speicher_im_test() {
        let store = MemoryKeyStore::default();
        assert_eq!(store.get().unwrap(), None);
        store.set("sk-ant-test").unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("sk-ant-test"));
        store.delete().unwrap();
        store.delete().unwrap();
        assert_eq!(store.get().unwrap(), None);
    }

    #[test]
    fn ohne_schluesselbund_klare_meldung() {
        let store = MemoryKeyStore::missing();
        assert_eq!(store.available().unwrap_err(), no_keyring());
        assert!(store.get().is_err());
        assert!(store.set("sk-ant-test").is_err());
        assert!(MemoryKeyStore::default().available().is_ok());
    }

    #[test]
    fn schluessel_pruefen_ohne_ihn_zu_wiederholen() {
        let good = "sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789";
        assert_eq!(check_key(&format!("  {good}\n")).unwrap(), good);
        for bad in [
            "",
            "abc",
            "sk-ant-mit leerzeichen-0123456789",
            "geheim-0123456789-0123456789",
        ] {
            let err = check_key(bad).unwrap_err();
            assert!(bad.is_empty() || !err.contains(bad), "{err}");
        }
    }
}
