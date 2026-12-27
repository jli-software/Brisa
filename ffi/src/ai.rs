//! The AI on the phone: the keys behind Android's key store, the settings
//! of the preparation, and its work step by step. What is done and in
//! which order decides the core (`ai::work`), as on the desktop; the ChatGPT
//! subscription is not offered here (its sign-in belongs to the Codex CLI).

use std::sync::Arc;

use brisa_core::ai::work::{self, Stop};
use brisa_core::ai::{self, Access, AiError, AiProvider, Provider};
use brisa_core::db::Db;
use brisa_core::secret::{self, KeyStore};
use brisa_core::settings::{AiSettings, Depth, Tone};
use brisa_core::{page, t};

use crate::{Brisa, BrisaError, Result, count, db_error, lock};

/// Why the key store did not do it. No details: they could name the key.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum VaultError {
    Failed,
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(t!("keyring.error"))
    }
}

impl std::error::Error for VaultError {}

impl From<uniffi::UnexpectedUniFFICallbackError> for VaultError {
    fn from(_: uniffi::UnexpectedUniFFICallbackError) -> Self {
        VaultError::Failed
    }
}

/// Where the app keeps the AI keys, each under its name: encrypted with a
/// key that never leaves Android's key store. Never in Brisa's folder.
#[uniffi::export(with_foreign)]
pub trait KeyVault: Send + Sync {
    fn load(&self, name: String) -> std::result::Result<Option<String>, VaultError>;
    fn save(&self, name: String, key: String) -> std::result::Result<(), VaultError>;
    fn remove(&self, name: String) -> std::result::Result<(), VaultError>;
}

/// The app's vault as the core's key store.
struct Keys(Option<Arc<dyn KeyVault>>);

impl Keys {
    fn at(
        &self,
        provider: AiProvider,
    ) -> std::result::Result<(&Arc<dyn KeyVault>, String), String> {
        match (&self.0, secret::account(provider)) {
            (Some(vault), Some(name)) => Ok((vault, name.into())),
            _ => Err(VaultError::Failed.to_string()),
        }
    }
}

impl KeyStore for Keys {
    fn get(&self, provider: AiProvider) -> std::result::Result<Option<String>, String> {
        if self.0.is_none() {
            return Ok(None);
        }
        let (vault, name) = self.at(provider)?;
        let key = vault.load(name).map_err(|e| e.to_string())?;
        Ok(key.filter(|k| !k.trim().is_empty()))
    }

    fn set(&self, provider: AiProvider, key: &str) -> std::result::Result<(), String> {
        let (vault, name) = self.at(provider)?;
        vault.save(name, key.into()).map_err(|e| e.to_string())
    }

    fn delete(&self, provider: AiProvider) -> std::result::Result<(), String> {
        let (vault, name) = self.at(provider)?;
        vault.remove(name).map_err(|e| e.to_string())
    }
}

/// Makes the provider for an access (tests: a made-up one).
pub type MakeFn =
    Box<dyn Fn(&Access) -> std::result::Result<Arc<dyn Provider>, String> + Send + Sync>;

/// What the AI needs between two steps.
pub(crate) struct Thinking {
    vault: Option<Arc<dyn KeyVault>>,
    make: MakeFn,
    /// The provider in use: its connection stays open from step to step.
    provider: Option<Arc<dyn Provider>>,
}

impl Thinking {
    pub fn new(make: MakeFn) -> Self {
        Self {
            vault: None,
            make,
            provider: None,
        }
    }
}

/// One of several to choose from, with its name to show.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Choice {
    pub key: String,
    pub label: String,
    pub chosen: bool,
}

/// The page „KI“.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AiInfo {
    pub providers: Vec<Choice>,
    /// The chosen provider has a key.
    pub has_key: bool,
    /// Where the user gets one.
    pub key_page: String,
    /// What a key of this provider starts with, for the empty field.
    pub key_example: String,
    /// „0.42 Fr.“: this month on this device, both providers together.
    pub month: String,
    /// The most a month may cost, in francs.
    pub budget: String,
    /// Articles still to prepare.
    pub open: u32,
    pub tones: Vec<Choice>,
    pub depths: Vec<Choice>,
    pub wish: String,
    /// What the user uses, and the firms that matter: one text each,
    /// separated by commas.
    pub products: String,
    pub companies: String,
}

/// One step of the AI.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AiRound {
    /// Something new: read the wall again.
    pub changed: bool,
    /// There is more to do: call again.
    pub more: bool,
    /// Why it stopped, if the user should know.
    pub problem: Option<String>,
}

#[uniffi::export]
impl Brisa {
    /// The app's key store, once after [`Brisa::open`].
    pub fn attach_keys(&self, vault: Arc<dyn KeyVault>) {
        let mut thinking = lock(&self.thinking);
        thinking.vault = Some(vault);
        thinking.provider = None;
    }

    pub fn ai_info(&self) -> Result<AiInfo> {
        // The key store first: its lock never waits for the other.
        let provider = self.ai_provider();
        let has_key = matches!(self.keys().get(provider), Ok(Some(_)));
        let state = self.state();
        let settings = &state.settings.ai;
        let now = brisa_core::now();
        let (key_page, key_example) = match provider {
            AiProvider::DeepSeek => ("https://platform.deepseek.com/api_keys", "sk-…"),
            _ => ("https://platform.claude.com/", "sk-ant-…"),
        };
        Ok(AiInfo {
            providers: AiProvider::WITH_KEY
                .map(|p| choice(p.key(), p.label(), p == provider))
                .into(),
            has_key,
            key_page: key_page.into(),
            key_example: key_example.into(),
            month: ai::francs(work::month_cost_chf(&state.db, now)?),
            budget: format!("{:.2}", settings.budget_chf),
            open: count(work::status(&state.db, settings, now)?.open as usize),
            tones: Tone::ALL
                .map(|t| choice(t.key(), t.label(), t == settings.tone()))
                .into(),
            depths: Depth::ALL
                .map(|d| choice(d.key(), d.label(), d == settings.depth()))
                .into(),
            wish: settings.wish.clone(),
            products: settings.products.join(", "),
            companies: settings.companies.join(", "),
        })
    }

    /// Per device, never synced.
    pub fn choose_provider(&self, key: String) -> Result<()> {
        self.keep(|s| s.ai.set_provider(with_key(&key)))?;
        lock(&self.thinking).provider = None;
        Ok(())
    }

    /// Checks and keeps a key for the chosen provider.
    pub fn save_key(&self, key: String) -> Result<()> {
        let provider = self.ai_provider();
        let key = key.trim();
        secret::check_key(provider, key).map_err(|e| BrisaError::Failed(e.into()))?;
        self.keys().set(provider, key)?;
        lock(&self.thinking).provider = None;
        Ok(())
    }

    pub fn remove_key(&self) -> Result<()> {
        self.keys().delete(self.ai_provider())?;
        lock(&self.thinking).provider = None;
        Ok(())
    }

    /// „Testen“: the smallest request with the saved key.
    pub fn test_key(&self) -> Result<String> {
        let settings = self.ai_settings();
        let provider = self
            .thinker(&settings)
            .map_err(|stop| BrisaError::Failed(stop.describe()))?;
        let db = Db::open(&self.db_path)?;
        work::ping(&db, &*provider, brisa_core::now()).map_err(|e| e.describe())?;
        Ok(t!("prefs.test_ok").into())
    }

    pub fn choose_tone(&self, key: String) -> Result<()> {
        self.change(|s| s.ai.set_tone(Tone::from_key(&key)))
    }

    pub fn choose_depth(&self, key: String) -> Result<()> {
        self.change(|s| s.ai.set_depth(Depth::from_key(&key)))
    }

    pub fn set_wish(&self, wish: String) -> Result<()> {
        self.change(|s| s.ai.set_wish(&wish))
    }

    pub fn set_profile(&self, products: String, companies: String) -> Result<()> {
        let list = |text: String| AiSettings::parse_products(&text.replace(',', "\n"));
        self.change(|s| {
            s.ai.products = list(products);
            s.ai.companies = list(companies);
        })
    }

    pub fn set_budget(&self, francs: String) -> Result<()> {
        let budget = AiSettings::parse_budget(&francs)
            .ok_or_else(|| BrisaError::Failed(t!("prefs.bad_budget").into()))?;
        self.change(|s| s.ai.budget_chf = budget)
    }

    /// The feed had only a teaser: fetches the whole article from its page.
    /// Works without AI; `true`: read it again.
    pub fn load_page(&self, id: i64) -> Result<bool> {
        // Its own connection: the wall stays readable meanwhile.
        let db = Db::open(&self.db_path)?;
        Ok(page::fill(&db, &*self.fetch, id)?)
    }

    /// The next step: the article `first` before all others, then what
    /// „Start“ shows, then the rest. Without a key nothing happens.
    pub fn think(&self, first: Option<i64>) -> Result<AiRound> {
        let settings = self.ai_settings();
        let provider = match self.thinker(&settings) {
            Ok(provider) => provider,
            Err(stop) => {
                return Ok(AiRound {
                    changed: false,
                    more: false,
                    // No key is no problem: the AI is just off.
                    problem: (stop != Stop::NoKey).then(|| stop.describe()),
                });
            }
        };
        let db = Db::open(&self.db_path)?;
        let report = work::step_with(
            &db,
            &*provider,
            &settings,
            first,
            Some(&*self.fetch),
            brisa_core::now(),
        )?;
        Ok(AiRound {
            changed: report.saved > 0 || report.refused > 0,
            more: report.more && report.stop.is_none(),
            // Busy or no network: the next round tries again by itself.
            problem: report
                .stop
                .filter(|s| !s.is_transient())
                .map(|s| s.describe()),
        })
    }

    /// The AI still has something to do for this article.
    pub fn unprepared(&self, id: i64) -> Result<bool> {
        use brisa_core::ai::JobState::{Done, Pending};
        let article = self.state().db.article(id).map_err(db_error)?;
        Ok(article
            .is_some_and(|a| a.overview == Pending || (a.overview == Done && a.summary == Pending)))
    }
}

impl Brisa {
    fn keys(&self) -> Keys {
        Keys(lock(&self.thinking).vault.clone())
    }

    /// The AI settings with a provider this device can use.
    fn ai_settings(&self) -> AiSettings {
        let mut settings = self.state().settings.ai.clone();
        settings.set_provider(with_key(settings.provider().key()));
        settings
    }

    fn ai_provider(&self) -> AiProvider {
        self.ai_settings().provider()
    }

    /// The provider, made anew after a change of provider or key.
    fn thinker(&self, settings: &AiSettings) -> std::result::Result<Arc<dyn Provider>, Stop> {
        let keys = self.keys();
        let mut thinking = lock(&self.thinking);
        if let Some(provider) = &thinking.provider
            && provider.kind() == settings.provider()
        {
            return Ok(provider.clone());
        }
        let access = Access::of(settings, &keys, None)?;
        let provider =
            (thinking.make)(&access).map_err(|e| Stop::Error(AiError::BadResponse(e)))?;
        thinking.provider = Some(provider.clone());
        Ok(provider)
    }
}

fn choice(key: &str, label: &str, chosen: bool) -> Choice {
    Choice {
        key: key.into(),
        label: label.into(),
        chosen,
    }
}

/// The provider called `key`, if it works with a key; else Claude.
fn with_key(key: &str) -> AiProvider {
    AiProvider::WITH_KEY
        .into_iter()
        .find(|p| p.key() == key)
        .unwrap_or_default()
}
