//! Brisa's core as a library for the Android app, through UniFFI.
//!
//! The interface is plain: records with ready texts, one object
//! ([`Brisa`]), every error a text from the language tables. What is shown
//! and in which order decides the core (`mix`, `Hold`), exactly as on the
//! desktop; Kotlin only draws and calls.
//!
//! Every method blocks (database, network): call them on
//! `Dispatchers.IO`. None holds the database while the network is slow.
//!
//! Before [`Brisa::open`] the app calls `brisa.core.Tls.init(context)`
//! once (`tls.rs`).

uniffi::setup_scaffolding!();

mod ai;
mod convert;
mod prefs;
mod sources;
mod sync;
mod tls;
mod walls;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use brisa_core::db::Db;
use brisa_core::fetch::{Fetched, Fetcher, Kind};
use brisa_core::images::{self, Cache};
use brisa_core::mix::Hold;
use brisa_core::settings::{self, LanguageChoice, Settings};
use brisa_core::{i18n, paths, refresh, t, tn};

pub use ai::{AiInfo, AiRound, Choice, KeyVault, MakeFn, VaultError};
pub use convert::{Block, Colored, Link, Reader, Sign, SignKind, Term, Tile};
pub use prefs::{Language, Look, Prefs};
pub use sources::{Category, FoundFeed, FoundSite, Imported, Source, Symbol, address_in};
pub use sync::{Chosen, StoreEntry, StoreError, SyncInfo, SyncStore, Synced};
pub use walls::{Room, Wall};

/// Something did not work; the message is ready to show.
#[derive(Debug, uniffi::Error)]
#[uniffi(flat_error)]
pub enum BrisaError {
    Failed(String),
}

impl std::fmt::Display for BrisaError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let BrisaError::Failed(message) = self;
        f.write_str(message)
    }
}

impl std::error::Error for BrisaError {}

impl From<String> for BrisaError {
    fn from(message: String) -> Self {
        BrisaError::Failed(message)
    }
}

pub(crate) type Result<T> = std::result::Result<T, BrisaError>;

/// A database error as text.
pub(crate) fn db_error(e: brisa_core::db::DbError) -> BrisaError {
    BrisaError::Failed(t!("error.database", error = e))
}

type FetchFn = Box<dyn Fn(&str, Kind) -> std::result::Result<Fetched, String> + Send + Sync>;

/// Brisa's version.
#[uniffi::export]
pub fn version() -> String {
    brisa_core::VERSION.into()
}

/// What a refresh did.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Refreshed {
    /// Sources fetched (none: nothing was due).
    pub sources: u32,
    pub failed: u32,
    pub new_articles: u32,
    /// No source could be reached: no network, or the app may not use it.
    pub offline: bool,
    /// The line to show: „Aktualisiert 14:32 · 5 neu“, „Keine Verbindung“.
    pub message: String,
}

/// One round of image work.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImageRound {
    /// Something changed: read the wall again.
    pub changed: bool,
    /// There may be more: call again.
    pub more: bool,
}

/// What only one thread may touch at a time.
pub(crate) struct State {
    pub db: Db,
    pub settings: Settings,
    /// What keeps the walls still, for all rooms (as on the desktop).
    pub hold: Hold,
    /// The wall read last had nothing on it.
    pub empty: bool,
    /// The feeds of the address checked last, for `add_source`.
    pub found: Option<brisa_core::discover::Site>,
    pub sync: sync::State,
}

/// An open Brisa: its data folder, database and network.
#[derive(uniffi::Object)]
pub struct Brisa {
    state: Mutex<State>,
    db_path: PathBuf,
    settings_path: PathBuf,
    pub(crate) images: Cache,
    pub(crate) fetch: FetchFn,
    /// One refresh, one image round at a time.
    refreshing: Mutex<()>,
    /// The same, and whether old files were cleared away in this run.
    loading: Mutex<bool>,
    /// The same for the sync folder, with what is known of its files.
    syncing: Mutex<brisa_core::sync::Logs>,
    /// The AI's provider and the keys; held only for a moment.
    pub(crate) thinking: Mutex<ai::Thinking>,
}

#[uniffi::export]
impl Brisa {
    /// Opens (or creates) the data in `data_dir`, the app's own folder;
    /// `language` is the app's language as a tag (`de-CH`). An empty
    /// database gets the start sources.
    #[uniffi::constructor]
    pub fn open(data_dir: String, language: String) -> Result<Arc<Self>> {
        i18n::set_lang(i18n::from_tag(&language));
        if !tls::ready() {
            return Err(BrisaError::Failed(t!("error.no_tls").into()));
        }
        let fetcher = Fetcher::new()?;
        Self::open_with(
            &data_dir,
            &language,
            Box::new(move |url, kind| fetcher.fetch(url, kind)),
        )
    }

    /// The language changed while the app runs.
    pub fn set_language(&self, language: String) {
        apply_language(&self.state().settings, &language);
    }

    /// Fetches every source, or with `only_due` those whose interval is
    /// over – all of them if the last round found no network: it is tried
    /// again at once, not when the interval is over. What is new waits behind „N neue – zeigen“, unless the user
    /// asked (`only_due` false) or the wall was empty.
    pub fn refresh(&self, only_due: bool) -> Result<Refreshed> {
        let _one = lock(&self.refreshing);
        let now = brisa_core::now();
        let plan = {
            let state = self.state();
            let wait = only_due && !unreached(&state.db.sources().map_err(db_error)?);
            let mut plan = refresh::Plan::from_settings(&state.settings.feeds, wait, now);
            plan.ticker_min = state.settings.ticker.minutes();
            plan
        };
        let summary = refresh::refresh_file(&self.db_path, &*self.fetch, now, &plan)
            .map_err(|e| t!("status.refresh_failed", error = e))?;
        let mut state = self.state();
        let state = &mut *state;
        if summary.new_articles > 0 && (!only_due || state.empty) {
            state
                .hold
                .renew(brisa_core::now(), &state.settings.mix, true);
        }
        let offline = summary.sources > 0
            && summary.failed == summary.sources
            && unreached(&state.db.sources().map_err(db_error)?);
        let message = if offline {
            t!("fetch.no_connection").to_string()
        } else {
            let mut text = t!(
                "status.refreshed",
                time = brisa_core::time::clock(now),
                n = summary.new_articles
            );
            if summary.failed > 0 {
                text.push_str(" · ");
                text.push_str(&tn!("status.failed_sources", summary.failed));
            }
            text
        };
        Ok(Refreshed {
            sources: count(summary.sources),
            failed: count(summary.failed),
            new_articles: count(summary.new_articles),
            offline,
            message,
        })
    }

    /// One round of image work: source icons, preview images, downloads.
    /// Call it again while [`ImageRound::more`], and read the wall in
    /// between, so pictures appear bit by bit.
    pub fn load_images(&self) -> Result<ImageRound> {
        let mut tidied = lock(&self.loading);
        // Its own connection: the wall stays readable meanwhile.
        let db = Db::open(&self.db_path)?;
        let round = images::step(
            &db,
            &self.images,
            &*self.fetch,
            images::Batch::default(),
            brisa_core::now(),
        )?;
        let more = round.worked() && !round.offline;
        // Once per run, when all is done: files no article needs any more.
        if !more && !round.offline && !std::mem::replace(&mut *tidied, true) {
            self.images
                .prune(&db.cached_image_urls().map_err(db_error)?);
        }
        Ok(ImageRound {
            changed: round.worked(),
            more,
        })
    }
}

/// Did the last round reach no source at all, for want of a network?
fn unreached(sources: &[brisa_core::db::Source]) -> bool {
    let last = sources.iter().filter_map(|s| s.last_fetch).max();
    last.is_some()
        && sources.iter().filter(|s| s.last_fetch == last).all(|s| {
            s.last_error
                .as_deref()
                .is_some_and(brisa_core::fetch::is_offline)
        })
}

impl Brisa {
    /// [`Brisa::open`] with a given way to fetch (tests: no network).
    pub fn open_with(data_dir: &str, language: &str, fetch: FetchFn) -> Result<Arc<Self>> {
        let make = Box::new(brisa_core::ai::Access::connect);
        Self::open_with_ai(data_dir, language, fetch, make)
    }

    /// The same with a given AI.
    pub fn open_with_ai(
        data_dir: &str,
        language: &str,
        fetch: FetchFn,
        make: MakeFn,
    ) -> Result<Arc<Self>> {
        let dir = paths::checked_data_dir(data_dir)?;
        let settings_path = settings::settings_file(&dir);
        let settings = settings::load(&settings_path)?;
        apply_language(&settings, language);
        let db_path = paths::database_in(&dir);
        let mut db = Db::open(&db_path)?;
        db.seed(brisa_core::sources::START).map_err(db_error)?;
        Ok(Arc::new(Self {
            state: Mutex::new(State {
                hold: Hold::new(brisa_core::now(), &settings.mix),
                db,
                settings,
                empty: true,
                found: None,
                sync: sync::State::load(&dir, &settings_path),
            }),
            db_path,
            settings_path,
            images: Cache::in_data_dir(&dir),
            fetch,
            refreshing: Mutex::new(()),
            loading: Mutex::new(false),
            syncing: Mutex::default(),
            thinking: Mutex::new(ai::Thinking::new(make)),
        }))
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }
}

/// The language chosen in the settings, else the app's.
fn apply_language(settings: &Settings, tag: &str) {
    i18n::set_lang(match settings.view.language() {
        LanguageChoice::Fixed(lang) => lang,
        LanguageChoice::System => i18n::from_tag(tag),
    });
}

/// A call that panicked (Kotlin got an exception) does not lock Brisa up:
/// what is behind the locks is read again from the database anyway.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod ai_tests;
#[cfg(test)]
mod tests;
