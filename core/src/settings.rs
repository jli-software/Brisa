//! Settings in `settings.toml` next to the database.
//!
//! The file holds only what differs from the defaults: a fresh install has
//! none, and a later version can change a default for everyone who never
//! touched it. The AI key is not a setting: it lives in the system keyring
//! (`secret.rs`), never in this file.
//!
//! Per category (0.3.5): how the AI prepares its articles ([`Style`]) and a
//! free text „Worauf achten“ the AI follows for it, under
//! `[ai.categories."<name>"]`, again only where they differ from the
//! defaults ([`Style::default_for`], [`default_focus`]). Since 0.5.0 also
//! „Nur Betroffenes zeigen“ (`fold`): ⚪ articles of the category stay
//! folded in the list.
//!
//! 0.5.0 adds the theme (`[view]`), fetching and keeping articles
//! (`[feeds]`) and own keywords for the safety net (`[ai] keywords`, never
//! sent to the AI).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::i18n::Lang;
use crate::topic::{self, Topic};

/// Default target language of the AI: empty, the interface's language
/// (0.8.0; before: always „Deutsch“).
pub const DEFAULT_LANGUAGE: &str = "";
/// Default monthly budget for the AI, in Swiss francs.
pub const DEFAULT_BUDGET_CHF: f64 = 5.0;
/// Highest budget the settings accept (a typo like 500 should not pass).
pub const MAX_BUDGET_CHF: f64 = 100.0;

/// The Codex model until the user picks another (0.10): the smallest one of
/// the ChatGPT subscription.
pub const DEFAULT_CODEX_MODEL: &str = "gpt-6-luna";

/// Which AI prepares the articles (0.10). Per device: not every device has
/// Codex signed in (decided 11.12.2026), so never in the sync folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum AiProvider {
    /// Claude Haiku 5.5 with the API key from the keyring (paid per request).
    #[default]
    Claude,
    /// The ChatGPT subscription through the sign-in of the Codex CLI
    /// (unofficial, may break).
    Codex,
    /// DeepSeek Flash with its own API key (0.26, paid per request).
    DeepSeek,
}

impl AiProvider {
    pub const ALL: [AiProvider; 3] = [AiProvider::Claude, AiProvider::DeepSeek, AiProvider::Codex];
    /// Those with an API key: they cost per request and run on every
    /// device (Android has no Codex sign-in).
    pub const WITH_KEY: [AiProvider; 2] = [AiProvider::Claude, AiProvider::DeepSeek];

    /// Works with an API key and costs per request.
    pub fn has_key(self) -> bool {
        AiProvider::WITH_KEY.contains(&self)
    }

    /// The name in `settings.toml`.
    pub fn key(self) -> &'static str {
        match self {
            AiProvider::Claude => "claude",
            AiProvider::Codex => "codex",
            AiProvider::DeepSeek => "deepseek",
        }
    }

    /// Unknown or empty: Claude.
    pub fn from_key(key: &str) -> Self {
        match key.trim() {
            "codex" => AiProvider::Codex,
            "deepseek" => AiProvider::DeepSeek,
            _ => AiProvider::Claude,
        }
    }

    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            AiProvider::Claude => crate::t!("provider.claude"),
            AiProvider::Codex => crate::t!("provider.codex"),
            AiProvider::DeepSeek => crate::t!("provider.deepseek"),
        }
    }
}

/// How the AI writes (0.26): its sentences, never the facts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Tone {
    /// Sober, like a news agency.
    #[default]
    Factual,
    /// Plain words, short sentences, terms explained in passing.
    Simple,
    /// Like a colleague telling it.
    Casual,
}

impl Tone {
    pub const ALL: [Tone; 3] = [Tone::Factual, Tone::Simple, Tone::Casual];

    /// The name in `settings.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Tone::Factual => "factual",
            Tone::Simple => "simple",
            Tone::Casual => "casual",
        }
    }

    /// Unknown or empty: factual.
    pub fn from_key(key: &str) -> Self {
        Tone::ALL
            .into_iter()
            .find(|t| t.key() == key.trim())
            .unwrap_or_default()
    }

    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Tone::Factual => crate::t!("tone.factual"),
            Tone::Simple => crate::t!("tone.simple"),
            Tone::Casual => crate::t!("tone.casual"),
        }
    }
}

/// How much the AI tells about an article (0.26).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Depth {
    /// The essence; the reading version is condensed.
    Short,
    #[default]
    Normal,
    /// More sentences, background and terms.
    Long,
}

impl Depth {
    pub const ALL: [Depth; 3] = [Depth::Short, Depth::Normal, Depth::Long];

    /// The name in `settings.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Depth::Short => "short",
            Depth::Normal => "normal",
            Depth::Long => "long",
        }
    }

    /// Unknown or empty: normal.
    pub fn from_key(key: &str) -> Self {
        Depth::ALL
            .into_iter()
            .find(|d| d.key() == key.trim())
            .unwrap_or_default()
    }

    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Depth::Short => crate::t!("depth.short"),
            Depth::Normal => crate::t!("depth.normal"),
            Depth::Long => crate::t!("depth.long"),
        }
    }
}

/// Longest „Eigener Wunsch“ (it goes into every request).
pub const MAX_WISH_CHARS: usize = 300;

/// A model name as `settings.toml` may hold it: letters, digits, `.`, `-`,
/// `_`, at most 64; anything else is dropped (the default applies).
pub fn clean_model(name: &str) -> String {
    let name = name.trim();
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if ok { name.to_string() } else { String::new() }
}

/// Longest „Worauf achten“ per category (it goes into every request).
pub const MAX_FOCUS_CHARS: usize = 400;

/// Refresh interval until the user changes it, in minutes.
pub const DEFAULT_INTERVAL_MIN: u32 = 5;
/// Shortest and longest refresh interval the settings accept.
pub const MIN_INTERVAL_MIN: u32 = 5;
pub const MAX_INTERVAL_MIN: u32 = 24 * 60;
/// First fetch of a new source: entries older than this count as read.
pub const DEFAULT_FIRST_READ_DAYS: u32 = 3;
/// Articles older than this (by their date) are deleted; 0 = never.
pub const DEFAULT_KEEP_DAYS: u32 = 60;
/// Longest values the settings accept for both (about three years).
pub const MAX_DAYS: u32 = 1000;

/// „Worauf achten“ for the AI category until the user changes it.
pub const AI_FOCUS: &str = "Neue Modelle und Benchmarks hervorheben, Marketing weglassen, \
technisch erklären – für einen IT-Administrator, der KI selbst einsetzt.";

/// How the AI prepares the articles of a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Style {
    /// 🔴🟡⚪ by the profile, „Für dich“ (0.3.0–0.3.4 for every category).
    Security,
    /// ⭐ important or normal in the matter itself, marks, „Kurz gesagt“
    /// and „Technisch erklärt“; no profile, no „Betrifft dich“.
    News,
}

impl Style {
    pub const ALL: [Style; 2] = [Style::Security, Style::News];

    /// The name in `settings.toml`, the database and the AI's request.
    pub fn key(self) -> &'static str {
        match self {
            Style::Security => "security",
            Style::News => "news",
        }
    }

    pub fn from_key(key: &str) -> Option<Style> {
        Style::ALL.into_iter().find(|s| s.key() == key.trim())
    }

    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Style::Security => crate::t!("style.security"),
            Style::News => crate::t!("style.news"),
        }
    }

    /// The default of a category: Security and Microsoft are about
    /// security, everything else (AI, new categories) is news.
    pub fn default_for(category: &str) -> Style {
        match topic::from_category(category) {
            Topic::Security | Topic::Microsoft => Style::Security,
            _ => Style::News,
        }
    }
}

/// „Worauf achten“ of a category until the user changes it.
pub fn default_focus(category: &str) -> &'static str {
    match topic::from_category(category) {
        Topic::Ai => AI_FOCUS,
        _ => "",
    }
}

/// What differs from the defaults for one category (`settings.toml`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CategoryAi {
    /// [`Style::key`]; unknown values count as the default.
    pub style: Option<String>,
    /// „Worauf achten“; `Some("")` clears a default text.
    pub focus: Option<String>,
    /// „Nur Betroffenes zeigen“: ⚪ articles stay folded (default off).
    pub fold: Option<bool>,
}

/// Everything Brisa remembers between starts (besides the database).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ai: AiSettings,
    pub update: UpdateSettings,
    pub view: ViewSettings,
    pub feeds: FeedSettings,
    /// „Weiterfragen“ (0.6): targets, questions, „Text mitgeben“.
    pub ask: crate::ask::AskSettings,
    /// „Mischung“ of „Das Wichtigste“ (stage 18); goes through the sync
    /// folder.
    pub mix: crate::mix::MixSettings,
    /// The GitHub area (stage 24).
    pub github: GithubSettings,
    /// The Status area (stage 26).
    pub status: StatusSettings,
    /// The Entwickler area (stage 27).
    pub dev: DevSettings,
    /// The ticker (stage 26): watch words (synced), its interval (per
    /// device).
    pub ticker: TickerSettings,
    /// Notifications (stage 26), per device; all off by default.
    pub notify: crate::notify::NotifySettings,
    /// The sync folder of this device (0.7.0): never synced itself.
    pub sync: SyncSettings,
}

/// The Status area (stage 26). Its services are in the database and go
/// through the sync folder's `quellen.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatusSettings {
    /// The area in the sidebar (default on).
    pub show: bool,
}

impl Default for StatusSettings {
    fn default() -> Self {
        StatusSettings { show: true }
    }
}

/// The Entwickler area (stage 27). Its makers are in the database and go
/// through the sync folder's `quellen.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DevSettings {
    /// The area in the sidebar (default on).
    pub show: bool,
}

impl Default for DevSettings {
    fn default() -> Self {
        DevSettings { show: true }
    }
}

/// Ticker feeds are fetched every this many minutes (unless they have an
/// own interval).
pub const DEFAULT_TICKER_MIN: u32 = 2;
/// Choices for the ticker interval.
pub const TICKER_CHOICES: [u32; 3] = [1, 2, 5];

/// The ticker (stage 26).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TickerSettings {
    /// Minutes between two fetches of a ticker feed (per device).
    pub interval_min: u32,
    /// Watch words: an article with one goes to the ticker (synced).
    pub watch: Vec<String>,
}

impl Default for TickerSettings {
    fn default() -> Self {
        TickerSettings {
            interval_min: DEFAULT_TICKER_MIN,
            watch: Vec::new(),
        }
    }
}

impl TickerSettings {
    /// The interval, at least one minute.
    pub fn minutes(&self) -> u32 {
        self.interval_min.clamp(1, 60)
    }
}

/// The GitHub area (stage 24). Its followed projects are in the database
/// and go through the sync folder's `quellen.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GithubSettings {
    /// The area in the sidebar (default on).
    pub show: bool,
    /// [`crate::github::Period::key`]: `daily`, `weekly` (default) or
    /// `monthly`.
    pub period: String,
    /// Entdecken shows only projects with downloads (default on).
    pub only_software: bool,
    /// [`crate::github::Platform::key`]s Entdecken shows; empty: all. Per
    /// device: a Mac wants Mac programs.
    pub platforms: Vec<String>,
    /// [`crate::github::browse::Area::key`]s „Stöbern“ does not show
    /// (stage 25); empty: all.
    pub hidden_areas: Vec<String>,
}

impl Default for GithubSettings {
    fn default() -> Self {
        GithubSettings {
            show: true,
            period: String::new(),
            only_software: true,
            platforms: Vec::new(),
            hidden_areas: Vec::new(),
        }
    }
}

impl GithubSettings {
    pub fn period(&self) -> crate::github::Period {
        crate::github::Period::from_key(&self.period).unwrap_or_default()
    }

    pub fn set_period(&mut self, period: crate::github::Period) {
        self.period = if period == crate::github::Period::default() {
            String::new()
        } else {
            period.key().to_string()
        };
    }

    pub fn platforms(&self) -> Vec<crate::github::Platform> {
        crate::github::Platform::ALL
            .into_iter()
            .filter(|p| self.platforms.iter().any(|k| k == p.key()))
            .collect()
    }

    pub fn set_platforms(&mut self, platforms: &[crate::github::Platform]) {
        self.platforms = crate::github::Platform::ALL
            .into_iter()
            .filter(|p| platforms.contains(p))
            .map(|p| p.key().to_string())
            .collect();
    }

    /// The areas „Stöbern“ shows, in their order.
    pub fn areas(&self) -> Vec<crate::github::browse::Area> {
        crate::github::browse::Area::ALL
            .into_iter()
            .filter(|a| !self.hidden_areas.iter().any(|k| k == a.key()))
            .collect()
    }

    pub fn set_area_shown(&mut self, area: crate::github::browse::Area, shown: bool) {
        let mut hidden: Vec<crate::github::browse::Area> = crate::github::browse::Area::ALL
            .into_iter()
            .filter(|a| !self.areas().contains(a))
            .collect();
        hidden.retain(|a| *a != area);
        if !shown {
            hidden.push(area);
        }
        self.hidden_areas = crate::github::browse::Area::ALL
            .into_iter()
            .filter(|a| hidden.contains(a))
            .map(|a| a.key().to_string())
            .collect();
    }

    fn to_toml(&self) -> Option<toml::Value> {
        let defaults = GithubSettings::default();
        let mut table = toml::Table::new();
        if self.show != defaults.show {
            table.insert("show".into(), self.show.into());
        }
        if self.period() != crate::github::Period::default() {
            table.insert("period".into(), self.period().key().to_string().into());
        }
        if self.only_software != defaults.only_software {
            table.insert("only_software".into(), self.only_software.into());
        }
        let platforms = self.platforms();
        if !platforms.is_empty() {
            table.insert(
                "platforms".into(),
                toml::Value::Array(
                    platforms
                        .iter()
                        .map(|p| p.key().to_string().into())
                        .collect(),
                ),
            );
        }
        let shown = self.areas();
        let hidden: Vec<toml::Value> = crate::github::browse::Area::ALL
            .into_iter()
            .filter(|a| !shown.contains(a))
            .map(|a| a.key().to_string().into())
            .collect();
        if !hidden.is_empty() {
            table.insert("hidden_areas".into(), toml::Value::Array(hidden));
        }
        (!table.is_empty()).then_some(toml::Value::Table(table))
    }
}

/// Where this device syncs to (see `sync`). Device-local: the one part of
/// `settings.toml` that never goes into the sync folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncSettings {
    /// The `Brisa` folder in the cloud folder; empty: no sync.
    pub folder: String,
    /// This device's name in the folder's file names (`mac-mini-3f2a`).
    pub device: String,
}

/// How the start view shows the articles (stage 9).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StartView {
    /// Tiles: image, title, source – like a video wall.
    #[default]
    Wall,
    /// Cards with image and one sentence, the reader beside them.
    List,
    /// One article at a time, big, paged with ← →.
    Focus,
}

impl StartView {
    pub const ALL: [StartView; 3] = [StartView::Wall, StartView::List, StartView::Focus];

    pub fn key(self) -> &'static str {
        match self {
            StartView::Wall => "wall",
            StartView::List => "list",
            StartView::Focus => "focus",
        }
    }

    /// Unknown values are the default (`wall`).
    pub fn from_key(key: &str) -> StartView {
        StartView::ALL
            .into_iter()
            .find(|v| v.key() == key.trim())
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            StartView::Wall => crate::t!("start.view_wall"),
            StartView::List => crate::t!("start.view_list"),
            StartView::Focus => crate::t!("start.view_focus"),
        }
    }
}

/// Light, dark, or as the system is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    pub fn key(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    /// Unknown values are the default (`system`).
    pub fn from_key(key: &str) -> Appearance {
        Appearance::ALL
            .into_iter()
            .find(|a| a.key() == key.trim())
            .unwrap_or_default()
    }

    pub fn label(self) -> &'static str {
        match self {
            Appearance::System => crate::t!("appearance.system"),
            Appearance::Light => crate::t!("appearance.light"),
            Appearance::Dark => crate::t!("appearance.dark"),
        }
    }
}

/// The interface language: as the system, or a fixed one (0.8.0).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LanguageChoice {
    #[default]
    System,
    Fixed(Lang),
}

impl LanguageChoice {
    pub const ALL: [LanguageChoice; 3] = [
        LanguageChoice::System,
        LanguageChoice::Fixed(Lang::De),
        LanguageChoice::Fixed(Lang::En),
    ];

    /// The value in `settings.toml`: empty or a language code.
    pub fn key(self) -> &'static str {
        match self {
            LanguageChoice::System => "",
            LanguageChoice::Fixed(lang) => lang.code(),
        }
    }

    /// Unknown values are the default (as the system).
    pub fn from_key(key: &str) -> LanguageChoice {
        match key.trim() {
            "" => LanguageChoice::System,
            code => Lang::ALL
                .into_iter()
                .find(|l| l.code() == code)
                .map_or(LanguageChoice::System, LanguageChoice::Fixed),
        }
    }

    /// For the interface: „Wie das System“, then the languages by their
    /// own names.
    pub fn label(self) -> &'static str {
        match self {
            LanguageChoice::System => crate::t!("appearance.system"),
            LanguageChoice::Fixed(lang) => lang.name(),
        }
    }

    /// The language this means on this device.
    pub fn resolve(self) -> Lang {
        match self {
            LanguageChoice::System => crate::i18n::system(),
            LanguageChoice::Fixed(lang) => lang,
        }
    }
}

/// How Brisa looks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewSettings {
    /// [`Appearance::key`]: `system`, `light` or `dark`.
    pub theme: String,
    /// [`LanguageChoice::key`]: empty (as the system), `de` or `en`. Kept
    /// per device: never in the sync folder (decided 11.12.2026).
    pub language: String,
    /// [`StartView::key`]: `wall` (default), `list` or `focus`. Per device:
    /// a big screen wants the wall, a small one the list (stage 9).
    pub start: String,
    /// The full sidebar instead of the slim rail. Per device.
    pub sidebar: bool,
}

impl ViewSettings {
    pub fn language(&self) -> LanguageChoice {
        LanguageChoice::from_key(&self.language)
    }

    pub fn set_language(&mut self, choice: LanguageChoice) {
        self.language = choice.key().to_string();
    }

    pub fn appearance(&self) -> Appearance {
        Appearance::from_key(&self.theme)
    }

    pub fn start_view(&self) -> StartView {
        StartView::from_key(&self.start)
    }

    pub fn set_start_view(&mut self, view: StartView) {
        self.start = match view {
            StartView::Wall => String::new(),
            other => other.key().to_string(),
        };
    }

    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.theme = match appearance {
            Appearance::System => String::new(),
            other => other.key().to_string(),
        };
    }
}

/// Fetching and keeping articles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedSettings {
    /// Minutes between two fetches of a source without its own interval.
    pub interval_min: u32,
    /// First fetch of a new source: entries older than this many days are
    /// stored as read.
    pub first_read_days: u32,
    /// Articles older than this many days are deleted (with their AI
    /// results and images); 0 = never.
    pub keep_days: u32,
}

impl Default for FeedSettings {
    fn default() -> Self {
        Self {
            interval_min: DEFAULT_INTERVAL_MIN,
            first_read_days: DEFAULT_FIRST_READ_DAYS,
            keep_days: DEFAULT_KEEP_DAYS,
        }
    }
}

impl FeedSettings {
    /// What the refresh needs, at `now`.
    pub fn rules(&self, now: i64) -> crate::db::InsertRules {
        let days = |d: u32| now - i64::from(d) * 86_400;
        crate::db::InsertRules {
            // 0: nothing counts as read.
            read_before_on_first: if self.first_read_days == 0 {
                i64::MIN
            } else {
                days(self.first_read_days)
            },
            skip_before: (self.keep_days > 0).then(|| days(self.keep_days)),
        }
    }

    /// Articles published before this are deleted; `None`: keep all.
    pub fn keep_after(&self, now: i64) -> Option<i64> {
        (self.keep_days > 0).then(|| now - i64::from(self.keep_days) * 86_400)
    }

    /// A number of minutes from the settings field, in range.
    pub fn parse_interval(text: &str) -> Option<u32> {
        let value: u32 = text.trim().trim_end_matches("min").trim().parse().ok()?;
        (MIN_INTERVAL_MIN..=MAX_INTERVAL_MIN)
            .contains(&value)
            .then_some(value)
    }

    /// A number of days from the settings field (0 allowed), in range.
    pub fn parse_days(text: &str) -> Option<u32> {
        let value: u32 = text
            .trim()
            .trim_end_matches("Tage")
            .trim_end_matches("days")
            .trim()
            .parse()
            .ok()?;
        (value <= MAX_DAYS).then_some(value)
    }
}

/// Updates from GitHub Releases (see `update`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateSettings {
    /// „Automatisch aktualisieren“: at start and every 24 hours.
    pub auto: bool,
    /// Pre-releases (`-rc`) too.
    pub prerelease: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self {
            auto: true,
            prerelease: false,
        }
    }
}

/// The AI part: language, profile, budget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    /// Language of titles, reasons and summaries („Deutsch“, „English“);
    /// empty: the interface's language ([`Self::target`]).
    pub language: String,
    /// „Was ich einsetze“: one product per entry.
    pub products: Vec<String>,
    /// „Eigene Stichwörter“: like the products for the safety net, but
    /// never sent to the AI.
    pub keywords: Vec<String>,
    /// „Firmen, die mich betreffen“ (stage 20): service providers,
    /// partners, makers. An incident at one of them is urgent; goes to the
    /// AI and to the safety net.
    pub companies: Vec<String>,
    /// „Was für mich brisant ist“: free text.
    pub priorities: String,
    /// Monthly budget in Swiss francs; used up → no more requests.
    pub budget_chf: f64,
    /// Per category by its name: style and „Worauf achten“, only where they
    /// differ from the defaults.
    pub categories: BTreeMap<String, CategoryAi>,
    /// [`AiProvider::key`]; empty: Claude. Per device (never synced).
    pub provider: String,
    /// The Codex model; empty: [`DEFAULT_CODEX_MODEL`]. Per device.
    pub codex_model: String,
    /// [`Tone::key`]; empty: factual.
    pub tone: String,
    /// [`Depth::key`]; empty: normal.
    pub depth: String,
    /// „Eigener Wunsch“: how the AI should write, in the user's words.
    pub wish: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            language: DEFAULT_LANGUAGE.into(),
            products: Vec::new(),
            keywords: Vec::new(),
            companies: Vec::new(),
            priorities: String::new(),
            budget_chf: DEFAULT_BUDGET_CHF,
            categories: BTreeMap::new(),
            provider: String::new(),
            codex_model: String::new(),
            tone: String::new(),
            depth: String::new(),
            wish: String::new(),
        }
    }
}

impl AiSettings {
    /// Which AI prepares the articles on this device.
    pub fn provider(&self) -> AiProvider {
        AiProvider::from_key(&self.provider)
    }

    pub fn set_provider(&mut self, provider: AiProvider) {
        self.provider = match provider {
            AiProvider::Claude => String::new(),
            other => other.key().to_string(),
        };
    }

    /// How the AI writes.
    pub fn tone(&self) -> Tone {
        Tone::from_key(&self.tone)
    }

    /// Sets the tone; the default is kept as empty.
    pub fn set_tone(&mut self, tone: Tone) {
        self.tone = match tone {
            Tone::Factual => String::new(),
            other => other.key().to_string(),
        };
    }

    /// How much the AI tells.
    pub fn depth(&self) -> Depth {
        Depth::from_key(&self.depth)
    }

    /// Sets the depth; the default is kept as empty.
    pub fn set_depth(&mut self, depth: Depth) {
        self.depth = match depth {
            Depth::Normal => String::new(),
            other => other.key().to_string(),
        };
    }

    /// Sets „Eigener Wunsch“: one line, at most [`MAX_WISH_CHARS`].
    pub fn set_wish(&mut self, wish: &str) {
        let wish = wish.split_whitespace().collect::<Vec<_>>().join(" ");
        self.wish = wish.chars().take(MAX_WISH_CHARS).collect();
    }

    /// The Codex model on this device.
    pub fn codex_model(&self) -> String {
        match clean_model(&self.codex_model) {
            m if m.is_empty() => DEFAULT_CODEX_MODEL.to_string(),
            m => m,
        }
    }

    /// Sets the Codex model; the default is kept as empty.
    pub fn set_codex_model(&mut self, model: &str) {
        let model = clean_model(model);
        self.codex_model = if model == DEFAULT_CODEX_MODEL {
            String::new()
        } else {
            model
        };
    }

    /// The target language as the AI reads it: the setting, or the
    /// interface's language by its own name.
    pub fn target(&self) -> String {
        match self.language.trim() {
            "" => crate::i18n::lang().name().to_string(),
            l => l.to_string(),
        }
    }

    /// The target language as a code, if Brisa knows it (`de`, `en`):
    /// articles in it keep their title and get no reading version.
    pub fn target_code(&self) -> Option<&'static str> {
        let l = self.target().to_lowercase();
        if l.starts_with("deutsch") || l.starts_with("german") || l == "de" {
            Some("de")
        } else if l.starts_with("english") || l.starts_with("englisch") || l == "en" {
            Some("en")
        } else {
            None
        }
    }

    /// The target language is German: German sources keep their title.
    pub fn is_german(&self) -> bool {
        self.target_code() == Some("de")
    }

    /// How the AI prepares the articles of `category`.
    pub fn style(&self, category: &str) -> Style {
        self.categories
            .get(category)
            .and_then(|c| c.style.as_deref())
            .and_then(Style::from_key)
            .unwrap_or_else(|| Style::default_for(category))
    }

    /// „Worauf achten“ for `category`.
    pub fn focus(&self, category: &str) -> String {
        match self.categories.get(category).and_then(|c| c.focus.clone()) {
            Some(focus) => focus,
            None => default_focus(category).to_string(),
        }
    }

    /// „Nur Betroffenes zeigen“ for `category`.
    pub fn fold(&self, category: &str) -> bool {
        self.categories
            .get(category)
            .and_then(|c| c.fold)
            .unwrap_or(false)
    }

    /// Sets style and „Worauf achten“ of `category` (its fold stays); keeps
    /// only what differs from the defaults.
    pub fn set_category(&mut self, category: &str, style: Style, focus: &str) {
        let fold = self.fold(category);
        self.set_category_all(category, style, focus, fold);
    }

    /// Sets „Nur Betroffenes zeigen“ of `category`.
    pub fn set_fold(&mut self, category: &str, fold: bool) {
        let (style, focus) = (self.style(category), self.focus(category));
        self.set_category_all(category, style, &focus, fold);
    }

    fn set_category_all(&mut self, category: &str, style: Style, focus: &str, fold: bool) {
        let focus = clean_focus(focus);
        let entry = CategoryAi {
            style: (style != Style::default_for(category)).then(|| style.key().to_string()),
            focus: (focus != default_focus(category)).then_some(focus),
            fold: fold.then_some(true),
        };
        if entry == CategoryAi::default() {
            self.categories.remove(category);
        } else {
            self.categories.insert(category.to_string(), entry);
        }
    }

    /// A category got a new name: it keeps its style, „Worauf achten“ and
    /// fold (stored under the new name where they differ from its
    /// defaults).
    pub fn rename_category(&mut self, old: &str, new: &str) {
        let (style, focus, fold) = (self.style(old), self.focus(old), self.fold(old));
        self.categories.remove(old);
        self.set_category_all(new, style, &focus, fold);
    }

    /// A category is gone: its settings go too.
    pub fn remove_category(&mut self, name: &str) {
        self.categories.remove(name);
    }

    /// Products and own keywords, and the companies: what the safety net
    /// looks for.
    pub fn watch_list(&self) -> crate::ai::net::Watch {
        let mut products = self.products.clone();
        for k in &self.keywords {
            if !products.iter().any(|p| p.eq_ignore_ascii_case(k)) {
                products.push(k.clone());
            }
        }
        crate::ai::net::Watch {
            products,
            companies: self.companies.clone(),
        }
    }

    /// Products from a text with one per line (or separated by commas):
    /// trimmed, without empty ones and duplicates, at most 200.
    pub fn parse_products(text: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for item in text.split(['\n', ',', ';']) {
            let item = item.trim().trim_start_matches(['-', '•', '*']).trim();
            if item.is_empty() || item.chars().count() > 80 {
                continue;
            }
            if !out.iter().any(|p| p.eq_ignore_ascii_case(item)) {
                out.push(item.to_string());
            }
        }
        out.truncate(200);
        out
    }

    /// A budget from the settings field: `5`, `2.50`, `2,5`, `Fr. 3`.
    pub fn parse_budget(text: &str) -> Option<f64> {
        let cleaned: String = text
            .trim()
            .trim_start_matches("Fr.")
            .trim_start_matches("CHF")
            .trim()
            .replace(',', ".")
            .replace('\'', "");
        let value: f64 = cleaned.parse().ok()?;
        (value.is_finite() && (0.0..=MAX_BUDGET_CHF).contains(&value)).then_some(value)
    }
}

/// „Worauf achten“ as it is kept: one line, single spaces, at most
/// [`MAX_FOCUS_CHARS`] characters.
pub fn clean_focus(text: &str) -> String {
    let line = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    line.chars().take(MAX_FOCUS_CHARS).collect()
}

/// The file next to the database.
pub fn settings_file(data_dir: &Path) -> PathBuf {
    data_dir.join("settings.toml")
}

/// Reads the settings; a missing file gives the defaults. A broken file
/// is an error (the caller keeps the defaults and says so, but never
/// overwrites the file silently).
pub fn load(path: &Path) -> Result<Settings, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text)
            .map(|s: Settings| s.sanitized())
            .map_err(|e| crate::t!("file.broken", file = path.display(), error = e.message())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(crate::t!(
            "file.unreadable",
            file = path.display(),
            error = e
        )),
    }
}

/// Writes the settings: only the values that differ from the defaults.
/// Without any, the file is removed.
pub fn save(path: &Path, settings: &Settings) -> Result<(), String> {
    let text = to_toml(settings);
    if text.trim().is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(crate::t!(
                "file.undeletable",
                file = path.display(),
                error = e
            )),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // Write next to it first: a crash never leaves half a file.
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)
        .map_err(|e| crate::t!("file.unwritable", file = tmp.display(), error = e))?;
    std::fs::rename(&tmp, path)
        .map_err(|e| crate::t!("file.unwritable", file = path.display(), error = e))
}

/// The TOML text with only the differences.
pub fn to_toml(settings: &Settings) -> String {
    let defaults = AiSettings::default();
    let ai = &settings.ai;
    let mut table = toml::Table::new();
    if ai.language != defaults.language {
        table.insert("language".into(), ai.language.clone().into());
    }
    if ai.products != defaults.products {
        table.insert(
            "products".into(),
            toml::Value::Array(ai.products.iter().cloned().map(Into::into).collect()),
        );
    }
    if ai.keywords != defaults.keywords {
        table.insert(
            "keywords".into(),
            toml::Value::Array(ai.keywords.iter().cloned().map(Into::into).collect()),
        );
    }
    if ai.companies != defaults.companies {
        table.insert(
            "companies".into(),
            toml::Value::Array(ai.companies.iter().cloned().map(Into::into).collect()),
        );
    }
    if ai.priorities != defaults.priorities {
        table.insert("priorities".into(), ai.priorities.clone().into());
    }
    if ai.budget_chf != defaults.budget_chf {
        table.insert("budget_chf".into(), ai.budget_chf.into());
    }
    if ai.provider() != AiProvider::default() {
        table.insert("provider".into(), ai.provider().key().into());
    }
    if !ai.codex_model.is_empty() {
        table.insert("codex_model".into(), ai.codex_model.clone().into());
    }
    for (key, value) in [("tone", &ai.tone), ("depth", &ai.depth), ("wish", &ai.wish)] {
        if !value.is_empty() {
            table.insert(key.into(), value.clone().into());
        }
    }
    let mut categories = toml::Table::new();
    for (name, c) in &ai.categories {
        let mut entry = toml::Table::new();
        if let Some(style) = &c.style {
            entry.insert("style".into(), style.clone().into());
        }
        if let Some(focus) = &c.focus {
            entry.insert("focus".into(), focus.clone().into());
        }
        if let Some(fold) = c.fold {
            entry.insert("fold".into(), fold.into());
        }
        if !entry.is_empty() {
            categories.insert(name.clone(), toml::Value::Table(entry));
        }
    }
    if !categories.is_empty() {
        table.insert("categories".into(), toml::Value::Table(categories));
    }
    let mut root = toml::Table::new();
    if !table.is_empty() {
        root.insert("ai".into(), toml::Value::Table(table));
    }
    let update_defaults = UpdateSettings::default();
    let mut update = toml::Table::new();
    if settings.update.auto != update_defaults.auto {
        update.insert("auto".into(), settings.update.auto.into());
    }
    if settings.update.prerelease != update_defaults.prerelease {
        update.insert("prerelease".into(), settings.update.prerelease.into());
    }
    if !update.is_empty() {
        root.insert("update".into(), toml::Value::Table(update));
    }
    let mut view = toml::Table::new();
    if settings.view.appearance() != Appearance::default() {
        view.insert(
            "theme".into(),
            settings.view.appearance().key().to_string().into(),
        );
    }
    if settings.view.language() != LanguageChoice::default() {
        view.insert(
            "language".into(),
            settings.view.language().key().to_string().into(),
        );
    }
    if settings.view.start_view() != StartView::default() {
        view.insert(
            "start".into(),
            settings.view.start_view().key().to_string().into(),
        );
    }
    if settings.view.sidebar {
        view.insert("sidebar".into(), true.into());
    }
    if !view.is_empty() {
        root.insert("view".into(), toml::Value::Table(view));
    }
    let feed_defaults = FeedSettings::default();
    let mut feeds = toml::Table::new();
    let f = &settings.feeds;
    for (key, value, default) in [
        ("interval_min", f.interval_min, feed_defaults.interval_min),
        (
            "first_read_days",
            f.first_read_days,
            feed_defaults.first_read_days,
        ),
        ("keep_days", f.keep_days, feed_defaults.keep_days),
    ] {
        if value != default {
            feeds.insert(key.into(), i64::from(value).into());
        }
    }
    if !feeds.is_empty() {
        root.insert("feeds".into(), toml::Value::Table(feeds));
    }
    if let Some(ask) = settings.ask.to_toml() {
        root.insert("ask".into(), ask);
    }
    if let Some(mix) = settings.mix.to_toml() {
        root.insert("mix".into(), mix);
    }
    if let Some(github) = settings.github.to_toml() {
        root.insert("github".into(), github);
    }
    if !settings.status.show {
        let mut status = toml::Table::new();
        status.insert("show".into(), false.into());
        root.insert("status".into(), toml::Value::Table(status));
    }
    if !settings.dev.show {
        let mut dev = toml::Table::new();
        dev.insert("show".into(), false.into());
        root.insert("dev".into(), toml::Value::Table(dev));
    }
    let mut ticker = toml::Table::new();
    if settings.ticker.interval_min != DEFAULT_TICKER_MIN {
        ticker.insert(
            "interval_min".into(),
            i64::from(settings.ticker.interval_min).into(),
        );
    }
    let words = crate::ticker::clean_words(&settings.ticker.watch);
    if !words.is_empty() {
        ticker.insert(
            "watch".into(),
            toml::Value::Array(words.into_iter().map(Into::into).collect()),
        );
    }
    if !ticker.is_empty() {
        root.insert("ticker".into(), toml::Value::Table(ticker));
    }
    if let Some(notify) = settings.notify.to_toml() {
        root.insert("notify".into(), notify);
    }
    let mut sync = toml::Table::new();
    if !settings.sync.folder.is_empty() {
        sync.insert("folder".into(), settings.sync.folder.clone().into());
    }
    if !settings.sync.device.is_empty() {
        sync.insert("device".into(), settings.sync.device.clone().into());
    }
    if !sync.is_empty() {
        root.insert("sync".into(), toml::Value::Table(sync));
    }
    if root.is_empty() {
        return String::new();
    }
    toml::to_string(&root).unwrap_or_default()
}

/// Settings from TOML text, checked like a file of their own (the sync
/// folder's `einstellungen.toml`).
pub fn parse(text: &str) -> Result<Settings, String> {
    toml::from_str(text)
        .map(|s: Settings| s.sanitized())
        .map_err(|e| e.message().to_string())
}

impl Settings {
    /// Values a hand-edited file may have wrong, brought back in range.
    fn sanitized(mut self) -> Self {
        let ai = &mut self.ai;
        ai.language = ai.language.trim().to_string();
        ai.products = AiSettings::parse_products(&ai.products.join("\n"));
        ai.keywords = AiSettings::parse_products(&ai.keywords.join("\n"));
        ai.companies = AiSettings::parse_products(&ai.companies.join("\n"));
        if !ai.budget_chf.is_finite() || ai.budget_chf < 0.0 {
            ai.budget_chf = DEFAULT_BUDGET_CHF;
        }
        ai.budget_chf = ai.budget_chf.min(MAX_BUDGET_CHF);
        let provider = ai.provider();
        ai.set_provider(provider);
        let model = ai.codex_model.clone();
        ai.set_codex_model(&model);
        ai.set_tone(ai.tone());
        ai.set_depth(ai.depth());
        let wish = ai.wish.clone();
        ai.set_wish(&wish);
        // Through `set_category_all`: defaults and unknown styles drop out,
        // „Worauf achten“ gets its limits.
        let entries: Vec<(String, Style, String, bool)> = ai
            .categories
            .keys()
            .map(|name| (name.clone(), ai.style(name), ai.focus(name), ai.fold(name)))
            .collect();
        ai.categories.clear();
        for (name, style, focus, fold) in entries {
            ai.set_category_all(&name, style, &focus, fold);
        }
        self.mix = std::mem::take(&mut self.mix).sanitized();
        let view = Appearance::from_key(&self.view.theme);
        self.view.set_appearance(view);
        let language = LanguageChoice::from_key(&self.view.language);
        self.view.set_language(language);
        let f = &mut self.feeds;
        f.interval_min = f.interval_min.clamp(MIN_INTERVAL_MIN, MAX_INTERVAL_MIN);
        f.first_read_days = f.first_read_days.min(MAX_DAYS);
        f.keep_days = f.keep_days.min(MAX_DAYS);
        self.ask = self.ask.sanitized();
        let github = self.github.period();
        self.github.set_period(github);
        let platforms = self.github.platforms();
        self.github.set_platforms(&platforms);
        self.sync.device = crate::sync::clean_device(&self.sync.device);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_nur_abweichungen() {
        let mut settings = Settings::default();
        assert!(settings.update.auto, "Standard: automatisch");
        assert_eq!(to_toml(&settings), "");
        settings.update.auto = false;
        let text = to_toml(&settings);
        assert_eq!(text.trim(), "[update]\nauto = false");
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back, settings);
        let pre: Settings = toml::from_str("[update]\nprerelease = true").unwrap();
        assert!(pre.update.auto && pre.update.prerelease);
    }

    #[test]
    fn ohne_datei_die_vorgaben() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_file(dir.path());
        let s = load(&path).unwrap();
        assert_eq!(s, Settings::default());
        assert_eq!(s.ai.budget_chf, 5.0);
        assert!(s.ai.is_german());
        // Speichern ohne Abweichung legt keine Datei an.
        save(&path, &s).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn nur_abweichungen_werden_gespeichert() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_file(dir.path());
        let mut s = Settings::default();
        s.ai.products = vec!["Exchange".into(), "Intune".into()];
        s.ai.budget_chf = 2.5;
        save(&path, &s).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[ai]"), "{text}");
        assert!(text.contains("products"), "{text}");
        assert!(text.contains("budget_chf = 2.5"), "{text}");
        assert!(
            !text.contains("language"),
            "Vorgabe bleibt draussen: {text}"
        );
        assert!(!text.contains("priorities"), "{text}");
        assert_eq!(load(&path).unwrap(), s);
        // Startansicht und Seitenleiste (Etappe 9): nur wenn abweichend.
        assert!(
            !text.contains("start") && !text.contains("sidebar"),
            "{text}"
        );
        s.view.set_start_view(StartView::Focus);
        s.view.sidebar = true;
        save(&path, &s).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("start = \"focus\""), "{text}");
        assert!(text.contains("sidebar = true"), "{text}");
        assert_eq!(load(&path).unwrap(), s);
        s.view.set_start_view(StartView::Wall);
        assert_eq!(s.view.start, "", "Wand ist die Vorgabe");
        // Zurück auf die Vorgaben: Datei weg.
        save(&path, &Settings::default()).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn bereiche_von_stoebern_ausblenden() {
        use crate::github::browse::Area;
        let dir = tempfile::tempdir().unwrap();
        let path = settings_file(dir.path());
        let mut s = Settings::default();
        assert_eq!(s.github.areas(), Area::ALL.to_vec());
        s.github.set_area_shown(Area::Apps, false);
        s.github.set_area_shown(Area::Agents, false);
        s.github.set_area_shown(Area::Agents, false);
        assert_eq!(s.github.hidden_areas, ["agents", "apps"]);
        assert!(!s.github.areas().contains(&Area::Apps));
        save(&path, &s).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("hidden_areas = [\"agents\", \"apps\"]"),
            "{text}"
        );
        assert_eq!(load(&path).unwrap(), s);
        s.github.set_area_shown(Area::Apps, true);
        s.github.set_area_shown(Area::Agents, true);
        assert!(s.github.hidden_areas.is_empty());
        // Unbekannte Namen von Hand zählen nicht.
        let mut odd = Settings::default();
        odd.github.hidden_areas = vec!["spiele".into()];
        assert_eq!(odd.github.areas(), Area::ALL.to_vec());
    }

    #[test]
    fn kaputte_datei_ist_ein_fehler_und_bleibt() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_file(dir.path());
        std::fs::write(&path, "[ai\nbudget = ").unwrap();
        let err = load(&path).unwrap_err();
        assert!(err.contains("fehlerhaft"), "{err}");
        assert!(path.exists());
    }

    #[test]
    fn werte_von_hand_werden_geprueft() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_file(dir.path());
        std::fs::write(
            &path,
            "[ai]\nlanguage = \"  \"\nbudget_chf = -3.0\nproducts = [\" Exchange \", \"exchange\", \"\"]\nunbekannt = 1\n",
        )
        .unwrap();
        let s = load(&path).unwrap();
        assert_eq!(s.ai.language, "", "leer: wie die Oberfläche");
        assert_eq!(s.ai.budget_chf, 5.0);
        assert_eq!(s.ai.products, ["Exchange"]);
    }

    #[test]
    fn art_und_worauf_achten_pro_kategorie() {
        let mut ai = AiSettings::default();
        // Vorgaben: Security und Microsoft = Sicherheit, KI und neue = News.
        assert_eq!(ai.style("Security"), Style::Security);
        assert_eq!(ai.style("Microsoft"), Style::Security);
        assert_eq!(ai.style("KI"), Style::News);
        assert_eq!(ai.style("Eigene"), Style::News);
        assert_eq!(ai.focus("KI"), AI_FOCUS);
        assert_eq!(ai.focus("Security"), "");
        // Nur Abweichungen werden gemerkt.
        ai.set_category("KI", Style::News, AI_FOCUS);
        ai.set_category("Security", Style::Security, "  ");
        assert!(ai.categories.is_empty());
        ai.set_category("KI", Style::Security, "Nur\nModelle  ");
        ai.set_category("Security", Style::Security, "Fortinet zuerst");
        assert_eq!(ai.style("KI"), Style::Security);
        assert_eq!(ai.focus("KI"), "Nur Modelle");
        assert_eq!(ai.focus("Security"), "Fortinet zuerst");
        // Leer statt Vorgabe ist eine Abweichung.
        ai.set_category("KI", Style::News, "");
        assert_eq!(ai.focus("KI"), "");
        assert_eq!(ai.categories["KI"].style, None);
        // Länge begrenzt.
        ai.set_category("Eigene", Style::News, &"x".repeat(MAX_FOCUS_CHARS + 50));
        assert_eq!(ai.focus("Eigene").chars().count(), MAX_FOCUS_CHARS);

        let dir = tempfile::tempdir().unwrap();
        let path = settings_file(dir.path());
        let s = Settings {
            ai,
            ..Default::default()
        };
        save(&path, &s).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[ai.categories.KI]"), "{text}");
        assert!(text.contains("focus = \"\""), "{text}");
        assert!(text.contains("[ai.categories.Security]"), "{text}");
        assert!(!text.contains("style = \"security\""), "Vorgabe: {text}");
        assert_eq!(load(&path).unwrap(), s);
    }

    #[test]
    fn kategorien_von_hand_werden_geprueft() {
        let dir = tempfile::tempdir().unwrap();
        let path = settings_file(dir.path());
        std::fs::write(
            &path,
            "[ai.categories.KI]\nstyle = \"wetter\"\n\n[ai.categories.Security]\nstyle = \"news\"\n\n[ai.categories.Leer]\nstyle = \"news\"\n",
        )
        .unwrap();
        let s = load(&path).unwrap();
        assert_eq!(s.ai.style("KI"), Style::News, "unbekannt = Vorgabe");
        assert_eq!(s.ai.style("Security"), Style::News);
        assert!(!s.ai.categories.contains_key("KI"));
        assert!(
            !s.ai.categories.contains_key("Leer"),
            "News ist dort Vorgabe"
        );
        assert_eq!(Style::from_key("news"), Some(Style::News));
        assert_eq!(Style::News.label(), "News");
    }

    #[test]
    fn theme_abruf_aufbewahrung_nur_abweichungen() {
        let mut s = Settings::default();
        assert_eq!(s.view.appearance(), Appearance::System);
        assert_eq!(s.feeds.interval_min, 5);
        assert_eq!(s.feeds.first_read_days, 3);
        assert_eq!(s.feeds.keep_days, 60);
        assert_eq!(to_toml(&s), "");
        s.view.set_appearance(Appearance::Light);
        s.feeds.keep_days = 0;
        s.ai.keywords = vec!["Log4j".into()];
        let text = to_toml(&s);
        assert!(text.contains("[view]\ntheme = \"light\""), "{text}");
        assert!(text.contains("[feeds]\nkeep_days = 0"), "{text}");
        assert!(!text.contains("interval_min"), "{text}");
        assert!(text.contains("keywords = [\"Log4j\"]"), "{text}");
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back, s);
        s.view.set_appearance(Appearance::System);
        assert!(!to_toml(&s).contains("[view]"));
        // Von Hand: ausserhalb des Bereichs und unbekanntes Theme.
        let dir = tempfile::tempdir().unwrap();
        let path = settings_file(dir.path());
        std::fs::write(
            &path,
            "[view]\ntheme = \"lila\"\n[feeds]\ninterval_min = 1\nkeep_days = 99999\n",
        )
        .unwrap();
        let s = load(&path).unwrap();
        assert_eq!(s.view.appearance(), Appearance::System);
        assert_eq!(s.feeds.interval_min, MIN_INTERVAL_MIN);
        assert_eq!(s.feeds.keep_days, MAX_DAYS);
        assert_eq!(FeedSettings::parse_interval("30"), Some(30));
        assert_eq!(FeedSettings::parse_interval("2"), None);
        assert_eq!(FeedSettings::parse_days("0"), Some(0));
        assert_eq!(FeedSettings::parse_days("60 Tage"), Some(60));
        assert_eq!(FeedSettings::parse_days("x"), None);
        let rules = FeedSettings::default().rules(1_000_000);
        assert_eq!(rules.read_before_on_first, 1_000_000 - 3 * 86_400);
        assert_eq!(rules.skip_before, Some(1_000_000 - 60 * 86_400));
        // 0: nichts gelesen, nichts übersprungen.
        let none = FeedSettings {
            first_read_days: 0,
            keep_days: 0,
            ..Default::default()
        }
        .rules(1_000_000);
        assert_eq!(none.read_before_on_first, i64::MIN);
        assert_eq!(none.skip_before, None);
    }

    #[test]
    fn einklappen_und_umbenennen_behalten_die_merkmale() {
        let mut ai = AiSettings::default();
        assert!(!ai.fold("Hersteller"));
        ai.set_fold("Hersteller", true);
        ai.set_category("Hersteller", Style::Security, "Cisco zuerst");
        assert!(ai.fold("Hersteller"), "Art setzen lässt fold stehen");
        assert_eq!(ai.style("Hersteller"), Style::Security);
        // Security umbenennen: bleibt Sicherheit (jetzt als Abweichung).
        ai.rename_category("Security", "Meldungen");
        assert_eq!(ai.style("Meldungen"), Style::Security);
        assert_eq!(
            ai.categories["Meldungen"].style.as_deref(),
            Some("security")
        );
        ai.rename_category("Hersteller", "Anbieter");
        assert!(ai.fold("Anbieter"));
        assert_eq!(ai.focus("Anbieter"), "Cisco zuerst");
        assert!(!ai.categories.contains_key("Hersteller"));
        ai.set_fold("Anbieter", false);
        assert!(!ai.fold("Anbieter"));
        ai.remove_category("Anbieter");
        assert!(!ai.categories.contains_key("Anbieter"));
        let text = to_toml(&Settings {
            ai: {
                let mut a = AiSettings::default();
                a.set_fold("X", true);
                a
            },
            ..Default::default()
        });
        assert!(text.contains("fold = true"), "{text}");
        // Stichwörter und Produkte zusammen, ohne Doppelte.
        let ai = AiSettings {
            products: vec!["Exchange".into()],
            keywords: vec!["exchange".into(), "Log4j".into()],
            ..AiSettings::default()
        };
        assert_eq!(ai.watch_list().products, ["Exchange", "Log4j"]);
        // Firmen (Etappe 20): eigene Liste, gespeichert nur wenn gesetzt.
        let mut s = Settings::default();
        assert!(!to_toml(&s).contains("companies"));
        s.ai.companies = vec!["Contoso".into(), "  ".into(), "contoso".into()];
        let back: Settings = toml::from_str(&to_toml(&s)).unwrap();
        assert_eq!(back.sanitized().ai.companies, ["Contoso"]);
        assert_eq!(s.ai.watch_list().companies.len(), 3);
    }

    #[test]
    fn produkte_und_budget_aus_eingaben() {
        assert_eq!(
            AiSettings::parse_products("Exchange Hybrid\n- Intune\n\n• Entra ID, Fortinet;intune"),
            ["Exchange Hybrid", "Intune", "Entra ID", "Fortinet"]
        );
        assert_eq!(AiSettings::parse_budget("5"), Some(5.0));
        assert_eq!(AiSettings::parse_budget("2,50"), Some(2.5));
        assert_eq!(AiSettings::parse_budget("Fr. 3"), Some(3.0));
        assert_eq!(AiSettings::parse_budget("0"), Some(0.0));
        assert_eq!(AiSettings::parse_budget("-1"), None);
        assert_eq!(AiSettings::parse_budget("500"), None);
        assert_eq!(AiSettings::parse_budget("viel"), None);
        let english = AiSettings {
            language: "English".into(),
            ..AiSettings::default()
        };
        assert!(!english.is_german());
    }

    #[test]
    fn anbieter_und_codex_modell() {
        let mut s = Settings::default();
        assert_eq!(s.ai.provider(), AiProvider::Claude);
        assert_eq!(s.ai.codex_model(), DEFAULT_CODEX_MODEL);
        s.ai.set_provider(AiProvider::Codex);
        s.ai.set_codex_model("gpt-6.2-sol");
        let text = to_toml(&s);
        assert!(text.contains("provider = \"codex\""), "{text}");
        assert!(text.contains("codex_model = \"gpt-6.2-sol\""), "{text}");
        assert_eq!(parse(&text).unwrap(), s);
        // Vorgaben stehen nicht in der Datei.
        s.ai.set_provider(AiProvider::Claude);
        s.ai.set_codex_model(DEFAULT_CODEX_MODEL);
        assert_eq!(to_toml(&s), "");
        // Von Hand Falsches: unbekannter Anbieter = Claude, kaputtes Modell = Vorgabe.
        let s = parse("[ai]\nprovider = \"jev\"\ncodex_model = \"gpt 6; rm -rf\"\n").unwrap();
        assert_eq!(s.ai.provider(), AiProvider::Claude);
        assert_eq!(s.ai.codex_model, "");
        assert_eq!(s.ai.codex_model(), DEFAULT_CODEX_MODEL);
        assert_eq!(clean_model(" gpt-6-luna "), "gpt-6-luna");
        assert_eq!(clean_model(&"x".repeat(65)), "");
    }
}
