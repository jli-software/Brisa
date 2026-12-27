//! The window: rail or sidebar | start view (wall, list, focus) | reader.
//!
//! All colors come from `cx.theme()` (see `theme.rs`); category colors are
//! the theme's `chart.1`–`chart.5`. Images are only ever local files from
//! Brisa's own image cache (`brisa_core::images`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::icons::Ph;
use brisa_core::ai::check::Term;
use brisa_core::ai::codex::LoginProblem;
use brisa_core::ai::work::{self, Restyle, Stop};
use brisa_core::ai::{
    self, Access, AiError, AiProvider, JobState, Keep, Mark, Provider, Rating, Style,
};
use brisa_core::db::{Article, ArticleRow, Category, Db, Filter, ImageState, LIST_LIMIT, Source};
use brisa_core::fetch::{Fetched, Kind};
use brisa_core::html::Block;
use brisa_core::images::{self, Cache};
use brisa_core::mix::{self, Space};
use brisa_core::refresh::{Plan, Summary};
use brisa_core::secret::KeyStore;
use brisa_core::settings::{AiSettings, Settings, StartView};
use brisa_core::start::{self as bands, BundleKey, Entry};
use brisa_core::topic::Topic;
use brisa_core::{t, tn};
use gpui_kit::base::{SelectableText, TextSelection};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::updates::{UpdateState, Updates};
use crate::{
    AddCategory, AddSource, AskAi, ClearSelection, Color1, Color2, Color3, Color4, Color5,
    CopyText, ExportOpml, FocusSearch, ImportOpml, ManageSources, MarkLast, NextArticle,
    OpenInBrowser, OpenPalette, OpenSettings, PrevArticle, Quit, Refresh, Rerate, ShowNew,
    ToggleLanguage, ToggleOriginal, ToggleRead, ToggleTheme,
};

/// Automatic refresh: this often Brisa looks which sources are due (each
/// one after its interval, by default 5 minutes since stage 21).
pub const REFRESH_TICK: Duration = Duration::from_secs(60);

/// Image steps after a refresh (each one looks at a few pages and loads a
/// few images, then the list reloads).
const IMAGE_STEPS: usize = 12;
/// Decoded images GPUI keeps: thumbnails and large ones.
const KEEP_THUMBS: usize = 160;
const KEEP_LARGE: usize = 6;
/// Pictures of the wall: about two screens full.
pub(crate) const KEEP_TILES: usize = 40;
/// How long the copy button shows its check.
const LINK_COPIED: Duration = Duration::from_millis(1500);

/// Fetches a URL; in tests a fake without network.
pub type FetchFn = Arc<dyn Fn(&str, Kind) -> Result<Fetched, String> + Send + Sync>;

/// Makes the AI provider (from the key, or the Codex home and model); in
/// tests a fake.
pub type ProviderFn = Arc<dyn Fn(&Access) -> Result<Arc<dyn Provider>, String> + Send + Sync>;

/// AI steps in one run at most (each one a few requests).
const AI_STEPS: usize = 200;
/// First pause after a transient AI error; doubles up to `AI_RETRY_MAX`.
const AI_RETRY: Duration = Duration::from_secs(30);
const AI_RETRY_MAX: Duration = Duration::from_secs(15 * 60);

/// What `Brisa::new` needs.
pub struct Options {
    pub db_path: PathBuf,
    /// The image cache (`<data folder>/bilder/`).
    pub images: Cache,
    pub fetch: FetchFn,
    /// Refresh right after the start and then each source when it is due.
    pub auto_refresh: bool,
    /// Draw Brisa's own title bar (Windows).
    pub title_bar: bool,
    /// `settings.toml`.
    pub settings_path: PathBuf,
    /// Where the AI key lives.
    pub keys: Arc<dyn KeyStore>,
    pub provider: ProviderFn,
    /// The Codex home (`~/.codex`) with the sign-in for the ChatGPT
    /// subscription; `None`: none on this system (tests: a temporary one).
    pub codex_home: Option<PathBuf>,
    /// Whether and how Brisa updates itself.
    pub updates: Updates,
    /// Opens an address of „Weiterfragen“ (in tests: only writes down).
    pub open: brisa_core::ask::OpenFn,
    /// Where notifications go (in tests: only written down).
    pub notify: crate::status::Notify,
}

/// What the AI is doing, for the status line and the reader.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AiState {
    /// The AI can work: Claude has a key, or Codex is signed in.
    pub has_key: bool,
    /// Codex chosen but not usable: why (shown instead of „no key“).
    pub codex_login: Option<LoginProblem>,
    /// No keyring on this system (Linux without Secret Service): the
    /// explanation for the settings.
    pub no_keyring: Option<String>,
    pub running: bool,
    /// Overviews and automatic summaries still to do.
    pub open: usize,
    pub month_cost: f64,
    /// Requests this month with the provider chosen now (Codex: shown
    /// instead of francs).
    pub month_requests: u64,
    /// Why it stopped (no key, invalid key, budget, …); `None`: fine.
    pub problem: Option<Stop>,
}

/// Everything the left column and the list show, read in one go.
struct Snapshot {
    categories: Vec<Category>,
    sources: Vec<Source>,
    unread_total: i64,
    counts: ai::Counts,
    restyles: Vec<Restyle>,
    articles: Vec<ArticleRow>,
    folded: Vec<ai::Folded>,
    entries: Vec<Entry>,
    /// „Dringend“: cards with something unread (the number on its button).
    urgent: usize,
    info: SpaceInfo,
    /// Came after the wall was mixed: the pill „N neue – zeigen“.
    fresh: usize,
}

/// What a space knows beyond its articles.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpaceInfo {
    /// „Start“: articles of the last two days („60 von 212“).
    pub of: usize,
    /// Article id → the sources of the same message (its own first), if
    /// more than one reports it.
    pub sources: HashMap<i64, Vec<String>>,
    /// „Dringend“: exploited vulnerabilities that do not concern the user,
    /// and the category most of them are in.
    pub elsewhere: usize,
    pub elsewhere_category: Option<i64>,
}

impl SpaceInfo {
    fn note(&mut self, rows: &[ArticleRow], picks: &[mix::Pick]) {
        for p in picks {
            if p.sources(rows) < 2 {
                continue;
            }
            let mut names: Vec<String> = Vec::new();
            for r in std::iter::once(p.row).chain(p.also.iter().copied()) {
                let name = &rows[r].source_title;
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            self.sources.insert(rows[p.row].id, names);
        }
    }
}

/// What the list shows: the space (or the sidebar's filter), the search
/// words, the folded categories, the bundles the user opened and the mix.
struct View<'a> {
    space: Option<Space>,
    filter: Filter,
    query: &'a str,
    open: &'a [i64],
    start: &'a bands::Open,
    /// What keeps the walls still (stages 19 and 21).
    hold: &'a mut mix::Hold,
}

/// The search field's placeholder, in the interface language.
pub(crate) fn search_placeholder() -> String {
    t!("list.search", key = crate::shortcut("f"))
}

fn load(db: &Db, view: View, ai: &AiSettings) -> Result<Snapshot, String> {
    let fail = |e: brisa_core::db::DbError| t!("error.database", error = e);
    let now = brisa_core::now();
    let searching = !view.query.trim().is_empty();
    // Everything of late: „Dringend“ counts on every space, and the three
    // spaces across all categories mix from it.
    let mut all = db.search(Filter::All, "", LIST_LIMIT).map_err(fail)?;
    ai::arrange(&mut all, Keep::All, ai, now);
    // The number on „Dringend“ counts what just came in, too; the walls
    // show only what was there when they were mixed (stage 21).
    let urgent_unread = mix::urgent(&all, now).unread;
    view.hold.settle(&all);
    let fresh = match view.space {
        Some(space) if !searching => mix::fresh(&all, view.hold, space, now, ai),
        _ => 0,
    };
    let urgent = mix::urgent_held(&all, now, view.hold);
    let mut info = SpaceInfo::default();
    let mut folded = Vec::new();
    let picked = |picks: &[mix::Pick]| -> Vec<ArticleRow> {
        picks.iter().map(|p| all[p.row].clone()).collect()
    };
    let (articles, entries) = match (view.space, searching) {
        (Some(Space::Top), false) => {
            let top = mix::top_frozen(&all, view.hold);
            info.of = top.of;
            info.note(&all, &top.picks);
            let rows = picked(&top.picks);
            let entries = bands::flat(&rows);
            (rows, entries)
        }
        (Some(Space::Urgent), false) => {
            info.note(&all, &urgent.cards);
            info.elsewhere = urgent.elsewhere;
            info.elsewhere_category = urgent.elsewhere_category;
            let rows = picked(&urgent.cards);
            let entries = bands::flat(&rows);
            (rows, entries)
        }
        (Some(Space::Light), false) => {
            let rows: Vec<ArticleRow> = mix::light(&all, now, ai, view.hold)
                .into_iter()
                .map(|ix| all[ix].clone())
                .collect();
            let order: Vec<usize> = (0..rows.len()).collect();
            let entries = bands::by_day(&rows, &order, now);
            (rows, entries)
        }
        (space, _) => {
            let filter = match space {
                Some(Space::Category(id)) => Filter::Category(id),
                Some(_) => Filter::All,
                None => view.filter,
            };
            let keep = match filter {
                Filter::Mine => Keep::Mine,
                Filter::Important => Keep::Important,
                Filter::Mark(mark) => Keep::Mark(mark),
                Filter::All | Filter::Category(_) | Filter::Source(_) => Keep::All,
            };
            let mut rows = if !searching && filter == Filter::All {
                all
            } else {
                let mut rows = db.search(filter, view.query, LIST_LIMIT).map_err(fail)?;
                ai::arrange(&mut rows, keep, ai, now);
                rows
            };
            // Searching or looking at one source: everything found shows,
            // in order, nothing bundled.
            let whole = searching || matches!(filter, Filter::Source(_));
            if !whole {
                folded = ai::fold(&mut rows, ai, view.open);
            }
            let entries = if whole {
                bands::flat(&rows)
            } else if matches!(space, Some(Space::Category(_))) {
                // A category is an endless wall (stage 21): strictly by
                // time with a line per day, no bundles, nothing new until
                // the pill.
                rows.retain(|r| view.hold.keeps(r.id));
                let order = mix::timeline(&rows, view.hold);
                bands::by_day(&rows, &order, now)
            } else {
                bands::arrange(&rows, now, view.start, &bands::Rules::default())
            };
            (rows, entries)
        }
    };
    let (articles, entries) = bands::in_display_order(articles, entries);
    Ok(Snapshot {
        categories: db.categories().map_err(fail)?,
        sources: db.sources().map_err(fail)?,
        unread_total: db.unread_total().map_err(fail)?,
        counts: ai::counts(&db.unread_marks().map_err(fail)?, ai),
        restyles: work::restyles(db, ai, now)?,
        articles,
        folded,
        entries,
        urgent: urgent_unread,
        info,
        fresh,
    })
}

pub struct Brisa {
    pub(crate) db: Option<Db>,
    pub(crate) db_path: PathBuf,
    pub(crate) images: Cache,
    pub(crate) fetch: FetchFn,
    title_bar: bool,
    pub(crate) categories: Vec<Category>,
    pub(crate) sources: Vec<Source>,
    pub(crate) unread_total: i64,
    /// Unread 🔴/🟡 („Betrifft mich“), ⭐ and per mark.
    pub(crate) counts: ai::Counts,
    /// Categories whose articles were prepared in another style: the
    /// question above the list.
    pub(crate) restyles: Vec<Restyle>,
    /// „Nicht jetzt“: no question until the next start or style change.
    pub(crate) restyle_later: bool,
    pub(crate) filter: Filter,
    /// With the filter „Alle“: the space across all categories
    /// (Wichtigste, Leicht, Dringend); `None`: the sidebar's „Alle“. See
    /// [`Brisa::space`].
    pub(crate) cross: Option<Space>,
    /// „Dringend“: the number on its button.
    pub(crate) urgent: usize,
    /// What the space knows beyond its articles.
    pub(crate) info: SpaceInfo,
    /// „Mischung“ is open (see `crate::spaces`).
    pub(crate) mix_panel: Option<crate::spaces::MixPanel>,
    /// The focus went past its last card: „Du bist durch“.
    pub(crate) focus_done: bool,
    /// The search field above the list (Ctrl+F) and what is in it.
    pub(crate) search: Entity<InputState>,
    pub(crate) query: String,
    /// Categories with „Nur Betroffenes zeigen“ the user opened (until the
    /// next start), and what the list folded away.
    pub(crate) open_folds: Vec<i64>,
    pub(crate) folded: Vec<ai::Folded>,
    /// In the order the start view shows them (see `start::in_display_order`).
    pub(crate) articles: Vec<ArticleRow>,
    /// Bands, articles and bundles of the start view.
    pub(crate) entries: Vec<Entry>,
    /// The lines of the virtual list (see `crate::start::Item`).
    pub(crate) items: Vec<crate::start::Item>,
    /// Bands closed, bundles opened (until the next start).
    pub(crate) start_open: bands::Open,
    /// j/k stands on a bundle (Enter opens it) instead of an article.
    pub(crate) bundle_cursor: Option<BundleKey>,
    /// Wand, Liste or Fokus.
    pub(crate) view_mode: StartView,
    /// The reader beside „Leicht“ and „Dringend“ is open; on the wall the
    /// card over it (stage 19).
    pub(crate) reader_open: bool,
    /// Width of the card over the wall (from the window's size).
    pub(crate) card_width: f32,
    /// What keeps the walls still: read ones stay until something new
    /// comes in (stage 19, `brisa_core::mix::Hold`).
    pub(crate) hold: mix::Hold,
    /// Came after the wall was mixed: the pill „N neue – zeigen“.
    pub(crate) fresh: usize,
    /// The running refresh was asked for (Ctrl+R, „Jetzt abrufen“): what
    /// it brings shows at once, without the pill.
    refresh_asked: bool,
    /// „Technisch erklärt“ / „Kurz erklärt“ opened below the text.
    pub(crate) extras_open: bool,
    pub(crate) list_state: ListState,
    /// Tiles per line of the wall (from the window's width).
    pub(crate) wall_columns: usize,
    /// Width of one tile and of the focus card (from the window's size).
    pub(crate) tile_width: f32,
    pub(crate) focus_width: f32,
    /// For the right-click menus.
    pub(crate) weak: WeakEntity<Self>,
    pub(crate) selected: Option<usize>,
    pub(crate) current: Option<Article>,
    /// The article whose link was just copied: its copy button shows a
    /// check for a moment.
    pub(crate) link_copied: Option<i64>,
    /// The reader shows the original instead of the German reading version
    /// (`t`); back to German with every article opened.
    pub(crate) show_original: bool,
    pub(crate) refreshing: bool,
    /// Images are being looked for and loaded in the background.
    pub(crate) loading_images: bool,
    pub(crate) status: SharedString,
    thumbs: Entity<LruImages>,
    pub(crate) large: Entity<LruImages>,
    /// The pictures of the wall and the focus.
    pub(crate) tiles: Entity<LruImages>,
    /// Tile sizes of older images being made, or made this start.
    pub(crate) medium_task: Option<Task<()>>,
    pub(crate) medium_done: bool,
    pruned: bool,
    pub(crate) reader_scroll: ScrollHandle,
    pub(crate) focus: FocusHandle,
    measured: bool,
    refresh_task: Option<Task<()>>,
    image_task: Option<Task<()>>,
    _auto_refresh: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
    pub(crate) settings_path: PathBuf,
    pub(crate) settings: Settings,
    keys: Arc<dyn KeyStore>,
    provider: ProviderFn,
    pub(crate) codex_home: Option<PathBuf>,
    /// The server refused the Codex sign-in (expired, not writable): the
    /// time `auth.json` had then. Until it changes (`codex login`) or the
    /// settings are saved, Brisa does not ask again.
    codex_refused: Option<Option<std::time::SystemTime>>,
    pub(crate) ai: AiState,
    /// The article just opened: the AI does it first.
    ai_priority: Option<i64>,
    /// The page of the open article is being fetched.
    page_task: Option<Task<()>>,
    ai_task: Option<Task<()>>,
    /// Transient errors in a row; decides the pause.
    ai_failures: u32,
    ai_retry_task: Option<Task<()>>,
    pub(crate) updates: Updates,
    pub(crate) update: UpdateState,
    pub(crate) update_loop: Option<Task<()>>,
    pub(crate) update_task: Option<Task<()>>,
    /// „Weiterfragen“: how addresses open, the arrow's menu, the opening.
    pub(crate) open: brisa_core::ask::OpenFn,
    pub(crate) ask_menu: crate::ask::AskMenu,
    pub(crate) ask_task: Option<Task<()>>,
    /// The sync folder (see `crate::sync`).
    pub(crate) sync: crate::sync::SyncState,
    /// For the theme from the sync folder.
    pub(crate) window: Option<AnyWindowHandle>,
    /// The GitHub area (stage 24): made when first opened.
    pub(crate) github: Option<crate::github::GithubState>,
    /// It is open instead of the articles.
    pub(crate) github_open: bool,
    /// Unread important versions of followed projects.
    pub(crate) github_unread: usize,
    /// GitHub may be asked (not in screenshots).
    pub(crate) github_net: bool,
    /// Followed projects are being checked (with the refresh).
    pub(crate) github_checking: bool,
    pub(crate) github_follow_task: Option<Task<()>>,
    /// The Status area (stage 26), made when opened.
    pub(crate) health: Option<crate::status::HealthState>,
    pub(crate) health_open: bool,
    /// The worst light of all services; `None`: none looked at.
    pub(crate) health_level: Option<brisa_core::status::Level>,
    pub(crate) health_services: usize,
    pub(crate) health_working: bool,
    pub(crate) health_task: Option<Task<()>>,
    /// A notification was clicked: open this tab at the next frame.
    pub(crate) health_pending: Option<crate::status::Tab>,
    pub(crate) ticker_unseen: usize,
    pub(crate) notify: crate::status::Notify,
    /// Colors (stage 28): how many items carry each, their names.
    pub(crate) color_counts: [usize; 5],
    pub(crate) color_names: brisa_core::marks::Names,
    /// The color wall is open (instead of the articles).
    pub(crate) color_wall: Option<brisa_core::marks::Color>,
    pub(crate) color_entries: Vec<crate::colors::ColorEntry>,
    pub(crate) color_scroll: ScrollHandle,
    /// The color's name being renamed.
    pub(crate) color_rename: Option<(Entity<InputState>, Subscription)>,
    /// The tile under the pointer.
    pub(crate) color_hover: Option<brisa_core::marks::Item>,
    /// The Entwickler area (stage 27), made when opened.
    pub(crate) dev: Option<crate::dev::DevState>,
    pub(crate) dev_open: bool,
    /// Breaking entries since the area was looked at.
    pub(crate) dev_unseen: usize,
    pub(crate) dev_working: bool,
    pub(crate) dev_task: Option<Task<()>>,
    /// A notification of it was clicked: open it at the next frame.
    pub(crate) dev_pending: bool,
}

impl Brisa {
    pub fn new(options: Options, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut status = SharedString::default();
        let db = match Db::open(&options.db_path) {
            Ok(mut db) => {
                if let Err(e) = db.seed(brisa_core::sources::START) {
                    status = t!("status.seed_failed", error = e).into();
                }
                Some(db)
            }
            Err(e) => {
                status = e.into();
                None
            }
        };
        let settings = match brisa_core::settings::load(&options.settings_path) {
            Ok(s) => s,
            Err(e) => {
                status = t!("status.settings_problem", error = e).into();
                Settings::default()
            }
        };
        let no_keyring = options.keys.available().err();
        let has_key = match no_keyring {
            Some(_) => false,
            // Codex: looked at below (`refresh_access`).
            None if !settings.ai.provider().has_key() => false,
            None => match options.keys.get(settings.ai.provider()) {
                Ok(key) => key.is_some(),
                Err(e) => {
                    status = e.into();
                    false
                }
            },
        };
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        crate::theme::apply(settings.view.appearance(), window, cx);
        // Each minute the sources that are due (the first time: those not
        // fetched within their interval).
        let auto = options.auto_refresh.then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    if this.update(cx, |this, cx| this.refresh_due(cx)).is_err() {
                        break;
                    }
                    cx.background_executor().timer(REFRESH_TICK).await;
                }
            })
        });
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(search_placeholder())
                .clean_on_escape()
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &search,
                window,
                |this, state, event, window, cx| match event {
                    InputEvent::Change => {
                        let text = state.read(cx).value().to_string();
                        this.set_query(text, cx);
                    }
                    // Enter: into the list, the first hit opens.
                    InputEvent::PressEnter { .. } => {
                        window.focus(&this.focus, cx);
                        if !this.articles.is_empty() {
                            this.open_index(0, cx);
                        }
                    }
                    _ => {}
                },
            ),
            // „Wie das System“: follow it while Brisa runs.
            cx.observe_window_appearance(window, |this, window, cx| {
                crate::theme::apply(this.settings.view.appearance(), window, cx);
                cx.notify();
            }),
            // Back in the window: what the other devices did meanwhile.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.sync_on_focus(cx);
                }
            }),
        ];
        let mut this = Self {
            db,
            db_path: options.db_path,
            images: options.images,
            fetch: options.fetch,
            title_bar: options.title_bar,
            categories: Vec::new(),
            sources: Vec::new(),
            unread_total: 0,
            counts: ai::Counts::default(),
            restyles: Vec::new(),
            restyle_later: false,
            filter: Filter::All,
            cross: Some(Space::Top),
            urgent: 0,
            info: SpaceInfo::default(),
            mix_panel: None,
            focus_done: false,
            search,
            query: String::new(),
            open_folds: Vec::new(),
            folded: Vec::new(),
            articles: Vec::new(),
            entries: Vec::new(),
            items: Vec::new(),
            start_open: bands::Open::default(),
            bundle_cursor: None,
            view_mode: settings.view.start_view(),
            reader_open: false,
            link_copied: None,
            card_width: 720.,
            hold: mix::Hold::new(brisa_core::now(), &settings.mix),
            fresh: 0,
            refresh_asked: false,
            extras_open: false,
            list_state: ListState::new(0, ListAlignment::Top, px(600.)),
            wall_columns: 3,
            tile_width: 300.,
            focus_width: 640.,
            weak: cx.weak_entity(),
            selected: None,
            show_original: false,
            current: None,
            refreshing: false,
            loading_images: false,
            status,
            thumbs: cx.new(|cx| LruImages::new(KEEP_THUMBS, cx)),
            large: cx.new(|cx| LruImages::new(KEEP_LARGE, cx)),
            tiles: cx.new(|cx| LruImages::new(KEEP_TILES, cx)),
            medium_task: None,
            medium_done: false,
            pruned: false,
            reader_scroll: ScrollHandle::new(),
            focus,
            measured: false,
            refresh_task: None,
            image_task: None,
            _auto_refresh: auto,
            _subscriptions: subscriptions,
            settings_path: options.settings_path,
            settings,
            keys: options.keys,
            provider: options.provider,
            codex_home: options.codex_home,
            codex_refused: None,
            ai: AiState {
                has_key,
                no_keyring,
                ..AiState::default()
            },
            ai_priority: None,
            page_task: None,
            ai_task: None,
            ai_failures: 0,
            ai_retry_task: None,
            updates: options.updates,
            update: UpdateState::default(),
            update_loop: None,
            update_task: None,
            open: options.open,
            ask_menu: crate::ask::AskMenu::default(),
            ask_task: None,
            sync: crate::sync::SyncState::default(),
            window: Some(window.window_handle()),
            github: None,
            github_open: false,
            github_unread: 0,
            github_net: std::env::var_os("BRISA_SCREENSHOT").is_none(),
            github_checking: false,
            github_follow_task: None,
            health: None,
            health_open: false,
            health_level: None,
            health_services: 0,
            health_working: false,
            health_task: None,
            health_pending: None,
            ticker_unseen: 0,
            notify: options.notify.clone(),
            color_counts: [0; 5],
            color_names: Default::default(),
            color_wall: None,
            color_entries: Vec::new(),
            color_scroll: ScrollHandle::new(),
            color_rename: None,
            color_hover: None,
            dev: None,
            dev_open: false,
            dev_unseen: 0,
            dev_working: false,
            dev_task: None,
            dev_pending: false,
        };
        this.reload();
        this.reload_colors();
        // One light count; the area itself loads only when opened.
        if this.settings.github.show {
            this.github_count();
        }
        this.health_summary();
        // Channels added to the presets reach makers followed earlier.
        this.dev_refresh_presets();
        this.dev_summary();
        // A click on a notification brings Brisa and its Status area.
        let weak = cx.entity().downgrade();
        cx.on_system_notification_response(move |response, cx| {
            if let Some(view) = weak.upgrade() {
                view.update(cx, |this, cx| this.open_from_note(&response.tag, cx));
            }
        });
        this.fill_medium(cx);
        if this.settings.ai.provider() == AiProvider::Codex {
            this.refresh_access();
        }
        this.update_ai_status();
        this.start_sync(cx);
        if options.auto_refresh {
            this.start_updates(cx);
        } else {
            // Without a refresh at the start: the AI goes on with what is there.
            this.run_ai(cx);
        }
        this
    }

    // ---- Data ---------------------------------------------------------------

    /// Reads categories, sources, counters and the list again.
    pub(crate) fn reload(&mut self) {
        let Some(db) = &self.db else {
            return;
        };
        // Another mix: the walls mix anew. Nothing else moves them by
        // itself (stage 21): new articles wait for the pill.
        self.hold.follow_mix(brisa_core::now(), &self.settings.mix);
        let view = View {
            space: self.space(),
            filter: self.filter,
            query: &self.query,
            open: &self.open_folds,
            start: &self.start_open,
            hold: &mut self.hold,
        };
        match load(db, view, &self.settings.ai) {
            Ok(s) => {
                self.categories = s.categories;
                self.sources = s.sources;
                self.unread_total = s.unread_total;
                self.counts = s.counts;
                self.restyles = s.restyles;
                self.articles = s.articles;
                self.folded = s.folded;
                self.entries = s.entries;
                self.urgent = s.urgent;
                self.info = s.info;
                self.fresh = s.fresh;
            }
            Err(e) => self.status = e.into(),
        }
        if self.colors_open() {
            // The color wall shows its own articles.
            self.load_color_wall();
            return;
        }
        let current = self.current.as_ref().map(|a| a.id);
        self.selected = current.and_then(|id| self.articles.iter().position(|a| a.id == id));
        if let Some(key) = self.bundle_cursor
            && !self
                .entries
                .iter()
                .any(|e| matches!(e, Entry::Bundle(b) if b.key() == key))
        {
            self.bundle_cursor = None;
        }
        self.rebuild_items();
    }

    /// Only the counters (after reading an article).
    fn reload_counts(&mut self) {
        let Some(db) = &self.db else {
            return;
        };
        if let (Ok(c), Ok(s), Ok(t), Ok(r)) = (
            db.categories(),
            db.sources(),
            db.unread_total(),
            db.unread_marks(),
        ) {
            self.categories = c;
            self.sources = s;
            self.unread_total = t;
            self.counts = ai::counts(&r, &self.settings.ai);
        }
    }

    /// Ctrl+R: all sources now, in the background, unless a refresh runs.
    /// What it brings shows at once (asked for).
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.refreshing {
            self.refresh_asked = true;
        }
        self.start_refresh(false, cx);
    }

    /// The pill „N neue – zeigen“ or `r`: the wall mixes anew with what
    /// came in since, from the top (stage 21).
    pub(crate) fn show_new(&mut self, cx: &mut Context<Self>) {
        self.hold.renew(brisa_core::now(), &self.settings.mix, true);
        self.focus_done = false;
        self.bundle_cursor = None;
        self.reload();
        self.list_state.scroll_to(ListOffset::default());
        cx.notify();
    }

    /// The sources that are due (automatic refresh, a new source).
    pub(crate) fn refresh_due(&mut self, cx: &mut Context<Self>) {
        self.start_refresh(true, cx);
        self.health_tick(false, cx);
        self.dev_tick(false, cx);
    }

    /// A refresh nobody asked for, of all sources (tests: the automatic
    /// one without waiting for the interval).
    #[cfg(test)]
    pub(crate) fn refresh_unasked(&mut self, cx: &mut Context<Self>) {
        self.start_refresh(false, cx);
    }

    fn start_refresh(&mut self, only_due: bool, cx: &mut Context<Self>) {
        if self.refreshing || self.db.is_none() {
            return;
        }
        self.refreshing = true;
        if !only_due {
            self.status = t!("status.refreshing").into();
        }
        cx.notify();
        let path = self.db_path.clone();
        let fetch = self.fetch.clone();
        let feeds = self.settings.feeds.clone();
        let ticker_min = self.settings.ticker.minutes();
        let job = cx.background_executor().spawn(async move {
            let now = brisa_core::now();
            let mut plan = Plan::from_settings(&feeds, only_due, now);
            plan.ticker_min = ticker_min;
            brisa_core::refresh::refresh_file(&path, &*fetch, now, &plan)
        });
        self.refresh_task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| this.refresh_done(result, cx));
        }));
    }

    fn refresh_done(&mut self, result: Result<Summary, String>, cx: &mut Context<Self>) {
        self.refreshing = false;
        let asked = std::mem::take(&mut self.refresh_asked);
        // Nothing was due: everything stays as it is.
        if matches!(&result, Ok(s) if s.sources == 0) {
            cx.notify();
            return;
        }
        let result_news = result.as_ref().ok().map(|s| s.new_articles > 0);
        self.status = match result {
            Ok(s) => {
                let mut text = t!(
                    "status.refreshed",
                    time = brisa_core::time::clock(brisa_core::now()),
                    n = s.new_articles
                );
                if s.failed > 0 {
                    text.push_str(" · ");
                    text.push_str(&tn!("status.failed_sources", s.failed));
                }
                text
            }
            Err(e) => t!("status.refresh_failed", error = e),
        }
        .into();
        // Something new came in. Asked for, or nothing on the wall yet:
        // the walls mix anew, read ones sink. Else the wall stays as it is
        // and the pill counts what waits (stage 21).
        if matches!(&result_news, Some(true)) && (asked || self.entries.is_empty()) {
            self.hold.renew(brisa_core::now(), &self.settings.mix, true);
        }
        self.reload();
        self.load_images(cx);
        if !self.sync_then_ai(cx) {
            self.run_ai(cx);
        }
        self.github_check_follows(cx);
        // New articles: ticker feeds and watch words.
        self.health_tick(false, cx);
        cx.notify();
    }

    // ---- AI -----------------------------------------------------------------

    /// Counts what is open and what this month cost.
    pub(crate) fn update_ai_status(&mut self) {
        let Some(db) = &self.db else {
            return;
        };
        if let Ok(s) = work::status(db, &self.settings.ai, brisa_core::now()) {
            self.ai.open = s.open;
            self.ai.month_cost = s.month_cost_chf;
            self.ai.month_requests = s.month_requests;
        }
    }

    /// Whether the chosen provider can work: Claude and DeepSeek have a key
    /// in the keyring, Codex is signed in (`auth.json`, read without network).
    pub(crate) fn refresh_access(&mut self) {
        match self.settings.ai.provider() {
            provider @ (AiProvider::Claude | AiProvider::DeepSeek) => {
                self.ai.codex_login = None;
                self.ai.has_key =
                    self.ai.no_keyring.is_none() && matches!(self.keys.get(provider), Ok(Some(_)));
            }
            AiProvider::Codex => {
                let state = match &self.codex_home {
                    Some(home) => ai::codex::auth::login_state(home),
                    None => Err(LoginProblem::Missing),
                };
                self.ai.has_key = state.is_ok();
                self.ai.codex_login = state.err();
            }
        }
    }

    /// When `auth.json` of Codex last changed (`None`: no file).
    fn auth_time(&self) -> Option<std::time::SystemTime> {
        let home = self.codex_home.as_ref()?;
        std::fs::metadata(ai::codex::auth::auth_file(home))
            .and_then(|m| m.modified())
            .ok()
    }

    /// Starts the AI in the background, step by step, unless it runs: the
    /// running loop takes `ai_priority` with its next step.
    pub(crate) fn run_ai(&mut self, cx: &mut Context<Self>) {
        if self.settings.ai.provider() == AiProvider::Codex
            && !self.ai.has_key
            && self.codex_refused != Some(self.auth_time())
        {
            // Maybe signed in meanwhile (`codex login`): one file read.
            self.codex_refused = None;
            self.refresh_access();
            if self.ai.has_key {
                self.ai.problem = None;
            }
        }
        if self.db.is_none() || !self.ai.has_key || self.ai.running {
            return;
        }
        self.ai.running = true;
        self.ai_retry_task = None;
        let path = self.db_path.clone();
        let keys = self.keys.clone();
        let make = self.provider.clone();
        let codex_home = self.codex_home.clone();
        let fetch = self.fetch.clone();
        cx.notify();
        self.ai_task = Some(cx.spawn(async move |this, cx| {
            let mut provider: Option<Arc<dyn Provider>> = None;
            // What the provider was made for: another choice in the
            // settings makes a new one.
            let mut made_for: Option<(AiProvider, String)> = None;
            let mut stop: Option<Stop> = None;
            for _ in 0..AI_STEPS {
                let Ok((priority, settings)) = this.update(cx, |this, _| {
                    (this.ai_priority.take(), this.settings.ai.clone())
                }) else {
                    return;
                };
                let wanted = (settings.provider(), settings.codex_model());
                if made_for.as_ref() != Some(&wanted) {
                    provider = None;
                }
                made_for = Some(wanted);
                let (keys, make, given, home, fetch) = (
                    keys.clone(),
                    make.clone(),
                    provider.clone(),
                    codex_home.clone(),
                    fetch.clone(),
                );
                let path = path.clone();
                let (made, result) = cx
                    .background_executor()
                    .spawn(async move {
                        ai_step(
                            &path, given, &*keys, home, &make, &fetch, &settings, priority,
                        )
                    })
                    .await;
                provider = made;
                let report = match result {
                    Ok(report) => report,
                    Err(e) => {
                        stop = Some(Stop::Error(AiError::BadResponse(e)));
                        break;
                    }
                };
                let worked = report.saved > 0 || report.refused > 0 || report.requests > 0;
                let more = report.more;
                stop = report.stop;
                if this
                    .update(cx, |this, cx| {
                        if worked {
                            this.reload();
                            this.reload_current_ai();
                            this.github_reload();
                        }
                        this.update_ai_status();
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
                if stop.is_some() || !more {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| this.ai_done(stop, cx));
        }));
    }

    fn ai_done(&mut self, stop: Option<Stop>, cx: &mut Context<Self>) {
        self.ai.running = false;
        self.update_ai_status();
        let transient = stop.as_ref().is_some_and(Stop::is_transient);
        if transient {
            self.ai_failures += 1;
            let wait = retry_wait(stop.as_ref(), self.ai_failures);
            self.ai_retry_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |this, cx| this.run_ai(cx));
            }));
        } else {
            self.ai_failures = 0;
        }
        if stop == Some(Stop::NoKey) {
            self.ai.has_key = false;
        }
        if let Some(Stop::Error(AiError::CodexLogin(problem))) = &stop {
            self.ai.has_key = false;
            self.ai.codex_login = Some(problem.clone());
            self.codex_refused = Some(self.auth_time());
        }
        self.ai.problem = stop;
        // An article opened while it was stopping: start again for it.
        if self.ai_priority.is_some() && self.ai.problem.is_none() {
            self.run_ai(cx);
        }
        cx.notify();
    }

    /// Reads the open article again after an AI step.
    pub(crate) fn reload_current_ai(&mut self) {
        let (Some(db), Some(current)) = (&self.db, &self.current) else {
            return;
        };
        if let Ok(Some(article)) = db.article(current.id) {
            self.current = Some(article);
        }
    }

    /// The feed had only a teaser: the whole article from its page first
    /// (`brisa_core::page`), then the AI. Also without AI.
    fn load_page(&mut self, cx: &mut Context<Self>) {
        let (Some(db), Some(current)) = (&self.db, &self.current) else {
            return;
        };
        let id = current.id;
        if !matches!(db.page_job(id), Ok(Some(_))) {
            self.ask_ai_for_current(cx);
            return;
        }
        let (path, fetch) = (self.db_path.clone(), self.fetch.clone());
        let job = cx.background_executor().spawn(async move {
            let db = Db::open(&path)?;
            brisa_core::page::fill(&db, &*fetch, id)
        });
        self.page_task = Some(cx.spawn(async move |this, cx| {
            let changed = matches!(job.await, Ok(true));
            let _ = this.update(cx, |this, cx| {
                if changed {
                    this.reload_current_ai();
                }
                if this.current.as_ref().is_some_and(|c| c.id == id) {
                    this.ask_ai_for_current(cx);
                }
                cx.notify();
            });
        }));
    }

    /// The AI should do the open article first (summary on opening).
    fn ask_ai_for_current(&mut self, cx: &mut Context<Self>) {
        let Some(article) = &self.current else {
            return;
        };
        let wanted = article.overview == JobState::Pending
            || (article.overview == JobState::Done && article.summary == JobState::Pending);
        if wanted && self.ai.has_key {
            self.ai_priority = Some(article.id);
            self.run_ai(cx);
        }
    }

    /// The settings were saved: store them, then go on with the AI. The
    /// theme follows with [`crate::theme::apply`] (needs the window).
    pub(crate) fn apply_settings(
        &mut self,
        settings: Settings,
        key: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if let Some(key) = &key {
            self.keys.set(settings.ai.provider(), key)?;
        }
        let mut settings = settings;
        // The sync folder is set in its own section, not by this dialog.
        settings.sync = self.settings.sync.clone();
        brisa_core::settings::save(&self.settings_path, &settings)?;
        let styles = |s: &AiSettings| -> Vec<Style> {
            self.categories.iter().map(|c| s.style(&c.name)).collect()
        };
        if styles(&settings.ai) != styles(&self.settings.ai) {
            // Another style: ask again.
            self.restyle_later = false;
        }
        self.settings = settings;
        if !self.settings.github.show {
            self.leave_github();
        }
        if !self.settings.dev.show {
            self.leave_dev();
        }
        // Areas of „Stöbern“ shown or hidden.
        self.github_reload();
        // A new key, another provider or other settings: try again from
        // the start.
        self.codex_refused = None;
        self.refresh_access();
        self.ai.problem = None;
        self.ai_failures = 0;
        self.reload();
        self.update_ai_status();
        self.run_ai(cx);
        self.sync_local_change(crate::sync::Doc::Settings, cx);
        cx.notify();
        Ok(())
    }

    pub(crate) fn remove_key(
        &mut self,
        provider: AiProvider,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.keys.delete(provider)?;
        self.refresh_access();
        self.ai.problem = None;
        cx.notify();
        Ok(())
    }

    pub(crate) fn ai_parts(&self) -> crate::prefs::AiParts {
        crate::prefs::AiParts {
            keys: self.keys.clone(),
            make: self.provider.clone(),
            db_path: self.db_path.clone(),
            codex_home: self.codex_home.clone(),
        }
    }

    /// Articles „Neu einstufen“ would rate again.
    pub(crate) fn rerate_count(&self) -> usize {
        self.db
            .as_ref()
            .and_then(|db| db.count_since(brisa_core::now() - work::WINDOW_SECS).ok())
            .unwrap_or(0)
    }

    /// „Neu einstufen“: the last 7 days again.
    pub(crate) fn rerate(&mut self, cx: &mut Context<Self>) -> Result<usize, String> {
        let Some(db) = &self.db else {
            return Ok(0);
        };
        let n = db
            .reset_ai(brisa_core::now() - work::WINDOW_SECS)
            .map_err(|e| t!("error.database", error = e))?;
        self.ai.problem = None;
        self.update_ai_status();
        self.run_ai(cx);
        cx.notify();
        Ok(n)
    }

    /// The question above the list: what to prepare again, and what it
    /// costs. `None` when there is nothing to ask (or „Nicht jetzt“).
    pub(crate) fn restyle_question(&self) -> Option<(String, String)> {
        if self.restyle_later || !self.ai.has_key || self.restyles.is_empty() {
            return None;
        }
        let articles: usize = self.restyles.iter().map(|r| r.articles).sum();
        let names = self
            .restyles
            .iter()
            .map(|r| {
                t!(
                    "restyle.now",
                    category = r.category,
                    style = r.style.label()
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let detail = tn!(
            "restyle.question",
            articles,
            days = work::DAYS,
            cost = ai::francs(ai::estimate_chf(
                self.settings.ai.provider(),
                articles,
                brisa_core::now()
            ))
        );
        Some((names, detail))
    }

    /// „Neu aufbereiten“: the articles of these categories again, in the
    /// style they have now.
    pub(crate) fn restyle(&mut self, cx: &mut Context<Self>) -> Result<usize, String> {
        let Some(db) = &self.db else {
            return Ok(0);
        };
        let since = brisa_core::now() - work::WINDOW_SECS;
        let mut n = 0;
        for r in &self.restyles {
            n += db
                .restyle(r.category_id, r.style, since)
                .map_err(|e| t!("error.database", error = e))?;
        }
        self.ai.problem = None;
        self.reload();
        self.update_ai_status();
        self.run_ai(cx);
        cx.notify();
        Ok(n)
    }

    /// „Nicht jetzt“.
    pub(crate) fn restyle_later(&mut self, cx: &mut Context<Self>) {
        self.restyle_later = true;
        cx.notify();
    }

    /// Looks for and loads images in the background, a few at a time; the
    /// list reloads after each step, so they appear bit by bit.
    pub(crate) fn load_images(&mut self, cx: &mut Context<Self>) {
        if self.loading_images || self.db.is_none() {
            return;
        }
        self.loading_images = true;
        let path = self.db_path.clone();
        let cache = self.images.clone();
        let fetch = self.fetch.clone();
        let prune = !std::mem::replace(&mut self.pruned, true);
        self.image_task = Some(cx.spawn(async move |this, cx| {
            for _ in 0..IMAGE_STEPS {
                let (path, cache, fetch) = (path.clone(), cache.clone(), fetch.clone());
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let db = Db::open(&path)?;
                        images::step(
                            &db,
                            &cache,
                            &*fetch,
                            images::Batch::default(),
                            brisa_core::now(),
                        )
                    })
                    .await;
                let go_on = matches!(&result, Ok(r) if r.worked() && !r.offline);
                let worked = matches!(&result, Ok(r) if r.worked());
                if this
                    .update(cx, |this, cx| {
                        if worked {
                            this.reload();
                            this.reload_current();
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
                if !go_on {
                    break;
                }
            }
            // Once per start: files no article needs any more.
            if prune {
                let cache = cache.clone();
                cx.background_executor()
                    .spawn(async move {
                        if let Ok(urls) = Db::open(&path)
                            .and_then(|db| db.cached_image_urls().map_err(|e| e.to_string()))
                        {
                            cache.prune(&urls);
                        }
                    })
                    .await;
            }
            let _ = this.update(cx, |this, cx| {
                this.loading_images = false;
                cx.notify();
            });
        }));
    }

    /// Reads the open article again (its image may have arrived).
    fn reload_current(&mut self) {
        let (Some(db), Some(current)) = (&self.db, &self.current) else {
            return;
        };
        if current.image_state == ImageState::Pending
            && let Ok(Some(article)) = db.article(current.id)
        {
            self.current = Some(article);
        }
    }

    pub(crate) fn select_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.leave_github();
        self.filter = filter;
        if filter == Filter::All {
            self.cross = None;
        }
        self.focus_done = false;
        self.reload();
        self.list_state.scroll_to(ListOffset::default());
        cx.notify();
    }

    /// The search words changed: the list follows at once (the index is
    /// fast enough for each keystroke).
    pub(crate) fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        if query == self.query {
            return;
        }
        self.query = query;
        self.reload();
        self.list_state.scroll_to(ListOffset::default());
        cx.notify();
    }

    /// Ctrl+F: into the search field, its text selected.
    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
    }

    /// „Anzeigen“ / „Einklappen“ for the folded rows of a category.
    pub(crate) fn toggle_fold(&mut self, category_id: i64, cx: &mut Context<Self>) {
        match self.open_folds.iter().position(|id| *id == category_id) {
            Some(ix) => {
                self.open_folds.remove(ix);
            }
            None => self.open_folds.push(category_id),
        }
        self.reload();
        cx.notify();
    }

    /// Light, dark or like the system (palette, settings).
    pub(crate) fn set_appearance(
        &mut self,
        appearance: brisa_core::settings::Appearance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut settings = self.settings.clone();
        settings.view.set_appearance(appearance);
        if let Err(e) = brisa_core::settings::save(&self.settings_path, &settings) {
            self.status = e.into();
        }
        self.settings = settings;
        crate::theme::apply(appearance, window, cx);
        self.sync_local_change(crate::sync::Doc::Settings, cx);
        cx.notify();
    }

    /// „Sprache“ (settings, palette): applies at once and stays on this
    /// device (`[view] language`, never in the sync folder).
    pub(crate) fn set_language(
        &mut self,
        choice: brisa_core::settings::LanguageChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut settings = self.settings.clone();
        settings.view.set_language(choice);
        let saved = brisa_core::settings::save(&self.settings_path, &settings);
        self.settings = settings;
        brisa_core::i18n::set_lang(choice.resolve());
        self.relabel(window, cx);
        if let Err(e) = saved {
            self.status = e.into();
        }
    }

    /// After a language switch: the texts kept outside of `render`.
    pub(crate) fn relabel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = search_placeholder();
        self.search
            .update(cx, |s, cx| s.set_placeholder(placeholder, window, cx));
        self.status = t!("status.ready").into();
        self.reload();
        self.update_ai_status();
        cx.notify();
    }

    /// Opens article `ix` of the list in the reader and marks it read.
    pub(crate) fn open_index(&mut self, ix: usize, cx: &mut Context<Self>) {
        let (Some(row), Some(db)) = (self.articles.get_mut(ix), &self.db) else {
            return;
        };
        let mut now_read = None;
        if !row.read {
            match db.set_read(row.id, true) {
                Ok(()) => {
                    row.read = true;
                    now_read = Some(row.id);
                    // It keeps its place on the wall.
                    self.hold.note_read(row.id);
                }
                Err(e) => self.status = t!("error.database", error = e).into(),
            }
        }
        match db.article(row.id) {
            Ok(article) => self.current = article,
            Err(e) => self.status = t!("error.database", error = e).into(),
        }
        self.selected = Some(ix);
        self.bundle_cursor = None;
        self.focus_done = false;
        // On the wall (and in „Leicht“, „Dringend“) a click opens the
        // reader beside it; the focus pages without it.
        if self.layout().reader_beside() {
            self.reader_open = true;
        }
        self.show_original = false;
        self.extras_open = false;
        self.reload_counts();
        self.reveal_cursor();
        self.reader_scroll.set_offset(point(px(0.), px(0.)));
        self.load_page(cx);
        if let Some(id) = now_read {
            self.sync_read(id, true, cx);
        }
        cx.notify();
    }

    pub(crate) fn toggle_read(&mut self, cx: &mut Context<Self>) {
        let (Some(article), Some(db)) = (self.current.as_mut(), &self.db) else {
            return;
        };
        let read = !article.read;
        if let Err(e) = db.set_read(article.id, read) {
            self.status = t!("error.database", error = e).into();
            return;
        }
        article.read = read;
        let id = article.id;
        if let Some(row) = self.articles.iter_mut().find(|r| r.id == id) {
            row.read = read;
        }
        self.reload_counts();
        self.sync_read(id, read, cx);
        cx.notify();
    }

    /// „Nochmal versuchen“: the failed reading help of the open article is
    /// asked again, first.
    pub(crate) fn retry_reading(&mut self, cx: &mut Context<Self>) {
        let (Some(article), Some(db)) = (self.current.as_mut(), &self.db) else {
            return;
        };
        if let Err(e) = db.retry_reading(article.id) {
            self.status = t!("error.database", error = e).into();
            return;
        }
        article.summary = JobState::Pending;
        self.ai_priority = Some(article.id);
        self.run_ai(cx);
        cx.notify();
    }

    /// Original ↔ German reading version (only if there is one).
    pub(crate) fn toggle_original(&mut self, cx: &mut Context<Self>) {
        if self
            .current
            .as_ref()
            .is_some_and(|a| a.reading_de.is_some())
        {
            self.show_original = !self.show_original;
            self.reader_scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
    }

    /// Scrolls the reader down by `y` pixels (screenshots).
    #[cfg(feature = "screenshot")]
    pub(crate) fn scroll_reader(&mut self, y: f32, cx: &mut Context<Self>) {
        self.reader_scroll.set_offset(point(px(0.), px(-y)));
        cx.notify();
    }

    /// The article's source writes in the target language: no reading
    /// version, the original is the text.
    fn same_language(&self, article: &Article) -> bool {
        ai::same_language(
            &self.settings.ai,
            article.language.as_deref(),
            &article.title,
            &article.content,
        )
    }

    /// The AI is still writing the reading version of `article`.
    /// The reading version is in the interface language („Deutsche
    /// Fassung“, „English version“); else it is called „Lesefassung“.
    fn reading_in_own_language(&self) -> bool {
        self.settings.ai.target_code() == Some(brisa_core::i18n::lang().code())
    }

    fn reading_pending(&self, article: &Article) -> bool {
        let blocked = self.ai.problem.as_ref().is_some_and(|p| !p.is_transient());
        article.summary == JobState::Pending
            && article.overview != JobState::Refused
            && article.reading_de.is_none()
            && !self.same_language(article)
            && self.ai.has_key
            && !blocked
    }

    fn open_in_browser(&mut self, cx: &mut Context<Self>) {
        let Some(article) = &self.current else {
            return;
        };
        match article
            .link
            .as_deref()
            .and_then(brisa_core::links::safe_link)
        {
            Some(link) => cx.open_url(&link),
            None => {
                self.status = t!("status.bad_link").into();
                cx.notify();
            }
        }
    }

    /// Copies the article's link; the button shows a check for a moment.
    fn copy_link(&mut self, cx: &mut Context<Self>) {
        let Some(article) = &self.current else {
            return;
        };
        let Some(link) = article
            .link
            .as_deref()
            .and_then(brisa_core::links::safe_link)
        else {
            self.status = t!("status.bad_link").into();
            cx.notify();
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(link.to_string()));
        let id = article.id;
        self.link_copied = Some(id);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LINK_COPIED).await;
            let _ = this.update(cx, |this, cx| {
                if this.link_copied == Some(id) {
                    this.link_copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    // ---- Actions ------------------------------------------------------------

    fn on_refresh(&mut self, _: &Refresh, _: &mut Window, cx: &mut Context<Self>) {
        self.refresh(cx);
    }

    /// `b`: the color used last on the chosen article or project.
    fn on_mark_last(&mut self, _: &MarkLast, _: &mut Window, cx: &mut Context<Self>) {
        if !self.mark_last(cx) {
            cx.propagate();
        }
    }

    /// `1`–`5`: a color on the chosen article or project, or off.
    fn on_color(&mut self, n: i64, cx: &mut Context<Self>) {
        let done = brisa_core::marks::Color::from_number(n).is_some_and(|c| self.color_key(c, cx));
        if !done {
            cx.propagate();
        }
    }

    fn on_show_new(&mut self, _: &ShowNew, _: &mut Window, cx: &mut Context<Self>) {
        if self.fresh > 0 {
            self.show_new(cx);
        }
    }

    // The single keys (j/k/m/o/t, arrows, Enter) rest while text is
    // selected: the selection is kept for copying, Esc or a click ends it.

    fn on_next(&mut self, _: &NextArticle, window: &mut Window, cx: &mut Context<Self>) {
        if !TextSelection::has_selection(window, cx) {
            self.step(1, cx);
        }
    }

    fn on_prev(&mut self, _: &PrevArticle, window: &mut Window, cx: &mut Context<Self>) {
        if !TextSelection::has_selection(window, cx) {
            self.step(-1, cx);
        }
    }

    fn on_toggle_read(&mut self, _: &ToggleRead, window: &mut Window, cx: &mut Context<Self>) {
        if !TextSelection::has_selection(window, cx) {
            self.toggle_read(cx);
        }
    }

    fn on_open_in_browser(
        &mut self,
        _: &OpenInBrowser,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if TextSelection::has_selection(window, cx) {
            return;
        }
        // Enter on a bundle opens it (or closes it again).
        match self.bundle_cursor {
            Some(key) => {
                self.start_open.toggle_bundle(key);
                self.reload();
                self.reveal_cursor();
                cx.notify();
            }
            None => self.open_in_browser(cx),
        }
    }

    fn on_ask_ai(&mut self, _: &AskAi, window: &mut Window, cx: &mut Context<Self>) {
        if !TextSelection::has_selection(window, cx) {
            self.ask_ai(None, None, cx);
        }
    }

    fn on_toggle_original(
        &mut self,
        _: &ToggleOriginal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !TextSelection::has_selection(window, cx) {
            self.toggle_original(cx);
        }
    }

    /// Ctrl+C / Cmd+C and „Kopieren“: the selected text, as plain text.
    fn on_copy(&mut self, _: &CopyText, window: &mut Window, cx: &mut Context<Self>) {
        let text = TextSelection::selected_text(window, cx);
        if text.is_empty() {
            cx.propagate();
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    fn on_clear_selection(
        &mut self,
        _: &ClearSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if TextSelection::has_selection(window, cx) {
            TextSelection::clear(window, cx);
            cx.notify();
        } else if self.mix_panel.is_some() {
            self.mix_panel = None;
            window.focus(&self.focus, cx);
            cx.notify();
        } else if ((self.github_open() || self.colors_open()) && self.github_close_card(cx))
            || (self.dev_open() && self.dev_close_card(cx))
        {
        } else if self.reader_open && self.layout() != crate::start::Layout::List {
            self.close_card(cx);
        } else {
            cx.propagate();
        }
    }

    fn on_quit(&mut self, _: &Quit, _: &mut Window, cx: &mut Context<Self>) {
        self.flush_sync();
        cx.quit();
    }

    fn on_open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(window, cx);
    }

    fn on_open_palette(&mut self, _: &OpenPalette, window: &mut Window, cx: &mut Context<Self>) {
        self.open_palette(window, cx);
    }

    fn on_focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_search(window, cx);
    }

    fn on_add_source(&mut self, _: &AddSource, window: &mut Window, cx: &mut Context<Self>) {
        self.open_add_source(window, cx);
    }

    fn on_manage_sources(
        &mut self,
        _: &ManageSources,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_manage(false, window, cx);
    }

    fn on_add_category(&mut self, _: &AddCategory, window: &mut Window, cx: &mut Context<Self>) {
        self.open_manage(true, window, cx);
    }

    /// Light ↔ dark (from „Wie das System“: the other one of what shows).
    fn on_toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        use brisa_core::settings::Appearance;
        let next = if cx.theme().is_dark() {
            Appearance::Light
        } else {
            Appearance::Dark
        };
        self.set_appearance(next, window, cx);
    }

    /// Deutsch ↔ English (palette): the other one of what shows.
    fn on_toggle_language(
        &mut self,
        _: &ToggleLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use brisa_core::i18n::Lang;
        use brisa_core::settings::LanguageChoice;
        let next = match brisa_core::i18n::lang() {
            Lang::De => Lang::En,
            Lang::En => Lang::De,
        };
        self.set_language(LanguageChoice::Fixed(next), window, cx);
    }

    fn on_import_opml(&mut self, _: &ImportOpml, window: &mut Window, cx: &mut Context<Self>) {
        self.import_opml(window, cx);
    }

    fn on_export_opml(&mut self, _: &ExportOpml, _: &mut Window, cx: &mut Context<Self>) {
        self.export_opml(cx);
    }

    fn on_rerate(&mut self, _: &Rerate, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings_at(crate::prefs::Page::Ai, true, window, cx);
    }

    // ---- Rendering ----------------------------------------------------------

    pub(crate) fn filter_title(&self) -> String {
        match self.filter {
            Filter::All => t!("nav.all_articles").into(),
            Filter::Mine => t!("nav.mine").into(),
            Filter::Important => t!("nav.important").into(),
            Filter::Mark(mark) => mark.label().into(),
            Filter::Category(id) => self
                .categories
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.name.clone())
                .unwrap_or_default(),
            Filter::Source(id) => self
                .sources
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.title.clone())
                .unwrap_or_default(),
        }
    }

    fn filter_unread(&self) -> i64 {
        match self.filter {
            Filter::All => self.unread_total - self.counts.folded_total(),
            Filter::Mine => self.counts.mine,
            Filter::Important => self.counts.important,
            Filter::Mark(mark) => self.mark_count(mark),
            Filter::Category(id) => self
                .categories
                .iter()
                .find(|c| c.id == id)
                .map_or(0, |c| c.unread - self.counts.folded_in_category(id)),
            Filter::Source(id) => self
                .sources
                .iter()
                .find(|s| s.id == id)
                .map_or(0, |s| s.unread - self.counts.folded_in_source(id)),
        }
    }

    fn mark_count(&self, mark: Mark) -> i64 {
        self.counts
            .marks
            .iter()
            .find(|(m, _)| *m == mark)
            .map_or(0, |(_, n)| *n)
    }

    /// There is a category of style „News“: the news filters make sense.
    pub(crate) fn has_news(&self) -> bool {
        self.categories
            .iter()
            .any(|c| self.settings.ai.style(&c.name) == Style::News)
    }

    /// One entry on the left: „Alle“, a category or a source.
    fn nav_item(&self, item: NavItem, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let NavItem {
            id,
            label,
            count,
            filter,
            source,
            warning,
            lead,
        } = item;
        let active = self.filter == filter
            && !self.github_open()
            && !self.health_open()
            && !self.colors_open()
            && !self.dev_open();
        let warning_id = ElementId::from(SharedString::from(format!("{id}-warning")));
        div()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .flex()
            .items_center()
            .gap_2()
            .mx_2()
            .h(px(if source { 26. } else { 30. }))
            .pl(px(if source { 20. } else { 10. }))
            .pr_2()
            .rounded_md()
            .cursor_pointer()
            .when(source, |d| d.text_xs())
            .when(!source, |d| d.font_weight(FontWeight::MEDIUM))
            .text_color(if source && !active {
                theme.muted_foreground
            } else {
                theme.sidebar_foreground
            })
            .when(active, |d| {
                d.bg(theme.list_active).text_color(theme.foreground)
            })
            .when(!active, |d| d.hover(|s| s.bg(theme.sidebar_accent)))
            .on_click(cx.listener(move |this, _, _, cx| this.select_filter(filter, cx)))
            .children(lead)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(label),
            )
            .when_some(warning, |d, message| {
                d.child(
                    div()
                        .id(warning_id)
                        .flex_none()
                        .text_color(theme.warning)
                        .child(Icon::new(IconName::TriangleAlert).xsmall())
                        .tooltip(move |window, cx| {
                            Tooltip::new(t!("nav.last_fetch_failed", error = message))
                                .build(window, cx)
                        }),
                )
            })
            .when(count > 0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(if active {
                            theme.primary
                        } else {
                            theme.muted_foreground
                        })
                        .child(count.to_string()),
                )
            })
    }

    /// „Status“ in the sidebar (stage 26): the worst light, unseen ticker
    /// lines.
    fn health_nav_item(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let active = self.health_open();
        let count = self.ticker_unseen;
        let color = self
            .health_level
            .map(|l| crate::status::level_color(l, cx))
            .unwrap_or(theme.muted_foreground);
        let theme = cx.theme();
        div()
            .id("nav-health")
            .debug_selector(|| "nav-health".into())
            .flex()
            .items_center()
            .gap_2()
            .mx_2()
            .h(px(30.))
            .pl(px(10.))
            .pr_2()
            .rounded_md()
            .cursor_pointer()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.sidebar_foreground)
            .when(active, |d| {
                d.bg(theme.list_active).text_color(theme.foreground)
            })
            .when(!active, |d| d.hover(|s| s.bg(theme.sidebar_accent)))
            .on_click(cx.listener(|this, _, window, cx| this.open_health(window, cx)))
            .child(
                Icon::new(Ph::Pulse.when_on(active))
                    .xsmall()
                    .text_color(color),
            )
            .child(div().flex_1().min_w_0().child(t!("health.title")))
            .when(count > 0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.primary)
                        .child(count.to_string()),
                )
            })
            .into_any_element()
    }

    /// „GitHub“ in the sidebar (stage 24), the number of unread versions.
    fn github_nav_item(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let active = self.github_open();
        let count = self.github_unread;
        div()
            .id("nav-github")
            .debug_selector(|| "nav-github".into())
            .flex()
            .items_center()
            .gap_2()
            .mx_2()
            .h(px(30.))
            .pl(px(10.))
            .pr_2()
            .rounded_md()
            .cursor_pointer()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.sidebar_foreground)
            .when(active, |d| {
                d.bg(theme.list_active).text_color(theme.foreground)
            })
            .when(!active, |d| d.hover(|s| s.bg(theme.sidebar_accent)))
            .on_click(cx.listener(|this, _, window, cx| this.open_github(window, cx)))
            .child(
                Icon::new(Ph::GithubLogo.when_on(active))
                    .xsmall()
                    .text_color(theme.muted_foreground),
            )
            .child(div().flex_1().min_w_0().child(t!("github.title")))
            .when(count > 0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.primary)
                        .child(count.to_string()),
                )
            })
            .into_any_element()
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut items: Vec<AnyElement> = vec![
            self.nav_item(
                NavItem {
                    id: "nav-all".into(),
                    label: t!("nav.all").into(),
                    count: self.unread_total - self.counts.folded_total(),
                    filter: Filter::All,
                    source: false,
                    warning: None,
                    lead: Some(
                        Icon::new(IconName::Inbox)
                            .xsmall()
                            .text_color(cx.theme().muted_foreground)
                            .into_any_element(),
                    ),
                },
                cx,
            )
            .into_any_element(),
            self.nav_item(
                NavItem {
                    id: "nav-mine".into(),
                    label: t!("nav.mine").into(),
                    count: self.counts.mine,
                    filter: Filter::Mine,
                    source: false,
                    warning: None,
                    lead: Some(
                        Icon::new(Ph::Flame)
                            .xsmall()
                            .text_color(cx.theme().danger)
                            .into_any_element(),
                    ),
                },
                cx,
            )
            .into_any_element(),
        ];
        if self.has_news() {
            items.push(
                self.nav_item(
                    NavItem {
                        id: "nav-important".into(),
                        label: t!("nav.important").into(),
                        count: self.counts.important,
                        filter: Filter::Important,
                        source: false,
                        warning: None,
                        lead: Some(
                            Icon::new(Ph::Star)
                                .xsmall()
                                .text_color(cx.theme().warning)
                                .into_any_element(),
                        ),
                    },
                    cx,
                )
                .into_any_element(),
            );
            for mark in Mark::ALL {
                let color = if mark == Mark::NewModel {
                    cx.theme().primary
                } else {
                    cx.theme().muted_foreground
                };
                items.push(
                    self.nav_item(
                        NavItem {
                            id: format!("nav-mark-{}", mark.key()),
                            label: mark.label().into(),
                            count: self.mark_count(mark),
                            filter: Filter::Mark(mark),
                            source: true,
                            warning: None,
                            lead: Some(
                                Icon::new(mark_icon(mark))
                                    .size(px(13.))
                                    .text_color(color)
                                    .into_any_element(),
                            ),
                        },
                        cx,
                    )
                    .into_any_element(),
                );
            }
        }
        for (position, category) in self.categories.iter().enumerate() {
            let color = crate::theme::category_color(position, cx);
            items.push(div().h(px(8.)).into_any_element());
            items.push(
                self.nav_item(
                    NavItem {
                        id: format!("nav-category-{}", category.id),
                        label: category.name.clone(),
                        count: category.unread - self.counts.folded_in_category(category.id),
                        filter: Filter::Category(category.id),
                        source: false,
                        warning: None,
                        lead: Some(
                            div()
                                .debug_selector({
                                    let id = category.id;
                                    move || format!("dot-category-{id}")
                                })
                                .flex_none()
                                .mx(px(2.))
                                .size(px(9.))
                                .rounded_full()
                                .bg(color)
                                .into_any_element(),
                        ),
                    },
                    cx,
                )
                .into_any_element(),
            );
            for source in self.sources.iter().filter(|s| s.category_id == category.id) {
                let badge = self.source_badge(source, color, 14.).into_any_element();
                items.push(
                    self.nav_item(
                        NavItem {
                            id: format!("nav-source-{}", source.id),
                            label: source.title.clone(),
                            count: source.unread - self.counts.folded_in_source(source.id),
                            filter: Filter::Source(source.id),
                            source: true,
                            warning: source.last_error.clone(),
                            lead: Some(badge),
                        },
                        cx,
                    )
                    .into_any_element(),
                );
            }
        }
        if self.settings.status.show || self.settings.dev.show || self.settings.github.show {
            items.push(div().h(px(8.)).into_any_element());
        }
        if self.settings.status.show {
            items.push(self.health_nav_item(cx));
        }
        if self.settings.dev.show {
            items.push(self.dev_nav_item(cx));
        }
        if self.settings.github.show {
            items.push(self.github_nav_item(cx));
        }
        items.extend(self.sidebar_colors(cx));
        items.push(
            div()
                .debug_selector(|| "open-manage".into())
                .mt_3()
                .mx_2()
                .child(
                    Button::new("open-manage")
                        .ghost()
                        .small()
                        .icon(Icon::new(Ph::Rss).text_color(cx.theme().muted_foreground))
                        .label(t!("nav.manage_sources"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_manage(false, window, cx)),
                        ),
                )
                .into_any_element(),
        );
        let theme = cx.theme();
        div()
            .w(px(250.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(
                div()
                    .h(px(44.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_4()
                    .child(
                        div().debug_selector(|| "hide-sidebar".into()).child(
                            Button::new("hide-sidebar")
                                .ghost()
                                .small()
                                .icon(Icon::new(Ph::SidebarSimple))
                                .tooltip(t!("start.sidebar_hide"))
                                .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.primary)
                            .child("Brisa"),
                    )
                    .child(
                        div().debug_selector(|| "add-source".into()).child(
                            Button::new("add-source")
                                .ghost()
                                .small()
                                .icon(Icon::new(Ph::Plus))
                                .tooltip(t!("nav.add_source", key = crate::shortcut("n")))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_add_source(window, cx)
                                })),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "open-settings".into()).child(
                            Button::new("open-settings")
                                .ghost()
                                .small()
                                .icon(Icon::new(Ph::GearSix))
                                .tooltip(t!("nav.settings", key = crate::shortcut(",")))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_settings(window, cx)
                                })),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "refresh".into()).child(
                            Button::new("refresh")
                                .ghost()
                                .small()
                                .icon(IconName::RefreshCw)
                                .loading(self.refreshing)
                                .tooltip(t!("nav.refresh", key = crate::shortcut("r")))
                                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                        ),
                    ),
            )
            .child(
                div()
                    .id("nav")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pb_2()
                    .children(items),
            )
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(theme.sidebar_border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().debug_selector(|| "status".into()).child(
                        if self.status.is_empty() {
                            SharedString::from(t!("status.ready"))
                        } else {
                            self.status.clone()
                        },
                    ))
                    .children(self.render_ai_status(cx))
                    .children(self.render_sync_status(cx))
                    .children(self.render_update_note(cx)),
            )
    }

    /// „Update 0.4.1 installiert …“ with „Jetzt neu starten“.
    fn render_update_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let version = self.update.installed.clone()?;
        let theme = cx.theme();
        Some(
            div()
                .debug_selector(|| "update-note".into())
                .mt_1()
                .flex()
                .flex_col()
                .gap_1p5()
                .p_2()
                .rounded_md()
                .bg(theme.primary.opacity(0.12))
                .text_color(theme.foreground)
                .child(t!("update.installed", version = version))
                .child(
                    div().debug_selector(|| "update-restart".into()).child(
                        Button::new("update-restart")
                            .primary()
                            .xsmall()
                            .label(t!("update.restart_now"))
                            .on_click(cx.listener(|this, _, _, cx| this.restart_now(cx))),
                    ),
                )
                .into_any_element(),
        )
    }

    /// „KI: 12 offen · 0.42 Fr. diesen Monat“, or the problem; a click opens
    /// the settings.
    pub(crate) fn ai_status_text(&self) -> (SharedString, bool) {
        let codex = self.settings.ai.provider() == AiProvider::Codex;
        if codex && !self.ai.has_key {
            // Short: the page „KI“ says what is wrong and what to do.
            return (t!("ai_status.codex_off").into(), true);
        }
        let cost = if codex {
            t!("codex.subscription").to_string()
        } else {
            ai::francs(self.ai.month_cost)
        };
        if !codex && self.ai.no_keyring.is_some() {
            return (t!("ai_status.no_keyring").into(), true);
        }
        if !self.ai.has_key {
            return (t!("ai_status.no_key").into(), true);
        }
        if let Some(problem) = &self.ai.problem {
            let waiting = problem.is_transient();
            return (
                t!(
                    "ai_status.problem",
                    problem = problem.describe(),
                    cost = cost
                )
                .into(),
                !waiting,
            );
        }
        let text = match (codex, self.ai.running, self.ai.open) {
            (true, true, open) => t!("ai_status.codex_working", open = open),
            (true, false, 0) => t!("ai_status.codex_done").into(),
            (true, false, open) => t!("ai_status.codex_open", open = open),
            (false, true, open) => t!("ai_status.working", open = open, cost = cost),
            (false, false, 0) => t!("ai_status.done", cost = cost),
            (false, false, open) => t!("ai_status.open", open = open, cost = cost),
        };
        (text.into(), false)
    }

    /// Only when the AI needs a hand (no key, an error): the rest (open
    /// articles, cost) stays in the settings, the status line stays short.
    fn render_ai_status(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (text, alarm) = self.ai_status_text();
        if !alarm {
            return None;
        }
        let theme = cx.theme();
        Some(
            div()
                .id("ai-status")
                .debug_selector(|| "ai-status".into())
                .flex()
                .items_start()
                .gap_1p5()
                .cursor_pointer()
                .text_color(theme.warning)
                .hover(|s| s.text_color(theme.foreground))
                .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))
                .child(
                    div()
                        .flex_none()
                        .pt(px(2.))
                        .child(Icon::new(Ph::Sparkle).size(px(12.))),
                )
                .child(div().flex_1().min_w_0().child(text)),
        )
    }

    /// Only when the sync folder has a problem; a click opens the settings
    /// (the problem is spelled out there).
    fn render_sync_status(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.sync.problems.is_empty() {
            return None;
        }
        let theme = cx.theme();
        Some(
            div()
                .id("sync-status")
                .debug_selector(|| "sync-status".into())
                .flex()
                .items_start()
                .gap_1p5()
                .cursor_pointer()
                .text_color(theme.warning)
                .hover(|s| s.text_color(theme.foreground))
                // Straight to the page that says what is wrong.
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_settings_at(crate::prefs::Page::Sync, false, window, cx)
                }))
                .child(
                    div()
                        .flex_none()
                        .pt(px(2.))
                        .child(Icon::new(Ph::CloudCheck).size(px(12.))),
                )
                .child(div().flex_1().min_w_0().child(t!("sync_status.problem"))),
        )
    }

    /// Position of a category: decides its color.
    pub(crate) fn category_position(&self, category_id: i64) -> usize {
        self.categories
            .iter()
            .position(|c| c.id == category_id)
            .unwrap_or(0)
    }

    fn source(&self, id: i64) -> Option<&Source> {
        self.sources.iter().find(|s| s.id == id)
    }

    /// The icon of a source, or its initials in the category color.
    pub(crate) fn source_badge(&self, source: &Source, color: Hsla, size: f32) -> AnyElement {
        let initials = brisa_core::sources::initials(&source.title);
        let fallback = move || initials_badge(&initials, color, size);
        match (source.icon_state, &source.icon_url) {
            (ImageState::Ok, Some(url)) => img(self.images.icon(url))
                .flex_none()
                .size(px(size))
                .rounded(px(3.))
                .object_fit(ObjectFit::Contain)
                .with_fallback(fallback)
                .into_any_element(),
            _ => fallback(),
        }
    }

    /// Above the start view: what it shows, how many unread, the search
    /// and the switch Wand · Liste · Fokus.
    /// On top: the row of spaces, how many, the search, the view switch,
    /// „Mischung“.
    fn render_top_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let unread = self.filter_unread();
        let searching = self.searching();
        let switch =
            (self.layout() != crate::start::Layout::Light).then(|| self.render_view_switch(cx));
        let spaces = self.render_spaces(cx);
        let mix = self.render_mix_button(cx);
        let note = if searching {
            let n = self.articles.len();
            if n >= LIST_LIMIT {
                t!("list.over_hits", n = LIST_LIMIT)
            } else {
                tn!("list.hits", n)
            }
        } else if let Some(note) = self.top_note() {
            note
        } else if unread > 0
            && self
                .space()
                .is_some_and(|s| matches!(s, Space::Category(_)))
        {
            t!("list.unread", n = unread)
        } else {
            String::new()
        };
        let theme = cx.theme();
        div()
            .h(px(56.))
            .flex_none()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .border_b_1()
            .border_color(theme.border)
            .child(spaces)
            .child(
                div()
                    .flex_none()
                    .debug_selector(|| "list-note".into())
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(note),
            )
            .child(
                div()
                    .debug_selector(|| "search".into())
                    .flex_none()
                    .w(px(220.))
                    .child(
                        Input::new(&self.search).small().cleanable(true).prefix(
                            Icon::new(IconName::Search)
                                .small()
                                .text_color(theme.muted_foreground),
                        ),
                    ),
            )
            .children(switch)
            .children(mix)
            .into_any_element()
    }

    /// The articles: questions and folds on top, then the cards or tiles
    /// (or what to do while there are none).
    fn render_content(&self, width: Option<f32>, cx: &mut Context<Self>) -> AnyElement {
        let searching = !self.query.trim().is_empty();
        let body = if self.articles.is_empty() {
            let (title, hint) = if searching {
                (t!("list.no_hits"), t!("list.no_hits_hint"))
            } else if self.refreshing {
                (t!("list.fetching"), "")
            } else if !self.folded.is_empty() {
                (t!("list.nothing_mine"), t!("list.nothing_mine_hint"))
            } else {
                (t!("list.empty"), t!("list.empty_hint"))
            };
            self.render_space_empty(cx)
                .unwrap_or_else(|| empty_state(title, hint, cx).into_any_element())
        } else if self.layout() == crate::start::Layout::Focus {
            self.render_focus(cx)
        } else {
            self.render_entries(cx)
        };
        let folds = self.render_folds(cx);
        let question = self.restyle_question().map(|q| self.render_restyle(q, cx));
        let wall = self.layout() != crate::start::Layout::List;
        let pill = self.render_fresh_pill(cx);
        let mix = self.render_mix_panel(cx);
        let card = self.render_card(cx);
        let theme = cx.theme();
        div()
            .debug_selector(|| "content".into())
            .relative()
            .when_some(width, |d, w| d.w(px(w)).flex_none())
            .when(width.is_none(), |d| d.flex_1().min_w_0())
            .h_full()
            .flex()
            .flex_col()
            .image_cache(if wall {
                self.tiles.clone()
            } else {
                self.thumbs.clone()
            })
            .when(wall, |d| d.bg(theme.background))
            .when(!wall, |d| {
                d.bg(theme.colors.list)
                    .border_r_1()
                    .border_color(theme.border)
            })
            .children(question)
            .children(folds)
            .child(body)
            .children(pill)
            .children(mix)
            .children(card)
            .into_any_element()
    }

    /// „Nur Betroffenes zeigen“: one line per category with folded rows.
    fn render_folds(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.folded.is_empty() {
            return None;
        }
        let several = self.folded.len() > 1;
        let lines: Vec<AnyElement> = self
            .folded
            .iter()
            .map(|f| {
                let id = f.category_id;
                let news = self.settings.ai.style(&f.category) == Style::News;
                let what = if news {
                    tn!("list.folded_news", f.rows)
                } else {
                    tn!("list.folded_security", f.rows)
                };
                let text = if several {
                    format!("{}: {what}", f.category)
                } else {
                    what
                };
                let theme = cx.theme();
                div()
                    .debug_selector(move || format!("fold-{id}"))
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        Icon::new(if f.open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .xsmall(),
                    )
                    .child(div().flex_1().min_w_0().child(text))
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(move || format!("fold-toggle-{id}"))
                            .child(
                                Button::new(SharedString::from(format!("fold-toggle-{id}")))
                                    .ghost()
                                    .xsmall()
                                    .label(if f.open {
                                        t!("list.fold")
                                    } else {
                                        t!("list.unfold")
                                    })
                                    .on_click(
                                        cx.listener(move |this, _, _, cx| this.toggle_fold(id, cx)),
                                    ),
                            ),
                    )
                    .into_any_element()
            })
            .collect();
        let theme = cx.theme();
        Some(
            div()
                .debug_selector(|| "folds".into())
                .flex_none()
                .flex()
                .flex_col()
                .gap_0p5()
                .px_4()
                .py_1()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.secondary.opacity(0.5))
                .children(lines)
                .into_any_element(),
        )
    }

    /// The question before preparing articles again in another style.
    fn render_restyle(
        &self,
        (names, detail): (String, String),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        div()
            .debug_selector(|| "restyle".into())
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .m_3()
            .px_4()
            .py_3()
            .rounded_lg()
            .border_1()
            .border_color(theme.primary.opacity(0.5))
            .bg(theme.primary.opacity(0.08))
            .text_sm()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child(
                        Icon::new(Ph::Sparkle)
                            .size(px(14.))
                            .text_color(theme.primary),
                    )
                    .child(div().flex_1().min_w_0().child(names)),
            )
            .child(
                div()
                    .debug_selector(|| "restyle-detail".into())
                    .text_color(theme.muted_foreground)
                    .child(detail),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        div().debug_selector(|| "restyle-later".into()).child(
                            Button::new("restyle-later")
                                .ghost()
                                .small()
                                .label(t!("restyle.later"))
                                .on_click(cx.listener(|this, _, _, cx| this.restyle_later(cx))),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "restyle-go".into()).child(
                            Button::new("restyle-go")
                                .primary()
                                .small()
                                .label(t!("restyle.go"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Err(e) = this.restyle(cx) {
                                        this.status = e.into();
                                    }
                                })),
                        ),
                    ),
            )
            .into_any_element()
    }

    /// What the AI says about an article, for the reader. `None` while
    /// there is nothing to say (no AI, no hit of the safety net).
    fn ai_info(&self, article: &Article, cx: &App) -> Option<AiInfo> {
        // As it was prepared; not prepared yet: as its category is now.
        let style = article
            .ai_style
            .unwrap_or_else(|| self.settings.ai.style(&article.category_name));
        let news = style == Style::News;
        let watch = self.settings.ai.watch_list();
        let (rating, product) = if news {
            (None, None)
        } else {
            ai::net::effective(
                article.rating,
                &article.title,
                article.title_de.as_deref(),
                &watch,
            )
        };
        let blocked = self.ai.problem.as_ref().is_some_and(|p| !p.is_transient());
        let declined =
            article.overview == JobState::Refused || article.summary == JobState::Refused;
        // „Für dich“ / „Kurz gesagt“; for old data (0.3.0/0.3.1) the summary
        // in its place.
        let old = article.summary_de.as_ref().filter(|_| !news);
        let assessment: Option<(SharedString, bool)> = match article.assessment_de.as_ref().or(old)
        {
            Some(text) => Some((text.clone().into(), false)),
            None if declined => Some((t!("reader.declined").into(), true)),
            // Nothing to explain: no reading help is asked (`summary_jobs`).
            None if brisa_core::detect::title_only(&article.title, &article.content) => {
                Some((t!("reader.title_only").into(), true))
            }
            None if article.summary == JobState::Failed => Some((t!("reader.failed").into(), true)),
            None if self.ai.has_key && !blocked => Some((
                if news {
                    t!("reader.summary_pending")
                } else {
                    t!("reader.assessment_pending")
                }
                .into(),
                true,
            )),
            None => None,
        };
        let concerns = rating.is_some_and(Rating::concerns_me);
        // The AI's reason; the safety net's own when it raised the rating.
        // ⚪: no reason line (no „Betrifft dich“).
        let raised = product.is_some() && !article.rating.is_some_and(Rating::concerns_me);
        let reason: Option<String> = match (&product, raised) {
            (Some(p), true) => {
                let from = if self
                    .settings
                    .ai
                    .products
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case(p))
                {
                    t!("prefs.products")
                } else {
                    t!("prefs.keywords")
                };
                Some(t!("reader.net_reason", product = p, from = from))
            }
            _ if news || concerns || rating.is_none() => article.reason_de.clone(),
            _ => None,
        };
        let prepared = article.overview == JobState::Done;
        if rating.is_none() && assessment.is_none() && reason.is_none() && !(news && prepared) {
            return None;
        }
        let color = if news {
            cx.theme().warning
        } else {
            rating_color(rating, cx)
        };
        let retry = article.assessment_de.is_none()
            && !declined
            && article.summary == JobState::Failed
            && !brisa_core::detect::title_only(&article.title, &article.content)
            && self.ai.has_key
            && !blocked;
        Some(AiInfo {
            color,
            retry,
            star: news && article.important,
            concerns,
            assessment,
            technical: article.technical_de.clone().filter(|_| news),
            glossary: article.glossary.clone(),
            marks: if news {
                article.marks.clone()
            } else {
                Vec::new()
            },
            reason,
            news,
        })
    }

    /// „Technisch erklärt“ (news): a quiet block like „Kurz erklärt“.
    fn technical_block(sel: &Sel, info: &AiInfo, cx: &App) -> Option<AnyElement> {
        let text = info.technical.clone()?;
        let theme = cx.theme();
        Some(
            div()
                .debug_selector(|| "ai-technical".into())
                .flex()
                .flex_col()
                .gap_2()
                .px_4()
                .py_3()
                .rounded_lg()
                .bg(theme.secondary)
                .text_sm()
                .line_height(relative(1.5))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(Ph::Cpu).size(px(12.)))
                        .child(t!("reader.technical")),
                )
                .child(
                    div()
                        .text_color(theme.foreground.opacity(0.86))
                        .child(sel.text("sel-technical", text, Sel::TECHNICAL)),
                )
                .into_any_element(),
        )
    }

    /// „Kurz erklärt“: a small, quiet block of terms, one line each.
    fn glossary_block(sel: &Sel, info: &AiInfo, cx: &App) -> Option<AnyElement> {
        if info.glossary.is_empty() {
            return None;
        }
        let theme = cx.theme();
        Some(
            div()
                .debug_selector(|| "ai-glossary".into())
                .flex()
                .flex_col()
                .gap_2()
                .px_4()
                .py_3()
                .rounded_lg()
                .bg(theme.secondary)
                .text_sm()
                .line_height(relative(1.5))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(Ph::BookOpen).size(px(12.)))
                        .child(t!("reader.glossary")),
                )
                .children(info.glossary.iter().enumerate().map(|(i, t)| {
                    div().text_color(theme.muted_foreground).child(
                        sel.text(
                            ("sel-glossary", i),
                            format!("{} – {}", t.term, t.text),
                            Sel::GLOSSARY + i as u64,
                        )
                        .highlights([(
                            0..t.term.len(),
                            HighlightStyle {
                                color: Some(theme.foreground),
                                font_weight: Some(FontWeight::SEMIBOLD),
                                ..Default::default()
                            },
                        )]),
                    )
                }))
                .into_any_element(),
        )
    }

    /// The summary as the lead under the headline: a little larger, no
    /// heading, no „Kurz gesagt:“ in front (or the placeholder, quiet).
    fn lede_text(sel: &Sel, info: &AiInfo, card: bool, cx: &App) -> Option<AnyElement> {
        let theme = cx.theme();
        let (text, placeholder) = info.assessment.clone()?;
        let text: SharedString = if placeholder {
            text
        } else {
            ai::check::lede(&text).into()
        };
        Some(
            div()
                .debug_selector(move || {
                    if placeholder {
                        "ai-placeholder".into()
                    } else {
                        "ai-assessment".into()
                    }
                })
                .text_size(px(if card { 17. } else { 18. }))
                .line_height(relative(1.55))
                .text_color(theme.foreground.opacity(0.82))
                .when(placeholder, |d| {
                    d.italic().text_color(theme.muted_foreground)
                })
                .child(sel.text("sel-assessment", text, Sel::ASSESSMENT))
                .into_any_element(),
        )
    }

    /// One calm line: „Betrifft dich: …“ with the red or yellow dot – only
    /// when it does (🔴/🟡). News: ⭐ and the marks, the reason after them.
    fn concern_line(sel: &Sel, info: &AiInfo, cx: &App) -> Option<AnyElement> {
        // News: ⭐ sits in the head line, the marks and the gist would only
        // repeat the text (Jonas, 12.12.2026).
        if info.news {
            return None;
        }
        let theme = cx.theme();
        let marks: Vec<&'static str> = info.marks.iter().map(|m| m.label()).collect();
        let lead: Option<AnyElement> = if info.news {
            if !info.star && marks.is_empty() {
                return None;
            }
            let mut words: Vec<&str> = Vec::new();
            if info.star {
                words.push(t!("nav.important"));
            }
            words.extend(marks);
            Some(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1p5()
                    .text_color(if info.star {
                        theme.warning
                    } else {
                        theme.primary
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(
                        Icon::new(if info.star {
                            Ph::Star.fill()
                        } else {
                            Ph::Sparkle.fill()
                        })
                        .size(px(13.)),
                    )
                    .child(words.join(" · "))
                    .into_any_element(),
            )
        } else if info.concerns {
            Some(
                div()
                    .flex_none()
                    .mt(px(7.))
                    .size(px(8.))
                    .rounded_full()
                    .bg(info.color)
                    .into_any_element(),
            )
        } else {
            return None;
        };
        let reason = info.reason.clone().filter(|_| info.news || info.concerns);
        // „Betrifft dich:“ in the rating color, the rest calm.
        let reason = reason.map(|r| {
            let head = r
                .find(':')
                .filter(|&p| p <= 24 && !info.news)
                .map(|p| p + 1);
            let mut text = sel.text("sel-reason", r, Sel::REASON);
            if let Some(end) = head {
                text = text.highlights([(
                    0..end,
                    HighlightStyle {
                        color: Some(info.color),
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                )]);
            }
            div()
                .debug_selector(|| "ai-reason".into())
                .flex_1()
                .min_w_0()
                .text_color(theme.foreground.opacity(0.86))
                .child(text)
        });
        Some(
            div()
                .debug_selector(|| "ai-box".into())
                .flex()
                .items_start()
                .gap_2()
                .text_sm()
                .line_height(relative(1.5))
                .children(lead)
                .children(reason)
                .into_any_element(),
        )
    }

    /// The links the article names, one line each: the words they were set
    /// on, the host quieter. A click opens them in the browser.
    fn links_block(&self, article: &Article, cx: &mut Context<Self>) -> Option<AnyElement> {
        let links =
            brisa_core::links::in_text(&article.content, article.link.as_deref(), MAX_LINKS);
        if links.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (link, muted) = (theme.link, theme.muted_foreground);
        let rows = links.into_iter().enumerate().map(|(i, l)| {
            let url = l.url.clone();
            let label = l.shown();
            div()
                .id(("reader-link", i))
                .debug_selector(move || format!("reader-link-{i}"))
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .cursor_pointer()
                .text_sm()
                .child(
                    div()
                        .flex_none()
                        .text_color(muted)
                        .child(Icon::new(Ph::ArrowSquareOut).size(px(13.))),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(link)
                        .hover(|s| s.underline())
                        .child(label),
                )
                .when(l.label.is_some(), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(muted)
                            .child(l.host.clone()),
                    )
                })
                .tooltip({
                    let url = l.url.clone();
                    move |window, cx| Tooltip::new(url.clone()).build(window, cx)
                })
                .on_click(cx.listener(move |_, _, _, cx| cx.open_url(&url)))
        });
        Some(
            div()
                .debug_selector(|| "reader-links".into())
                .flex()
                .flex_col()
                .gap_1p5()
                .children(rows)
                .into_any_element(),
        )
    }

    /// The picture on top: the image, else a banner with the topic
    /// picture. In the card it runs to the edges and is lower.
    fn render_hero(&self, article: &Article, color: Hsla, card: bool) -> AnyElement {
        let topic = article.topic;
        // The topic's name only where it says more than the category.
        let label =
            (!topic.label().eq_ignore_ascii_case(&article.category_name)).then_some(topic.label());
        let banner = move || topic_banner(topic, label, color);
        let height = (self.card_width * 9. / 16.).min(CARD_PICTURE);
        match (article.image_state, &article.image_url) {
            // The frame keeps its shape; the image fills it, cut at the
            // edges. `overflow_hidden`: a picture of another shape is cut
            // at the frame instead of painting over the text below it.
            (ImageState::Ok, Some(url)) => div()
                .debug_selector(|| "hero-bild".into())
                .w_full()
                .overflow_hidden()
                .when(card, |d| d.flex_none().h(px(height)))
                .when(!card, |d| d.aspect_ratio(16. / 9.).rounded_xl())
                .child(
                    img(self.images.large(url))
                        .size_full()
                        .when(!card, |i| i.rounded_xl())
                        .object_fit(ObjectFit::Cover)
                        .with_fallback(banner),
                )
                .into_any_element(),
            _ => div()
                .debug_selector(|| "hero-thema".into())
                .w_full()
                .flex_none()
                .child(banner())
                .into_any_element(),
        }
    }

    /// A small symbol button of the reader's head line.
    fn head_button(
        id: &'static str,
        icon: Ph,
        tip: String,
        on: impl Fn(&mut Brisa, &mut Window, &mut Context<Brisa>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .debug_selector(move || id.into())
            .child(
                Button::new(id)
                    .ghost()
                    .small()
                    .icon(Icon::new(icon))
                    .tooltip(tip)
                    .on_click(cx.listener(move |this, _, window, cx| on(this, window, cx))),
            )
            .into_any_element()
    }

    /// The reader's head line: source with its logo · category · time ·
    /// reading time, on the right the symbols (browser, weiterfragen,
    /// language, read) and in the card ×.
    fn reader_head(
        &self,
        article: &Article,
        color: Hsla,
        minutes: usize,
        card: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_link = article
            .link
            .as_deref()
            .and_then(brisa_core::links::safe_link)
            .is_some();
        let own = self.reading_in_own_language();
        let mut buttons: Vec<AnyElement> = Vec::new();
        if has_link {
            buttons.push(Self::head_button(
                "open-browser",
                Ph::ArrowSquareOut,
                t!("read.open_tip").into(),
                |this, _, cx| this.open_in_browser(cx),
                cx,
            ));
            let copied = self.link_copied == Some(article.id);
            buttons.push(Self::head_button(
                "copy-link",
                if copied { Ph::Check } else { Ph::Link },
                if copied {
                    t!("read.link_copied")
                } else {
                    t!("read.copy_link_tip")
                }
                .into(),
                |this, _, cx| this.copy_link(cx),
                cx,
            ));
        }
        buttons.push(Self::head_button(
            "ask-ai-head",
            Ph::ChatCircleDots,
            t!("read.ask_tip").into(),
            |this, _, cx| this.ask_ai(None, None, cx),
            cx,
        ));
        if article.reading_de.is_some() {
            let tip = match (self.show_original, own) {
                (true, true) => t!("read.to_own"),
                (true, false) => t!("read.to_version"),
                (false, _) => t!("read.to_original"),
            };
            buttons.push(Self::head_button(
                "reading-toggle",
                Ph::Translate,
                tip.into(),
                |this, _, cx| this.toggle_original(cx),
                cx,
            ));
        }
        buttons.push(Self::head_button(
            "toggle-read",
            if article.read {
                Ph::EnvelopeSimple
            } else {
                Ph::CheckCircle
            },
            if article.read {
                t!("reader.mark_unread")
            } else {
                t!("reader.mark_read")
            }
            .into(),
            |this, _, cx| this.toggle_read(cx),
            cx,
        ));
        let source_badge = self
            .source(article.source_id)
            .map(|s| self.source_badge(s, color, 16.));
        // ⭐ news: first in the line, nothing else of the AI up here.
        let star = article.important
            && article
                .ai_style
                .unwrap_or_else(|| self.settings.ai.style(&article.category_name))
                == Style::News;
        let theme = cx.theme();
        let dot = || div().text_color(theme.muted_foreground).child("·");
        let meta = div()
            .debug_selector(|| "reader-meta".into())
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_2()
            .gap_y_1()
            .text_sm()
            .text_color(theme.muted_foreground)
            .when(star, |d| {
                d.child(
                    div()
                        .debug_selector(|| "reader-star".into())
                        .text_color(theme.warning)
                        .child(Icon::new(Ph::Star.fill()).size(px(14.))),
                )
            })
            .child(
                div()
                    .debug_selector(|| "badge-source".into())
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_color(theme.foreground)
                    .font_weight(FontWeight::MEDIUM)
                    .children(source_badge)
                    .child(article.source_title.clone()),
            )
            .child(dot())
            .child(
                div()
                    .debug_selector(|| "badge-category".into())
                    .text_color(color)
                    .child(article.category_name.clone()),
            )
            .child(dot())
            .child(brisa_core::time::date_time(article.published))
            .child(dot())
            .child(t!("read.minutes", n = minutes));
        let border = theme.border;
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(meta)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_0p5()
                    .children(buttons)
                    .when(card, |d| {
                        d.child(div().mx_1().w(px(1.)).h(px(18.)).bg(border)).child(
                            Self::head_button(
                                "card-close",
                                Ph::X,
                                t!("read.close").into(),
                                |this, _, cx| this.close_card(cx),
                                cx,
                            ),
                        )
                    }),
            )
            .into_any_element()
    }

    /// „Technisch erklärt“ and „Kurz erklärt“: one folded line below the
    /// text, a click opens them.
    fn reader_extras(
        &self,
        sel: &Sel,
        info: &AiInfo,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let technical = Self::technical_block(sel, info, cx);
        let glossary = Self::glossary_block(sel, info, cx);
        if technical.is_none() && glossary.is_none() {
            return None;
        }
        let mut words: Vec<String> = Vec::new();
        if technical.is_some() {
            words.push(t!("read.technical").into());
        }
        if glossary.is_some() {
            words.push(t!("read.terms", n = info.glossary.len()));
        }
        let open = self.extras_open;
        let theme = cx.theme();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .id("reader-extras")
                        .debug_selector(|| "reader-extras".into())
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .cursor_pointer()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .hover(|s| s.text_color(theme.foreground))
                        .child(
                            Icon::new(if open { Ph::CaretDown } else { Ph::CaretRight })
                                .size(px(12.)),
                        )
                        .child(words.join(" · "))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.extras_open = !this.extras_open;
                            cx.notify();
                        })),
                )
                .when(open, |d| d.children(technical).children(glossary))
                .into_any_element(),
        )
    }

    /// The reader's content (stage 19, the same in both sizes): picture,
    /// head line, headline, the summary as the lead, „Betrifft dich“ if it
    /// does, the article's links, then the text; the extras folded below,
    /// at the end „Artikel öffnen“ and „Weiterfragen“. `card`: the card
    /// over the wall – the picture separate, to run to the edges.
    pub(crate) fn reader_parts(
        &self,
        card: bool,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, Vec<AnyElement>)> {
        let article = self.current.as_ref()?;
        let sel = Sel;
        let color = crate::theme::category_color(self.category_position(article.category_id), cx);
        let hero = div()
            .relative()
            .child(self.render_hero(article, color, card))
            .children(self.color_dots(self.article_colors(article.id), cx))
            .into_any_element();
        // The text: the German reading version, unless the original is
        // wanted (`t`) or there is none (yet).
        let german = article
            .reading_de
            .as_deref()
            .filter(|_| !self.show_original);
        let text = german.unwrap_or(&article.content);
        let minutes = brisa_core::html::reading_minutes(text);
        let own = self.reading_in_own_language();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let mut body: Vec<AnyElement> = Vec::new();
        if self.reading_pending(article) {
            body.push(
                div()
                    .debug_selector(|| "reading-pending".into())
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .italic()
                    .text_color(muted)
                    .child(Icon::new(Ph::Translate).size(px(14.)))
                    .child(if own {
                        t!("reader.version_pending_own")
                    } else {
                        t!("reader.version_pending")
                    })
                    .into_any_element(),
            );
        }
        if text.trim().is_empty() {
            body.push(
                div()
                    .text_color(muted)
                    .child(t!("reader.no_text"))
                    .into_any_element(),
            );
        } else {
            body.extend(render_blocks(&sel, text, color, cx));
        }
        // The reading version covers what the AI got: the start of a very
        // long article.
        if german.is_some() && article.content.chars().count() > ai::prompt::READING_TEXT_CHARS {
            body.push(
                div()
                    .text_sm()
                    .italic()
                    .text_color(muted)
                    .child(t!("reader.version_partial"))
                    .into_any_element(),
            );
        }
        let info = self.ai_info(article, cx);
        let head = self.reader_head(article, color, minutes, card, cx);
        let links = self.links_block(article, cx);
        let extras = info.as_ref().and_then(|i| self.reader_extras(&sel, i, cx));
        let title = if self.show_original {
            article.title.clone()
        } else {
            article
                .title_de
                .clone()
                .unwrap_or_else(|| article.title.clone())
        };
        let open = Button::new("open-article")
            .primary()
            .small()
            .icon(Icon::new(Ph::ArrowSquareOut))
            .label(t!("read.open"))
            .disabled(
                article
                    .link
                    .as_deref()
                    .and_then(brisa_core::links::safe_link)
                    .is_none(),
            )
            .on_click(cx.listener(|this, _, _, cx| this.open_in_browser(cx)));
        let ask = self.render_ask(cx);
        let theme = cx.theme();
        let mut column: Vec<AnyElement> = Vec::new();
        let hero = if card {
            hero
        } else {
            column.push(hero);
            div().into_any_element()
        };
        column.push(
            div()
                .mt(px(if card { 0. } else { 20. }))
                .child(head)
                .into_any_element(),
        );
        column.push(
            div()
                .mt_3()
                .text_size(px(if card { 24. } else { 26. }))
                .font_weight(FontWeight::BOLD)
                .line_height(relative(1.28))
                .debug_selector(|| "reader-title".into())
                .child(sel.text("sel-title", title, Sel::TITLE))
                .into_any_element(),
        );
        if let Some(info) = &info {
            column.extend(
                Self::lede_text(&sel, info, card, cx)
                    .map(|t| div().mt_3().child(t).into_any_element()),
            );
            column.extend(
                Self::concern_line(&sel, info, cx)
                    .map(|l| div().mt_3().child(l).into_any_element()),
            );
            if info.retry {
                column.push(
                    div()
                        .mt_3()
                        .debug_selector(|| "retry-reading".into())
                        .child(
                            Button::new("retry-reading")
                                .small()
                                .outline()
                                .icon(Icon::new(Ph::ArrowClockwise))
                                .label(t!("reader.retry"))
                                .on_click(cx.listener(|this, _, _, cx| this.retry_reading(cx))),
                        )
                        .into_any_element(),
                );
            }
        }
        column.extend(links.map(|l| div().mt_4().child(l).into_any_element()));
        column.push(div().my_6().h(px(1.)).bg(theme.border).into_any_element());
        column.push(
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .text_size(px(if card { 16. } else { 17. }))
                .line_height(relative(1.72))
                .children(body)
                .into_any_element(),
        );
        column.extend(extras.map(|e| div().mt_6().child(e).into_any_element()));
        column.push(
            div()
                .mt_8()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(div().debug_selector(|| "open-article".into()).child(open))
                .child(ask)
                .into_any_element(),
        );
        Some((hero, column))
    }

    /// The reader in the list and beside „Leicht“ and „Dringend“.
    pub(crate) fn render_reader(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((_, column)) = self.reader_parts(false, cx) else {
            let theme = cx.theme();
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(theme.background)
                .child(empty_state(
                    t!("reader.choose"),
                    t!("reader.choose_hint", key = crate::shortcut("k")),
                    cx,
                ))
                .into_any_element();
        };
        let theme = cx.theme();
        div()
            .image_cache(self.large.clone())
            .id("reader")
            .debug_selector(|| "reader".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme.background)
            .overflow_y_scroll()
            .track_scroll(&self.reader_scroll)
            .child(
                // One readable column (~70 characters), centered.
                div()
                    .w_full()
                    .max_w(px(720.))
                    .mx_auto()
                    .px_10()
                    .pt_8()
                    .pb_16()
                    .flex()
                    .flex_col()
                    .children(column),
            )
            .context_menu(self.copy_menu())
            .into_any_element()
    }

    /// Right click in the reader or the card: „Kopieren“.
    pub(crate) fn copy_menu(
        &self,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let focus = self.focus.clone();
        let colors = self
            .current
            .as_ref()
            .map(|a| (self.weak.clone(), brisa_core::marks::Item::Article(a.id)));
        move |menu, window, cx| {
            let none = !TextSelection::has_selection(window, cx);
            let menu = match &colors {
                Some((this, item)) => crate::colors::color_menu(this, item.clone(), menu),
                None => menu,
            };
            menu.action_context(focus.clone()).menu_with_disabled(
                t!("reader.copy"),
                Box::new(CopyText),
                none,
            )
        }
    }

    fn render_title_bar(&self, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        gpui_kit::component::TitleBar::new()
            .bg(theme.title_bar)
            .border_color(theme.title_bar_border)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if self.unread_total > 0 {
                        t!("title.unread", n = self.unread_total)
                    } else {
                        "Brisa".into()
                    }),
            )
    }
}

/// One AI step on its own connection (background thread). Makes the
/// provider (from the key, or the Codex home and model) on the first step
/// and hands it back for the next.
#[allow(clippy::too_many_arguments)]
fn ai_step(
    path: &std::path::Path,
    provider: Option<Arc<dyn Provider>>,
    keys: &dyn KeyStore,
    codex_home: Option<PathBuf>,
    make: &ProviderFn,
    fetch: &FetchFn,
    settings: &AiSettings,
    priority: Option<i64>,
) -> (Option<Arc<dyn Provider>>, Result<work::StepReport, String>) {
    let stopped = |stop: Stop| {
        let report = work::StepReport {
            stop: Some(stop),
            ..Default::default()
        };
        (None, Ok(report))
    };
    let provider = match provider {
        Some(p) => p,
        None => {
            let access = match Access::of(settings, keys, codex_home) {
                Ok(access) => access,
                Err(stop) => return stopped(stop),
            };
            match make(&access) {
                Ok(p) => p,
                Err(e) => return (None, Err(e)),
            }
        }
    };
    let result = Db::open(path).and_then(|mut db| {
        let now = brisa_core::now();
        let report = work::step_with(&db, &*provider, settings, priority, Some(&**fetch), now)?;
        if report.more || report.stop.is_some() {
            return Ok(report);
        }
        // The articles are done: short titles and „Was ist neu“ of GitHub
        // (stage 24; nothing to do unless the area was opened or a project
        // is followed).
        let github = brisa_core::github::ai::step(&mut db, &*provider, settings, now)?;
        // Then the unclear entries of Entwickler (stage 27).
        let dev = if github.more || github.stop.is_some() {
            work::StepReport::default()
        } else {
            brisa_core::dev::ai::step(&mut db, &*provider, settings, now)?
        };
        Ok(work::StepReport {
            requests: report.requests + github.requests + dev.requests,
            saved: report.saved + github.saved + dev.saved,
            refused: report.refused + github.refused + dev.refused,
            more: github.more || dev.more,
            stop: github.stop.or(dev.stop),
        })
    });
    (Some(provider), result)
}

/// The pause after the `failures`-th transient error in a row: what the
/// API asks for (`retry-after`), at least 30 s doubling up to 15 min.
fn retry_wait(stop: Option<&Stop>, failures: u32) -> Duration {
    // The subscription's limit: wait until it is free again (it says when;
    // up to a day), else as for other waits.
    if let Some(Stop::Error(AiError::UsageLimit {
        resets_at: Some(at),
    })) = stop
    {
        let secs = (*at - brisa_core::now()).clamp(0, 24 * 3600) as u64 + 30;
        return Duration::from_secs(secs).max(AI_RETRY);
    }
    let asked = match stop {
        Some(Stop::Error(AiError::RateLimited { retry_after }))
        | Some(Stop::Error(AiError::Busy { retry_after, .. })) => *retry_after,
        _ => None,
    };
    let grown = AI_RETRY.saturating_mul(1 << failures.saturating_sub(1).min(5));
    asked.unwrap_or_default().max(grown).min(AI_RETRY_MAX)
}

/// The theme color of a rating: 🔴 danger, 🟡 warning, ⚪ muted.
pub(crate) fn rating_color(rating: Option<Rating>, cx: &App) -> Hsla {
    let theme = cx.theme();
    match rating {
        Some(Rating::Critical) => theme.danger,
        Some(Rating::Relevant) => theme.warning,
        _ => theme.muted_foreground,
    }
}

/// What the reader shows from the AI.
/// Links of an article listed in the reader at most.
const MAX_LINKS: usize = 5;
/// The picture of the card at most this high.
const CARD_PICTURE: f32 = 300.;

pub(crate) struct AiInfo {
    /// The rating's color (the dot of „Betrifft dich“).
    color: Hsla,
    /// ⭐ news.
    star: bool,
    /// The reading help failed: „Nochmal versuchen“.
    retry: bool,
    /// 🔴/🟡: „Betrifft dich“ shows.
    concerns: bool,
    /// „Für dich“ / „Kurz gesagt“, and whether it is only a placeholder.
    assessment: Option<(SharedString, bool)>,
    /// „Technisch erklärt“ (news).
    technical: Option<String>,
    /// „Kurz erklärt“.
    glossary: Vec<Term>,
    /// News marks.
    marks: Vec<Mark>,
    reason: Option<String>,
    news: bool,
}

/// Input for [`Brisa::nav_item`].
struct NavItem {
    id: String,
    label: String,
    count: i64,
    filter: Filter,
    /// A source (smaller, indented) instead of a category.
    source: bool,
    /// Error of the last fetch: warning sign with tooltip.
    warning: Option<String>,
    /// In front of the label: color dot, source icon.
    lead: Option<AnyElement>,
}

/// The reader's selectable text (gpui-kit's window-wide text selection):
/// every run gets its place in reading order, so a drag from one block
/// into the next selects and copies in that order. Copied is always the
/// plain text, never markup.
pub(crate) struct Sel;

impl Sel {
    /// Reading order of the parts above the article text (stage 19:
    /// headline, lead, „Betrifft dich“) …
    pub const TITLE: u64 = 10;
    pub const ASSESSMENT: u64 = 20;
    pub const REASON: u64 = 30;
    /// … and of the extras below it.
    pub const TECHNICAL: u64 = 1 << 40;
    pub const GLOSSARY: u64 = (1 << 40) + 1000;
    /// The article text: block `n`, line `i`.
    pub fn body(n: usize, i: usize) -> u64 {
        1000 + n as u64 * 1000 + i as u64
    }

    fn text(
        &self,
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        order: u64,
    ) -> SelectableText {
        SelectableText::new(id, text).document_order(order)
    }
}

/// One line in the reader, selectable; link targets `(https://…)` quieter
/// than the text.
fn reader_line(sel: &Sel, line: &str, muted: Hsla, n: usize, i: usize) -> AnyElement {
    let quiet = HighlightStyle {
        color: Some(muted),
        ..Default::default()
    };
    let links = brisa_core::html::link_ranges(line);
    let id = ElementId::Name(format!("sel-{n}-{i}").into());
    div()
        .child(
            sel.text(id, line.to_string(), Sel::body(n, i))
                .highlights(links.into_iter().map(move |r| (r, quiet))),
        )
        .into_any_element()
}

/// The stored text as blocks: headings, paragraphs (the first one as the
/// lead), lists and quotes, each set apart.
fn render_blocks(sel: &Sel, content: &str, color: Hsla, cx: &App) -> Vec<AnyElement> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let body = theme.foreground.opacity(0.88);
    brisa_core::html::blocks(content)
        .into_iter()
        .enumerate()
        .map(|(n, block)| match block {
            Block::Heading(text) => div()
                .debug_selector(move || format!("block-{n}-titel"))
                .mt_3()
                .text_size(px(21.))
                .font_weight(FontWeight::BOLD)
                .line_height(relative(1.35))
                .text_color(theme.foreground)
                .child(sel.text(("sel-heading", n), text, Sel::body(n, 0)))
                .into_any_element(),
            Block::Paragraph(lines) => div()
                .debug_selector(move || format!("block-{n}-absatz"))
                .flex()
                .flex_col()
                .when(n == 0, |d| {
                    // The lead: larger and brighter.
                    d.text_size(px(19.)).font_weight(FontWeight::MEDIUM)
                })
                .when(n > 0, |d| d.text_color(body))
                .children(
                    lines
                        .iter()
                        .enumerate()
                        .map(|(i, l)| reader_line(sel, l, muted, n, i)),
                )
                .into_any_element(),
            Block::List(items) => div()
                .debug_selector(move || format!("block-{n}-liste"))
                .flex()
                .flex_col()
                .gap_2()
                .text_color(body)
                .children(items.iter().enumerate().map(|(i, item)| {
                    div()
                        .flex()
                        .gap_3()
                        .pl_1()
                        .child(
                            div()
                                .flex_none()
                                .w(px(12.))
                                .text_color(color)
                                .font_weight(FontWeight::BOLD)
                                .child("•"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(reader_line(sel, item, muted, n, i)),
                        )
                }))
                .into_any_element(),
            Block::Quote(lines) => div()
                .debug_selector(move || format!("block-{n}-zitat"))
                .flex()
                .flex_col()
                .pl_5()
                .py_1()
                .border_l(px(3.))
                .border_color(color.opacity(0.7))
                .italic()
                .text_color(muted)
                .children(
                    lines
                        .iter()
                        .enumerate()
                        .map(|(i, l)| reader_line(sel, l, muted, n, i)),
                )
                .into_any_element(),
        })
        .collect()
}

/// The icon of a news mark.
pub(crate) fn mark_icon(mark: Mark) -> Ph {
    match mark {
        Mark::NewModel => Ph::Brain,
        Mark::Feature => Ph::PuzzlePiece,
        Mark::Research => Ph::Flask,
        Mark::Security => Ph::ShieldWarning,
        Mark::Business => Ph::Coins,
        Mark::Law => Ph::Scales,
    }
}

/// A mark as a small badge; „Neues Modell“ in the accent color. `large`:
/// in the reader.
fn mark_badge(mark: Mark, large: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (bg, fg) = match mark {
        Mark::NewModel => (theme.primary.opacity(0.18), theme.primary),
        _ => (theme.secondary, theme.muted_foreground),
    };
    div()
        .debug_selector(move || format!("mark-{}", mark.key()))
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .h(px(if large { 26. } else { 18. }))
        .px(px(if large { 10. } else { 6. }))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .when(large, |d| d.child(Icon::new(mark_icon(mark)).size(px(12.))))
        .child(mark.label())
        .into_any_element()
}

/// News in the list: ⭐ „Wichtig“ and the marks. With two marks only the
/// star, so source and age still fit.
pub(crate) fn news_marks(ix: usize, row: &ArticleRow, cx: &App) -> Vec<AnyElement> {
    let mut out: Vec<AnyElement> = Vec::new();
    if row.important {
        let color = cx.theme().warning;
        out.push(
            div()
                .debug_selector(move || format!("important-{ix}"))
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .text_color(color)
                .font_weight(FontWeight::BOLD)
                .child(Icon::new(Ph::Star).size(px(12.)))
                .when(row.marks.len() < 2, |d| d.child(t!("nav.important")))
                .into_any_element(),
        );
    }
    out.extend(row.marks.iter().map(|m| mark_badge(*m, false, cx)));
    if !out.is_empty() {
        out.push(div().flex_none().child("·").into_any_element());
    }
    out
}

/// The symbol of a topic.
pub(crate) fn topic_icon(topic: Topic) -> Ph {
    match topic {
        Topic::Ransomware => Ph::LockKey,
        Topic::Phishing => Ph::EnvelopeSimple,
        Topic::Malware => Ph::Bug,
        Topic::Leak => Ph::Database,
        Topic::Outage => Ph::CloudSlash,
        Topic::Vulnerability => Ph::ShieldWarning,
        Topic::Ai => Ph::Sparkle,
        Topic::Hardware => Ph::Cpu,
        Topic::Security => Ph::Shield,
        Topic::Microsoft => Ph::Cloud,
        Topic::News => Ph::Newspaper,
    }
}

/// The topic picture as a banner on top of the reader.
fn topic_banner(topic: Topic, label: Option<&'static str>, color: Hsla) -> AnyElement {
    div()
        .w_full()
        .h(px(132.))
        .flex()
        .items_center()
        .justify_center()
        .gap_3()
        .rounded_xl()
        .bg(color.opacity(0.14))
        .text_color(color)
        .child(Icon::new(topic_icon(topic)).size(px(48.)))
        .children(label.map(|label| {
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label)
        }))
        .into_any_element()
}

/// Initials of a source in its category color.
pub(crate) fn initials_badge(initials: &str, color: Hsla, size: f32) -> AnyElement {
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .bg(color.opacity(0.22))
        .text_color(color)
        .text_size(px((size * 0.5).max(7.)))
        .font_weight(FontWeight::BOLD)
        .child(initials.to_string())
        .into_any_element()
}

/// Decoded images GPUI keeps, about `max`; the least recently drawn one
/// goes first. Without it GPUI would keep every image ever shown.
///
/// An image drawn in this frame or the one before is never dropped, even
/// past `max`: a tall, wide window draws more tiles than `max`, and
/// dropping a picture still on screen loads it anew – it blinks, and with
/// many such pictures none ever arrives. Frames, not time: between two
/// frames there may be a long pause.
pub struct LruImages {
    max: usize,
    /// Most recently used first.
    order: Vec<u64>,
    /// Each image with the frame it was last drawn in.
    items: HashMap<u64, (ImageCacheItem, u64)>,
    /// The frame drawing now (counts frames that draw pictures of this
    /// cache) and whether it is still open.
    frame: u64,
    frame_open: std::rc::Rc<std::cell::Cell<bool>>,
    /// Images started anew (tests count reloads).
    #[cfg(test)]
    pub(crate) created: usize,
}

impl LruImages {
    pub(crate) fn new(max: usize, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| {
            for (_, (item, _)) in std::mem::take(&mut this.items) {
                if let Some(Ok(image)) = item.get() {
                    cx.drop_image(image, None);
                }
            }
        })
        .detach();
        Self {
            max,
            order: Vec::with_capacity(max),
            items: HashMap::with_capacity(max),
            frame: 0,
            frame_open: Default::default(),
            #[cfg(test)]
            created: 0,
        }
    }
}

#[cfg(test)]
impl LruImages {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }
}

impl ImageCache for LruImages {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        // The first picture of a frame opens it; the next frame closes it.
        if !self.frame_open.get() {
            self.frame_open.set(true);
            self.frame += 1;
            let open = self.frame_open.clone();
            window.on_next_frame(move |_, _| open.set(false));
        }
        let now = self.frame;
        let key = hash(resource);
        if let Some((item, used)) = self.items.get_mut(&key) {
            *used = now;
            if let Some(pos) = self.order.iter().position(|k| *k == key) {
                self.order.remove(pos);
            }
            self.order.insert(0, key);
            return item.use_image(window);
        }
        while self.order.len() >= self.max {
            let Some(&oldest) = self.order.last() else {
                break;
            };
            if self
                .items
                .get(&oldest)
                .is_some_and(|(_, used)| *used + 1 >= now)
            {
                break;
            }
            self.order.pop();
            if let Some((item, _)) = self.items.remove(&oldest)
                && let Some(Ok(image)) = item.get()
            {
                cx.drop_image(image, Some(window));
            }
        }
        let item = ImageCacheItem::new(resource, cx);
        #[cfg(test)]
        {
            self.created += 1;
        }
        let result = item.use_image(window);
        self.items.insert(key, (item, now));
        self.order.insert(0, key);
        result
    }
}

fn empty_state(title: &'static str, hint: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .p_6()
        .text_color(theme.muted_foreground)
        .child(Icon::new(IconName::Inbox).large())
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(div().text_xs().text_center().child(hint.into()))
}

impl Render for Brisa {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.measured && std::env::var_os("BRISA_MEASURE").is_some() {
            self.measured = true;
            window.on_next_frame(|_, cx| {
                let ms = crate::START
                    .get()
                    .map(|s| s.elapsed().as_millis())
                    .unwrap_or(0);
                eprintln!("measure first_frame_ms={ms}");
                if std::env::var_os("BRISA_QUIT").is_some() {
                    cx.quit();
                }
            });
        }
        // The wall: as many tiles per line as fit.
        let side = if self.settings.view.sidebar {
            crate::start::SIDEBAR
        } else {
            crate::start::RAIL
        };
        // On the wall the article opens as a card over it, not beside it.
        let reader = if self.reader_open && self.layout() != crate::start::Layout::Wall {
            crate::start::READER_PANEL
        } else {
            0.
        };
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width) - side - reader;
        let columns = crate::start::columns_for(width);
        self.tile_width = crate::start::tile_width(width, columns);
        self.focus_width = crate::start::focus_width(width, f32::from(viewport.height));
        self.card_width = crate::card::card_width(width);
        if columns != self.wall_columns {
            self.wall_columns = columns;
            self.rebuild_items();
        }
        let left = if self.settings.view.sidebar {
            self.render_sidebar(cx).into_any_element()
        } else {
            self.render_rail(cx)
        };
        self.health_take_pending(window, cx);
        if std::mem::take(&mut self.dev_pending) {
            self.open_dev(window, cx);
        }
        let github = self.github_open();
        let health = self.health_open();
        let colors = self.colors_open();
        let dev = self.dev_open();
        let top = if colors {
            self.render_colors_top(cx)
        } else if dev {
            self.render_dev_top(cx)
        } else if health {
            self.render_health_top(cx)
        } else if github {
            self.render_github_top(cx)
        } else {
            self.render_top_bar(cx)
        };
        let main: Vec<AnyElement> = if colors {
            vec![self.render_colors(cx)]
        } else if dev {
            vec![self.render_dev(cx)]
        } else if health {
            vec![self.render_health(cx)]
        } else if github {
            vec![self.render_github(cx)]
        } else {
            match self.layout() {
                crate::start::Layout::List => vec![
                    self.render_content(Some(crate::start::LIST_WIDTH), cx),
                    self.render_reader(cx),
                ],
                _ => {
                    let mut main = vec![self.render_content(None, cx)];
                    if self.reader_open
                        && self.current.is_some()
                        && self.layout() != crate::start::Layout::Wall
                    {
                        main.push(self.render_reader_panel(cx));
                    }
                    main
                }
            }
        };
        let theme = cx.theme();
        div()
            .id("brisa")
            .key_context("Brisa")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .on_action(cx.listener(Self::on_refresh))
            .on_action(cx.listener(Self::on_show_new))
            .on_action(cx.listener(Self::on_mark_last))
            .on_action(cx.listener(|this, _: &Color1, _, cx| this.on_color(1, cx)))
            .on_action(cx.listener(|this, _: &Color2, _, cx| this.on_color(2, cx)))
            .on_action(cx.listener(|this, _: &Color3, _, cx| this.on_color(3, cx)))
            .on_action(cx.listener(|this, _: &Color4, _, cx| this.on_color(4, cx)))
            .on_action(cx.listener(|this, _: &Color5, _, cx| this.on_color(5, cx)))
            .on_action(cx.listener(Self::on_next))
            .on_action(cx.listener(Self::on_prev))
            .on_action(cx.listener(Self::on_toggle_read))
            .on_action(cx.listener(Self::on_open_in_browser))
            .on_action(cx.listener(Self::on_toggle_original))
            .on_action(cx.listener(Self::on_quit))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_copy))
            .on_action(cx.listener(Self::on_clear_selection))
            .on_action(cx.listener(Self::on_open_palette))
            .on_action(cx.listener(Self::on_focus_search))
            .on_action(cx.listener(Self::on_add_source))
            .on_action(cx.listener(Self::on_manage_sources))
            .on_action(cx.listener(Self::on_add_category))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(Self::on_toggle_language))
            .on_action(cx.listener(Self::on_import_opml))
            .on_action(cx.listener(Self::on_export_opml))
            .on_action(cx.listener(Self::on_rerate))
            .on_action(cx.listener(Self::on_ask_ai))
            .on_action(cx.listener(Self::on_paste_address))
            .on_drop(cx.listener(Self::on_drop_files))
            .when(self.title_bar, |d| d.child(self.render_title_bar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(left)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(top)
                            .child(div().flex_1().min_h_0().flex().flex_row().children(main)),
                    ),
            )
    }
}
