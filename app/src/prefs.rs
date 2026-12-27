//! The settings dialog (Ctrl+,) in five pages: „Allgemein“ (theme,
//! fetching, keeping, updates), „Mein Umfeld“ (products, companies, own keywords,
//! what is urgent), „KI“ (provider – Claude with key and budget, or the
//! ChatGPT subscription through Codex with its model –, language,
//! „Neu einstufen“),
//! „Kategorien“ (style, „Nur Betroffenes zeigen“, „Worauf achten“) and
//! „Weiterfragen“ (`prefs/ask_page.rs`).
//!
//! The key goes straight into the system keyring and is never shown again
//! (the field stays empty; a placeholder says one is saved). Everything
//! else lands in `settings.toml`, only where it differs from the defaults.
//! Nothing is saved before „Speichern“, except the key test, which only
//! tries the key.

use std::sync::Arc;

use crate::icons::Ph;
use brisa_core::ai::codex::{self as codex, LoginProblem};
use brisa_core::ai::{self, Access, AiProvider, work};
use brisa_core::db::Db;
use brisa_core::github::Level;
use brisa_core::secret;
use brisa_core::settings::{
    AiSettings, Appearance, Depth, FeedSettings, LanguageChoice, MAX_DAYS, MAX_INTERVAL_MIN,
    MIN_INTERVAL_MIN, Settings, StartView, Style, Tone, UpdateSettings,
};
use brisa_core::{t, tn};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use brisa_core::sync::Mode;

use crate::view::Brisa;

mod ask_page;

/// Where the user creates the key, loads credit and sets a spending limit.
pub const CONSOLE_URL: &str = "https://platform.claude.com/";
/// The same at DeepSeek.
pub const DEEPSEEK_URL: &str = "https://platform.deepseek.com/api_keys";

/// The pages of the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    /// „Radar“: what I use, what is critical for me, own keywords.
    Radar,
    Ai,
    Categories,
    Ask,
    /// Status and ticker (stage 26): the area, the ticker, watch words.
    Status,
    /// Notifications (stage 26): main switch, a threshold per kind.
    Notify,
    /// GitHub (stage 24): the area, the followed projects.
    Github,
    Sync,
}

impl Page {
    pub const ALL: [Page; 9] = [
        Page::General,
        Page::Radar,
        Page::Ai,
        Page::Categories,
        Page::Ask,
        Page::Status,
        Page::Notify,
        Page::Github,
        Page::Sync,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Page::General => t!("prefs.page_general"),
            Page::Radar => t!("prefs.page_radar"),
            Page::Ai => t!("prefs.page_ai"),
            Page::Categories => t!("prefs.page_categories"),
            Page::Ask => t!("prefs.page_ask"),
            Page::Status => t!("health.page"),
            Page::Notify => t!("notify.page"),
            Page::Github => t!("github.title"),
            Page::Sync => t!("prefs.page_sync"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Page::General => "allgemein",
            Page::Radar => "radar",
            Page::Ai => "ki",
            Page::Categories => "kategorien",
            Page::Ask => "weiterfragen",
            Page::Status => "status",
            Page::Notify => "benachrichtigungen",
            Page::Github => "github",
            Page::Sync => "sync",
        }
    }

    pub fn icon(self) -> Ph {
        match self {
            Page::General => Ph::SlidersHorizontal,
            Page::Radar => Ph::Target,
            Page::Ai => Ph::Sparkle,
            Page::Categories => Ph::SquaresFour,
            Page::Ask => Ph::ChatCircleDots,
            Page::Status => Ph::Pulse,
            Page::Notify => Ph::Bell,
            Page::Github => Ph::GithubLogo,
            Page::Sync => Ph::ArrowsClockwise,
        }
    }

    /// The privacy line stands under these pages (what goes to the AI).
    fn shows_privacy(self) -> bool {
        matches!(self, Page::Radar | Page::Ai | Page::Ask)
    }
}

/// The dialog's width (with the page list on the left).
pub const WIDTH: f32 = 820.;
/// The page area: this high when the window has room, never lower than
/// `BODY_MIN`.
const BODY_MAX: f32 = 560.;
const BODY_MIN: f32 = 180.;
/// What the dialog needs above and below the page area: its margins to
/// the window, title, footer and gaps (test
/// `tests/prefs.rs::passt_in_kleine_fenster`).
const CHROME: f32 = 170.;
/// Narrower windows get the pages as a row on top instead of a list on
/// the left.
const SIDEBAR_FROM: f32 = 760.;

/// The result of „Verbindung testen“.
#[derive(Clone, PartialEq)]
enum Test {
    None,
    Running,
    Ok,
    Failed(String),
}

/// The step before „Neu einstufen“: ask first, with the estimate.
#[derive(Clone, PartialEq)]
enum Rerate {
    None,
    /// `cost`: `None` with the subscription (Codex).
    Asking {
        articles: usize,
        cost: Option<f64>,
    },
    Done(usize),
}

/// One category in the settings.
struct CategoryRow {
    name: String,
    style: Style,
    /// „Nur Betroffenes zeigen“.
    fold: bool,
    focus: Entity<InputState>,
}

pub struct SettingsView {
    brisa: WeakEntity<Brisa>,
    page: Page,
    /// „GitHub-Bereich anzeigen“ (saved with the rest).
    github_show: bool,
    /// The areas „Stöbern“ shows (stage 25).
    github_areas: Vec<brisa_core::github::browse::Area>,
    /// „Projekt folgen“: an address of github.com.
    github_address: Entity<InputState>,
    github_error: Option<SharedString>,
    /// „Status-Bereich anzeigen“ (stage 26).
    status_show: bool,
    dev_show: bool,
    /// Minutes between two fetches of a ticker source (this device).
    ticker_min: u32,
    /// Watch words, one per line (synced).
    watch: Entity<TextareaState>,
    /// Notifications (this device).
    notify: brisa_core::notify::NotifySettings,
    /// The settings as they were: kept for categories not in the list.
    base: Settings,
    categories: Vec<CategoryRow>,
    appearance: Appearance,
    interval: Entity<InputState>,
    first_read: Entity<InputState>,
    keep: Entity<InputState>,
    key: Entity<InputState>,
    language: Entity<InputState>,
    products: Entity<TextareaState>,
    /// „Firmen, die mich betreffen“ (stage 20).
    companies: Entity<TextareaState>,
    keywords: Entity<TextareaState>,
    priorities: Entity<TextareaState>,
    budget: Entity<InputState>,
    /// The provider chosen in the dialog (saved with „Speichern“).
    provider: AiProvider,
    /// Codex: the model chosen, the models Codex lists, the sign-in as read
    /// when the dialog opened (or after a test), requests this month.
    codex_model: String,
    codex_models: Vec<codex::Model>,
    codex_login: Result<(), LoginProblem>,
    codex_home: Option<std::path::PathBuf>,
    codex_month: SharedString,
    /// What the server last refused (until a test goes through).
    codex_refused: Option<LoginProblem>,
    /// „Aufbereitung“: how the AI writes and how much (0.26).
    tone: Tone,
    depth: Depth,
    wish: Entity<InputState>,
    /// „Weiterfragen“.
    ask: ask_page::AskPage,
    /// „Automatisch aktualisieren“ (and the rest of `[update]` as it was).
    update: UpdateSettings,
    /// Version and what the updater can do (without Brisa: tests).
    update_line: SharedString,
    /// Redraws when Brisa changes (the update line, „Prüfe …“).
    _watch: Option<Subscription>,
    has_key: bool,
    /// No keyring on this system: why, and the key fields stay disabled.
    no_keyring: Option<SharedString>,
    test: Test,
    rerate: Rerate,
    error: Option<SharedString>,
    month: SharedString,
    scroll: ScrollHandle,
    /// The sync question was shown (scrolled to once).
    sync_asked: bool,
    /// The privacy line shows its whole text („mehr“).
    privacy_open: bool,
    _test_task: Option<Task<()>>,
}

impl Brisa {
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A folder with another device's data waits for an answer.
        let page = if self.sync.asking.is_some() {
            Page::Sync
        } else {
            Page::General
        };
        self.open_settings_at(page, false, window, cx);
    }

    /// The settings on `page`; `rerate`: with the question of „Neu
    /// einstufen“ open (palette).
    pub(crate) fn open_settings_at(
        &mut self,
        page: Page,
        rerate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let me = cx.entity();
        let brisa = me.downgrade();
        let settings = self.settings.clone();
        let has_key = self.ai.has_key;
        let no_keyring = self.ai.no_keyring.clone().map(SharedString::from);
        let month = self.month_line();
        let codex_month = self.codex_month_line();
        let codex_home = self.codex_home.clone();
        // Refused by the server although `auth.json` reads fine (an expired
        // renewal, an unwritable file): the page says so.
        let codex_refused = self
            .ai
            .codex_login
            .clone()
            .filter(|p| matches!(p, LoginProblem::Expired | LoginProblem::Unwritable(_)));
        let update_line = self.update_line();
        let names: Vec<String> = self.categories.iter().map(|c| c.name.clone()).collect();
        let view = cx.new(|cx| {
            let mut view = SettingsView::new(
                brisa, &settings, &names, has_key, no_keyring, month, window, cx,
            );
            view.update_line = update_line;
            view.codex_refused = codex_refused;
            view.set_codex_home(codex_home, codex_month);
            view._watch = Some(cx.observe(&me, |_, _, cx| cx.notify()));
            view.page = page;
            view
        });
        if rerate {
            view.update(cx, |v, cx| v.ask_rerate(cx));
        }
        #[cfg(feature = "screenshot")]
        if let Ok(key) = std::env::var("BRISA_SHOT_SETTINGS")
            && let Some(page) = Page::ALL.into_iter().find(|p| p.key() == key)
        {
            view.update(cx, |v, cx| v.show_page(page, cx));
        }
        #[cfg(feature = "screenshot")]
        if std::env::var_os("BRISA_SHOT_SETTINGS_END").is_some() {
            // Screenshot: the page scrolled to its end.
            view.update(cx, |v, _| {
                v.scroll.set_offset(gpui_kit::point(px(0.), px(-5000.)))
            });
        }
        #[cfg(feature = "screenshot")]
        if std::env::var_os("BRISA_SHOT_SYNC").is_some() {
            // Screenshot: the page „Sync“.
            view.update(cx, |v, cx| v.show_page(Page::Sync, cx));
        }
        #[cfg(feature = "screenshot")]
        if let Ok(name) = std::env::var("BRISA_SHOT_STYLE") {
            // Screenshot: this category switched to the other style.
            view.update(cx, |v, cx| {
                v.show_page(Page::Categories, cx);
                v.toggle_style(&name, cx)
            });
        }
        window.open_dialog(cx, move |dialog, _, _| {
            let save = view.clone();
            dialog
                .w(px(WIDTH))
                .title(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(Ph::GearSix).size(px(18.)))
                        .child(t!("prefs.title")),
                )
                .child(view.clone())
                .on_ok(move |_, window, cx| save.update(cx, |v, cx| v.save(window, cx)))
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|b| b.ghost().label(t!("prefs.cancel"))))
                        .child(
                            DialogAction::new().child(
                                div().debug_selector(|| "settings-save".into()).child(
                                    Button::new("settings-save")
                                        .primary()
                                        .label(t!("prefs.save")),
                                ),
                            ),
                        ),
                )
        });
    }

    /// „Bisher 0.42 Fr. diesen Monat“ (Claude and DeepSeek together).
    pub(crate) fn month_line(&self) -> SharedString {
        let cost = AiProvider::WITH_KEY
            .map(|p| self.month_usage(p).cost_chf)
            .iter()
            .sum();
        t!("prefs.month", cost = ai::francs(cost)).into()
    }

    /// „Bisher 42 Anfragen über das Abo diesen Monat“ (Codex).
    pub(crate) fn codex_month_line(&self) -> SharedString {
        let n = self.month_usage(AiProvider::Codex).requests;
        tn!("prefs.codex_month", n as usize).into()
    }

    fn month_usage(&self, provider: AiProvider) -> brisa_core::db::MonthUsage {
        self.db
            .as_ref()
            .and_then(|db| {
                db.month_usage(&ai::usage_month(provider, brisa_core::now()))
                    .ok()
            })
            .unwrap_or_default()
    }
}

impl SettingsView {
    #[allow(clippy::too_many_arguments)]
    fn new(
        brisa: WeakEntity<Brisa>,
        settings: &Settings,
        categories: &[String],
        has_key: bool,
        no_keyring: Option<SharedString>,
        month: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let ai = &settings.ai;
        let number = |value: u32, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(value.to_string()))
        };
        let interval = number(settings.feeds.interval_min, window, cx);
        let first_read = number(settings.feeds.first_read_days, window, cx);
        let keep = number(settings.feeds.keep_days, window, cx);
        let keywords = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(6, 6)
                .placeholder(t!("prefs.keywords_example"))
                .default_value(ai.keywords.join("\n"))
        });
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(key_placeholder(has_key, ai.provider()))
        });
        let language = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(ai.language.clone())
                .placeholder(target_language_placeholder())
        });
        let products = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(6, 6)
                .placeholder(t!("prefs.products_example"))
                .default_value(ai.products.join("\n"))
        });
        let companies = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 4)
                .placeholder(t!("prefs.companies_example"))
                .default_value(ai.companies.join("\n"))
        });
        let priorities = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(5, 5)
                .placeholder(t!("prefs.priorities_example"))
                .default_value(ai.priorities.clone())
        });
        let budget =
            cx.new(|cx| InputState::new(window, cx).default_value(format_budget(ai.budget_chf)));
        let wish = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(ai.wish.clone())
                .placeholder(t!("prefs.wish_example"))
        });
        let categories = categories
            .iter()
            .map(|name| CategoryRow {
                name: name.clone(),
                style: ai.style(name),
                fold: ai.fold(name),
                focus: cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(ai.focus(name))
                        .placeholder(t!("prefs.focus"))
                }),
            })
            .collect();
        let ask = ask_page::AskPage::new(&settings.ask, window, cx);
        let github_address =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("github.address_placeholder")));
        let watch = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 4)
                .placeholder(t!("health.watch_example"))
                .default_value(settings.ticker.watch.join("\n"))
        });
        Self {
            status_show: settings.status.show,
            dev_show: settings.dev.show,
            ticker_min: settings.ticker.minutes(),
            watch,
            notify: settings.notify.clone(),
            brisa,
            page: Page::General,
            github_show: settings.github.show,
            github_areas: settings.github.areas(),
            github_address,
            github_error: None,
            base: settings.clone(),
            categories,
            appearance: settings.view.appearance(),
            interval,
            first_read,
            keep,
            key,
            language,
            products,
            companies,
            keywords,
            priorities,
            budget,
            provider: ai.provider(),
            codex_model: ai.codex_model(),
            codex_models: Vec::new(),
            codex_login: Err(LoginProblem::Missing),
            codex_home: None,
            codex_month: SharedString::default(),
            codex_refused: None,
            tone: ai.tone(),
            depth: ai.depth(),
            wish,
            ask,
            update: settings.update.clone(),
            update_line: SharedString::default(),
            _watch: None,
            has_key,
            no_keyring,
            test: Test::None,
            rerate: Rerate::None,
            error: None,
            month,
            scroll: ScrollHandle::new(),
            sync_asked: false,
            privacy_open: false,
            _test_task: None,
        }
    }

    /// Where Codex keeps its sign-in: read it and the model list now.
    pub(crate) fn set_codex_home(&mut self, home: Option<std::path::PathBuf>, month: SharedString) {
        self.codex_models = match &home {
            Some(h) => codex::models(h, &self.codex_model),
            None => vec![codex::Model {
                slug: self.codex_model.clone(),
                name: self.codex_model.clone(),
            }],
        };
        self.codex_login = match &home {
            Some(h) => codex::auth::login_state(h)
                .and_then(|()| self.codex_refused.clone().map_or(Ok(()), Err)),
            None => Err(LoginProblem::Missing),
        };
        self.codex_home = home;
        self.codex_month = month;
    }

    fn set_provider(&mut self, provider: AiProvider, window: &mut Window, cx: &mut Context<Self>) {
        if self.provider != provider {
            self.provider = provider;
            self.test = Test::None;
            self.rerate = Rerate::None;
            if provider.has_key() {
                // Each provider has its own key; a typed one belonged to
                // the other.
                self.has_key = self.no_keyring.is_none()
                    && self
                        .brisa
                        .read_with(cx, |b, _| b.ai_parts())
                        .is_ok_and(|p| matches!(p.keys.get(provider), Ok(Some(_))));
                let hint = key_placeholder(self.has_key, provider);
                self.key.update(cx, |k, cx| {
                    k.set_value("", window, cx);
                    k.set_placeholder(hint, window, cx);
                });
            }
            if provider == AiProvider::Codex {
                // Maybe signed in since the dialog opened.
                let (home, month) = (self.codex_home.clone(), self.codex_month.clone());
                self.set_codex_home(home, month);
            }
            cx.notify();
        }
    }

    fn set_codex_model(&mut self, model: &str, cx: &mut Context<Self>) {
        self.codex_model = model.to_string();
        self.test = Test::None;
        cx.notify();
    }

    pub(crate) fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    /// Switches a category to the other style (screenshots).
    #[cfg(feature = "screenshot")]
    pub(crate) fn toggle_style(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(row) = self.categories.iter_mut().find(|r| r.name == name) {
            row.style = match row.style {
                Style::Security => Style::News,
                Style::News => Style::Security,
            };
            cx.notify();
        }
    }

    fn set_style(&mut self, ix: usize, style: Style, cx: &mut Context<Self>) {
        if let Some(row) = self.categories.get_mut(ix) {
            row.style = style;
            cx.notify();
        }
    }

    fn set_fold(&mut self, ix: usize, fold: bool, cx: &mut Context<Self>) {
        if let Some(row) = self.categories.get_mut(ix) {
            row.fold = fold;
            cx.notify();
        }
    }

    /// Categories whose style differs from the saved one.
    fn changed_styles(&self) -> Vec<&CategoryRow> {
        self.categories
            .iter()
            .filter(|r| r.style != self.base.ai.style(&r.name))
            .collect()
    }

    /// The settings as typed; `Err` names the first wrong field (and the
    /// dialog shows its page).
    fn read(&self, cx: &App) -> Result<Settings, (Page, String)> {
        let text = |s: &Entity<InputState>| s.read(cx).value().to_string();
        let interval = FeedSettings::parse_interval(&text(&self.interval)).ok_or((
            Page::General,
            t!(
                "prefs.bad_interval",
                min = MIN_INTERVAL_MIN,
                max = MAX_INTERVAL_MIN
            ),
        ))?;
        let days = |s: &Entity<InputState>, what: &str| {
            FeedSettings::parse_days(&text(s)).ok_or((
                Page::General,
                t!("prefs.bad_days", what = what, max = MAX_DAYS),
            ))
        };
        let first_read_days = days(&self.first_read, t!("prefs.new_source"))?;
        let keep_days = days(&self.keep, t!("prefs.keep"))?;
        let language = text(&self.language).trim().to_string();
        let budget_chf = AiSettings::parse_budget(&text(&self.budget))
            .ok_or((Page::Ai, t!("prefs.bad_budget").to_string()))?;
        let mut ai = AiSettings {
            language,
            products: AiSettings::parse_products(&self.products.read(cx).value()),
            companies: AiSettings::parse_products(&self.companies.read(cx).value()),
            keywords: AiSettings::parse_products(&self.keywords.read(cx).value()),
            priorities: self.priorities.read(cx).value().trim().to_string(),
            budget_chf,
            categories: self.base.ai.categories.clone(),
            ..self.base.ai.clone()
        };
        ai.set_provider(self.provider);
        ai.set_codex_model(&self.codex_model);
        ai.set_tone(self.tone);
        ai.set_depth(self.depth);
        ai.set_wish(&self.wish.read(cx).value());
        for row in &self.categories {
            ai.set_category(&row.name, row.style, &row.focus.read(cx).value());
            ai.set_fold(&row.name, row.fold);
        }
        let mut settings = self.base.clone();
        settings.ai = ai;
        settings.ask = self.ask.read(cx).map_err(|e| (Page::Ask, e))?;
        settings.update = self.update.clone();
        settings.github.show = self.github_show;
        settings.status.show = self.status_show;
        settings.dev.show = self.dev_show;
        settings.ticker.interval_min = self.ticker_min;
        settings.ticker.watch = brisa_core::ticker::clean_words(&AiSettings::parse_products(
            &self.watch.read(cx).value(),
        ));
        settings.notify = self.notify.clone();
        for area in brisa_core::github::browse::Area::ALL {
            settings
                .github
                .set_area_shown(area, self.github_areas.contains(&area));
        }
        settings.view.set_appearance(self.appearance);
        settings.feeds = FeedSettings {
            interval_min: interval,
            first_read_days,
            keep_days,
        };
        Ok(settings)
    }

    /// The typed key, checked; `Ok(None)` if the field is empty.
    fn typed_key(&self, cx: &App) -> Result<Option<String>, String> {
        if self.no_keyring.is_some() || !self.provider.has_key() {
            return Ok(None);
        }
        let typed = self.key.read(cx).value().to_string();
        if typed.trim().is_empty() {
            return Ok(None);
        }
        secret::check_key(self.provider, &typed)
            .map(Some)
            .map_err(|e| t!("prefs.bad_key", error = e))
    }

    /// „Speichern“: `true` closes the dialog.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let result = self.read(cx).and_then(|settings| {
            let key = self.typed_key(cx).map_err(|e| (Page::Ai, e))?;
            Ok((settings, key))
        });
        let (settings, key) = match result {
            Ok(v) => v,
            Err((page, e)) => {
                self.page = page;
                self.error = Some(e.into());
                cx.notify();
                return false;
            }
        };
        let appearance = settings.view.appearance();
        let saved = self
            .brisa
            .update(cx, |brisa, cx| brisa.apply_settings(settings, key, cx));
        crate::theme::apply(appearance, window, cx);
        match saved {
            Ok(Ok(())) => {
                // The keys (j/k/a, Ctrl+,) work again without a click.
                if let Ok(focus) = self.brisa.read_with(cx, |b, _| b.focus.clone()) {
                    window.defer(cx, move |window, cx| window.focus(&focus, cx));
                }
                true
            }
            Ok(Err(e)) => {
                self.error = Some(e.into());
                cx.notify();
                false
            }
            Err(_) => true,
        }
    }

    /// „Verbindung testen“: with the typed key, else the saved one;
    /// Codex with its sign-in and the model chosen here.
    fn test_connection(&mut self, cx: &mut Context<Self>) {
        let typed = match self.typed_key(cx) {
            Ok(k) => k,
            Err(e) => {
                self.test = Test::Failed(e);
                cx.notify();
                return;
            }
        };
        let Ok(parts) = self.brisa.read_with(cx, |b, _| b.ai_parts()) else {
            return;
        };
        let (provider, model) = (self.provider, self.codex_model.clone());
        self.test = Test::Running;
        self.error = None;
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let access = match provider {
                AiProvider::Claude | AiProvider::DeepSeek => {
                    let key = match typed {
                        Some(k) => k,
                        None => match parts.keys.get(provider) {
                            Ok(Some(k)) => k,
                            Ok(None) => return Err(t!("prefs.no_key_saved").to_string()),
                            Err(e) => return Err(e),
                        },
                    };
                    Access::with_key(provider, key)
                }
                AiProvider::Codex => match parts.codex_home {
                    Some(home) => Access::Codex { home, model },
                    None => return Err(LoginProblem::Missing.describe()),
                },
            };
            let made = (parts.make)(&access)?;
            let db = Db::open(&parts.db_path)?;
            work::ping(&db, &*made, brisa_core::now()).map_err(|e| e.describe())
        });
        self._test_task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.test = match result {
                    Ok(()) => {
                        this.codex_refused = None;
                        Test::Ok
                    }
                    Err(e) => Test::Failed(e),
                };
                if this.provider == AiProvider::Codex {
                    // A renewal or a new sign-in shows at once.
                    let (home, month) = (this.codex_home.clone(), this.codex_month.clone());
                    this.set_codex_home(home, month);
                }
                cx.notify();
            });
        }));
    }

    fn remove_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = self
            .brisa
            .update(cx, |brisa, cx| brisa.remove_key(self.provider, cx))
            .unwrap_or(Ok(()));
        match result {
            Ok(()) => {
                self.has_key = false;
                self.test = Test::None;
                let provider = self.provider;
                self.key.update(cx, |k, cx| {
                    k.set_value("", window, cx);
                    k.set_placeholder(key_placeholder(false, provider), window, cx);
                });
            }
            Err(e) => self.error = Some(e.into()),
        }
        cx.notify();
    }

    /// „Sprache“ as chosen on this device.
    fn language_choice(&self, cx: &App) -> LanguageChoice {
        self.brisa
            .upgrade()
            .map(|b| b.read(cx).settings.view.language())
            .unwrap_or_else(|| self.base.view.language())
    }

    /// „Sprache“: applies at once (the whole window, this dialog too) and
    /// is saved at once, per device; „Abbrechen“ does not undo it.
    fn set_language(
        &mut self,
        choice: LanguageChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.base.view.set_language(choice);
        match self.brisa.upgrade() {
            Some(brisa) => brisa.update(cx, |b, cx| b.set_language(choice, window, cx)),
            None => brisa_core::i18n::set_lang(choice.resolve()),
        }
        self.relabel(window, cx);
    }

    /// After a language switch: the texts kept in fields and lines.
    pub(crate) fn relabel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hint = key_placeholder(self.has_key, self.provider);
        self.key
            .update(cx, |s, cx| s.set_placeholder(hint, window, cx));
        self.wish.update(cx, |s, cx| {
            s.set_placeholder(t!("prefs.wish_example"), window, cx)
        });
        self.language.update(cx, |s, cx| {
            s.set_placeholder(target_language_placeholder(), window, cx)
        });
        self.products.update(cx, |s, cx| {
            s.set_placeholder(t!("prefs.products_example"), window, cx)
        });
        self.companies.update(cx, |s, cx| {
            s.set_placeholder(t!("prefs.companies_example"), window, cx)
        });
        self.keywords.update(cx, |s, cx| {
            s.set_placeholder(t!("prefs.keywords_example"), window, cx)
        });
        self.priorities.update(cx, |s, cx| {
            s.set_placeholder(t!("prefs.priorities_example"), window, cx)
        });
        for row in &self.categories {
            row.focus
                .update(cx, |s, cx| s.set_placeholder(t!("prefs.focus"), window, cx));
        }
        self.ask.relabel(window, cx);
        if let Some(brisa) = self.brisa.upgrade() {
            let b = brisa.read(cx);
            self.month = b.month_line();
            self.codex_month = b.codex_month_line();
            self.update_line = b.update_line();
        }
        // Messages in the old language would only confuse.
        self.error = None;
        if matches!(self.test, Test::Failed(_)) {
            self.test = Test::None;
        }
        cx.notify();
    }

    pub(crate) fn ask_rerate(&mut self, cx: &mut Context<Self>) {
        let articles = self
            .brisa
            .read_with(cx, |b, _| b.rerate_count())
            .unwrap_or(0);
        self.rerate = Rerate::Asking {
            articles,
            cost: self
                .provider
                .has_key()
                .then(|| ai::estimate_chf(self.provider, articles, brisa_core::now())),
        };
        cx.notify();
    }

    fn rerate(&mut self, cx: &mut Context<Self>) {
        let done = self.brisa.update(cx, |b, cx| b.rerate(cx)).unwrap_or(Ok(0));
        match done {
            Ok(n) => self.rerate = Rerate::Done(n),
            Err(e) => self.error = Some(e.into()),
        }
        cx.notify();
    }
}

/// „nicht angemeldet …“ standing alone: „Nicht angemeldet …“.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The key field: says whether a key is saved.
fn key_placeholder(has_key: bool, provider: AiProvider) -> &'static str {
    match provider {
        _ if has_key => t!("prefs.key_saved"),
        AiProvider::DeepSeek => "sk-…",
        _ => "sk-ant-…",
    }
}

/// „Zielsprache“ left empty: the interface language.
fn target_language_placeholder() -> String {
    t!(
        "prefs.target_language_default",
        language = brisa_core::i18n::lang().name()
    )
}

fn format_budget(chf: f64) -> String {
    if chf.fract() == 0.0 {
        format!("{chf:.0}")
    } else {
        format!("{chf:.2}")
    }
}

/// One category: name, „Sicherheit“ | „News“, „Nur Betroffenes“,
/// „Worauf achten“.
fn category_row(ix: usize, row: &CategoryRow, cx: &mut Context<SettingsView>) -> Div {
    let toggle = |style: Style, cx: &mut Context<SettingsView>| {
        let active = row.style == style;
        let key = style.key();
        div()
            .debug_selector(move || format!("settings-style-{ix}-{key}"))
            .child(
                Button::new(SharedString::from(format!("settings-style-{ix}-{key}")))
                    .small()
                    .label(style.label())
                    .map(|b| if active { b.primary() } else { b.ghost() })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_style(ix, style, cx))),
            )
    };
    let color = crate::theme::category_color(ix, cx);
    div()
        .debug_selector(move || format!("settings-category-{ix}"))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_3()
        .gap_y_1p5()
        .child(
            div()
                .w(px(110.))
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .font_weight(FontWeight::SEMIBOLD)
                .child(div().flex_none().size(px(9.)).rounded_full().bg(color))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(row.name.clone()),
                ),
        )
        .child(
            segmented(cx)
                .flex_none()
                .child(toggle(Style::Security, cx))
                .child(toggle(Style::News, cx)),
        )
        .child(
            div()
                .flex_none()
                .debug_selector(move || format!("settings-fold-{ix}"))
                .child(
                    Switch::new(SharedString::from(format!("settings-fold-{ix}")))
                        .checked(row.fold)
                        .small()
                        .label(t!("prefs.fold"))
                        .tooltip(t!("prefs.fold_tip"))
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            this.set_fold(ix, *checked, cx)
                        })),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(200.))
                .child(Input::new(&row.focus).small()),
        )
}

// The settings' look, the same on every page: a group is a heading and
// a card; in the card one line per setting, the name left, the control
// right. Explanations sit behind (i), not on the page.

/// The heading of a group: symbol, title, (i) with an explanation.
fn section(icon: Ph, title: &'static str, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.muted_foreground)
        .child(
            div()
                .flex_none()
                .text_color(theme.primary)
                .child(Icon::new(icon).size(px(14.))),
        )
        .child(title.to_uppercase())
}

/// The (i) beside a name: the explanation as a tooltip.
fn info(id: impl Into<SharedString>, tip: impl Into<SharedString>) -> Button {
    Button::new(id.into())
        .ghost()
        .xsmall()
        .icon(Icon::new(Ph::Info))
        .tooltip(tip)
}

/// A group: heading (with an optional (i) and a badge right), then its
/// lines on one card, divided by thin rules.
#[derive(IntoElement)]
struct Group {
    icon: Ph,
    title: &'static str,
    tip: Option<(SharedString, SharedString)>,
    badge: Option<AnyElement>,
    lines: Vec<AnyElement>,
}

fn group(icon: Ph, title: &'static str) -> Group {
    Group {
        icon,
        title,
        tip: None,
        badge: None,
        lines: Vec::new(),
    }
}

impl Group {
    fn tip(mut self, id: &str, tip: impl Into<SharedString>) -> Self {
        self.tip = Some((format!("{id}-info").into(), tip.into()));
        self
    }

    fn badge(mut self, badge: impl IntoElement) -> Self {
        self.badge = Some(badge.into_any_element());
        self
    }

    fn line(mut self, line: impl IntoElement) -> Self {
        self.lines.push(line.into_any_element());
        self
    }

    fn lines(mut self, lines: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.lines
            .extend(lines.into_iter().map(IntoElement::into_any_element));
        self
    }
}

impl RenderOnce for Group {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(section(self.icon, self.title, cx))
                    .when_some(self.tip, |d, (id, tip)| d.child(info(id, tip)))
                    .child(div().flex_1())
                    .children(self.badge),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.group_box)
                    .children(self.lines.into_iter().enumerate().map(|(ix, line)| {
                        div()
                            .when(ix > 0, |d| d.border_t_1().border_color(theme.border))
                            .child(line)
                    })),
            )
    }
}

/// One setting on a card: name (and a short line under it) left, the
/// control right; wide things (text fields, lists) below, full width.
#[derive(IntoElement)]
struct Line {
    label: Option<SharedString>,
    sub: Option<AnyElement>,
    tip: Option<(SharedString, SharedString)>,
    control: Option<AnyElement>,
    below: Option<AnyElement>,
}

fn line(label: impl Into<SharedString>) -> Line {
    Line {
        label: Some(label.into()),
        sub: None,
        tip: None,
        control: None,
        below: None,
    }
}

/// A line without a name: only what is below.
fn bare(content: impl IntoElement) -> Line {
    Line {
        label: None,
        sub: None,
        tip: None,
        control: None,
        below: Some(content.into_any_element()),
    }
}

impl Line {
    fn sub(mut self, sub: impl IntoElement) -> Self {
        self.sub = Some(sub.into_any_element());
        self
    }

    fn tip(mut self, id: &str, tip: impl Into<SharedString>) -> Self {
        self.tip = Some((format!("{id}-info").into(), tip.into()));
        self
    }

    fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }

    fn below(mut self, below: impl IntoElement) -> Self {
        self.below = Some(below.into_any_element());
        self
    }
}

impl RenderOnce for Line {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let head = self.label.map(|label| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_x_4()
                .gap_y_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(150.))
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .child(div().min_w_0().child(label))
                                .when_some(self.tip, |d, (id, tip)| d.child(info(id, tip))),
                        )
                        .when_some(self.sub, |d, sub| {
                            d.child(div().min_w_0().text_xs().text_color(muted).child(sub))
                        }),
                )
                .children(
                    self.control
                        .map(|c| div().flex_none().max_w_full().child(c)),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .px_4()
            .py_3()
            .children(head)
            .children(self.below)
    }
}

/// Choices side by side in one frame (the active one filled).
fn segmented(cx: &App) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_0p5()
        .p_0p5()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
}

/// A short number field and its unit.
fn amount(input: &Entity<InputState>, unit: &'static str, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(px(72.)).child(Input::new(input).small()))
        .child(div().text_color(cx.theme().muted_foreground).child(unit))
}

/// A small label: where the words of a field go.
fn badge(icon: Ph, text: &'static str, color: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(color.opacity(0.12))
        .text_color(color)
        .text_xs()
        .child(Icon::new(icon).size(px(12.)))
        .child(text)
}

/// A button that does `f` in the main window.
fn on_brisa(
    cx: &Context<SettingsView>,
    f: fn(&mut Brisa, &mut Context<Brisa>),
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _: &ClickEvent, _, cx| {
        if let Some(brisa) = this.brisa.upgrade() {
            brisa.update(cx, f);
        }
    })
}

/// A note with an icon on a tinted ground.
fn note(selector: &'static str, icon: Ph, color: Hsla, text: impl IntoElement) -> Div {
    div()
        .debug_selector(move || selector.into())
        .flex()
        .gap_2()
        .p_3()
        .rounded_md()
        .bg(color.opacity(0.10))
        .text_xs()
        .child(
            div()
                .flex_none()
                .text_color(color)
                .child(Icon::new(icon).size(px(14.))),
        )
        .child(div().flex_1().min_w_0().child(text))
}

impl SettingsView {
    fn render_general(&mut self, cx: &mut Context<Self>) -> Div {
        let (update_line, can_check) = match self.brisa.upgrade() {
            Some(brisa) => {
                let b = brisa.read(cx);
                (b.update_line(), b.can_check_updates())
            }
            None => (self.update_line.clone(), false),
        };
        let appearance = segmented(cx).children(Appearance::ALL.map(|a| {
            let active = self.appearance == a;
            let key = a.key();
            div()
                .debug_selector(move || format!("settings-theme-{key}"))
                .child(
                    Button::new(SharedString::from(format!("settings-theme-{key}")))
                        .small()
                        .label(a.label())
                        .map(|b| if active { b.primary() } else { b.ghost() })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.appearance = a;
                            cx.notify();
                        })),
                )
        }));
        let start_now = self
            .brisa
            .upgrade()
            .map(|b| b.read(cx).view_mode)
            .unwrap_or_else(|| self.base.view.start_view());
        let start_view = segmented(cx).children(StartView::ALL.map(|view| {
            let active = start_now == view;
            let key = view.key();
            div()
                .debug_selector(move || format!("settings-view-{key}"))
                .child(
                    Button::new(SharedString::from(format!("settings-view-{key}")))
                        .small()
                        .label(view.label())
                        .map(|b| if active { b.primary() } else { b.ghost() })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // At once and per device, like the language.
                            this.base.view.set_start_view(view);
                            if let Some(brisa) = this.brisa.upgrade() {
                                brisa.update(cx, |b, cx| b.set_view(view, cx));
                            }
                            cx.notify();
                        })),
                )
        }));
        let current = self.language_choice(cx);
        let language = segmented(cx).children(LanguageChoice::ALL.map(|choice| {
            let active = current == choice;
            let key = match choice.key() {
                "" => "system",
                code => code,
            };
            div()
                .debug_selector(move || format!("settings-language-{key}"))
                .child(
                    Button::new(SharedString::from(format!("settings-language-{key}")))
                        .small()
                        .label(choice.label())
                        .map(|b| if active { b.primary() } else { b.ghost() })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.set_language(choice, window, cx)
                        })),
                )
        }));
        let update_button = div()
            .debug_selector(|| "settings-update-check".into())
            .child(
                Button::new("update-check")
                    .small()
                    .outline()
                    .label(t!("prefs.check_updates"))
                    .disabled(!can_check)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(brisa) = this.brisa.upgrade() {
                            brisa.update(cx, |b, cx| b.check_updates_now(cx));
                        }
                    })),
            );
        let auto = Switch::new("auto-update")
            .checked(self.update.auto)
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                this.update.auto = *checked;
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                group(Ph::Palette, t!("prefs.view"))
                    .line(
                        line(t!("prefs.language"))
                            .sub(t!("prefs.language_hint"))
                            .control(language),
                    )
                    .line(line(t!("prefs.appearance")).control(appearance))
                    .line(line(t!("start.setting")).control(start_view)),
            )
            .child(
                group(Ph::Rss, t!("prefs.fetching"))
                    .line(
                        line(t!("prefs.interval"))
                            .tip("settings-interval", t!("prefs.interval_hint"))
                            .control(amount(&self.interval, t!("prefs.minutes"), cx)),
                    )
                    .line(
                        line(t!("prefs.first_read"))
                            .tip("settings-first-read", t!("prefs.first_read_hint"))
                            .control(amount(&self.first_read, t!("prefs.days"), cx)),
                    )
                    .line(
                        line(t!("prefs.keep_days"))
                            .tip("settings-keep", t!("prefs.keep_hint"))
                            .control(amount(&self.keep, t!("prefs.days_after"), cx)),
                    ),
            )
            .child(
                div().debug_selector(|| "settings-update".into()).child(
                    group(Ph::FileArrowDown, t!("prefs.updates"))
                        .line(line(t!("prefs.auto_update")).control(auto))
                        .line(
                            div()
                                .debug_selector(|| "settings-update-line".into())
                                .child({
                                    // „Brisa 0.16.0“ as the name, the state below.
                                    let (name, state) = update_line
                                        .split_once(" · ")
                                        .map(|(n, s)| (n.to_string(), Some(s.to_string())))
                                        .unwrap_or((update_line.to_string(), None));
                                    let l = line(name).control(update_button);
                                    match state {
                                        Some(s) => l.sub(s),
                                        None => l,
                                    }
                                }),
                        ),
                ),
            )
    }

    /// „Sync-Ordner“: where, when last, what went wrong; the question when
    /// the chosen folder already has Brisa's data.
    /// „GitHub“: the area on or off; the followed projects with their
    /// level – changed at once, like „Quellen verwalten“.
    fn render_github(&mut self, cx: &mut Context<Self>) -> Div {
        let follows = self
            .brisa
            .upgrade()
            .map(|b| b.read(cx).github_follows())
            .unwrap_or_default();
        let show = Switch::new("settings-github-show")
            .checked(self.github_show)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.github_show = *on;
                cx.notify();
            }));
        let theme = cx.theme().clone();
        let rows: Vec<AnyElement> = follows
            .iter()
            .enumerate()
            .map(|(ix, follow)| {
                let levels = Level::ALL.map(|level| {
                    let key = level.key();
                    let name = follow.name.clone();
                    div()
                        .debug_selector(move || format!("settings-github-{ix}-{key}"))
                        .child(
                            Button::new(SharedString::from(format!("settings-github-{ix}-{key}")))
                                .small()
                                .label(level.label())
                                .tooltip(crate::github::level_hint(level))
                                .map(|b| {
                                    if follow.level == level {
                                        b.primary()
                                    } else {
                                        b.ghost()
                                    }
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(brisa) = this.brisa.upgrade() {
                                        brisa.update(cx, |b, cx| b.github_follow(&name, level, cx));
                                    }
                                    cx.notify();
                                })),
                        )
                });
                let name = follow.name.clone();
                let remove = div()
                    .debug_selector(move || format!("settings-github-{ix}-remove"))
                    .child(
                        Button::new(SharedString::from(format!("settings-github-{ix}-remove")))
                            .small()
                            .ghost()
                            .icon(Icon::new(Ph::Trash))
                            .tooltip(t!("github.unfollow"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(brisa) = this.brisa.upgrade() {
                                    brisa.update(cx, |b, cx| b.github_unfollow(&name, cx));
                                }
                                cx.notify();
                            })),
                    );
                let sub = match (&follow.last_error, follow.checked) {
                    (Some(e), _) => t!("github.check_failed", error = e),
                    (None, Some(at)) => t!(
                        "github.checked",
                        when = brisa_core::time::age_label(at, brisa_core::now())
                    ),
                    (None, None) => t!("github.not_checked").to_string(),
                };
                line(follow.name.clone())
                    .sub(sub)
                    .control(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(segmented(cx).children(levels))
                            .child(remove),
                    )
                    .into_any_element()
            })
            .collect();
        let add = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.github_address).small()),
                    )
                    .child(
                        div().debug_selector(|| "settings-github-add".into()).child(
                            Button::new("settings-github-add")
                                .small()
                                .outline()
                                .icon(Icon::new(Ph::Plus))
                                .label(t!("github.follow"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.github_follow_typed(window, cx)
                                })),
                        ),
                    ),
            )
            .children(
                self.github_error
                    .clone()
                    .map(|e| div().text_xs().text_color(theme.danger).child(e)),
            );
        let areas: Vec<AnyElement> =
            brisa_core::github::browse::Area::ALL
                .into_iter()
                .map(|area| {
                    let key = area.key();
                    line(area.label())
                        .control(
                            div()
                                .debug_selector(move || format!("settings-github-area-{key}"))
                                .child(
                                    Switch::new(SharedString::from(format!(
                                        "settings-github-area-{key}"
                                    )))
                                    .checked(self.github_areas.contains(&area))
                                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                        this.github_areas.retain(|a| *a != area);
                                        if *on {
                                            this.github_areas.push(area);
                                        }
                                        cx.notify();
                                    })),
                                ),
                        )
                        .into_any_element()
                })
                .collect();
        let areas_group = group(Ph::Binoculars, t!("github.areas"))
            .tip("settings-github-areas", t!("github.areas_hint"))
            .lines(areas);
        let follows_group = group(Ph::Bell, t!("github.followed_projects"))
            .tip("settings-github-levels", t!("github.levels_hint"))
            .lines(rows)
            .line(bare(add));
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                group(Ph::GithubLogo, t!("github.title")).line(
                    line(t!("github.show")).sub(t!("github.show_hint")).control(
                        div()
                            .debug_selector(|| "settings-github-show".into())
                            .child(show),
                    ),
                ),
            )
            .child(areas_group)
            .child(follows_group)
    }

    /// „Status“ (stage 26): the area, the ticker's pace, watch words.
    fn render_status(&mut self, cx: &mut Context<Self>) -> Div {
        let show = Switch::new("settings-status-show")
            .checked(self.status_show)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.status_show = *on;
                cx.notify();
            }));
        let dev_show = Switch::new("settings-dev-show")
            .checked(self.dev_show)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.dev_show = *on;
                cx.notify();
            }));
        let now = self.ticker_min;
        let paces = brisa_core::settings::TICKER_CHOICES.map(|min| {
            div()
                .debug_selector(move || format!("settings-ticker-{min}"))
                .child(
                    Button::new(SharedString::from(format!("settings-ticker-{min}")))
                        .small()
                        .label(t!("health.minutes", n = min))
                        .map(|b| if min == now { b.primary() } else { b.ghost() })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.ticker_min = min;
                            cx.notify();
                        })),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                group(Ph::Pulse, t!("health.title")).line(
                    line(t!("health.show")).sub(t!("health.show_hint")).control(
                        div()
                            .debug_selector(|| "settings-status-show".into())
                            .child(show),
                    ),
                ),
            )
            .child(
                group(Ph::Code, t!("dev.title")).line(
                    line(t!("dev.show")).sub(t!("dev.show_hint")).control(
                        div()
                            .debug_selector(|| "settings-dev-show".into())
                            .child(dev_show),
                    ),
                ),
            )
            .child(
                group(Ph::Broadcast, t!("health.tab.ticker"))
                    .tip("settings-ticker", t!("health.ticker_hint"))
                    .line(
                        line(t!("health.pace")).sub(t!("health.pace_hint")).control(
                            crate::github::segmented(cx)
                                .debug_selector(|| "settings-ticker-pace".into())
                                .children(paces),
                        ),
                    ),
            )
            .child(
                group(Ph::MagnifyingGlass, t!("health.watch"))
                    .tip("settings-watch", t!("health.watch_hint"))
                    .line(bare(
                        div()
                            .debug_selector(|| "settings-watch".into())
                            .child(Textarea::new(&self.watch)),
                    )),
            )
    }

    /// „Benachrichtigungen“ (stage 26): main switch, a threshold per kind.
    fn render_notify(&mut self, cx: &mut Context<Self>) -> Div {
        use brisa_core::notify::{Source, Threshold};
        let on = self.notify.enabled;
        let main = Switch::new("settings-notify-on")
            .checked(on)
            .on_click(cx.listener(|this, on: &bool, _, cx| {
                this.notify.enabled = *on;
                cx.notify();
            }));
        let rows = Source::ALL.map(|source| {
            let chosen = self.notify.threshold(source);
            let buttons = Threshold::ALL.map(|threshold| {
                let key = format!("settings-notify-{}-{}", source.key(), threshold.key());
                div()
                    .debug_selector({
                        let key = key.clone();
                        move || key.clone()
                    })
                    .child(
                        Button::new(SharedString::from(key))
                            .small()
                            .label(threshold.label())
                            .disabled(!on)
                            .map(|b| {
                                if threshold == chosen {
                                    b.primary()
                                } else {
                                    b.ghost()
                                }
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.notify.set_threshold(source, threshold);
                                cx.notify();
                            })),
                    )
            });
            line(source.label())
                .sub(source.hint())
                .control(crate::github::segmented(cx).children(buttons))
        });
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                group(Ph::Bell, t!("notify.page")).line(
                    line(t!("notify.enabled"))
                        .sub(t!("notify.enabled_hint"))
                        .control(
                            div()
                                .debug_selector(|| "settings-notify-on".into())
                                .child(main),
                        ),
                ),
            )
            .child(
                group(Ph::SlidersHorizontal, t!("notify.thresholds"))
                    .tip("settings-notify", t!("notify.thresholds_hint"))
                    .lines(rows),
            )
    }

    fn github_follow_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.github_address.read(cx).value().to_string();
        match brisa_core::github::repo_of(&text) {
            Some(name) => {
                self.github_error = None;
                self.github_address
                    .update(cx, |a, cx| a.set_value("", window, cx));
                if let Some(brisa) = self.brisa.upgrade() {
                    brisa.update(cx, |b, cx| {
                        b.github_follow(&name, brisa_core::github::Level::Important, cx)
                    });
                }
            }
            None => self.github_error = Some(t!("github.not_repo").into()),
        }
        cx.notify();
    }

    fn render_sync(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let Some(brisa) = self.brisa.upgrade() else {
            return div();
        };
        let b = brisa.read(cx);
        let root = b.sync_root();
        let status = b.sync_line();
        let asking = b.sync.asking.clone();
        let problems = b.sync.problems.clone();
        let notes = b.sync.notes.clone();
        // The question appears at the bottom: bring it into view once.
        if asking.is_some() != self.sync_asked {
            self.sync_asked = asking.is_some();
            if self.sync_asked {
                self.scroll.scroll_to_bottom();
            }
        }
        let buttons = div()
            .flex()
            .gap_2()
            .child(
                div()
                    .debug_selector(|| "settings-sync-choose".into())
                    .child(
                        Button::new("settings-sync-choose")
                            .small()
                            .label(if root.is_some() {
                                t!("prefs.sync_other")
                            } else {
                                t!("prefs.sync_choose")
                            })
                            .on_click(on_brisa(cx, Brisa::choose_sync_folder)),
                    ),
            )
            .when(root.is_some(), |d| {
                d.child(
                    div().debug_selector(|| "settings-sync-now".into()).child(
                        Button::new("settings-sync-now")
                            .small()
                            .outline()
                            .label(t!("prefs.sync_now"))
                            .on_click(on_brisa(cx, Brisa::sync_now)),
                    ),
                )
                .child(
                    div().debug_selector(|| "settings-sync-off".into()).child(
                        Button::new("settings-sync-off")
                            .small()
                            .ghost()
                            .label(t!("prefs.sync_off"))
                            .on_click(on_brisa(cx, Brisa::disable_sync)),
                    ),
                )
            });
        let folder = div()
            .debug_selector(|| "settings-sync-folder".into())
            .child(
                line(match &root {
                    Some(root) => root.display().to_string(),
                    None => t!("prefs.sync_none").to_string(),
                })
                .sub(
                    div()
                        .debug_selector(|| "settings-sync-line".into())
                        .child(status),
                )
                .control(buttons),
            );
        let ask = asking.map(|root| {
            div()
                .debug_selector(|| "settings-sync-ask".into())
                .flex()
                .flex_col()
                .gap_2()
                .child(t!("prefs.sync_ask", folder = root.display()))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(t!("prefs.sync_ask_hint")),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .debug_selector(|| "settings-sync-cancel".into())
                                .child(
                                    Button::new("settings-sync-cancel")
                                        .ghost()
                                        .small()
                                        .label(t!("prefs.sync_later"))
                                        .on_click(on_brisa(cx, |b, cx| b.answer_sync(None, cx))),
                                ),
                        )
                        .child(
                            div().debug_selector(|| "settings-sync-merge".into()).child(
                                Button::new("settings-sync-merge")
                                    .outline()
                                    .small()
                                    .label(t!("prefs.sync_merge"))
                                    .on_click(on_brisa(cx, |b, cx| {
                                        b.answer_sync(Some(Mode::Merge), cx)
                                    })),
                            ),
                        )
                        .child(
                            div().debug_selector(|| "settings-sync-adopt".into()).child(
                                Button::new("settings-sync-adopt")
                                    .primary()
                                    .small()
                                    .label(t!("prefs.sync_adopt"))
                                    .on_click(on_brisa(cx, |b, cx| {
                                        b.answer_sync(Some(Mode::Adopt), cx)
                                    })),
                            ),
                        ),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                group(Ph::Folder, t!("prefs.folder"))
                    .tip("settings-sync", t!("prefs.sync_intro"))
                    .line(folder)
                    .lines(ask.map(bare)),
            )
            .when(!problems.is_empty(), |d| {
                d.child(note(
                    "settings-sync-problem",
                    Ph::WarningCircle,
                    theme.danger,
                    problems.join("\n"),
                ))
            })
            .when(!notes.is_empty(), |d| {
                d.child(note(
                    "settings-sync-notes",
                    Ph::GitMerge,
                    theme.warning,
                    t!("prefs.sync_notes", notes = notes.join("\n")),
                ))
            })
    }

    /// „Radar“: what Brisa needs to know about the user to sort.
    fn render_radar(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let to_ai = || badge(Ph::Sparkle, t!("prefs.to_ai"), theme.primary);
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                group(Ph::Cpu, t!("prefs.products"))
                    .tip("settings-products", t!("prefs.products_hint"))
                    .badge(to_ai())
                    .line(bare(Textarea::new(&self.products))),
            )
            .child(
                div().debug_selector(|| "settings-companies".into()).child(
                    group(Ph::Buildings, t!("prefs.companies"))
                        .tip("settings-companies-tip", t!("prefs.companies_hint"))
                        .badge(to_ai())
                        .line(bare(Textarea::new(&self.companies))),
                ),
            )
            .child(
                group(Ph::Siren, t!("prefs.priorities"))
                    .tip("settings-priorities", t!("prefs.priorities_hint"))
                    .badge(to_ai())
                    .line(bare(Textarea::new(&self.priorities))),
            )
            .child(
                div().debug_selector(|| "settings-keywords".into()).child(
                    group(Ph::Hash, t!("prefs.keywords"))
                        .tip("settings-keywords", t!("prefs.keywords_hint"))
                        .badge(badge(Ph::LockKey, t!("prefs.local"), theme.success))
                        .line(bare(Textarea::new(&self.keywords))),
                ),
            )
    }

    /// The privacy line under „Radar“, „KI“ and „Weiterfragen“: short,
    /// „mehr“ shows all.
    fn render_privacy(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let ask = self.page == Page::Ask;
        let open = self.privacy_open;
        let text = match (ask, open) {
            (true, _) => t!("ask_page.privacy"),
            (false, true) => t!("prefs.privacy"),
            (false, false) => t!("prefs.privacy_short"),
        };
        div()
            .debug_selector(move || {
                if ask {
                    "settings-ask-privacy".into()
                } else {
                    "settings-privacy".into()
                }
            })
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_1p5()
            .rounded_md()
            .bg(theme.warning.opacity(0.08))
            .text_xs()
            .child(
                div()
                    .flex_none()
                    .text_color(theme.warning)
                    .child(Icon::new(Ph::ShieldWarning).size(px(14.))),
            )
            .child(div().flex_1().min_w_0().child(text))
            .when(!ask, |d| {
                d.child(
                    div()
                        .flex_none()
                        .debug_selector(|| "settings-privacy-more".into())
                        .child(
                            Button::new("settings-privacy-more")
                                .ghost()
                                .xsmall()
                                .label(if open {
                                    t!("prefs.less")
                                } else {
                                    t!("prefs.more")
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.privacy_open = !this.privacy_open;
                                    cx.notify();
                                })),
                        ),
                )
            })
    }

    fn render_ai(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let provider =
            segmented(cx).children(AiProvider::ALL.map(|p| {
                let active = self.provider == p;
                let key = p.key();
                div()
                    .debug_selector(move || format!("settings-provider-{key}"))
                    .child(
                        Button::new(SharedString::from(format!("settings-provider-{key}")))
                            .small()
                            .label(p.label())
                            .map(|b| if active { b.primary() } else { b.ghost() })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_provider(p, window, cx)
                            })),
                    )
            }));
        let access = match self.provider {
            AiProvider::Claude | AiProvider::DeepSeek => self.render_key(&theme, cx),
            AiProvider::Codex => self.render_codex(&theme, cx),
        };
        let rerate = match &self.rerate {
            Rerate::None => line(t!("prefs.rerate_hint", days = work::DAYS)).control(
                div().debug_selector(|| "settings-rerate".into()).child(
                    Button::new("settings-rerate")
                        .small()
                        .outline()
                        .label(t!("prefs.rerate_button"))
                        .on_click(cx.listener(|this, _, _, cx| this.ask_rerate(cx))),
                ),
            ),
            Rerate::Asking { articles, cost } => bare(
                div()
                    .debug_selector(|| "settings-rerate-ask".into())
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(match cost {
                        Some(cost) => tn!(
                            "prefs.rerate_ask",
                            *articles,
                            days = work::DAYS,
                            cost = ai::francs(*cost)
                        ),
                        None => tn!("prefs.rerate_ask_codex", *articles, days = work::DAYS),
                    })
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                Button::new("settings-rerate-no")
                                    .ghost()
                                    .small()
                                    .label(t!("prefs.cancel"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.rerate = Rerate::None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("settings-rerate-yes")
                                    .primary()
                                    .small()
                                    .label(t!("prefs.rerate"))
                                    .disabled(*articles == 0)
                                    .on_click(cx.listener(|this, _, _, cx| this.rerate(cx))),
                            ),
                    ),
            ),
            Rerate::Done(n) => bare(
                div()
                    .text_color(theme.success)
                    .child(tn!("prefs.rerate_done", *n)),
            ),
        };
        let money = match self.provider {
            AiProvider::Claude | AiProvider::DeepSeek => div().child(
                line(t!("prefs.budget"))
                    .tip("settings-budget", t!("prefs.budget_hint"))
                    .sub(self.month.clone())
                    .control(amount(&self.budget, t!("prefs.francs"), cx)),
            ),
            AiProvider::Codex => div()
                .debug_selector(|| "settings-codex-usage".into())
                .child(line(t!("prefs.codex_cost")).sub(self.codex_month.clone())),
        };
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(
                group(Ph::Key, t!("prefs.access"))
                    .line(
                        line(t!("prefs.provider_label"))
                            .tip("settings-provider", t!("prefs.provider_hint"))
                            .control(provider),
                    )
                    .lines(access),
            )
            .child(self.render_writing(cx))
            .child(
                group(Ph::Translate, t!("prefs.language")).line(
                    line(t!("prefs.target_language"))
                        .tip("settings-target-language", t!("prefs.target_language_hint"))
                        .control(div().w(px(240.)).child(Input::new(&self.language).small())),
                ),
            )
            .child(group(Ph::Coins, t!("prefs.costs")).line(money))
            .child(group(Ph::ArrowClockwise, t!("prefs.rerate")).line(rerate))
    }

    /// „Aufbereitung“: tone, amount, the user's own wish.
    fn render_writing(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let tone = segmented(cx).children(Tone::ALL.map(|t| {
            let active = self.tone == t;
            let id = format!("settings-tone-{}", t.key());
            div()
                .debug_selector({
                    let id = id.clone();
                    move || id
                })
                .child(
                    Button::new(SharedString::from(id))
                        .small()
                        .label(t.label())
                        .map(|b| if active { b.primary() } else { b.ghost() })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tone = t;
                            cx.notify();
                        })),
                )
        }));
        let depth = segmented(cx).children(Depth::ALL.map(|d| {
            let active = self.depth == d;
            let id = format!("settings-depth-{}", d.key());
            div()
                .debug_selector({
                    let id = id.clone();
                    move || id
                })
                .child(
                    Button::new(SharedString::from(id))
                        .small()
                        .label(d.label())
                        .map(|b| if active { b.primary() } else { b.ghost() })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.depth = d;
                            cx.notify();
                        })),
                )
        }));
        group(Ph::BookOpen, t!("prefs.writing"))
            .line(line(t!("prefs.tone")).control(tone))
            .line(
                line(t!("prefs.depth"))
                    .tip("settings-depth", t!("prefs.depth_hint"))
                    .control(depth),
            )
            .line(
                line(t!("prefs.wish"))
                    .tip("settings-wish", t!("prefs.wish_hint"))
                    .below(Input::new(&self.wish).small()),
            )
    }

    /// Claude and DeepSeek: the key field, its status and the way to the
    /// provider's console.
    fn render_key(
        &mut self,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> Vec<Line> {
        let (key_icon, key_text, key_color) = match (&self.test, self.has_key) {
            _ if self.no_keyring.is_some() => (
                Ph::WarningCircle,
                self.no_keyring
                    .as_ref()
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
                theme.danger,
            ),
            (Test::Running, _) => (
                Ph::Key,
                t!("prefs.testing").to_string(),
                theme.muted_foreground,
            ),
            (Test::Ok, _) => (
                Ph::ShieldCheck,
                t!("prefs.test_ok").to_string(),
                theme.success,
            ),
            (Test::Failed(e), _) => (Ph::WarningCircle, e.clone(), theme.danger),
            (Test::None, true) => (
                Ph::Key,
                t!("prefs.key_in_keyring").to_string(),
                theme.success,
            ),
            (Test::None, false) => (Ph::Key, t!("prefs.no_key").to_string(), theme.warning),
        };
        let key_row = div()
            .flex()
            .gap_2()
            .child(
                div().flex_1().child(
                    Input::new(&self.key)
                        .small()
                        .mask_toggle()
                        .disabled(self.no_keyring.is_some()),
                ),
            )
            .child(
                Button::new("settings-test")
                    .small()
                    .outline()
                    .label(t!("prefs.test"))
                    .loading(self.test == Test::Running)
                    .disabled(self.no_keyring.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.test_connection(cx))),
            )
            .when(self.has_key, |d| {
                d.child(
                    Button::new("settings-remove-key")
                        .small()
                        .ghost()
                        .label(t!("prefs.remove_key"))
                        .on_click(cx.listener(|this, _, window, cx| this.remove_key(window, cx))),
                )
            });
        let (sub, console, url) = match self.provider {
            AiProvider::DeepSeek => (
                t!("prefs.key_sub_deepseek"),
                "DeepSeek Platform",
                DEEPSEEK_URL,
            ),
            _ => (t!("prefs.key_sub"), "Claude Console", CONSOLE_URL),
        };
        // Status on the left, the way to the console on the right.
        let key_status = div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .child(
                div()
                    .debug_selector(|| "settings-key-status".into())
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_color(key_color)
                    .child(div().flex_none().child(Icon::new(key_icon).size(px(13.))))
                    .child(key_text),
            )
            .child(
                div().flex_none().child(
                    Button::new("settings-console")
                        .ghost()
                        .xsmall()
                        .icon(gpui_kit::component::IconName::ExternalLink)
                        .label(console)
                        .tooltip(t!("prefs.console_tip"))
                        .on_click(move |_, _, cx| cx.open_url(url)),
                ),
            );
        vec![
            line(t!("prefs.key_label"))
                .sub(sub)
                .tip(
                    "settings-key",
                    t!("prefs.key_hint", keyring = secret::keyring_name()),
                )
                .below(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(key_row)
                        .child(key_status),
                ),
        ]
    }

    /// Codex: the sign-in as Codex left it, a test, the model.
    fn render_codex(
        &mut self,
        theme: &gpui_kit::component::Theme,
        cx: &mut Context<Self>,
    ) -> Vec<Line> {
        let (icon, text, color) = match (&self.test, &self.codex_login) {
            (Test::Running, _) => (
                Ph::Key,
                t!("prefs.testing").to_string(),
                theme.muted_foreground,
            ),
            (Test::Ok, _) => (
                Ph::ShieldCheck,
                t!("prefs.test_ok").to_string(),
                theme.success,
            ),
            (Test::Failed(e), _) => (Ph::WarningCircle, e.clone(), theme.danger),
            (Test::None, Ok(())) => (
                Ph::ShieldCheck,
                t!("prefs.codex_signed_in").to_string(),
                theme.success,
            ),
            (Test::None, Err(problem)) => (
                Ph::WarningCircle,
                capitalized(&problem.describe()),
                theme.warning,
            ),
        };
        let status = div()
            .debug_selector(|| "settings-codex-status".into())
            .flex()
            .items_center()
            .gap_1p5()
            .text_color(color)
            .child(div().flex_none().child(Icon::new(icon).size(px(13.))))
            .child(text);
        let test = div().debug_selector(|| "settings-test".into()).child(
            Button::new("settings-test")
                .small()
                .outline()
                .label(t!("prefs.test"))
                .loading(self.test == Test::Running)
                .on_click(cx.listener(|this, _, _, cx| this.test_connection(cx))),
        );
        let models = segmented(cx).children(self.codex_models.iter().map(|m| {
            let active = self.codex_model == m.slug;
            let slug = m.slug.clone();
            let id = format!("settings-model-{slug}");
            div()
                .debug_selector({
                    let id = id.clone();
                    move || id.clone()
                })
                .child(
                    Button::new(SharedString::from(id))
                        .small()
                        .label(m.name.clone())
                        .map(|b| if active { b.primary() } else { b.ghost() })
                        // The default says why it is one.
                        .when(m.slug == brisa_core::settings::DEFAULT_CODEX_MODEL, |b| {
                            b.tooltip(t!("prefs.codex_model_hint"))
                        })
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.set_codex_model(&slug, cx)),
                        ),
                )
        }));
        vec![
            line(t!("prefs.codex_login"))
                .tip("settings-codex", t!("prefs.codex_hint"))
                .sub(status)
                .control(test),
            line(t!("prefs.codex_model")).below(div().flex().child(models)),
        ]
    }

    fn render_categories(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let changed = self
            .changed_styles()
            .iter()
            .map(|r| t!("prefs.quoted", name = r.name))
            .collect::<Vec<_>>()
            .join(", ");
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                group(Ph::SquaresFour, t!("prefs.page_categories"))
                    .tip("settings-categories", t!("prefs.categories_intro"))
                    .lines(
                        self.categories
                            .iter()
                            .enumerate()
                            .map(|(ix, row)| bare(category_row(ix, row, cx))),
                    ),
            )
            .when(!changed.is_empty(), |d| {
                d.child(note(
                    "settings-style-hint",
                    Ph::Sparkle,
                    theme.primary,
                    t!("prefs.style_hint", names = changed, days = work::DAYS),
                ))
            })
    }
}

impl SettingsView {
    /// One entry of the page list (left) or the page row (top).
    fn page_button(&self, page: Page, side: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme().clone();
        let active = self.page == page;
        let key = page.key();
        div()
            .id(SharedString::from(format!("settings-tab-{key}")))
            .debug_selector(move || format!("settings-tab-{key}"))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .cursor_pointer()
            .whitespace_nowrap()
            .text_color(if active {
                theme.foreground
            } else {
                theme.muted_foreground
            })
            .when(active, |d| d.bg(theme.primary.opacity(0.14)))
            .when(!active, |d| d.hover(|d| d.bg(theme.secondary)))
            .when(side, |d| d.w_full())
            .child(
                div()
                    .flex_none()
                    .when(active, |d| d.text_color(theme.primary))
                    .child(Icon::new(page.icon()).size(px(16.))),
            )
            .child(page.label())
            .on_click(cx.listener(move |this, _, _, cx| this.show_page(page, cx)))
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        // As high as the window allows: the dialog keeps its title and
        // buttons visible, only the page scrolls.
        let viewport = window.viewport_size();
        let height = (viewport.height - px(CHROME)).clamp(px(BODY_MIN), px(BODY_MAX));
        let side = viewport.width >= px(SIDEBAR_FROM);
        let page = match self.page {
            Page::General => self.render_general(cx),
            Page::Radar => self.render_radar(cx),
            Page::Ai => self.render_ai(cx),
            Page::Categories => self.render_categories(cx),
            Page::Ask => self.render_ask(cx),
            Page::Status => self.render_status(cx),
            Page::Notify => self.render_notify(cx),
            Page::Github => self.render_github(cx),
            Page::Sync => self.render_sync(cx),
        };
        let body = div()
            .id("settings-scroll")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .when(side, |d| d.pl_5())
            .pr_3()
            .pb_2()
            .child(page);
        let pages = Page::ALL.map(|page| self.page_button(page, side, cx));
        let (top, left) = if side {
            let list = div()
                .flex_none()
                .w(px(176.))
                .pr_2()
                .flex()
                .flex_col()
                .gap_0p5()
                .border_r_1()
                .border_color(theme.border)
                .children(pages);
            (None, Some(list))
        } else {
            let row = div()
                .flex_none()
                .flex()
                .gap_1()
                .pb_2()
                .overflow_hidden()
                .border_b_1()
                .border_color(theme.border)
                .children(pages);
            (Some(row), None)
        };
        div()
            .debug_selector(|| "settings".into())
            .h(height)
            .flex()
            .flex_col()
            .gap_3()
            .text_sm()
            .children(top)
            .child(div().flex_1().min_h_0().flex().children(left).child(body))
            .when(self.page.shows_privacy(), |d| {
                d.child(self.render_privacy(cx))
            })
            .when_some(self.error.clone(), |d, e| {
                d.child(
                    div()
                        .debug_selector(|| "settings-error".into())
                        .flex_none()
                        .p_2()
                        .rounded_md()
                        .bg(theme.danger.opacity(0.12))
                        .text_color(theme.danger)
                        .child(e),
                )
            })
    }
}

/// What the settings need from the window for a connection test.
pub struct AiParts {
    pub keys: Arc<dyn secret::KeyStore>,
    pub make: crate::view::ProviderFn,
    pub db_path: std::path::PathBuf,
    pub codex_home: Option<std::path::PathBuf>,
}
