//! The AI keys (one per provider) in the system keyring (Windows: Credential Manager, macOS:
//! Keychain, Linux: Secret Service such as gnome-keyring or KeePassXC; entry
//! „Brisa“). Never in `settings.toml`, the database, a log or a message:
//! errors name only the kind of failure.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::settings::AiProvider;

/// Service name in the keyring.
pub const SERVICE: &str = "Brisa";
/// Account of the Anthropic key.
pub const ANTHROPIC_ACCOUNT: &str = "anthropic-api-key";
/// Account of the DeepSeek key.
pub const DEEPSEEK_ACCOUNT: &str = "deepseek-api-key";

/// The entry of `provider`'s key; `None`: it needs none (Codex signs in
/// by itself).
pub fn account(provider: AiProvider) -> Option<&'static str> {
    match provider {
        AiProvider::Claude => Some(ANTHROPIC_ACCOUNT),
        AiProvider::DeepSeek => Some(DEEPSEEK_ACCOUNT),
        AiProvider::Codex => None,
    }
}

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

/// Where the keys live: the system keyring, on Android its key store, in
/// tests a memory.
pub trait KeyStore: Send + Sync {
    /// Whether there is a keyring at all; `Err` explains what is missing
    /// ([`no_keyring`]).
    fn available(&self) -> Result<(), String> {
        Ok(())
    }
    /// The stored key of `provider`; `None` if there is none.
    fn get(&self, provider: AiProvider) -> Result<Option<String>, String>;
    fn set(&self, provider: AiProvider, key: &str) -> Result<(), String>;
    /// Removes the key; no key is not an error.
    fn delete(&self, provider: AiProvider) -> Result<(), String>;
}

/// The system keyring.
#[cfg(feature = "desktop")]
pub struct SystemKeyStore;

#[cfg(feature = "desktop")]
impl SystemKeyStore {
    fn entry(provider: AiProvider) -> Result<keyring::Entry, String> {
        let account = account(provider).ok_or(crate::t!("keyring.error"))?;
        keyring::Entry::new(SERVICE, account).map_err(describe)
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

    fn get(&self, provider: AiProvider) -> Result<Option<String>, String> {
        match Self::entry(provider)?.get_password() {
            Ok(key) => Ok(Some(key).filter(|k| !k.trim().is_empty())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(describe(e)),
        }
    }

    fn set(&self, provider: AiProvider, key: &str) -> Result<(), String> {
        Self::entry(provider)?.set_password(key).map_err(describe)
    }

    fn delete(&self, provider: AiProvider) -> Result<(), String> {
        match Self::entry(provider)?.delete_credential() {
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
    keys: Mutex<HashMap<AiProvider, String>>,
    /// Behaves like a system without a keyring.
    missing: bool,
}

impl MemoryKeyStore {
    /// With a key for Claude.
    pub fn with(key: &str) -> Self {
        Self {
            keys: Mutex::new(HashMap::from([(AiProvider::Claude, key.to_string())])),
            missing: false,
        }
    }

    /// No keyring on this system (Linux without Secret Service).
    pub fn missing() -> Self {
        Self {
            keys: Mutex::default(),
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

    fn get(&self, provider: AiProvider) -> Result<Option<String>, String> {
        self.check()?;
        let keys = self.keys.lock().map_err(|_| "Speicher")?;
        Ok(keys.get(&provider).cloned())
    }

    fn set(&self, provider: AiProvider, key: &str) -> Result<(), String> {
        self.check()?;
        let mut keys = self.keys.lock().map_err(|_| "Speicher")?;
        keys.insert(provider, key.to_string());
        Ok(())
    }

    fn delete(&self, provider: AiProvider) -> Result<(), String> {
        self.check()?;
        self.keys.lock().map_err(|_| "Speicher")?.remove(&provider);
        Ok(())
    }
}

/// Checks a key of `provider` typed into the settings. `Err` says what is
/// wrong without repeating the key. A key pasted for the other provider is
/// caught here: it must not go to the wrong company.
pub fn check_key(provider: AiProvider, key: &str) -> Result<String, &'static str> {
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
    let anthropic = key.starts_with("sk-ant-");
    match provider {
        AiProvider::Claude if !anthropic => return Err(crate::t!("key.prefix")),
        AiProvider::DeepSeek if anthropic || !key.starts_with("sk-") => {
            return Err(crate::t!("key.prefix_deepseek"));
        }
        _ => {}
    }
    Ok(key.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: AiProvider = AiProvider::Claude;

    #[test]
    fn speicher_im_test() {
        let store = MemoryKeyStore::default();
        assert_eq!(store.get(CLAUDE).unwrap(), None);
        store.set(CLAUDE, "sk-ant-test").unwrap();
        assert_eq!(store.get(CLAUDE).unwrap().as_deref(), Some("sk-ant-test"));
        store.delete(CLAUDE).unwrap();
        store.delete(CLAUDE).unwrap();
        assert_eq!(store.get(CLAUDE).unwrap(), None);
    }

    #[test]
    fn ohne_schluesselbund_klare_meldung() {
        let store = MemoryKeyStore::missing();
        assert_eq!(store.available().unwrap_err(), no_keyring());
        assert!(store.get(CLAUDE).is_err());
        assert!(store.set(CLAUDE, "sk-ant-test").is_err());
        assert!(MemoryKeyStore::default().available().is_ok());
    }

    #[test]
    fn schluessel_pruefen_ohne_ihn_zu_wiederholen() {
        let good = "sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789";
        assert_eq!(check_key(CLAUDE, &format!("  {good}\n")).unwrap(), good);
        for bad in [
            "",
            "abc",
            "sk-ant-mit leerzeichen-0123456789",
            "geheim-0123456789-0123456789",
        ] {
            let err = check_key(CLAUDE, bad).unwrap_err();
            assert!(bad.is_empty() || !err.contains(bad), "{err}");
        }
    }

    #[test]
    fn jeder_anbieter_hat_seinen_schluessel() {
        let store = MemoryKeyStore::with("sk-ant-test");
        store.set(AiProvider::DeepSeek, "sk-anderer").unwrap();
        assert_eq!(store.get(CLAUDE).unwrap().as_deref(), Some("sk-ant-test"));
        store.delete(CLAUDE).unwrap();
        let other = store.get(AiProvider::DeepSeek).unwrap();
        assert_eq!(other.as_deref(), Some("sk-anderer"));
        // Der falsche Schlüssel geht nie an die andere Firma.
        let deepseek = "sk-0123456789abcdef0123456789";
        let claude = "sk-ant-0123456789abcdef0123456789";
        assert!(check_key(AiProvider::DeepSeek, deepseek).is_ok());
        assert!(check_key(AiProvider::DeepSeek, claude).is_err());
        assert!(check_key(CLAUDE, deepseek).is_err());
    }
}
