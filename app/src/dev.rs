//! The Entwickler area (stage 27): what changed at the makers of the
//! tools one builds on – and whether something has to be done.
//!
//! „Änderungen“: a tile per maker (the most pressing entry big, two more
//! small, counters per grade, a red border when something breaks), the
//! nearest deadlines as chips above. „Fristen“: every shutdown date with
//! its countdown. „Hersteller“: presets (one click follows all channels of
//! a maker, single channels can be switched off) and an own address.
//!
//! A click on an entry opens it as a card: its text, grade, date, deadline
//! and „Öffnen“, the original in the browser. Text from the pages is
//! untrusted: plain text only, links only http/https.

use brisa_core::db::Db;
use brisa_core::dev::store::{Channel, Item, Vendor};
use brisa_core::dev::{Closeness, Format, Grade, closeness, days_left, parse, presets, work};
use brisa_core::fetch::Kind;
use brisa_core::{t, tn};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::icons::Ph;
use crate::spaces::Chip;
use crate::view::Brisa;

/// Entries loaded for the tiles.
const ITEMS: usize = 400;
/// A tile is at least this wide.
const TILE_MIN: f32 = 290.;
/// What counts for a tile: entries of the last two weeks.
const RECENT_DAYS: i64 = 14;
/// Deadlines shown as chips above the tiles: up to this many days away.
const STRIP_DAYS: i64 = 45;
/// The card is at most this wide.
const CARD_WIDTH: f32 = 560.;

/// The parts of the area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Changes,
    Deadlines,
    Vendors,
}

/// The area's state, made when it is opened the first time.
pub struct DevState {
    pub tab: Tab,
    pub vendors: Vec<Vendor>,
    pub channels: Vec<Channel>,
    pub items: Vec<Item>,
    pub deadlines: Vec<Item>,
    /// Only this maker's entries (its tile's „Alle“).
    pub vendor: Option<i64>,
    /// The entry shown as a card.
    pub card: Option<i64>,
    pub address: Entity<InputState>,
    pub address_error: Option<String>,
    pub adding: bool,
    pub error: Option<String>,
    pub scroll: ScrollHandle,
    task: Option<Task<()>>,
    _subscription: Subscription,
}

fn fail(e: impl std::fmt::Display) -> String {
    t!("error.database", error = e)
}

fn tip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

/// The colour of a grade (theme roles only).
pub(crate) fn grade_color(grade: Grade, cx: &App) -> Hsla {
    let theme = cx.theme();
    match grade {
        Grade::Breaking => theme.danger,
        Grade::New => theme.primary,
        Grade::Minor => theme.muted_foreground,
    }
}

pub(crate) fn grade_icon(grade: Grade) -> Ph {
    match grade {
        Grade::Breaking => Ph::Warning,
        Grade::New => Ph::Sparkle,
        Grade::Minor => Ph::Wrench,
    }
}

/// The colour of a deadline: red under a week, orange within 30 days.
fn due_color(c: Closeness, cx: &App) -> Hsla {
    let theme = cx.theme();
    match c {
        Closeness::Urgent | Closeness::Past => theme.danger,
        Closeness::Near => theme.warning,
        Closeness::Far => theme.muted_foreground,
    }
}

/// „12 T.“ / „heute“.
fn days_label(days: i64) -> String {
    if days <= 0 {
        t!("dev.today").into()
    } else {
        t!("dev.days", n = days)
    }
}

fn due_day(due: i64) -> String {
    brisa_core::dev::due_label(due)
}

/// A maker's sign: its initials on its colour.
fn shield(name: &str, color: Hsla, size: f32) -> Div {
    div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(size * 0.3))
        .bg(color.opacity(0.18))
        .text_color(color)
        .text_size(px((size * 0.46).max(9.)))
        .font_weight(FontWeight::BOLD)
        .child(sign(name))
}

/// One letter for a one-word name, else the initials.
fn sign(name: &str) -> String {
    if name.split_whitespace().count() > 1 {
        brisa_core::sources::initials(name)
    } else {
        name.chars()
            .next()
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default()
    }
}

/// Where an entry comes from, if it says more than the maker's name.
fn origin(i: &Item) -> Option<&str> {
    (i.channel != i.vendor).then_some(i.channel.as_str())
}

/// The host of an address, without `www.`.
fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.trim_start_matches("www.").to_string()
}

fn format_label(format: Format) -> &'static str {
    match format {
        Format::Feed => t!("dev.format.feed"),
        Format::Releases => t!("dev.format.releases"),
        Format::Changelog => t!("dev.format.changelog"),
        Format::Deprecations => t!("dev.format.deprecations"),
    }
}

/// The entries of a tile: recent ones first, then by grade, then newest.
fn ranked<'a>(items: impl Iterator<Item = &'a Item>, now: i64) -> Vec<&'a Item> {
    let since = now - RECENT_DAYS * 86_400;
    let mut out: Vec<&Item> = items.collect();
    out.sort_by_key(|i| {
        (
            std::cmp::Reverse(i.at >= since),
            std::cmp::Reverse(i.shown_grade()),
            std::cmp::Reverse(i.at),
        )
    });
    out
}

impl Brisa {
    // ---- Opening and state ----------------------------------------------------

    pub(crate) fn dev_open(&self) -> bool {
        self.dev_open && self.dev.is_some()
    }

    pub(crate) fn open_dev(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dev.is_none() {
            let address =
                cx.new(|cx| InputState::new(window, cx).placeholder(t!("dev.address_placeholder")));
            let subscription = cx.subscribe_in(&address, window, |this, _, event, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.dev_add_typed(cx);
                }
            });
            self.dev = Some(DevState {
                tab: Tab::default(),
                vendors: Vec::new(),
                channels: Vec::new(),
                items: Vec::new(),
                deadlines: Vec::new(),
                vendor: None,
                card: None,
                address,
                address_error: None,
                adding: false,
                error: None,
                scroll: ScrollHandle::new(),
                task: None,
                _subscription: subscription,
            });
        }
        self.leave_github();
        self.dev_open = true;
        self.reader_open = false;
        self.mix_panel = None;
        self.dev_reload();
        let unseen = self.dev_unseen > 0;
        if let Some(d) = &mut self.dev {
            if d.vendors.is_empty() {
                // Nothing followed yet: straight to „Hersteller“.
                d.tab = Tab::Vendors;
            } else if unseen {
                // Something breaks: the changes.
                d.tab = Tab::Changes;
                d.vendor = None;
            }
        }
        self.dev_mark_seen();
        cx.notify();
    }

    /// Back to the articles.
    pub(crate) fn leave_dev(&mut self) {
        self.dev_open = false;
        if let Some(d) = &mut self.dev {
            d.card = None;
        }
    }

    /// The dot on the button: Breaking entries since the area was looked
    /// at.
    pub(crate) fn dev_summary(&mut self) {
        self.dev_unseen = self
            .db
            .as_ref()
            .and_then(|db| db.dev_unseen().ok())
            .unwrap_or(0);
    }

    fn dev_mark_seen(&mut self) {
        if self.dev_open()
            && self.dev.as_ref().is_some_and(|d| d.tab == Tab::Changes)
            && let Some(db) = &self.db
        {
            let _ = db.dev_seen(brisa_core::now());
            self.dev_unseen = 0;
        }
    }

    pub(crate) fn dev_reload(&mut self) {
        self.dev_summary();
        let Some(db) = &self.db else {
            return;
        };
        let Some(d) = &mut self.dev else {
            return;
        };
        let now = brisa_core::now();
        let loaded = (|| -> Result<(), String> {
            d.vendors = db.dev_vendors().map_err(fail)?;
            d.channels = db.dev_channels().map_err(fail)?;
            d.items = db.dev_items(ITEMS).map_err(fail)?;
            d.deadlines = db.dev_deadlines(now).map_err(fail)?;
            if d.vendor
                .is_some_and(|id| !d.vendors.iter().any(|v| v.id == id))
            {
                d.vendor = None;
            }
            Ok(())
        })();
        d.error = loaded.err();
    }

    /// New channels of the presets reach makers followed earlier (start).
    pub(crate) fn dev_refresh_presets(&mut self) {
        let Some(db) = &self.db else {
            return;
        };
        let now = brisa_core::now();
        for v in db.dev_vendors().unwrap_or_default() {
            if let Some(preset) = presets::vendor(&v.key) {
                let off = db.dev_off(v.id).unwrap_or_default();
                let _ = db.dev_follow(preset, &off, now);
            }
        }
    }

    pub(crate) fn dev_set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(d) = &mut self.dev {
            d.tab = tab;
            d.card = None;
            d.scroll.set_offset(point(px(0.), px(0.)));
        }
        self.dev_reload();
        self.dev_mark_seen();
        cx.notify();
    }

    pub(crate) fn dev_show_vendor(&mut self, id: Option<i64>, cx: &mut Context<Self>) {
        if let Some(d) = &mut self.dev {
            d.vendor = id;
            d.tab = Tab::Changes;
            d.scroll.set_offset(point(px(0.), px(0.)));
        }
        cx.notify();
    }

    pub(crate) fn dev_open_card(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(d) = &mut self.dev {
            d.card = Some(id);
        }
        cx.notify();
    }

    /// Escape: the card goes first.
    pub(crate) fn dev_close_card(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(d) = &mut self.dev else {
            return false;
        };
        if d.card.take().is_some() {
            cx.notify();
            return true;
        }
        if d.vendor.take().is_some() {
            cx.notify();
            return true;
        }
        false
    }

    fn open_dev_link(&mut self, link: &str, cx: &mut Context<Self>) {
        match brisa_core::links::safe_link(link) {
            Some(link) => cx.open_url(&link),
            None => {
                self.status = t!("status.bad_link").into();
                cx.notify();
            }
        }
    }

    // ---- Following -----------------------------------------------------------------

    fn dev_follow_preset(&mut self, key: &'static str, cx: &mut Context<Self>) {
        let (Some(db), Some(preset)) = (&self.db, presets::vendor(key)) else {
            return;
        };
        if let Err(e) = db.dev_follow(preset, &[], brisa_core::now()) {
            self.status = fail(e).into();
        }
        self.dev_reload();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        // Its first look, silent.
        self.dev_tick(false, cx);
        cx.notify();
    }

    fn dev_unfollow(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(db) = &self.db else {
            return;
        };
        if let Err(e) = db.dev_unfollow(id) {
            self.status = fail(e).into();
        }
        self.dev_reload();
        self.health_reload();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        cx.notify();
    }

    /// Switches a channel of a followed maker on or off.
    fn dev_toggle_channel(&mut self, vendor: i64, key: String, cx: &mut Context<Self>) {
        let Some(db) = &self.db else {
            return;
        };
        let mut off = db.dev_off(vendor).unwrap_or_default();
        match off.iter().position(|k| *k == key) {
            Some(at) => {
                off.remove(at);
            }
            None => off.push(key),
        }
        if let Err(e) = db.dev_set_off(vendor, &off) {
            self.status = fail(e).into();
        }
        self.dev_reload();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        self.dev_tick(false, cx);
        cx.notify();
    }

    fn dev_add_typed(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.dev else {
            return;
        };
        let text = d.address.read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        self.dev_add(text, cx);
    }

    /// Reads the page behind `input` (in the background), finds out how to
    /// read it and follows it; its first look is stored silently.
    pub(crate) fn dev_add(&mut self, input: String, cx: &mut Context<Self>) {
        let Some(d) = &mut self.dev else {
            return;
        };
        if d.adding {
            return;
        }
        d.adding = true;
        d.address_error = None;
        let path = self.db_path.clone();
        let fetch = self.fetch.clone();
        let job = cx.background_executor().spawn(async move {
            let input = input.trim();
            let address = if input.contains("://") {
                input.to_string()
            } else {
                format!("https://{input}")
            };
            let url = brisa_core::links::safe_link(&address)
                .filter(|u| !brisa_core::links::is_local(u))
                .ok_or_else(|| t!("dev.bad_address").to_string())?;
            let fetched = fetch(&url, Kind::Changelog)?;
            let now = brisa_core::now();
            let today = brisa_core::dev::day_of(now);
            let format = parse::sniff(&fetched, &url, today)
                .ok_or_else(|| t!("dev.add_failed").to_string())?;
            let name = host(&url);
            let mut db = Db::open(&path)?;
            db.dev_follow_site(&url, &name, format, now).map_err(fail)?;
            let report = work::step(&mut db, &*fetch, now, false)?;
            Ok::<_, String>((name, report))
        });
        d.task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| this.dev_added(result, cx));
        }));
        cx.notify();
    }

    fn dev_added(
        &mut self,
        result: Result<(String, work::Report), String>,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = &mut self.dev else {
            return;
        };
        d.adding = false;
        match result {
            Ok((name, report)) => {
                self.status = t!("dev.added", name = name).into();
                if let Some(d) = &mut self.dev {
                    d.address_error = None;
                }
                self.sync_local_change(crate::sync::Doc::Sources, cx);
                self.notify_news(&report.news, cx);
                if report.new > 0 {
                    self.run_ai(cx);
                }
            }
            Err(e) => d.address_error = Some(e),
        }
        self.dev_reload();
        cx.notify();
    }

    // ---- Work --------------------------------------------------------------------

    /// One round: due channels, news for the ticker and notifications. With
    /// the automatic refresh; `all`: every channel now (the button).
    pub(crate) fn dev_tick(&mut self, all: bool, cx: &mut Context<Self>) {
        if !self.github_net || self.db.is_none() || self.dev_working || !self.settings.dev.show {
            return;
        }
        self.dev_working = true;
        let path = self.db_path.clone();
        let fetch = self.fetch.clone();
        let job = cx.background_executor().spawn(async move {
            let mut db = Db::open(&path)?;
            work::step(&mut db, &*fetch, brisa_core::now(), all)
        });
        self.dev_task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| this.dev_done(result, cx));
        }));
        cx.notify();
    }

    fn dev_done(&mut self, result: Result<work::Report, String>, cx: &mut Context<Self>) {
        self.dev_working = false;
        match result {
            Ok(report) => {
                self.notify_news(&report.news, cx);
                if report.new > 0 {
                    self.run_ai(cx);
                }
            }
            Err(e) => {
                if let Some(d) = &mut self.dev {
                    d.error = Some(e);
                }
            }
        }
        self.dev_reload();
        self.dev_mark_seen();
        self.health_reload();
        cx.notify();
    }

    // ---- Drawing ---------------------------------------------------------------------

    fn vendor_color(&self, d: &DevState, id: i64, cx: &App) -> Hsla {
        let ix = d.vendors.iter().position(|v| v.id == id).unwrap_or(0);
        crate::theme::category_color(ix, cx)
    }

    /// „Entwickler“ in the sidebar: the Breaking entries not looked at.
    pub(crate) fn dev_nav_item(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let active = self.dev_open();
        let count = self.dev_unseen;
        div()
            .id("nav-dev")
            .debug_selector(|| "nav-dev".into())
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
            .on_click(cx.listener(|this, _, window, cx| this.open_dev(window, cx)))
            .child(
                Icon::new(Ph::Code.when_on(active))
                    .xsmall()
                    .text_color(if count > 0 {
                        theme.danger
                    } else {
                        theme.muted_foreground
                    }),
            )
            .child(div().flex_1().min_w_0().child(t!("dev.title")))
            .when(count > 0, |d| {
                d.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(count.to_string()),
                )
            })
            .into_any_element()
    }

    /// The bar on top: Änderungen · Fristen · Hersteller, a note, check now.
    pub(crate) fn render_dev_top(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = &self.dev else {
            return div().into_any_element();
        };
        let now = brisa_core::now();
        let since = now - RECENT_DAYS * 86_400;
        let breaking = d
            .items
            .iter()
            .filter(|i| i.at >= since && i.shown_grade() == Grade::Breaking)
            .count();
        let near = d
            .deadlines
            .iter()
            .filter(|i| {
                i.due
                    .is_some_and(|due| closeness(due, now) != Closeness::Far)
            })
            .count();
        let row: Vec<AnyElement> = vec![
            self.space_chip(
                Chip {
                    id: "dev-changes".into(),
                    icon: Ph::Code,
                    icon_color: None,
                    label: t!("dev.tab.changes").into(),
                    count: Some(breaking),
                    active: d.tab == Tab::Changes,
                },
                |this, cx| {
                    this.dev_show_vendor(None, cx);
                    this.dev_set_tab(Tab::Changes, cx)
                },
                cx,
            ),
            self.space_chip(
                Chip {
                    id: "dev-deadlines".into(),
                    icon: Ph::Hourglass,
                    icon_color: (near > 0).then_some(cx.theme().warning),
                    label: t!("dev.tab.deadlines").into(),
                    count: Some(near),
                    active: d.tab == Tab::Deadlines,
                },
                |this, cx| this.dev_set_tab(Tab::Deadlines, cx),
                cx,
            ),
            self.space_chip(
                Chip {
                    id: "dev-vendors".into(),
                    icon: Ph::Buildings,
                    icon_color: None,
                    label: t!("dev.tab.vendors").into(),
                    count: None,
                    active: d.tab == Tab::Vendors,
                },
                |this, cx| this.dev_set_tab(Tab::Vendors, cx),
                cx,
            ),
        ];
        let theme = cx.theme();
        let note = if let Some(e) = &d.error {
            e.clone()
        } else if self.dev_working {
            t!("dev.checking").into()
        } else {
            d.channels
                .iter()
                .filter_map(|c| c.last_ok)
                .max()
                .map(|at| t!("dev.checked", time = brisa_core::time::clock(at)))
                .unwrap_or_default()
        };
        div()
            .debug_selector(|| "dev-top".into())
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
                    .id("dev-row")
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
                    .flex_none()
                    .max_w(px(320.))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(note),
            )
            .child(
                div().debug_selector(|| "dev-refresh".into()).child(
                    Button::new("dev-refresh")
                        .ghost()
                        .small()
                        .icon(Icon::new(Ph::ArrowClockwise))
                        .loading(self.dev_working)
                        .tooltip(t!("dev.refresh"))
                        .on_click(cx.listener(|this, _, _, cx| this.dev_tick(true, cx))),
                ),
            )
            .into_any_element()
    }

    pub(crate) fn render_dev(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = &self.dev else {
            return div().into_any_element();
        };
        let now = brisa_core::now();
        let body = match (d.tab, d.vendor) {
            (Tab::Changes, Some(id)) => self.vendor_list(d, id, now, cx),
            (Tab::Changes, None) => self.changes(d, now, cx),
            (Tab::Deadlines, _) => self.deadlines(d, now, cx),
            (Tab::Vendors, _) => self.vendors_page(d, cx),
        };
        let card = self.dev_card(d, now, cx);
        div()
            .debug_selector(|| "dev".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                div()
                    .id("dev-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&d.scroll)
                    .child(
                        div()
                            .p(px(crate::start::PAD))
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(body),
                    ),
            )
            .children(card)
            .into_any_element()
    }

    /// Columns and width of the tiles.
    fn dev_columns(&self, min: f32) -> (usize, f32) {
        let gap = crate::start::GAP;
        let width = self.wall_columns.max(1) as f32 * (self.tile_width + gap) - gap;
        let columns = (((width + gap) / (min + gap)).floor() as usize).max(1);
        let tile = (width - (columns - 1) as f32 * gap) / columns as f32;
        (columns, tile)
    }

    fn changes(&self, d: &DevState, now: i64, cx: &mut Context<Self>) -> AnyElement {
        if d.vendors.is_empty() {
            return empty(Ph::Code, t!("dev.none"), t!("dev.none_hint"), cx);
        }
        let (columns, width) = self.dev_columns(TILE_MIN);
        let tiles: Vec<AnyElement> = d
            .vendors
            .iter()
            .map(|v| self.vendor_tile(d, v, width, now, cx))
            .collect();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut tiles = tiles.into_iter().peekable();
        while tiles.peek().is_some() {
            let row: Vec<AnyElement> = tiles.by_ref().take(columns).collect();
            rows.push(
                div()
                    .flex()
                    .items_start()
                    .gap(px(crate::start::GAP))
                    .children(row)
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(crate::start::GAP))
            .children(self.deadline_strip(d, now, cx))
            .child(
                div()
                    .debug_selector(|| "dev-tiles".into())
                    .flex()
                    .flex_col()
                    .gap(px(crate::start::GAP))
                    .children(rows),
            )
            .into_any_element()
    }

    /// The nearest deadlines as chips.
    fn deadline_strip(&self, d: &DevState, now: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chips: Vec<AnyElement> = d
            .deadlines
            .iter()
            .filter(|i| i.due.is_some_and(|due| days_left(due, now) <= STRIP_DAYS))
            .take(12)
            .map(|i| self.deadline_chip(d, i, now, cx))
            .collect();
        (!chips.is_empty()).then(|| {
            div()
                .debug_selector(|| "dev-strip".into())
                .flex()
                .flex_wrap()
                .gap_2()
                .children(chips)
                .into_any_element()
        })
    }

    fn deadline_chip(
        &self,
        d: &DevState,
        i: &Item,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let due = i.due.unwrap_or(now);
        let days = days_left(due, now);
        let color = due_color(closeness(due, now), cx);
        let vendor = self.vendor_color(d, i.vendor_id, cx);
        let mut text = format!(
            "{}: {} · {}",
            i.vendor,
            t!("dev.deadline.runs_out", what = i.title.clone()),
            due_day(due)
        );
        if !i.replacement.is_empty() {
            text.push('\n');
            text.push_str(&t!("dev.replacement", what = i.replacement.clone()));
        }
        let id = i.id;
        let theme = cx.theme();
        div()
            .id(SharedString::from(format!("dev-chip-{id}")))
            .debug_selector(move || format!("dev-chip-{id}"))
            .flex()
            .items_center()
            .gap_2()
            .h(px(34.))
            .pl_1()
            .pr_3()
            .rounded_full()
            .border_1()
            .border_color(color)
            .bg(color.opacity(0.10))
            .cursor_pointer()
            .hover(|s| s.bg(color.opacity(0.18)))
            .tooltip(tip(text))
            .on_click(cx.listener(move |this, _, _, cx| this.dev_open_card(id, cx)))
            .child(shield(&i.vendor, vendor, 24.))
            .child(
                div()
                    .max_w(px(240.))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.foreground)
                    .child(i.title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .child(days_label(days)),
            )
            .into_any_element()
    }

    /// A maker's tile: the most pressing entry big, two more small.
    fn vendor_tile(
        &self,
        d: &DevState,
        v: &Vendor,
        width: f32,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let color = self.vendor_color(d, v.id, cx);
        let since = now - RECENT_DAYS * 86_400;
        let all = ranked(d.items.iter().filter(|i| i.vendor_id == v.id), now);
        let recent: Vec<&&Item> = all.iter().filter(|i| i.at >= since).collect();
        let count = |g: Grade| recent.iter().filter(|i| i.shown_grade() == g).count();
        let hot = count(Grade::Breaking) > 0;
        let failing = d
            .channels
            .iter()
            .filter(|c| c.vendor_id == v.id && !c.off && c.fails > 1)
            .count();
        let theme = cx.theme();
        let (muted, border, danger) = (theme.muted_foreground, theme.border, theme.danger);
        let counters: Vec<AnyElement> = Grade::ALL
            .iter()
            .filter(|g| count(**g) > 0)
            .map(|g| {
                let c = grade_color(*g, cx);
                div()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(Icon::new(grade_icon(*g)).xsmall().text_color(c))
                    .child(count(*g).to_string())
                    .into_any_element()
            })
            .collect();
        let counts_tip = Grade::ALL
            .iter()
            .map(|g| format!("{} {}", count(*g), g.label()))
            .collect::<Vec<_>>()
            .join(" · ");
        let vid = v.id;
        let mut tile = div()
            .debug_selector(move || format!("dev-tile-{vid}"))
            .w(px(width))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded_xl()
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(if hot { danger } else { border })
            .child(
                div()
                    .id(SharedString::from(format!("dev-tile-head-{vid}")))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .cursor_pointer()
                    .tooltip(tip(format!("{} · {}", v.name, t!("dev.show_all"))))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.dev_show_vendor(Some(vid), cx)),
                    )
                    .child(shield(&v.name, color, 30.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(v.name.clone()),
                    )
                    .when(failing > 0, |d| {
                        d.child(Icon::new(Ph::WarningCircle).xsmall().text_color(muted))
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("dev-counts-{vid}")))
                            .flex()
                            .gap_2()
                            .text_xs()
                            .text_color(muted)
                            .tooltip(tip(format!("{counts_tip}\n{}", t!("dev.recent"))))
                            .children(counters),
                    ),
            );
        let mut shown = all.iter();
        match shown.next() {
            Some(first) => {
                tile = tile.child(self.big_entry(first, now, cx));
                for i in shown.by_ref().take(2) {
                    tile = tile.child(self.small_entry(i, cx));
                }
            }
            None => {
                tile = tile.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t!("dev.tile_empty")),
                );
            }
        }
        if all.len() > 3 {
            tile = tile.child(
                div()
                    .id(SharedString::from(format!("dev-all-{vid}")))
                    .debug_selector(move || format!("dev-all-{vid}"))
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(cx.theme().primary)
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.dev_show_vendor(Some(vid), cx)),
                    )
                    .child(t!("dev.all", n = all.len()))
                    .child(Icon::new(Ph::ArrowRight).xsmall()),
            );
        }
        tile.into_any_element()
    }

    fn big_entry(&self, i: &Item, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let grade = i.shown_grade();
        let color = grade_color(grade, cx);
        let muted = cx.theme().muted_foreground;
        let id = i.id;
        div()
            .id(SharedString::from(format!("dev-big-{id}")))
            .debug_selector(move || format!("dev-big-{id}"))
            .flex()
            .gap_2()
            .cursor_pointer()
            .tooltip(tip(match origin(i) {
                Some(o) => format!("{o} · {}", grade.label()),
                None => grade.label().to_string(),
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.dev_open_card(id, cx)))
            .child(
                div()
                    .pt(px(3.))
                    .child(Icon::new(grade_icon(grade)).small().text_color(color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(15.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(3)
                            .child(i.display_title()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(match origin(i) {
                                Some(o) => {
                                    format!("{o} · {}", brisa_core::time::age_label(i.at, now))
                                }
                                None => brisa_core::time::age_label(i.at, now),
                            }),
                    ),
            )
            .into_any_element()
    }

    fn small_entry(&self, i: &Item, cx: &mut Context<Self>) -> AnyElement {
        let grade = i.shown_grade();
        let color = grade_color(grade, cx);
        let theme = cx.theme();
        let id = i.id;
        div()
            .id(SharedString::from(format!("dev-small-{id}")))
            .debug_selector(move || format!("dev-small-{id}"))
            .flex()
            .gap_2()
            .text_sm()
            .text_color(theme.muted_foreground)
            .cursor_pointer()
            .hover(|s| s.text_color(theme.foreground))
            .tooltip(tip(match origin(i) {
                Some(o) => format!("{o} · {}", grade.label()),
                None => grade.label().to_string(),
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.dev_open_card(id, cx)))
            .child(
                div()
                    .pt(px(2.))
                    .child(Icon::new(grade_icon(grade)).xsmall().text_color(color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_clamp(2)
                    .child(i.display_title()),
            )
            .into_any_element()
    }

    /// All entries of one maker, newest first.
    fn vendor_list(&self, d: &DevState, id: i64, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let Some(v) = d.vendors.iter().find(|v| v.id == id) else {
            return div().into_any_element();
        };
        let color = self.vendor_color(d, id, cx);
        let rows: Vec<AnyElement> = d
            .items
            .iter()
            .filter(|i| i.vendor_id == id)
            .map(|i| self.entry_row(i, now, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .max_w(px(900.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div().debug_selector(|| "dev-back".into()).child(
                            Button::new("dev-back")
                                .ghost()
                                .small()
                                .icon(Icon::new(Ph::ArrowLeft))
                                .label(t!("dev.back"))
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.dev_show_vendor(None, cx)),
                                ),
                        ),
                    )
                    .child(shield(&v.name, color, 28.))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(v.name.clone()),
                    ),
            )
            .when(rows.is_empty(), |d| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(t!("dev.tile_empty")),
                )
            })
            .child(div().flex().flex_col().children(rows))
            .into_any_element()
    }

    fn entry_row(&self, i: &Item, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let grade = i.shown_grade();
        let color = grade_color(grade, cx);
        let theme = cx.theme();
        let id = i.id;
        div()
            .id(SharedString::from(format!("dev-row-{id}")))
            .debug_selector(move || format!("dev-row-{id}"))
            .flex()
            .items_center()
            .gap_3()
            .min_h(px(38.))
            .py_1()
            .px_2()
            .border_b_1()
            .border_color(theme.border)
            .cursor_pointer()
            .hover(|s| s.bg(theme.list_hover))
            .on_click(cx.listener(move |this, _, _, cx| this.dev_open_card(id, cx)))
            .child(div().flex_none().w(px(3.)).h(px(22.)).rounded_sm().bg(
                if grade == Grade::Minor {
                    theme.border
                } else {
                    color
                },
            ))
            .child(Icon::new(grade_icon(grade)).xsmall().text_color(color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .when(grade == Grade::Breaking, |d| {
                        d.font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(grade == Grade::Minor, |d| {
                        d.text_color(theme.muted_foreground)
                    })
                    .child(i.display_title()),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(px(180.))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(origin(i).unwrap_or_default().to_string()),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(64.))
                    .text_xs()
                    .text_right()
                    .text_color(theme.muted_foreground)
                    .child(brisa_core::time::age_label(i.at, now)),
            )
            .into_any_element()
    }

    fn deadlines(&self, d: &DevState, now: i64, cx: &mut Context<Self>) -> AnyElement {
        if d.deadlines.is_empty() {
            return empty(
                Ph::Hourglass,
                t!("dev.no_deadlines"),
                t!("dev.no_deadlines_hint"),
                cx,
            );
        }
        let rows: Vec<AnyElement> = d
            .deadlines
            .iter()
            .map(|i| self.deadline_row(d, i, now, cx))
            .collect();
        div()
            .debug_selector(|| "dev-deadline-list".into())
            .flex()
            .flex_col()
            .max_w(px(900.))
            .children(rows)
            .into_any_element()
    }

    fn deadline_row(&self, d: &DevState, i: &Item, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let due = i.due.unwrap_or(now);
        let days = days_left(due, now);
        let near = closeness(due, now);
        let color = due_color(near, cx);
        let vendor = self.vendor_color(d, i.vendor_id, cx);
        // Fuller the nearer: 90 days and more almost empty.
        let fill = (1. - days as f32 / 90.).clamp(0.04, 1.);
        let mut sub = format!("{} · {}", i.vendor, due_day(due));
        if !i.replacement.is_empty() {
            sub.push_str(" → ");
            sub.push_str(&i.replacement);
        }
        let id = i.id;
        let theme = cx.theme();
        div()
            .id(SharedString::from(format!("dev-deadline-{id}")))
            .debug_selector(move || format!("dev-deadline-{id}"))
            .flex()
            .items_center()
            .gap_3()
            .py(px(10.))
            .px_2()
            .border_b_1()
            .border_color(theme.border)
            .cursor_pointer()
            .hover(|s| s.bg(theme.list_hover))
            .when(near == Closeness::Far, |d| d.opacity(0.8))
            .on_click(cx.listener(move |this, _, _, cx| this.dev_open_card(id, cx)))
            .child(shield(&i.vendor, vendor, 26.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .font_weight(FontWeight::MEDIUM)
                            .child(i.title.clone()),
                    )
                    .child(
                        div()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(sub),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(120.))
                    .h(px(6.))
                    .rounded_full()
                    .bg(theme.border)
                    .overflow_hidden()
                    .child(div().h_full().w(px(120. * fill)).rounded_full().bg(color)),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(72.))
                    .text_right()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color)
                    .child(days_label(days)),
            )
            .into_any_element()
    }

    fn vendors_page(&self, d: &DevState, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let (columns, width) = self.dev_columns(300.);
        let cards: Vec<AnyElement> = presets::VENDORS
            .iter()
            .enumerate()
            .map(|(ix, p)| self.preset_card(d, ix, p, width, cx))
            .collect();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut cards = cards.into_iter().peekable();
        while cards.peek().is_some() {
            let row: Vec<AnyElement> = cards.by_ref().take(columns).collect();
            rows.push(
                div()
                    .flex()
                    .items_start()
                    .gap(px(crate::start::GAP))
                    .children(row)
                    .into_any_element(),
            );
        }
        let own: Vec<AnyElement> = d
            .vendors
            .iter()
            .filter(|v| v.custom_url().is_some())
            .map(|v| self.own_row(d, v, cx))
            .collect();
        let heading = |icon: Ph, text: &str| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(muted)
                .child(Icon::new(icon).xsmall())
                .child(text.to_string())
        };
        div()
            .debug_selector(|| "dev-vendors-page".into())
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .max_w(px(760.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .debug_selector(|| "dev-address".into())
                            .child(Input::new(&d.address)),
                    )
                    .child(
                        div().debug_selector(|| "dev-add-button".into()).child(
                            Button::new("dev-add-button")
                                .primary()
                                .icon(Icon::new(Ph::Plus))
                                .label(t!("dev.add"))
                                .loading(d.adding)
                                .on_click(cx.listener(|this, _, _, cx| this.dev_add_typed(cx))),
                        ),
                    )
                    .child(
                        div()
                            .id("dev-add-info")
                            .debug_selector(|| "dev-add-info".into())
                            .tooltip(tip(t!("dev.add_hint").into()))
                            .child(Icon::new(Ph::Info).small().text_color(muted)),
                    ),
            )
            .when_some(d.address_error.clone(), |el, e| {
                el.child(
                    div()
                        .debug_selector(|| "dev-add-error".into())
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(e),
                )
            })
            .child(heading(Ph::Star, t!("dev.presets")))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(crate::start::GAP))
                    .children(rows),
            )
            .when(!own.is_empty(), |el| {
                el.child(heading(Ph::Globe, t!("dev.own")))
                    .child(div().max_w(px(760.)).flex().flex_col().children(own))
            })
            .into_any_element()
    }

    fn preset_card(
        &self,
        d: &DevState,
        ix: usize,
        p: &'static presets::Vendor,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let followed = d.vendors.iter().find(|v| v.key == p.key);
        let color = match followed {
            Some(v) => self.vendor_color(d, v.id, cx),
            None => cx.theme().muted_foreground,
        };
        let key = p.key;
        let mut head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(shield(p.name, color, 30.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(p.name),
            );
        head = match followed {
            Some(v) => {
                let id = v.id;
                head.child(
                    div()
                        .debug_selector(move || format!("dev-unfollow-{ix}"))
                        .child(
                            Button::new(SharedString::from(format!("dev-unfollow-{ix}")))
                                .ghost()
                                .small()
                                .icon(Icon::new(Ph::Check))
                                .label(t!("dev.following"))
                                .tooltip(t!("dev.unfollow"))
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.dev_unfollow(id, cx)),
                                ),
                        ),
                )
            }
            None => head.child(
                div()
                    .debug_selector(move || format!("dev-follow-{ix}"))
                    .child(
                        Button::new(SharedString::from(format!("dev-follow-{ix}")))
                            .primary()
                            .small()
                            .icon(Icon::new(Ph::Plus))
                            .label(t!("dev.follow"))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.dev_follow_preset(key, cx)),
                            ),
                    ),
            ),
        };
        let rows: Vec<AnyElement> = p
            .channels
            .iter()
            .map(|c| {
                let stored = followed.and_then(|v| {
                    d.channels
                        .iter()
                        .find(|s| s.vendor_id == v.id && s.key == c.key)
                });
                self.channel_row(ix, followed.map(|v| v.id), c, stored, cx)
            })
            .collect();
        let theme = cx.theme();
        div()
            .debug_selector(move || format!("dev-preset-{ix}"))
            .w(px(width))
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .p(px(14.))
            .rounded_xl()
            .bg(theme.secondary)
            .border_1()
            .border_color(if followed.is_some() {
                theme.primary.opacity(0.5)
            } else {
                theme.border
            })
            .child(head)
            .child(div().h(px(4.)))
            .children(rows)
            .into_any_element()
    }

    /// One channel of a preset: a box to switch it (once followed), its
    /// kind or filter, an error if the last look failed.
    fn channel_row(
        &self,
        ix: usize,
        vendor: Option<i64>,
        c: &'static presets::Channel,
        stored: Option<&Channel>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let on = vendor.is_some() && !stored.is_some_and(|s| s.off);
        let kind = if c.only.is_empty() {
            format_label(c.format).to_string()
        } else {
            t!("dev.only", words = c.only.join(", "))
        };
        let mut hint = format!("{} · {}", c.name, format_label(c.format));
        if c.skip_pre {
            hint = format!("{hint} · {}", t!("dev.no_pre"));
        }
        let error = stored.and_then(|s| s.last_error.clone().filter(|_| s.fails > 0));
        let key = c.key.to_string();
        let selector = format!("dev-channel-{ix}-{}", c.key);
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .flex()
            .items_center()
            .gap(px(10.))
            .py(px(6.))
            .border_t_1()
            .border_color(theme.border)
            .when_some(vendor, |el, id| {
                el.cursor_pointer()
                    .hover(|s| s.bg(theme.list_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.dev_toggle_channel(id, key.clone(), cx)
                    }))
            })
            .when(vendor.is_none(), |el| el.opacity(0.65))
            .tooltip(tip(hint))
            .child(
                div()
                    .size(px(18.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .border_1()
                    .border_color(if on {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .when(on, |el| el.bg(theme.primary))
                    .when(on, |el| {
                        el.child(
                            Icon::new(Ph::Check)
                                .size(px(12.))
                                .text_color(theme.primary_foreground),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .when(!on && vendor.is_some(), |el| {
                        el.text_color(theme.muted_foreground).line_through()
                    })
                    .child(c.name),
            )
            .when_some(error, |el, e| {
                el.child(
                    div()
                        .id(SharedString::from(format!(
                            "dev-channel-error-{ix}-{}",
                            c.key
                        )))
                        .tooltip(tip(t!("dev.channel_error", error = e)))
                        .child(
                            Icon::new(Ph::WarningCircle)
                                .xsmall()
                                .text_color(theme.warning),
                        ),
                )
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .when(!c.only.is_empty(), |el| {
                        el.child(Icon::new(Ph::Funnel).xsmall())
                    })
                    .child(kind),
            )
            .into_any_element()
    }

    fn own_row(&self, d: &DevState, v: &Vendor, cx: &mut Context<Self>) -> AnyElement {
        let color = self.vendor_color(d, v.id, cx);
        let channel = d.channels.iter().find(|c| c.vendor_id == v.id);
        let url = v.custom_url().unwrap_or_default().to_string();
        let kind = channel.map(|c| format_label(c.format)).unwrap_or_default();
        let error = channel.and_then(|c| c.last_error.clone().filter(|_| c.fails > 0));
        let id = v.id;
        let theme = cx.theme();
        div()
            .debug_selector(move || format!("dev-own-{id}"))
            .flex()
            .items_center()
            .gap_3()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(shield(&v.name, color, 26.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().font_weight(FontWeight::MEDIUM).child(v.name.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(format!("{kind} · {url}")),
                    ),
            )
            .when_some(error, |el, e| {
                el.child(
                    div()
                        .id(SharedString::from(format!("dev-own-error-{id}")))
                        .tooltip(tip(t!("dev.channel_error", error = e)))
                        .child(
                            Icon::new(Ph::WarningCircle)
                                .xsmall()
                                .text_color(theme.warning),
                        ),
                )
            })
            .child(
                div()
                    .debug_selector(move || format!("dev-own-remove-{id}"))
                    .child(
                        Button::new(SharedString::from(format!("dev-own-remove-{id}")))
                            .ghost()
                            .small()
                            .icon(Icon::new(Ph::Trash))
                            .tooltip(t!("dev.unfollow"))
                            .on_click(cx.listener(move |this, _, _, cx| this.dev_unfollow(id, cx))),
                    ),
            )
            .into_any_element()
    }

    /// The card of an entry over the area.
    fn dev_card(&self, d: &DevState, now: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = d.card?;
        let i = d
            .items
            .iter()
            .chain(&d.deadlines)
            .find(|i| i.id == id)
            .cloned()
            .or_else(|| self.db.as_ref()?.dev_item(id).ok().flatten())?;
        let grade = i.shown_grade();
        let gcolor = grade_color(grade, cx);
        let vcolor = self.vendor_color(d, i.vendor_id, cx);
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let tag = |icon: Option<Ph>, text: String, color: Option<Hsla>| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_0p5()
                .rounded_md()
                .border_1()
                .border_color(color.unwrap_or(border))
                .text_xs()
                .text_color(color.unwrap_or(muted))
                .children(icon.map(|i| Icon::new(i).xsmall()))
                .child(text)
        };
        let mut meta = vec![
            tag(
                Some(grade_icon(grade)),
                grade.label().to_string(),
                Some(gcolor),
            ),
            tag(
                None,
                match origin(&i) {
                    Some(o) => format!("{} · {o}", i.vendor),
                    None => i.vendor.clone(),
                },
                None,
            ),
        ];
        if i.due.is_none() {
            meta.push(tag(None, brisa_core::time::date_time(i.at), None));
        }
        if let Some(due) = i.due {
            let c = due_color(closeness(due, now), cx);
            meta.push(tag(
                Some(Ph::Hourglass),
                format!("{} · {}", due_day(due), days_label(days_left(due, now))),
                Some(c),
            ));
        }
        let paragraphs: Vec<AnyElement> = i
            .text
            .split("\n\n")
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| div().child(p.to_string()).into_any_element())
            .collect();
        let who = match (i.grade, i.by_ai) {
            (None, _) => t!("dev.waiting_ai"),
            (Some(_), true) => t!("dev.by_ai"),
            (Some(_), false) => t!("dev.by_code"),
        };
        let link = i.url.clone().and_then(|u| brisa_core::links::safe_link(&u));
        let width = CARD_WIDTH.min(self.card_width);
        let dim = if theme.is_dark() { 0.62 } else { 0.38 };
        let body = div()
            .p(px(22.))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_3()
                    .child(shield(&i.vendor, vcolor, 32.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(18.))
                            .line_height(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i.display_title()),
                    ),
            )
            .child(div().flex().flex_wrap().gap_1p5().children(meta))
            .when(!i.replacement.is_empty(), |el| {
                el.child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(t!("dev.replacement", what = i.replacement.clone())),
                )
            })
            .child(
                div()
                    .debug_selector(|| "dev-card-text".into())
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_sm()
                    .line_height(px(21.))
                    .children(paragraphs),
            )
            .when(!i.tags.is_empty(), |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(muted)
                        .child(Icon::new(Ph::Tag).xsmall())
                        .child(i.tags.clone()),
                )
            })
            .child(div().text_xs().text_color(muted).child(who))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_1()
                    .child(
                        div().debug_selector(|| "dev-card-close".into()).child(
                            Button::new("dev-card-close")
                                .ghost()
                                .label(t!("dev.close"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.dev_close_card(cx);
                                })),
                        ),
                    )
                    .child(
                        div().debug_selector(|| "dev-card-open".into()).child(
                            Button::new("dev-card-open")
                                .primary()
                                .icon(Icon::new(Ph::ArrowSquareOut))
                                .label(t!("dev.open"))
                                .disabled(link.is_none())
                                .when_some(link, |b, link| {
                                    b.tooltip(link.clone()).on_click(cx.listener(
                                        move |this, _, _, cx| this.open_dev_link(&link, cx),
                                    ))
                                }),
                        ),
                    ),
            );
        let card = div()
            .id("dev-card")
            .debug_selector(|| "dev-card".into())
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
                    .id("dev-card-scroll")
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
                        .id("dev-card-backdrop")
                        .debug_selector(|| "dev-card-backdrop".into())
                        .absolute()
                        .size_full()
                        .occlude()
                        .bg(gpui_kit::black().opacity(dim))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.dev_close_card(cx);
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .size_full()
                        .p(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().max_h_full().flex().items_center().child(card)),
                )
                .into_any_element(),
        )
    }
}

fn empty(icon: Ph, title: &str, hint: &str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .debug_selector(|| "dev-empty".into())
        .flex()
        .flex_col()
        .items_center()
        .gap_2()
        .py_16()
        .text_color(theme.muted_foreground)
        .child(Icon::new(icon).size(px(32.)))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .max_w(px(420.))
                .text_center()
                .child(hint.to_string()),
        )
        .into_any_element()
}

/// The text of the rail's tooltip.
pub(crate) fn rail_tip(unseen: usize) -> String {
    let mut out = t!("dev.title").to_string();
    if unseen > 0 {
        out.push_str(" · ");
        out.push_str(&tn!("dev.unseen", unseen));
    }
    out
}
