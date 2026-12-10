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
//! defaults ([`Style::default_for`], [`default_focus`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::topic::{self, Topic};

/// Default target language of the AI.
pub const DEFAULT_LANGUAGE: &str = "Deutsch";
/// Default monthly budget for the AI, in Swiss francs.
pub const DEFAULT_BUDGET_CHF: f64 = 5.0;
/// Highest budget the settings accept (a typo like 500 should not pass).
pub const MAX_BUDGET_CHF: f64 = 100.0;

/// Longest „Worauf achten“ per category (it goes into every request).
pub const MAX_FOCUS_CHARS: usize = 400;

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

    /// German name for the interface and the AI.
    pub fn label(self) -> &'static str {
        match self {
            Style::Security => "Sicherheit",
            Style::News => "News",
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
}

/// Everything Brisa remembers between starts (besides the database).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub ai: AiSettings,
    pub update: UpdateSettings,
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
    /// Language of titles, reasons and summaries („Deutsch“).
    pub language: String,
    /// „Was ich einsetze“: one product per entry.
    pub products: Vec<String>,
    /// „Was für mich brisant ist“: free text.
    pub priorities: String,
    /// Monthly budget in Swiss francs; used up → no more requests.
    pub budget_chf: f64,
    /// Per category by its name: style and „Worauf achten“, only where they
    /// differ from the defaults.
    pub categories: BTreeMap<String, CategoryAi>,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            language: DEFAULT_LANGUAGE.into(),
            products: Vec::new(),
            priorities: String::new(),
            budget_chf: DEFAULT_BUDGET_CHF,
            categories: BTreeMap::new(),
        }
    }
}

impl AiSettings {
    /// The target language is German: German sources keep their title.
    pub fn is_german(&self) -> bool {
        let l = self.language.trim().to_lowercase();
        l.is_empty() || l.starts_with("deutsch") || l.starts_with("german") || l == "de"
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

    /// Sets style and „Worauf achten“ of `category`; keeps only what
    /// differs from the defaults.
    pub fn set_category(&mut self, category: &str, style: Style, focus: &str) {
        let focus = clean_focus(focus);
        let entry = CategoryAi {
            style: (style != Style::default_for(category)).then(|| style.key().to_string()),
            focus: (focus != default_focus(category)).then_some(focus),
        };
        if entry == CategoryAi::default() {
            self.categories.remove(category);
        } else {
            self.categories.insert(category.to_string(), entry);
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
            .map_err(|e| format!("{} ist fehlerhaft: {}", path.display(), e.message())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(format!("{} nicht lesbar: {e}", path.display())),
    }
}

/// Writes the settings: only the values that differ from the defaults.
/// Without any, the file is removed.
pub fn save(path: &Path, settings: &Settings) -> Result<(), String> {
    let text = to_toml(settings);
    if text.trim().is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{} nicht löschbar: {e}", path.display()))
            }
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    // Write next to it first: a crash never leaves half a file.
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{} nicht schreibbar: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{} nicht schreibbar: {e}", path.display()))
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
    if ai.priorities != defaults.priorities {
        table.insert("priorities".into(), ai.priorities.clone().into());
    }
    if ai.budget_chf != defaults.budget_chf {
        table.insert("budget_chf".into(), ai.budget_chf.into());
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
    if root.is_empty() {
        return String::new();
    }
    toml::to_string(&root).unwrap_or_default()
}

impl Settings {
    /// Values a hand-edited file may have wrong, brought back in range.
    fn sanitized(mut self) -> Self {
        let ai = &mut self.ai;
        if ai.language.trim().is_empty() {
            ai.language = DEFAULT_LANGUAGE.into();
        }
        ai.products = AiSettings::parse_products(&ai.products.join("\n"));
        if !ai.budget_chf.is_finite() || ai.budget_chf < 0.0 {
            ai.budget_chf = DEFAULT_BUDGET_CHF;
        }
        ai.budget_chf = ai.budget_chf.min(MAX_BUDGET_CHF);
        // Through `set_category`: defaults and unknown styles drop out,
        // „Worauf achten“ gets its limits.
        let entries: Vec<(String, Style, String)> = ai
            .categories
            .keys()
            .map(|name| (name.clone(), ai.style(name), ai.focus(name)))
            .collect();
        ai.categories.clear();
        for (name, style, focus) in entries {
            ai.set_category(&name, style, &focus);
        }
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
        // Zurück auf die Vorgaben: Datei weg.
        save(&path, &Settings::default()).unwrap();
        assert!(!path.exists());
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
        assert_eq!(s.ai.language, "Deutsch");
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
}
