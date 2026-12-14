//! The GitHub area (stage 24): „Entdecken“, a wall of popular projects
//! with their pictures (today, this week, this month on github.com/
//! trending), and „Folgen“, the important versions of followed projects.
//! Stage 25: „Stöbern“, fresh popular projects in areas (AI agents,
//! skills and MCP, frameworks, tools, self-hosted, apps) from GitHub's
//! search, and „Gemerkt“, the projects saved with the bookmark (`b`).
//!
//! Nothing of it loads before the area is opened (Start must not get
//! slower): its state is made then, the lists are read then. Followed
//! projects are checked with the normal refresh; the AI writes short
//! titles and „Was ist neu“ after the articles (`brisa_core::github::ai`).
//!
//! GitHub text is untrusted: only ever plain text; links open only to
//! github.com, a project's website only as http/https.

use brisa_core::db::Db;
use brisa_core::github::browse::{self, Area};
use brisa_core::github::release::{self, Kind as ReleaseKind};
use brisa_core::github::store::{Follow, ReleaseRow, Repo};
use brisa_core::github::{self, Fit, Level, Period, PictureKind, Platform, work};
use brisa_core::{t, tn};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::icons::Ph;
use crate::spaces::Chip;
use crate::start::{GAP, PAD};
use crate::view::Brisa;

/// The card's big picture.
const CARD_PICTURE: f32 = 300.;
/// Characters of release notes per version in the card.
const NOTES_CHARS: usize = 3_000;
/// At most this many lines of release notes per version in the card.
const NOTES_LINES: usize = 12;

/// Rounds of work at most (a round: a search, details or pictures).
const ROUNDS: usize = 400;

/// The parts of the area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Discover,
    /// „Stöbern“ (stage 25).
    Browse,
    /// „Gemerkt“ (stage 25).
    Saved,
    Follow,
}

/// What the card over the wall shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardOf {
    Repo(String),
    /// A series of versions (positions in `GithubState::releases`).
    Releases(Vec<usize>),
}

/// The area's state, made when it is opened the first time.
pub struct GithubState {
    pub tab: Tab,
    /// The list of the chosen period as shown (filtered).
    pub repos: Vec<Repo>,
    /// The list before the filter.
    pub listed: usize,
    /// From the search: the trending page could not be read.
    pub fallback: bool,
    /// The versions a follower sees, newest first, and their series.
    pub releases: Vec<ReleaseRow>,
    pub series: Vec<Vec<usize>>,
    /// The followed projects as they are now.
    pub follows: Vec<Follow>,
    /// Their projects (picture, name) by name.
    pub followed: Vec<Repo>,
    /// „Stöbern“: what the searches found in the shown areas, mixed.
    pub browse: Vec<Repo>,
    /// The chosen area; `None`: „Alles“.
    pub browse_area: Option<Area>,
    /// The mix of „Stöbern“ („Neu mischen“ takes a new one).
    pub seed: u64,
    /// „Stöbern“ was opened: its searches run with the area's work.
    pub browsing: bool,
    /// The search waits after GitHub said „too many“.
    pub search_paused_until: Option<i64>,
    /// „Gemerkt“: the saved projects (and the ones just unsaved there).
    pub saved: Vec<Repo>,
    /// The chosen area of „Gemerkt“; `None`: all.
    pub saved_area: Option<Area>,
    /// Unsaved in „Gemerkt“: they stay until the tab is left (like read
    /// tiles), the bookmark empty.
    pub held: Vec<String>,
    pub card: Option<CardOf>,
    pub working: bool,
    pub paused_until: Option<i64>,
    pub offline: bool,
    pub error: Option<String>,
    /// „Projekt folgen“: the address field of „Folgen“.
    pub address: Entity<InputState>,
    pub address_error: Option<String>,
    pub scroll: ScrollHandle,
    /// The rows of „Stöbern“ and „Gemerkt“: only the visible ones are
    /// drawn (hundreds of tiles, 40 pictures kept).
    pub rows: UniformListScrollHandle,
    task: Option<Task<()>>,
    _subscription: Subscription,
}

impl GithubState {
    /// Back to the top of the wall.
    fn to_top(&self) {
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.rows
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(0.)));
    }

    /// The projects of „Stöbern“ in the chosen area.
    fn browse_shown(&self) -> Vec<&Repo> {
        self.browse
            .iter()
            .filter(|r| self.browse_area.is_none() || r.area == self.browse_area)
            .collect()
    }

    /// The projects of „Gemerkt“ in the chosen area.
    fn saved_shown(&self) -> Vec<&Repo> {
        self.saved
            .iter()
            .filter(|r| self.saved_area.is_none() || r.area == self.saved_area)
            .collect()
    }
}

fn fail(e: impl std::fmt::Display) -> String {
    t!("error.database", error = e)
}

impl Brisa {
    // ---- Opening and state --------------------------------------------------

    /// The area is open (instead of the articles).
    pub(crate) fn github_open(&self) -> bool {
        self.github_open && self.github.is_some()
    }

    /// Opens the area; the first time it makes its state and reads the
    /// lists.
    pub(crate) fn open_github(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.github.is_none() {
            let address = cx.new(|cx| {
                InputState::new(window, cx).placeholder(t!("github.address_placeholder"))
            });
            let subscription = cx.subscribe_in(&address, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.follow_typed(window, cx);
                }
            });
            self.github = Some(GithubState {
                tab: Tab::default(),
                repos: Vec::new(),
                listed: 0,
                fallback: false,
                releases: Vec::new(),
                series: Vec::new(),
                follows: Vec::new(),
                followed: Vec::new(),
                browse: Vec::new(),
                browse_area: None,
                seed: (brisa_core::now() / 86_400) as u64,
                browsing: false,
                search_paused_until: None,
                saved: Vec::new(),
                saved_area: None,
                held: Vec::new(),
                card: None,
                working: false,
                paused_until: None,
                offline: false,
                error: None,
                address,
                address_error: None,
                scroll: ScrollHandle::new(),
                rows: UniformListScrollHandle::new(),
                task: None,
                _subscription: subscription,
            });
        }
        self.github_open = true;
        self.leave_health();
        self.reader_open = false;
        self.mix_panel = None;
        self.github_reload();
        self.github_work(false, cx);
        cx.notify();
    }

    /// Back to the articles (another filter or space was chosen).
    pub(crate) fn leave_github(&mut self) {
        self.github_open = false;
        self.leave_health();
        if let Some(g) = &mut self.github {
            g.card = None;
            g.held.clear();
        }
    }

    /// Reads the area's lists from the database again.
    pub(crate) fn github_reload(&mut self) {
        self.github_count();
        let Some(db) = &self.db else {
            return;
        };
        let Some(g) = &mut self.github else {
            return;
        };
        let period = self.settings.github.period();
        let only_software = self.settings.github.only_software;
        let platforms = self.settings.github.platforms();
        let areas = self.settings.github.areas();
        match load(db, period) {
            Ok(loaded) => {
                g.listed = loaded.repos.len();
                g.repos = loaded
                    .repos
                    .into_iter()
                    .filter(|r| passes(r, only_software, &platforms))
                    .collect();
                g.fallback = loaded.fallback;
                g.series = group_series(&loaded.releases);
                g.releases = loaded.releases;
                g.follows = loaded.follows;
                g.followed = loaded.followed;
                g.browse = browse::mix(
                    loaded
                        .browse
                        .into_iter()
                        .filter(|r| r.area.is_none_or(|a| areas.contains(&a)))
                        .collect(),
                    |r| r.name.as_str(),
                    |r| browse::weight(r.stars),
                    g.seed,
                );
                g.saved = keep_held(&g.saved, loaded.saved, &g.held);
                g.search_paused_until = loaded.search_paused.filter(|p| *p > brisa_core::now());
                if g.browse_area.is_some_and(|a| !areas.contains(&a)) {
                    g.browse_area = None;
                }
                g.paused_until = loaded.paused.filter(|p| *p > brisa_core::now());
                g.error = None;
            }
            Err(e) => g.error = Some(e),
        }
        // A card of something no longer there closes.
        if let Some(CardOf::Releases(ixs)) = &g.card
            && ixs.iter().any(|ix| *ix >= g.releases.len())
        {
            g.card = None;
        }
    }

    /// The number on „GitHub“ and „Folgen“: unread important versions.
    pub(crate) fn github_count(&mut self) {
        self.github_unread = self
            .db
            .as_ref()
            .and_then(|db| db.gh_unread_releases().ok())
            .unwrap_or(0);
    }

    pub(crate) fn github_set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let mut start = false;
        if let Some(g) = &mut self.github {
            if g.tab == Tab::Saved && tab != Tab::Saved {
                g.held.clear();
            }
            g.tab = tab;
            g.card = None;
            g.to_top();
            if tab == Tab::Browse && !g.browsing {
                g.browsing = true;
                start = true;
            }
        }
        self.github_reload();
        // „Stöbern“ searches only once it was opened.
        if start {
            self.github_work(false, cx);
        }
        cx.notify();
    }

    /// An area pill of „Stöbern“ or „Gemerkt“.
    pub(crate) fn github_set_area(&mut self, area: Option<Area>, cx: &mut Context<Self>) {
        if let Some(g) = &mut self.github {
            match g.tab {
                Tab::Saved => g.saved_area = area,
                _ => g.browse_area = area,
            }
            g.card = None;
            g.to_top();
        }
        cx.notify();
    }

    /// „Neu mischen“.
    pub(crate) fn github_shuffle(&mut self, cx: &mut Context<Self>) {
        if let Some(g) = &mut self.github {
            g.seed = g
                .seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(brisa_core::now() as u64 | 1);
            g.to_top();
        }
        self.github_reload();
        cx.notify();
    }

    // ---- Saving -----------------------------------------------------------------

    /// The bookmark: saves `name`, or no longer. In „Gemerkt“ an unsaved
    /// project stays until the tab is left.
    pub(crate) fn github_toggle_saved(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(db) = &mut self.db else {
            return;
        };
        let saved = db
            .gh_saved_names()
            .unwrap_or_default()
            .iter()
            .any(|n| n.eq_ignore_ascii_case(name));
        let result = if saved {
            db.gh_unsave(name)
        } else {
            db.gh_save(name, brisa_core::now())
        };
        if let Err(e) = result {
            self.status = fail(e).into();
            cx.notify();
            return;
        }
        let mut fetch_details = false;
        if let Some(g) = &mut self.github {
            if saved && g.tab == Tab::Saved {
                g.held.push(name.to_string());
            } else {
                g.held.retain(|h| !h.eq_ignore_ascii_case(name));
            }
            fetch_details = !saved;
        }
        self.github_reload();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        // A project saved from an address or another device gets its page.
        if fetch_details {
            self.github_work(false, cx);
        }
        cx.notify();
    }

    /// `b`: the bookmark of the project in the open card.
    pub(crate) fn github_toggle_card_saved(&mut self, cx: &mut Context<Self>) -> bool {
        let name = match self.github.as_ref().and_then(|g| g.card.as_ref()) {
            Some(CardOf::Repo(name)) if self.github_open() => name.clone(),
            _ => return false,
        };
        self.github_toggle_saved(&name, cx);
        true
    }

    /// The saved projects' names (settings page), without opening the area.
    pub(crate) fn github_saved_names(&self) -> Vec<String> {
        self.db
            .as_ref()
            .and_then(|db| db.gh_saved_names().ok())
            .unwrap_or_default()
    }

    /// Saves the GitHub settings (period, filter) like a click elsewhere.
    fn save_github_settings(
        &mut self,
        change: impl FnOnce(&mut brisa_core::settings::GithubSettings),
        cx: &mut Context<Self>,
    ) {
        let mut settings = self.settings.clone();
        change(&mut settings.github);
        if let Err(e) = brisa_core::settings::save(&self.settings_path, &settings) {
            self.status = e.into();
        }
        self.settings = settings;
        self.sync_local_change(crate::sync::Doc::Settings, cx);
    }

    pub(crate) fn github_set_period(&mut self, period: Period, cx: &mut Context<Self>) {
        self.save_github_settings(|g| g.set_period(period), cx);
        if let Some(g) = &mut self.github {
            g.card = None;
            g.to_top();
        }
        self.github_reload();
        self.github_work(false, cx);
        cx.notify();
    }

    pub(crate) fn github_toggle_platform(&mut self, platform: Platform, cx: &mut Context<Self>) {
        let mut platforms = self.settings.github.platforms();
        match platforms.iter().position(|p| *p == platform) {
            Some(at) => {
                platforms.remove(at);
            }
            None => platforms.push(platform),
        }
        self.save_github_settings(|g| g.set_platforms(&platforms), cx);
        self.github_reload();
        cx.notify();
    }

    pub(crate) fn github_set_only_software(&mut self, on: bool, cx: &mut Context<Self>) {
        self.save_github_settings(|g| g.only_software = on, cx);
        self.github_reload();
        cx.notify();
    }

    // ---- Following ----------------------------------------------------------

    /// Follows `name` (or changes its level); its versions come at once.
    pub(crate) fn github_follow(&mut self, name: &str, level: Level, cx: &mut Context<Self>) {
        let Some(db) = &mut self.db else {
            return;
        };
        if let Err(e) = db.gh_follow(name, level, brisa_core::now()) {
            self.status = fail(e).into();
            cx.notify();
            return;
        }
        self.github_reload();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        self.github_check_follows(cx);
        cx.notify();
    }

    pub(crate) fn github_unfollow(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(db) = &mut self.db else {
            return;
        };
        if let Err(e) = db.gh_unfollow(name) {
            self.status = fail(e).into();
        }
        self.github_reload();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        cx.notify();
    }

    /// The followed projects (settings page), without opening the area.
    pub(crate) fn github_follows(&self) -> Vec<Follow> {
        self.db
            .as_ref()
            .and_then(|db| db.gh_follows().ok())
            .unwrap_or_default()
    }

    /// Enter in the address field of „Folgen“.
    fn follow_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = &mut self.github else {
            return;
        };
        let text = g.address.read(cx).value().to_string();
        match github::repo_of(&text) {
            Some(name) => {
                g.address_error = None;
                g.address.update(cx, |a, cx| a.set_value("", window, cx));
                self.github_follow(&name, Level::Important, cx);
            }
            None => {
                g.address_error = Some(t!("github.not_repo").to_string());
                cx.notify();
            }
        }
    }

    // ---- Work -------------------------------------------------------------------

    /// Reads the list of the chosen period (if due, or `force`), then
    /// details and pictures, step by step; then the followed projects.
    /// Not in screenshots: no network there.
    pub(crate) fn github_work(&mut self, force: bool, cx: &mut Context<Self>) {
        if !self.github_net || self.db.is_none() {
            return;
        }
        let Some(g) = &mut self.github else {
            return;
        };
        if g.working {
            return;
        }
        g.working = true;
        g.offline = false;
        let path = self.db_path.clone();
        let fetch = self.fetch.clone();
        let cache = self.images.clone();
        let period = self.settings.github.period();
        // Tests do not wait between two searches.
        let gap = if cfg!(test) { 0 } else { browse::SEARCH_GAP };
        let task = cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let run = |job: Job| {
                let path = path.clone();
                executor.spawn(async move {
                    let mut db = Db::open(&path)?;
                    job(&mut db)
                })
            };
            let mut last = {
                let fetch = fetch.clone();
                run(Box::new(move |db| {
                    work::refresh_list(db, &*fetch, period, brisa_core::now(), force)
                }))
                .await
            };
            let mut new_names = matches!(&last, Ok(r) if r.changed);
            // When the next search of „Stöbern“ may go (`None`: none due).
            let mut search_at: Option<i64> = Some(0);
            for _ in 0..ROUNDS {
                let stop = !matches!(&last, Ok(r) if r.paused_until.is_none() && !r.offline);
                // Reload, and what the user looks at now.
                let Ok((browsing, prefer)) = this.update(cx, |this, cx| {
                    this.github_reload();
                    cx.notify();
                    this.github
                        .as_ref()
                        .map(|g| {
                            let prefer = match g.tab {
                                Tab::Browse => g.browse_area,
                                _ => None,
                            };
                            (g.browsing, prefer)
                        })
                        .unwrap_or((false, None))
                }) else {
                    break;
                };
                if stop {
                    break;
                }
                let now = brisa_core::now();
                if browsing && search_at.is_some_and(|at| at <= now) {
                    let fetch = fetch.clone();
                    let found = run(Box::new(move |db| {
                        work::browse_step(db, &*fetch, now, prefer, gap)
                    }))
                    .await;
                    search_at = match &found {
                        Ok(r) if r.more => r.wait_until.or(Some(now + gap)),
                        _ => None,
                    };
                    if let Ok(r) = &found {
                        new_names |= r.changed;
                        if r.offline {
                            last = found.clone();
                            continue;
                        }
                        let paused = r.search_paused_until;
                        let _ = this.update(cx, |this, _| {
                            if let Some(g) = &mut this.github {
                                g.search_paused_until = paused;
                            }
                        });
                    }
                }
                let (fetch, cache) = (fetch.clone(), cache.clone());
                last = run(Box::new(move |db| {
                    work::step_for(db, &*fetch, &cache, brisa_core::now(), prefer)
                }))
                .await;
                let more = matches!(&last, Ok(r) if r.more);
                new_names |= more;
                if more {
                    continue;
                }
                // Nothing but the next search: wait for it.
                match search_at.filter(|_| browsing) {
                    Some(at) => {
                        let wait = (at - brisa_core::now()).clamp(0, browse::SEARCH_GAP);
                        if wait > 0 {
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(wait as u64))
                                .await;
                        }
                    }
                    None => break,
                }
            }
            if matches!(&last, Ok(r) if r.paused_until.is_none() && !r.offline) {
                let fetch = fetch.clone();
                last = run(Box::new(move |db| {
                    work::follow_step(db, &*fetch, brisa_core::now())
                }))
                .await;
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(g) = &mut this.github {
                    g.working = false;
                    match &last {
                        Ok(r) => {
                            g.offline = r.offline;
                            g.paused_until = r.paused_until;
                        }
                        Err(e) => g.error = Some(e.clone()),
                    }
                }
                this.github_reload();
                // Short titles and „Was ist neu“ after the articles.
                if new_names {
                    this.run_ai(cx);
                }
                cx.notify();
            });
        });
        if let Some(g) = &mut self.github {
            g.task = Some(task);
        }
    }

    /// With the refresh: new versions of followed projects (and their
    /// pictures), also while the area is closed.
    pub(crate) fn github_check_follows(&mut self, cx: &mut Context<Self>) {
        if !self.github_net || self.db.is_none() || self.github_checking {
            return;
        }
        let any = self
            .db
            .as_ref()
            .and_then(|db| db.gh_follows().ok())
            .is_some_and(|f| !f.is_empty());
        if !any {
            return;
        }
        self.github_checking = true;
        let path = self.db_path.clone();
        let fetch = self.fetch.clone();
        let cache = self.images.clone();
        let job = cx.background_executor().spawn(async move {
            let mut db = Db::open(&path)?;
            let now = brisa_core::now();
            let report = work::follow_step(&mut db, &*fetch, now)?;
            // The pictures of new followed projects and versions.
            for _ in 0..4 {
                let step = work::step(&mut db, &*fetch, &cache, now)?;
                if !step.more {
                    break;
                }
            }
            Ok::<_, String>(report)
        });
        self.github_follow_task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.github_checking = false;
                this.github_reload();
                if matches!(&result, Ok(r) if r.changed) {
                    this.run_ai(cx);
                }
                cx.notify();
            });
        }));
    }

    // ---- Card ------------------------------------------------------------------

    pub(crate) fn github_open_card(&mut self, card: CardOf, cx: &mut Context<Self>) {
        let Some(g) = &mut self.github else {
            return;
        };
        if let CardOf::Releases(ixs) = &card {
            mark_read(&mut self.db, g, ixs, true);
        }
        g.card = Some(card);
        self.github_count();
        cx.notify();
    }

    /// Esc, × or a click beside it.
    pub(crate) fn github_close_card(&mut self, cx: &mut Context<Self>) -> bool {
        let closed = self
            .github
            .as_mut()
            .is_some_and(|g| g.card.take().is_some());
        if closed {
            self.github_reload();
            cx.notify();
        }
        closed
    }

    pub(crate) fn github_mark_all_read(&mut self, cx: &mut Context<Self>) {
        let Some(g) = &mut self.github else {
            return;
        };
        let all: Vec<usize> = (0..g.releases.len()).collect();
        mark_read(&mut self.db, g, &all, true);
        self.github_reload();
        cx.notify();
    }

    fn github_mark_unread(&mut self, ixs: Vec<usize>, cx: &mut Context<Self>) {
        let Some(g) = &mut self.github else {
            return;
        };
        mark_read(&mut self.db, g, &ixs, false);
        g.card = None;
        self.github_reload();
        cx.notify();
    }

    /// Opens a GitHub address (only github.com) in the browser.
    fn open_github_link(&mut self, link: &str, cx: &mut Context<Self>) {
        match brisa_core::links::safe_link(link).filter(|l| is_github(l)) {
            Some(link) => cx.open_url(&link),
            None => {
                self.status = t!("status.bad_link").into();
                cx.notify();
            }
        }
    }

    // ---- Drawing -----------------------------------------------------------------

    /// The bar on top: Entdecken / Folgen, then the period and filters of
    /// „Entdecken“ or „Alle gelesen“.
    pub(crate) fn render_github_top(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(g) = &self.github else {
            return div().into_any_element();
        };
        let mut row: Vec<AnyElement> = vec![
            self.space_chip(
                Chip {
                    id: "github-discover".into(),
                    icon: Ph::Compass,
                    icon_color: None,
                    label: t!("github.discover").into(),
                    count: None,
                    active: g.tab == Tab::Discover,
                },
                |this, cx| this.github_set_tab(Tab::Discover, cx),
                cx,
            ),
            self.space_chip(
                Chip {
                    id: "github-browse".into(),
                    icon: Ph::Binoculars,
                    icon_color: None,
                    label: t!("github.browse").into(),
                    count: None,
                    active: g.tab == Tab::Browse,
                },
                |this, cx| this.github_set_tab(Tab::Browse, cx),
                cx,
            ),
            self.space_chip(
                Chip {
                    id: "github-saved".into(),
                    icon: Ph::BookmarkSimple,
                    icon_color: None,
                    label: t!("github.saved").into(),
                    count: None,
                    active: g.tab == Tab::Saved,
                },
                |this, cx| this.github_set_tab(Tab::Saved, cx),
                cx,
            ),
            self.space_chip(
                Chip {
                    id: "github-follow".into(),
                    icon: Ph::Bell,
                    icon_color: None,
                    label: t!("github.follow_tab").into(),
                    count: Some(self.github_unread),
                    active: g.tab == Tab::Follow,
                },
                |this, cx| this.github_set_tab(Tab::Follow, cx),
                cx,
            ),
            div().w(px(8.)).into_any_element(),
        ];
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        match g.tab {
            Tab::Discover => {
                let now = self.settings.github.period();
                let periods = Period::ALL.map(|period| {
                    let active = period == now;
                    let key = period.key();
                    div()
                        .debug_selector(move || format!("github-period-{key}"))
                        .child(
                            Button::new(SharedString::from(format!("github-period-{key}")))
                                .small()
                                .label(period.label())
                                .map(|b| if active { b.primary() } else { b.ghost() })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.github_set_period(period, cx)
                                })),
                        )
                });
                row.push(
                    segmented(cx)
                        .debug_selector(|| "github-periods".into())
                        .children(periods)
                        .into_any_element(),
                );
                let chosen = self.settings.github.platforms();
                let platforms = Platform::ALL.map(|platform| {
                    let on = chosen.contains(&platform);
                    let key = platform.key();
                    div()
                        .debug_selector(move || format!("github-platform-{key}"))
                        .child(
                            Button::new(SharedString::from(format!("github-platform-{key}")))
                                .small()
                                .icon(Icon::new(platform_icon(platform)))
                                .map(|b| if on { b.primary() } else { b.ghost() })
                                .tooltip(platform.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.github_toggle_platform(platform, cx)
                                })),
                        )
                });
                row.push(
                    div()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .children(platforms)
                        .into_any_element(),
                );
                row.push(
                    div()
                        .debug_selector(|| "github-only-software".into())
                        .child(
                            Switch::new("github-only-software")
                                .small()
                                .checked(self.settings.github.only_software)
                                .label(t!("github.only_software"))
                                .tooltip(t!("github.only_software_hint"))
                                .on_click(cx.listener(|this, on: &bool, _, cx| {
                                    this.github_set_only_software(*on, cx)
                                })),
                        )
                        .into_any_element(),
                );
            }
            // Their pills are in the bar below.
            Tab::Browse | Tab::Saved => {}
            Tab::Follow => {
                row.push(
                    div()
                        .debug_selector(|| "github-all-read".into())
                        .child(
                            Button::new("github-all-read")
                                .small()
                                .ghost()
                                .icon(Icon::new(Ph::Check))
                                .label(t!("github.all_read"))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.github_mark_all_read(cx)),
                                ),
                        )
                        .into_any_element(),
                );
            }
        }
        let note = self.github_note();
        div()
            .debug_selector(|| "github-top".into())
            .h(px(56.))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_4()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("github-row")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .overflow_x_scroll()
                    .children(row),
            )
            .child(
                div()
                    .debug_selector(|| "github-note".into())
                    .flex_none()
                    .max_w(px(320.))
                    .text_xs()
                    .text_color(muted)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(note),
            )
            .child(
                div().debug_selector(|| "github-refresh".into()).child(
                    Button::new("github-refresh")
                        .ghost()
                        .small()
                        .icon(Icon::new(Ph::ArrowClockwise))
                        .loading(g.working)
                        .tooltip(t!("github.refresh"))
                        .on_click(cx.listener(|this, _, _, cx| this.github_work(true, cx))),
                ),
            )
            .into_any_element()
    }

    /// The line right on top: working, waiting, the fallback.
    fn github_note(&self) -> String {
        let Some(g) = &self.github else {
            return String::new();
        };
        if let Some(until) = g.paused_until {
            return t!("github.paused", time = brisa_core::time::clock(until));
        }
        if g.offline {
            return t!("github.offline").into();
        }
        if let Some(e) = &g.error {
            return e.clone();
        }
        if g.working {
            return t!("github.loading").into();
        }
        if g.tab == Tab::Discover && g.fallback {
            return t!("github.fallback").into();
        }
        if g.tab == Tab::Browse
            && let Some(until) = g.search_paused_until
        {
            return t!(
                "github.search_paused",
                time = brisa_core::time::clock(until)
            );
        }
        if g.tab == Tab::Follow && !g.follows.is_empty() {
            return tn!("github.following", g.follows.len());
        }
        String::new()
    }

    /// The wall of „Entdecken“ or „Folgen“, the card over it.
    pub(crate) fn render_github(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(g) = &self.github else {
            return div().into_any_element();
        };
        let body = match g.tab {
            Tab::Discover => self.discover_wall(g, cx),
            Tab::Browse => self.browse_empty(g, cx),
            Tab::Saved => self.saved_empty(cx),
            Tab::Follow => self.follow_wall(g, cx),
        };
        let pills = match g.tab {
            Tab::Browse | Tab::Saved => Some(self.area_pills(g, cx)),
            _ => None,
        };
        let card = self.github_card(g, cx);
        let wall = self.wall_rows(g, cx).unwrap_or_else(|| {
            div()
                .image_cache(self.tiles.clone())
                .id("github-scroll")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&g.scroll)
                .child(body)
                .into_any_element()
        });
        div()
            .debug_selector(|| "github".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .children(pills)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(wall)
                    .children(card),
            )
            .into_any_element()
    }

    /// The area pills of „Stöbern“ (with „Neu mischen“) or „Gemerkt“
    /// (with how many, only areas that have some).
    fn area_pills(&self, g: &GithubState, cx: &mut Context<Self>) -> AnyElement {
        let saved = g.tab == Tab::Saved;
        let chosen = if saved { g.saved_area } else { g.browse_area };
        let areas: Vec<Area> = if saved {
            Area::ALL
                .into_iter()
                .filter(|a| g.saved.iter().any(|r| r.area == Some(*a)))
                .collect()
        } else {
            self.settings.github.areas()
        };
        let label = |text: &str, n: usize| {
            if saved {
                format!("{text}  {n}")
            } else {
                text.to_string()
            }
        };
        let mut pills: Vec<AnyElement> = vec![self.space_chip(
            Chip {
                id: "github-area-all".into(),
                icon: Ph::Sparkle,
                icon_color: None,
                label: label(
                    if saved {
                        t!("github.area_all_saved")
                    } else {
                        t!("github.area_all")
                    },
                    g.saved.len(),
                ),
                count: None,
                active: chosen.is_none(),
            },
            |this, cx| this.github_set_area(None, cx),
            cx,
        )];
        for area in areas {
            let n = g.saved.iter().filter(|r| r.area == Some(area)).count();
            pills.push(self.space_chip(
                Chip {
                    id: format!("github-area-{}", area.key()),
                    icon: area_icon(area),
                    icon_color: None,
                    label: label(area.label(), n),
                    count: None,
                    active: chosen == Some(area),
                },
                move |this, cx| this.github_set_area(Some(area), cx),
                cx,
            ));
        }
        let shuffle = (!saved).then(|| {
            div()
                .debug_selector(|| "github-shuffle".into())
                .flex_none()
                .child(
                    Button::new("github-shuffle")
                        .small()
                        .outline()
                        .icon(Icon::new(Ph::Shuffle))
                        .label(t!("github.shuffle"))
                        .tooltip(t!("github.shuffle_hint"))
                        .on_click(cx.listener(|this, _, _, cx| this.github_shuffle(cx))),
                )
        });
        div()
            .debug_selector(|| "github-pills".into())
            .flex_none()
            .h(px(56.))
            .flex()
            .items_center()
            .gap_2()
            .px(px(PAD))
            .child(
                div()
                    .id("github-pills-row")
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .overflow_x_scroll()
                    .children(pills),
            )
            .children(shuffle)
            .into_any_element()
    }

    /// „Stöbern“ without a project to show.
    fn browse_empty(&self, g: &GithubState, cx: &mut Context<Self>) -> AnyElement {
        let (title, hint) = if g.working {
            (
                t!("github.browse_loading"),
                t!("github.browse_loading_hint"),
            )
        } else if g.browse.is_empty() {
            (t!("github.browse_empty"), t!("github.browse_empty_hint"))
        } else {
            (
                t!("github.browse_area_empty"),
                t!("github.browse_loading_hint"),
            )
        };
        empty(Ph::Binoculars, title, hint, cx)
    }

    /// „Gemerkt“ without a project.
    fn saved_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        empty(
            Ph::BookmarkSimple,
            t!("github.saved_empty"),
            t!("github.saved_empty_hint"),
            cx,
        )
    }

    /// „Stöbern“ (mixed) or „Gemerkt“ (newest first) as rows of tiles of
    /// which only the visible ones are drawn; `None` without a project.
    fn wall_rows(&self, g: &GithubState, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (count, foot, name) = match g.tab {
            Tab::Browse => (g.browse_shown().len(), TileFoot::Area, "github-browse-wall"),
            Tab::Saved => (g.saved_shown().len(), TileFoot::Follow, "github-saved-wall"),
            _ => return None,
        };
        if count == 0 {
            return None;
        }
        let columns = self.wall_columns.max(1);
        let rows = count.div_ceil(columns);
        let list = uniform_list(
            "github-rows",
            rows,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let this = &*this;
                let Some(g) = this.github.as_ref() else {
                    return Vec::new();
                };
                let shown = match foot {
                    TileFoot::Follow => g.saved_shown(),
                    _ => g.browse_shown(),
                };
                range
                    .map(|row| {
                        let from = (row * columns).min(shown.len());
                        let to = (from + columns).min(shown.len());
                        let tiles = shown[from..to]
                            .iter()
                            .enumerate()
                            .map(|(k, repo)| this.repo_tile(from + k, repo, foot, cx))
                            .collect();
                        this.wall_line(tiles)
                    })
                    .collect()
            }),
        )
        .track_scroll(&g.rows)
        .size_full();
        Some(
            div()
                .debug_selector(move || name.into())
                .image_cache(self.tiles.clone())
                .size_full()
                .child(list)
                .into_any_element(),
        )
    }

    /// One line of tiles (empty places keep the columns).
    fn wall_line(&self, mut line: Vec<AnyElement>) -> AnyElement {
        let columns = self.wall_columns.max(1);
        while line.len() < columns {
            line.push(div().w(px(self.tile_width)).flex_none().into_any_element());
        }
        div()
            .flex()
            .items_stretch()
            .gap(px(GAP))
            .px(px(PAD))
            .pt(px(GAP))
            .children(line)
            .into_any_element()
    }

    /// Tiles in lines of `wall_columns`.
    fn lines_of(&self, tiles: Vec<AnyElement>) -> Div {
        let columns = self.wall_columns.max(1);
        let mut lines: Vec<AnyElement> = Vec::new();
        let mut tiles = tiles.into_iter().peekable();
        while tiles.peek().is_some() {
            let mut line: Vec<AnyElement> = tiles.by_ref().take(columns).collect();
            while line.len() < columns {
                line.push(div().w(px(self.tile_width)).flex_none().into_any_element());
            }
            lines.push(
                div()
                    .flex()
                    .items_stretch()
                    .gap(px(GAP))
                    .children(line)
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(GAP))
            .px(px(PAD))
            .py(px(GAP))
            .children(lines)
    }

    fn discover_wall(&self, g: &GithubState, cx: &mut Context<Self>) -> AnyElement {
        if g.repos.is_empty() {
            let (title, hint) = if g.listed > 0 && !g.working {
                (t!("github.empty_filter"), t!("github.empty_filter_hint"))
            } else if g.working || g.listed > 0 {
                (t!("github.loading"), t!("github.loading_hint"))
            } else {
                (t!("github.empty"), t!("github.empty_hint"))
            };
            return empty(Ph::Compass, title, hint, cx);
        }
        let tiles: Vec<AnyElement> = g
            .repos
            .iter()
            .enumerate()
            .map(|(ix, repo)| self.repo_tile(ix, repo, TileFoot::Meta, cx))
            .collect();
        let rest = g.listed.saturating_sub(g.repos.len());
        div()
            .debug_selector(|| "github-discover-wall".into())
            .child(self.lines_of(tiles))
            .when(rest > 0, |d| {
                d.child(
                    div()
                        .px(px(PAD))
                        .pb(px(24.))
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(tn!("github.hidden", rest)),
                )
            })
            .into_any_element()
    }

    fn follow_wall(&self, g: &GithubState, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let add = div()
            .debug_selector(|| "github-follow-add".into())
            .px(px(PAD))
            .pt(px(GAP))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().w(px(360.)).child(
                            Input::new(&g.address).small().prefix(
                                Icon::new(Ph::GithubLogo)
                                    .small()
                                    .text_color(theme.muted_foreground),
                            ),
                        ),
                    )
                    .child(
                        Button::new("github-follow-add-ok")
                            .small()
                            .outline()
                            .icon(Icon::new(Ph::Plus))
                            .label(t!("github.follow"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.follow_typed(window, cx)),
                            ),
                    ),
            )
            .children(g.address_error.clone().map(|e| {
                div()
                    .debug_selector(|| "github-follow-add-error".into())
                    .text_xs()
                    .text_color(theme.danger)
                    .child(e)
            }));
        if g.follows.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(add)
                .child(empty(
                    Ph::Bell,
                    t!("github.follow_empty"),
                    t!("github.follow_empty_hint"),
                    cx,
                ))
                .into_any_element();
        }
        let body = if g.series.is_empty() {
            empty(
                Ph::Bell,
                t!("github.follow_none_yet"),
                t!("github.follow_none_yet_hint"),
                cx,
            )
        } else {
            let tiles: Vec<AnyElement> = g
                .series
                .iter()
                .enumerate()
                .map(|(ix, series)| self.release_tile(ix, g, series, cx))
                .collect();
            self.lines_of(tiles).into_any_element()
        };
        div()
            .debug_selector(|| "github-follow-wall".into())
            .flex()
            .flex_col()
            .child(add)
            .child(body)
            .into_any_element()
    }

    /// A project's picture, `height` high: its own picture (cut to the
    /// frame or whole on a plate), else the owner's avatar on a plate.
    fn repo_picture(&self, repo: &Repo, height: f32, large: bool, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let plate = theme.muted;
        // Logos are made for one kind of background: a dark one (or dark
        // writing) needs a light plate in the dark theme too, a light one
        // a dark plate in the light theme too.
        let (light_plate, dark_plate) = if theme.is_dark() {
            (theme.foreground.opacity(0.86), theme.background)
        } else {
            (theme.muted, theme.foreground)
        };
        let name: SharedString = repo.short_name().to_string().into();
        let fallback = {
            let (name, plate, color, icon_color) = (
                name.clone(),
                plate,
                theme.foreground,
                theme.muted_foreground,
            );
            move || name_plate(None, &name, plate, color, icon_color, height)
        };
        let url = repo.picture_url();
        let kind = repo.picture.as_ref().map(|(_, k)| *k);
        match (url, kind, repo.fit) {
            (Some(url), Some(PictureKind::Avatar), _) => {
                let path = self.images.medium(url);
                name_plate(
                    Some(path),
                    &name,
                    plate,
                    theme.foreground,
                    theme.muted_foreground,
                    height,
                )
            }
            (Some(url), _, Some(Fit::Cover)) => {
                let (first, second) = if large {
                    (self.images.large(url), self.images.medium(url))
                } else {
                    (self.images.medium(url), self.images.large(url))
                };
                // A light plate under it: a screenshot or banner with a
                // transparent background is made for a light page.
                div()
                    .size_full()
                    .bg(light_plate)
                    .child(
                        img(first)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .with_fallback(move || {
                                let fallback = fallback.clone();
                                img(second.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .with_fallback(fallback)
                                    .into_any_element()
                            }),
                    )
                    .into_any_element()
            }
            (Some(url), _, fit) => {
                let bg = if fit == Some(Fit::ContainDark) {
                    dark_plate
                } else {
                    light_plate
                };
                let path = if large {
                    self.images.large(url)
                } else {
                    self.images.medium(url)
                };
                div()
                    .size_full()
                    .bg(bg)
                    .p(px((height * 0.1).clamp(8., 28.)))
                    .child(
                        img(path)
                            .size_full()
                            .object_fit(ObjectFit::Contain)
                            .with_fallback(fallback),
                    )
                    .into_any_element()
            }
            _ => fallback(),
        }
    }

    fn repo_tile(
        &self,
        ix: usize,
        repo: &Repo,
        foot: TileFoot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = self.tile_width;
        let height = (width - 4.) * 9. / 16.;
        let picture = self.repo_picture(repo, height, false, cx);
        let bookmark = self.bookmark(ix, repo, cx);
        let period = self.settings.github.period();
        let footer = match foot {
            TileFoot::Meta => repo_meta(repo, Some(period), cx).into_any_element(),
            TileFoot::Area => area_meta(repo, cx).into_any_element(),
            TileFoot::Follow => self.follow_meta(ix, repo, cx),
        };
        let theme = cx.theme();
        let name = repo.name.clone();
        let sentence = repo
            .short
            .clone()
            .unwrap_or_else(|| repo.description.clone());
        let version = repo.release_tag.clone().map(|tag| corner_pill(tag, cx));
        let followed = repo.followed.filter(|_| foot != TileFoot::Follow).map(|_| {
            div().absolute().top(px(8.)).left(px(8.)).child(pill(
                Ph::Bell,
                t!("github.followed").into(),
                cx,
            ))
        });
        div()
            .id(("github-tile", ix as u64))
            .debug_selector(move || format!("github-tile-{ix}"))
            .flex_none()
            .w(px(width))
            .flex()
            .flex_col()
            .rounded_xl()
            .overflow_hidden()
            .bg(theme.secondary)
            .border_2()
            .border_color(theme.border.opacity(0.))
            .hover(|s| s.border_color(theme.border))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.github_open_card(CardOf::Repo(name.clone()), cx)
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_none()
                    .h(px(height))
                    .overflow_hidden()
                    .child(picture)
                    .children(version)
                    .children(followed)
                    .child(bookmark),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .px(px(12.))
                    .pt(px(10.))
                    .pb(px(12.))
                    .child(repo_name(repo, 15., cx))
                    .child(
                        div()
                            .h(px(40.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .line_clamp(2)
                            .text_color(theme.foreground.opacity(0.78))
                            .child(sentence),
                    )
                    .child(footer),
            )
            .into_any_element()
    }

    /// The bookmark on a tile's picture: filled when saved.
    fn bookmark(&self, ix: usize, repo: &Repo, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let name = repo.name.clone();
        let saved = repo.saved;
        div()
            .id(("github-bookmark", ix as u64))
            .debug_selector(move || format!("github-bookmark-{ix}"))
            .absolute()
            .top(px(8.))
            .right(px(8.))
            .size(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .bg(gpui_kit::black().opacity(0.62))
            .hover(|s| s.bg(gpui_kit::black().opacity(0.8)))
            .cursor_pointer()
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(if saved {
                    t!("github.unsave")
                } else {
                    t!("github.save_hint")
                })
                .build(window, cx)
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.github_toggle_saved(&name, cx);
            }))
            .child(
                Icon::new(Ph::BookmarkSimple.when_on(saved))
                    .size(px(17.))
                    .text_color(if saved {
                        theme.warning
                    } else {
                        gpui_kit::white().opacity(0.92)
                    }),
            )
            .into_any_element()
    }

    /// Stars on the left, „Folgen“ or „Folge ich“ on the right (Gemerkt).
    fn follow_meta(&self, ix: usize, repo: &Repo, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let name = repo.name.clone();
        let right: AnyElement = match repo.followed {
            Some(_) => div()
                .debug_selector(move || format!("github-following-{ix}"))
                .flex()
                .items_center()
                .gap_1()
                .text_sm()
                .text_color(theme.primary)
                .child(Icon::new(Ph::Bell.fill()).size(px(14.)))
                .child(t!("github.following_it"))
                .into_any_element(),
            None => div()
                .debug_selector(move || format!("github-tile-follow-{ix}"))
                .child(
                    Button::new(("github-tile-follow", ix as u64))
                        .xsmall()
                        .outline()
                        .icon(Icon::new(Ph::Bell))
                        .label(t!("github.follow"))
                        .tooltip(t!("github.follow_important"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.github_follow(&name, Level::Important, cx);
                        })),
                )
                .into_any_element(),
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(stars(repo))
            .child(div().flex_1())
            .child(right)
            .into_any_element()
    }

    fn release_tile(
        &self,
        ix: usize,
        g: &GithubState,
        series: &[usize],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let first = &g.releases[series[0]];
        let width = self.tile_width;
        let height = (width - 4.) * 9. / 16.;
        let repo = g
            .followed
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(&first.name));
        let picture = match (&first.image, repo) {
            (Some(url), _) => img(self.images.medium(url))
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            (None, Some(repo)) => self.repo_picture(repo, height, false, cx),
            (None, None) => name_plate(
                None,
                first.name.rsplit('/').next().unwrap_or(&first.name),
                cx.theme().muted,
                cx.theme().foreground,
                cx.theme().muted_foreground,
                height,
            ),
        };
        let theme = cx.theme();
        let read = series.iter().all(|i| g.releases[*i].read);
        let title = release_title(first);
        let sentence = first
            .whats_new_de
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| brisa_core::github::release::gist(&first.body));
        let big = first.significance == Some(3) || first.kind == ReleaseKind::Major;
        let now = brisa_core::now();
        let age = brisa_core::time::age_label(first.published, now);
        let more = (series.len() > 1).then(|| {
            let oldest = g.releases[*series.last().expect("not empty")].published;
            let days = (first.published - oldest) / 86_400;
            let text = if days < 2 {
                t!("github.series_short", n = series.len())
            } else {
                t!("github.series", n = series.len(), days = days)
            };
            div()
                .debug_selector(move || format!("github-series-{ix}"))
                .text_color(theme.primary)
                .child(text)
        });
        let ixs = series.to_vec();
        div()
            .id(("github-release", ix as u64))
            .debug_selector(move || format!("github-release-{ix}"))
            .flex_none()
            .w(px(width))
            .flex()
            .flex_col()
            .rounded_xl()
            .overflow_hidden()
            .bg(theme.secondary)
            .border_2()
            .border_color(theme.border.opacity(0.))
            .hover(|s| s.border_color(theme.border))
            .cursor_pointer()
            .when(read, |d| d.opacity(0.62))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.github_open_card(CardOf::Releases(ixs.clone()), cx)
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_none()
                    .h(px(height))
                    .overflow_hidden()
                    .child(picture)
                    .child(corner_pill(first.tag.clone(), cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .px(px(12.))
                    .pt(px(10.))
                    .pb(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(Icon::new(Ph::GithubLogo).size(px(13.)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(first.name.clone()),
                            )
                            .when(big, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.warning)
                                        .child(t!("github.big")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .h(px(42.))
                            .text_size(px(15.))
                            .line_height(px(21.))
                            .line_clamp(2)
                            .font_weight(if read {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::SEMIBOLD
                            })
                            .child(title),
                    )
                    .child(
                        div()
                            .h(px(40.))
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .line_clamp(2)
                            .text_color(theme.foreground.opacity(0.78))
                            .child(sentence),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(age)
                            .children(more),
                    ),
            )
            .into_any_element()
    }

    /// The card over the wall: a project or a series of versions.
    fn github_card(&self, g: &GithubState, cx: &mut Context<Self>) -> Option<AnyElement> {
        let body = match g.card.as_ref()? {
            CardOf::Repo(name) => {
                // The database first: the bookmark changes it.
                let repo = self
                    .db
                    .as_ref()
                    .and_then(|db| db.gh_repo(name).ok().flatten())
                    .or_else(|| {
                        g.repos
                            .iter()
                            .chain(&g.browse)
                            .chain(&g.saved)
                            .chain(&g.followed)
                            .find(|r| &r.name == name)
                            .cloned()
                    })?;
                self.repo_card(&repo, cx)
            }
            CardOf::Releases(ixs) => self.releases_card(g, ixs, cx),
        };
        let theme = cx.theme();
        let width = self.card_width;
        let dim = if theme.is_dark() { 0.62 } else { 0.38 };
        let card = div()
            .image_cache(self.large.clone())
            .id("github-card")
            .debug_selector(|| "github-card".into())
            .occlude()
            .flex_none()
            .w(px(width))
            .max_h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded_2xl()
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .shadow(vec![BoxShadow {
                color: gpui_kit::black().opacity(0.45),
                offset: point(px(0.), px(18.)),
                blur_radius: px(56.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(
                div()
                    .id("github-card-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .child(body),
            );
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .id("github-card-backdrop")
                        .debug_selector(|| "github-card-backdrop".into())
                        .absolute()
                        .size_full()
                        .occlude()
                        .bg(gpui_kit::black().opacity(dim))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.github_close_card(cx);
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .pt(px(18.))
                        .pb(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().h_full().flex().items_center().child(card)),
                )
                .into_any_element(),
        )
    }

    fn card_close(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .absolute()
            .top(px(10.))
            .right(px(10.))
            .debug_selector(|| "github-card-close".into())
            .child(
                Button::new("github-card-close")
                    .icon(Icon::new(Ph::X))
                    .rounded(px(999.))
                    .tooltip(t!("github.close"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.github_close_card(cx);
                    })),
            )
            .into_any_element()
    }

    fn repo_card(&self, repo: &Repo, cx: &mut Context<Self>) -> AnyElement {
        let picture = self.repo_picture(repo, CARD_PICTURE, true, cx);
        let theme = cx.theme().clone();
        let about = repo
            .about
            .clone()
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| repo.description.clone());
        let now = brisa_core::now();
        let mut facts: Vec<AnyElement> = vec![fact(
            Ph::Star,
            t!("github.stars", n = github::short_count(repo.stars)),
            &theme,
        )];
        if repo.forks > 0 {
            facts.push(fact(
                Ph::GitFork,
                t!("github.forks", n = github::short_count(repo.forks)),
                &theme,
            ));
        }
        if let Some(language) = &repo.language {
            facts.push(fact(Ph::Code, language.clone(), &theme));
        }
        if let Some(license) = &repo.license {
            facts.push(fact(Ph::Scales, license.clone(), &theme));
        }
        if let Some(created) = repo.created {
            facts.push(fact(
                Ph::CalendarBlank,
                t!("github.since", date = year_of(created)),
                &theme,
            ));
        }
        match (&repo.release_tag, repo.release_at) {
            (Some(tag), Some(at)) => facts.push(fact(
                Ph::Tag,
                t!(
                    "github.version",
                    tag = tag,
                    age = brisa_core::time::age_label(at, now)
                ),
                &theme,
            )),
            _ if repo.assets.is_some() => {
                facts.push(fact(Ph::Tag, t!("github.no_release"), &theme))
            }
            _ => {}
        }
        if !repo.platforms.is_empty() {
            let names: Vec<&str> = repo.platforms.iter().map(|p| p.label()).collect();
            facts.push(fact(Ph::DownloadSimple, names.join(" · "), &theme));
        }
        let topics = repo.topics.iter().take(8).map(|t| {
            div()
                .px_2()
                .py_0p5()
                .rounded_full()
                .bg(theme.primary.opacity(0.12))
                .text_color(theme.primary)
                .text_xs()
                .child(t.clone())
        });
        let name = repo.name.clone();
        let followed = repo.followed;
        let follow: AnyElement = match followed {
            None => div()
                .debug_selector(|| "github-card-follow".into())
                .child(
                    Button::new("github-card-follow")
                        .primary()
                        .icon(Icon::new(Ph::Bell))
                        .label(t!("github.follow_important"))
                        .on_click(cx.listener({
                            let name = name.clone();
                            move |this, _, _, cx| this.github_follow(&name, Level::Important, cx)
                        })),
                )
                .into_any_element(),
            Some(level) => {
                let levels = Level::ALL.map(|l| {
                    let key = l.key();
                    let name = name.clone();
                    div()
                        .debug_selector(move || format!("github-card-level-{key}"))
                        .child(
                            Button::new(SharedString::from(format!("github-card-level-{key}")))
                                .small()
                                .label(l.label())
                                .tooltip(level_hint(l))
                                .map(|b| if l == level { b.primary() } else { b.ghost() })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.github_follow(&name, l, cx)
                                })),
                        )
                });
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(segmented(cx).children(levels))
                    .child(
                        div()
                            .debug_selector(|| "github-card-unfollow".into())
                            .child(
                                Button::new("github-card-unfollow")
                                    .small()
                                    .ghost()
                                    .label(t!("github.unfollow"))
                                    .on_click(cx.listener({
                                        let name = name.clone();
                                        move |this, _, _, cx| this.github_unfollow(&name, cx)
                                    })),
                            ),
                    )
                    .into_any_element()
            }
        };
        let page = github::repo_url(&repo.name);
        let website = repo
            .website
            .clone()
            .and_then(|w| brisa_core::links::safe_link(&w));
        div()
            .relative()
            .child(
                div()
                    .w_full()
                    .h(px(CARD_PICTURE))
                    .overflow_hidden()
                    .child(picture),
            )
            .child(self.card_close(cx))
            .child(
                div()
                    .px(px(28.))
                    .pt(px(18.))
                    .pb(px(26.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(repo_name(repo, 24., cx))
                    .children(repo.short.clone().map(|s| {
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(s)
                    }))
                    .child(
                        div()
                            .debug_selector(|| "github-card-about".into())
                            .text_size(px(15.))
                            .line_height(px(23.))
                            .text_color(theme.foreground.opacity(0.85))
                            .child(about),
                    )
                    .child(div().flex().flex_wrap().gap_x_4().gap_y_2().children(facts))
                    .child(div().flex().flex_wrap().gap_1p5().children(topics))
                    .child(
                        div()
                            .pt_2()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(
                                div().debug_selector(|| "github-card-open".into()).child(
                                    Button::new("github-card-open")
                                        .outline()
                                        .icon(Icon::new(Ph::GithubLogo))
                                        .label(t!("github.on_github"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_github_link(&page, cx)
                                        })),
                                ),
                            )
                            .children(website.map(|w| {
                                Button::new("github-card-website")
                                    .ghost()
                                    .icon(Icon::new(Ph::Globe))
                                    .label(t!("github.website"))
                                    .on_click(move |_, _, cx| cx.open_url(&w))
                            }))
                            .child(
                                div().debug_selector(|| "github-card-save".into()).child(
                                    Button::new("github-card-save")
                                        .ghost()
                                        .icon(Icon::new(Ph::BookmarkSimple.when_on(repo.saved)))
                                        .label(if repo.saved {
                                            t!("github.saved_one")
                                        } else {
                                            t!("github.save")
                                        })
                                        .tooltip(t!("github.save_key"))
                                        .on_click(cx.listener({
                                            let name = repo.name.clone();
                                            move |this, _, _, cx| {
                                                this.github_toggle_saved(&name, cx)
                                            }
                                        })),
                                ),
                            )
                            .child(div().flex_1())
                            .child(follow),
                    ),
            )
            .into_any_element()
    }

    fn releases_card(&self, g: &GithubState, ixs: &[usize], cx: &mut Context<Self>) -> AnyElement {
        let Some(first) = ixs.first().and_then(|i| g.releases.get(*i)) else {
            return div().into_any_element();
        };
        let repo = g
            .followed
            .iter()
            .find(|r| r.name.eq_ignore_ascii_case(&first.name));
        let picture = match (&first.image, repo) {
            (Some(url), _) => img(self.images.large(url))
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            (None, Some(repo)) => self.repo_picture(repo, CARD_PICTURE, true, cx),
            (None, None) => div().into_any_element(),
        };
        let theme = cx.theme().clone();
        let now = brisa_core::now();
        let versions = ixs.iter().filter_map(|i| g.releases.get(*i)).map(|r| {
            let mut room = NOTES_CHARS;
            let notes: Vec<String> = brisa_core::github::release::gist_lines(&r.body)
                .into_iter()
                .take_while(|l| {
                    let fits = room > 0;
                    room = room.saturating_sub(l.chars().count());
                    fits
                })
                .take(NOTES_LINES)
                .collect();
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .pt_3()
                .border_t_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(r.tag.clone()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(brisa_core::time::age_label(r.published, now)),
                        ),
                )
                .children(
                    r.whats_new_de
                        .clone()
                        .filter(|w| !w.is_empty())
                        .map(|w| div().text_size(px(15.)).line_height(px(23.)).child(w)),
                )
                .when(!notes.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_sm()
                            .line_height(px(20.))
                            .text_color(theme.muted_foreground)
                            .children(notes.into_iter().map(|l| div().child(l))),
                    )
                })
        });
        let link = first.link.clone();
        let unread = ixs.to_vec();
        div()
            .relative()
            .child(
                div()
                    .w_full()
                    .h(px(CARD_PICTURE))
                    .overflow_hidden()
                    .child(picture),
            )
            .child(self.card_close(cx))
            .child(
                div()
                    .px(px(28.))
                    .pt(px(18.))
                    .pb(px(26.))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(Icon::new(Ph::GithubLogo).size(px(15.)))
                            .child(first.name.clone()),
                    )
                    .child(
                        div()
                            .debug_selector(|| "github-card-title".into())
                            .text_size(px(24.))
                            .line_height(px(30.))
                            .font_weight(FontWeight::BOLD)
                            .child(release_title(first)),
                    )
                    .children(versions)
                    .child(
                        div()
                            .pt_2()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div().debug_selector(|| "github-card-open".into()).child(
                                    Button::new("github-card-open")
                                        .outline()
                                        .icon(Icon::new(Ph::GithubLogo))
                                        .label(t!("github.on_github"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_github_link(&link, cx)
                                        })),
                                ),
                            )
                            .child(
                                Button::new("github-card-unread")
                                    .ghost()
                                    .label(t!("github.mark_unread"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.github_mark_unread(unread.clone(), cx)
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// What a project tile shows under its sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TileFoot {
    /// Stars, gained, language, platforms (Entdecken).
    Meta,
    /// Stars and the area (Stöbern).
    Area,
    /// Stars and „Folgen“ (Gemerkt).
    Follow,
}

/// The symbol of an area.
pub(crate) fn area_icon(area: Area) -> Ph {
    match area {
        Area::Agents => Ph::Robot,
        Area::Skills => Ph::PuzzlePiece,
        Area::Frameworks => Ph::Stack,
        Area::Tools => Ph::Wrench,
        Area::SelfHosted => Ph::HardDrives,
        Area::Apps => Ph::AppWindow,
    }
}

fn stars(repo: &Repo) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap_0p5()
        .child(Icon::new(Ph::Star).size(px(12.)))
        .child(github::short_count(repo.stars))
}

/// Stars on the left, the area on the right (Stöbern).
fn area_meta(repo: &Repo, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(stars(repo))
        .child(div().flex_1())
        .children(repo.area.map(|area| {
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .child(Icon::new(area_icon(area)).size(px(13.)))
                .child(
                    div()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(area.label()),
                )
        }))
}

/// One piece of the area's work on its own connection.
type Job = Box<dyn FnOnce(&mut Db) -> Result<work::Report, String> + Send>;

/// What the area reads from the database at once.
struct Loaded {
    repos: Vec<Repo>,
    fallback: bool,
    releases: Vec<ReleaseRow>,
    follows: Vec<Follow>,
    followed: Vec<Repo>,
    paused: Option<i64>,
    browse: Vec<Repo>,
    saved: Vec<Repo>,
    search_paused: Option<i64>,
}

fn load(db: &Db, period: Period) -> Result<Loaded, String> {
    let follows = db.gh_follows().map_err(fail)?;
    let mut followed = Vec::new();
    for f in &follows {
        if let Some(repo) = db.gh_repo(&f.name).map_err(fail)? {
            followed.push(repo);
        }
    }
    Ok(Loaded {
        repos: db.gh_list(period).map_err(fail)?,
        fallback: db.gh_list_state(period).map_err(fail)?.is_some_and(|s| s.1),
        releases: db.gh_releases_shown(200).map_err(fail)?,
        follows,
        followed,
        paused: db.gh_paused_until().map_err(fail)?,
        browse: db.gh_browse_list().map_err(fail)?,
        saved: db.gh_saved_list().map_err(fail)?,
        search_paused: db.gh_browse_paused_until().map_err(fail)?,
    })
}

/// „Nur Software“ and the platforms: projects whose downloads are not
/// known yet wait (they come in list order, a few at a time).
pub(crate) fn passes(repo: &Repo, only_software: bool, platforms: &[Platform]) -> bool {
    if (only_software || !platforms.is_empty()) && repo.assets.is_none() {
        return false;
    }
    if only_software && !repo.is_software() {
        return false;
    }
    platforms.is_empty() || repo.platforms.iter().any(|p| platforms.contains(p))
}

/// Versions of one project close together are one tile.
pub(crate) fn group_series(releases: &[ReleaseRow]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut seen: Vec<bool> = vec![false; releases.len()];
    for start in 0..releases.len() {
        if seen[start] {
            continue;
        }
        let name = &releases[start].name;
        let of_project: Vec<usize> = (start..releases.len())
            .filter(|i| !seen[*i] && releases[*i].name.eq_ignore_ascii_case(name))
            .collect();
        let times: Vec<i64> = of_project.iter().map(|i| releases[*i].published).collect();
        let first = release::series(&times, release::SERIES_GAP)
            .into_iter()
            .next()
            .unwrap_or_default();
        let group: Vec<usize> = first.iter().map(|k| of_project[*k]).collect();
        for i in &group {
            seen[*i] = true;
        }
        out.push(group);
    }
    out
}

fn mark_read(db: &mut Option<Db>, g: &mut GithubState, ixs: &[usize], read: bool) {
    let Some(db) = db else {
        return;
    };
    for ix in ixs {
        if let Some(r) = g.releases.get_mut(*ix) {
            if r.read == read {
                continue;
            }
            if db
                .gh_mark_read(&r.name, std::slice::from_ref(&r.tag), read)
                .is_ok()
            {
                r.read = read;
            }
        }
    }
}

fn release_title(r: &ReleaseRow) -> String {
    r.title_de
        .clone()
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| {
            let short = r.name.rsplit('/').next().unwrap_or(&r.name);
            if r.title.trim().is_empty() || r.title == r.tag {
                format!("{short} {}", r.tag)
            } else {
                r.title.clone()
            }
        })
}

fn is_github(link: &str) -> bool {
    github::is_github_link(link)
}

pub(crate) fn platform_icon(platform: Platform) -> Ph {
    match platform {
        Platform::Windows => Ph::WindowsLogo,
        Platform::Mac => Ph::AppleLogo,
        Platform::Linux => Ph::LinuxLogo,
        Platform::Android => Ph::AndroidLogo,
        Platform::Ios => Ph::AppStoreLogo,
        Platform::Other => Ph::Package,
    }
}

pub(crate) fn level_hint(level: Level) -> &'static str {
    match level {
        Level::All => t!("github.level_hint.all"),
        Level::Important => t!("github.level_hint.important"),
        Level::Major => t!("github.level_hint.major"),
    }
}

fn year_of(ts: i64) -> String {
    brisa_core::time::year(ts)
}

/// Choices side by side in one frame (as in the settings).
pub(crate) fn segmented(cx: &App) -> Div {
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

/// `owner / name`, the name strong.
fn repo_name(repo: &Repo, size: f32, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .items_baseline()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_size(px(size))
        .child(
            div()
                .flex_none()
                .text_color(theme.muted_foreground)
                .child(format!("{} / ", repo.owner())),
        )
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(repo.short_name().to_string()),
        )
}

/// Stars, what they gained, language; the platforms on the right.
fn repo_meta(repo: &Repo, period: Option<Period>, cx: &App) -> Div {
    let theme = cx.theme();
    let gained = (repo.gained > 0).then(|| {
        let n = github::short_count(repo.gained);
        let text = match period {
            Some(Period::Today) => t!("github.gained.today", n = n),
            Some(Period::Month) => t!("github.gained.month", n = n),
            _ => t!("github.gained.week", n = n),
        };
        div()
            .flex_none()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.success)
            .child(text)
    });
    let platforms = repo.platforms.iter().map(|p| {
        Icon::new(platform_icon(*p))
            .size(px(13.))
            .text_color(theme.muted_foreground)
    });
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_0p5()
                .child(Icon::new(Ph::Star).size(px(12.)))
                .child(github::short_count(repo.stars)),
        )
        .children(gained)
        .children(repo.language.clone().map(|l| {
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(l)
        }))
        .child(div().flex_1())
        .child(div().flex_none().flex().gap_1().children(platforms))
}

/// A project without own picture: the owner's avatar (or the GitHub
/// symbol) and its name on a calm plate.
fn name_plate(
    avatar: Option<std::path::PathBuf>,
    name: &str,
    plate: Hsla,
    color: Hsla,
    icon_color: Hsla,
    height: f32,
) -> AnyElement {
    let size = (height * 0.42).clamp(36., 120.);
    let mark: AnyElement = match avatar {
        Some(path) => img(path)
            .flex_none()
            .size(px(size))
            .rounded(px(size * 0.18))
            .object_fit(ObjectFit::Cover)
            .with_fallback(move || {
                Icon::new(Ph::GithubLogo)
                    .size(px(size * 0.7))
                    .text_color(icon_color)
                    .into_any_element()
            })
            .into_any_element(),
        None => Icon::new(Ph::GithubLogo)
            .size(px(size * 0.7))
            .text_color(icon_color)
            .into_any_element(),
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .bg(plate)
        .child(mark)
        .child(
            div()
                .max_w_full()
                .px_3()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_size(px((height * 0.09).clamp(13., 22.)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(name.to_string()),
        )
        .into_any_element()
}

/// The version on a picture's corner: readable on any picture.
fn corner_pill(text: String, _cx: &App) -> AnyElement {
    div()
        .absolute()
        .bottom(px(8.))
        .right(px(8.))
        .max_w(px(180.))
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(gpui_kit::black().opacity(0.6))
        .text_xs()
        .text_color(gpui_kit::white().opacity(0.92))
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(text)
        .into_any_element()
}

fn pill(icon: Ph, text: SharedString, _cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(gpui_kit::black().opacity(0.6))
        .text_xs()
        .text_color(gpui_kit::white().opacity(0.92))
        .child(Icon::new(icon).size(px(12.)))
        .child(text)
}

fn fact(icon: Ph, text: impl Into<SharedString>, theme: &gpui_kit::component::Theme) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(Icon::new(icon).size(px(15.)))
        .child(text.into())
        .into_any_element()
}

fn empty(icon: Ph, title: &'static str, hint: &'static str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .debug_selector(|| "github-empty".into())
        .w_full()
        .py(px(80.))
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .text_color(theme.muted_foreground)
        .child(Icon::new(icon).large())
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.foreground)
                .child(title),
        )
        .child(div().text_xs().text_center().max_w(px(420.)).child(hint))
        .into_any_element()
}

/// The saved projects as loaded, with the ones just unsaved in „Gemerkt“
/// (`held`) back in their place of `before`.
pub(crate) fn keep_held(before: &[Repo], mut now: Vec<Repo>, held: &[String]) -> Vec<Repo> {
    for (ix, old) in before.iter().enumerate() {
        if !held.iter().any(|h| h.eq_ignore_ascii_case(&old.name))
            || now.iter().any(|r| r.name.eq_ignore_ascii_case(&old.name))
        {
            continue;
        }
        let mut repo = old.clone();
        repo.saved = false;
        now.insert(ix.min(now.len()), repo);
    }
    now
}

#[cfg(test)]
mod tests {
    use super::{Level, Platform, ReleaseKind, ReleaseRow, Repo, group_series, is_github, passes};

    fn row(name: &str, tag: &str, days: i64) -> ReleaseRow {
        ReleaseRow {
            name: name.into(),
            tag: tag.into(),
            title: tag.into(),
            link: String::new(),
            body: String::new(),
            published: 100 * 86_400 - days * 86_400,
            kind: ReleaseKind::Minor,
            image: None,
            significance: None,
            title_de: None,
            whats_new_de: None,
            read: false,
            level: Level::Important,
        }
    }

    #[test]
    fn serien_pro_projekt() {
        let releases = [
            row("a/a", "v3", 0),
            row("b/b", "v9", 1),
            row("a/a", "v2", 2),
            row("a/a", "v1", 30),
        ];
        assert_eq!(group_series(&releases), vec![vec![0, 2], vec![1], vec![3]]);
    }

    #[test]
    fn filter_nur_software_und_plattformen() {
        let mut repo = Repo {
            name: "o/r".into(),
            ..Repo::default()
        };
        assert!(passes(&repo, false, &[]), "ohne Filter alles");
        assert!(
            !passes(&repo, true, &[]),
            "Downloads noch unbekannt: wartet"
        );
        repo.assets = Some(0);
        assert!(!passes(&repo, true, &[]));
        assert!(passes(&repo, false, &[]));
        repo.assets = Some(4);
        repo.platforms = vec![Platform::Linux];
        assert!(passes(&repo, true, &[]));
        assert!(passes(&repo, true, &[Platform::Linux, Platform::Mac]));
        assert!(!passes(&repo, false, &[Platform::Windows]));
    }

    #[test]
    fn nur_github_adressen() {
        assert!(is_github("https://github.com/o/r/releases/tag/v1"));
        assert!(!is_github("https://github.com.evil.example/o/r"));
        assert!(!is_github("http://github.com/o/r"));
        assert!(!is_github("javascript:alert(1)"));
    }
}
