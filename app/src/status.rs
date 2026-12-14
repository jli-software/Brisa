//! The Status area (stage 26): one light per followed service, the open
//! incidents with their last update, a short history („Lage“); the ticker
//! (news of ticker feeds, status events, watch words, important articles);
//! „Dienst hinzufügen“ by address or preset.
//!
//! Its work runs with the automatic refresh: due services are looked at
//! (2 minutes while something is open, else 5), new ticker news is
//! collected, and what passes its threshold becomes a notification – only
//! if the user switched them on (default off).
//!
//! Text from status pages is untrusted: plain text only, shortened;
//! links only http/https, in the browser. No AI here.

use std::sync::Arc;

use brisa_core::db::Db;
use brisa_core::notify::{self, News, Note, Notifier, Prio, Recorder, Source};
use brisa_core::status::events::Change;
use brisa_core::status::store::{HistoryEntry, OpenIncident, Service};
use brisa_core::status::{Component, Level, Platform, detect, presets, work};
use brisa_core::ticker::Line;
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

/// History entries shown under „Lage“.
const HISTORY: usize = 12;
/// Ticker lines shown.
const TICKER: usize = 200;

/// Where notifications go: the system, or (tests, screenshots) only
/// written down.
#[derive(Clone)]
pub enum Notify {
    System,
    Record(Arc<Recorder>),
}

impl Notify {
    fn deliver(&self, notes: &[Note], cx: &mut App) {
        for note in notes {
            match self {
                Notify::System => cx.show_system_notification(SystemNotification {
                    tag: note.tag.clone().into(),
                    title: note.title.clone().into(),
                    body: note.body.clone().into(),
                    actions: Vec::new(),
                }),
                Notify::Record(recorder) => recorder.show(note),
            }
        }
    }
}

/// The parts of the area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Overview,
    Ticker,
    Add,
}

/// The area's state, made when it is opened the first time.
pub struct HealthState {
    pub tab: Tab,
    pub services: Vec<Service>,
    pub open: Vec<OpenIncident>,
    pub history: Vec<HistoryEntry>,
    pub ticker: Vec<Line>,
    /// The service whose components are shown.
    pub chosen: Option<i64>,
    pub components: Vec<Component>,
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

/// The colour of a level (theme roles only).
pub(crate) fn level_color(level: Level, cx: &App) -> Hsla {
    let theme = cx.theme();
    match level {
        Level::Ok => theme.success,
        Level::Maintenance => theme.primary,
        Level::Minor => theme.warning,
        Level::Major => theme.danger,
    }
}

pub(crate) fn level_icon(level: Level) -> Ph {
    match level {
        Level::Ok => Ph::CheckCircle,
        Level::Maintenance => Ph::Wrench,
        Level::Minor => Ph::WarningCircle,
        Level::Major => Ph::XCircle,
    }
}

fn dot(color: Hsla, size: f32) -> Div {
    div().flex_none().size(px(size)).rounded_full().bg(color)
}

fn tip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

impl Brisa {
    // ---- Opening and state ----------------------------------------------------

    pub(crate) fn health_open(&self) -> bool {
        self.health_open && self.health.is_some()
    }

    pub(crate) fn open_health(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.health.is_none() {
            let address = cx.new(|cx| {
                InputState::new(window, cx).placeholder(t!("health.address_placeholder"))
            });
            let subscription = cx.subscribe_in(&address, window, |this, _, event, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.health_add_typed(cx);
                }
            });
            self.health = Some(HealthState {
                tab: Tab::default(),
                services: Vec::new(),
                open: Vec::new(),
                history: Vec::new(),
                ticker: Vec::new(),
                chosen: None,
                components: Vec::new(),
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
        self.health_open = true;
        self.reader_open = false;
        self.mix_panel = None;
        if self.health.as_ref().is_some_and(|h| h.services.is_empty()) && self.health_count() == 0 {
            // Nothing followed yet: straight to „Dienst hinzufügen“.
            if let Some(h) = &mut self.health {
                h.tab = Tab::Add;
            }
        }
        self.health_reload();
        cx.notify();
    }

    /// Back to the articles.
    pub(crate) fn leave_health(&mut self) {
        self.health_open = false;
        self.leave_colors();
        self.leave_dev();
    }

    fn health_count(&self) -> usize {
        self.db
            .as_ref()
            .and_then(|db| db.status_services().ok())
            .map_or(0, |s| s.len())
    }

    /// The worst light (rail and sidebar) and the unseen ticker lines.
    pub(crate) fn health_summary(&mut self) {
        let Some(db) = &self.db else {
            return;
        };
        let services = db.status_services().unwrap_or_default();
        self.health_level = services
            .iter()
            .filter(|s| s.has_light)
            .filter_map(|s| s.level)
            .max();
        self.health_services = services.len();
        self.ticker_unseen = db.ticker_unseen().unwrap_or(0);
    }

    pub(crate) fn health_reload(&mut self) {
        self.health_summary();
        let Some(db) = &self.db else {
            return;
        };
        let Some(h) = &mut self.health else {
            return;
        };
        let loaded = (|| -> Result<(), String> {
            h.services = db.status_services().map_err(fail)?;
            h.open = db.status_open().map_err(fail)?;
            h.history = db.status_history(HISTORY).map_err(fail)?;
            h.ticker = db.ticker(TICKER).map_err(fail)?;
            if h.chosen
                .is_some_and(|id| !h.services.iter().any(|s| s.id == id))
            {
                h.chosen = None;
            }
            h.components = match h.chosen {
                Some(id) => db.status_components(id).map_err(fail)?,
                None => Vec::new(),
            };
            Ok(())
        })();
        h.error = loaded.err();
    }

    pub(crate) fn health_set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if let Some(h) = &mut self.health {
            h.tab = tab;
            h.scroll.set_offset(point(px(0.), px(0.)));
        }
        if tab == Tab::Ticker
            && let Some(db) = &self.db
        {
            let _ = db.ticker_seen();
        }
        self.health_reload();
        cx.notify();
    }

    pub(crate) fn health_choose(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(h) = &mut self.health {
            h.chosen = if h.chosen == Some(id) { None } else { Some(id) };
        }
        self.health_reload();
        cx.notify();
    }

    /// Mutes or unmutes a component (by name) of a service.
    fn health_toggle_mute(&mut self, id: i64, name: &str, cx: &mut Context<Self>) {
        let Some(db) = &self.db else {
            return;
        };
        let Ok(Some(service)) = db.status_service(id) else {
            return;
        };
        let mut muted = service.muted.clone();
        match muted.iter().position(|m| m.eq_ignore_ascii_case(name)) {
            Some(at) => {
                muted.remove(at);
            }
            None => muted.push(name.to_string()),
        }
        if let Err(e) = db.set_status_muted(id, &muted) {
            self.status = fail(e).into();
        }
        self.health_reload();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        cx.notify();
    }

    pub(crate) fn health_remove(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(db) = &self.db else {
            return;
        };
        if let Err(e) = db.delete_status_service(id) {
            self.status = fail(e).into();
        }
        self.health_reload();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        cx.notify();
    }

    // ---- Adding -----------------------------------------------------------------

    fn health_add_typed(&mut self, cx: &mut Context<Self>) {
        let Some(h) = &self.health else {
            return;
        };
        let text = h.address.read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        self.health_add(text, cx);
    }

    /// Finds the status page behind `input` (in the background) and
    /// follows it; its first look is stored silently.
    pub(crate) fn health_add(&mut self, input: String, cx: &mut Context<Self>) {
        let Some(h) = &mut self.health else {
            return;
        };
        if h.adding {
            return;
        }
        h.adding = true;
        h.address_error = None;
        let path = self.db_path.clone();
        let fetch = self.fetch.clone();
        let job = cx.background_executor().spawn(async move {
            let found = detect::find(&input, &*fetch)?;
            let mut db = Db::open(&path)?;
            let now = brisa_core::now();
            let id = db
                .add_status_service(&found.base, found.platform, &found.name, now)
                .map_err(fail)?;
            if db.status_before(id).map_err(fail)?.is_none() {
                let open = !found.snapshot.incidents.is_empty();
                db.store_status(
                    id,
                    &found.snapshot,
                    &[],
                    now,
                    work::next_ok(open, now, id as u64),
                )
                .map_err(fail)?;
            }
            Ok::<_, String>(found.name)
        });
        h.task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| this.health_added(result, cx));
        }));
        cx.notify();
    }

    fn health_added(&mut self, result: Result<String, String>, cx: &mut Context<Self>) {
        let Some(h) = &mut self.health else {
            return;
        };
        h.adding = false;
        match result {
            Ok(name) => {
                self.status = t!("health.added", name = name).into();
                if let Some(h) = &mut self.health {
                    h.tab = Tab::Overview;
                }
                self.sync_local_change(crate::sync::Doc::Sources, cx);
            }
            Err(e) => h.address_error = Some(e),
        }
        self.health_reload();
        cx.notify();
    }

    // ---- Work --------------------------------------------------------------------

    /// One round: due services, new ticker news, notifications. With the
    /// automatic refresh (each minute) and after each refresh; `all`:
    /// every service now (the button).
    pub(crate) fn health_tick(&mut self, all: bool, cx: &mut Context<Self>) {
        if !self.github_net || self.db.is_none() || self.health_working {
            return;
        }
        self.health_working = true;
        let path = self.db_path.clone();
        let fetch = self.fetch.clone();
        let words = brisa_core::ticker::clean_words(&self.settings.ticker.watch);
        let job = cx.background_executor().spawn(async move {
            let mut db = Db::open(&path)?;
            let now = brisa_core::now();
            let mut report = work::step(&mut db, &*fetch, now, all)?;
            report
                .news
                .extend(db.collect_ticker(&words, now).map_err(fail)?);
            Ok::<_, String>(report)
        });
        self.health_task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| this.health_done(result, cx));
        }));
        cx.notify();
    }

    fn health_done(&mut self, result: Result<work::Report, String>, cx: &mut Context<Self>) {
        self.health_working = false;
        let mut news = match result {
            Ok(r) => r.news,
            Err(e) => {
                if let Some(h) = &mut self.health {
                    h.error = Some(e);
                }
                Vec::new()
            }
        };
        news.extend(self.important_news());
        self.notify_news(&news, cx);
        self.health_reload();
        cx.notify();
    }

    /// Important articles (🔴, 🟡, significance 3) not notified yet.
    fn important_news(&mut self) -> Vec<News> {
        let Some(db) = &self.db else {
            return Vec::new();
        };
        db.important_news(&self.articles, &self.settings.ai, brisa_core::now())
            .unwrap_or_default()
    }

    /// Notifications for `news` under the user's thresholds.
    pub(crate) fn notify_news(&mut self, news: &[News], cx: &mut Context<Self>) {
        let notes = notify::notes(&self.settings.notify, news);
        if notes.is_empty() {
            return;
        }
        self.notify.deliver(&notes, cx);
    }

    /// A click on a notification: Brisa to the front, the Status area.
    pub(crate) fn open_from_note(&mut self, tag: &str, cx: &mut Context<Self>) {
        if tag.starts_with("dev:") {
            self.dev_pending = true;
            cx.activate(true);
            cx.notify();
            return;
        }
        self.health_pending = Some(if tag.starts_with("status:") {
            Tab::Overview
        } else {
            Tab::Ticker
        });
        cx.activate(true);
        cx.notify();
    }

    /// Opens what a notification asked for (needs the window).
    pub(crate) fn health_take_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.health_pending.take() {
            self.open_health(window, cx);
            self.health_set_tab(tab, cx);
        }
    }

    /// The ticker switch of a source („Quellen verwalten“).
    pub(crate) fn toggle_source_ticker(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(db) = &self.db else {
            return;
        };
        let on = self
            .sources
            .iter()
            .find(|s| s.id == id)
            .is_some_and(|s| s.ticker);
        if let Err(e) = db.set_source_ticker(id, !on) {
            self.status = fail(e).into();
        }
        self.reload();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        cx.notify();
    }

    fn open_status_link(&mut self, link: &str, cx: &mut Context<Self>) {
        match brisa_core::links::safe_link(link) {
            Some(link) => cx.open_url(&link),
            None => {
                self.status = t!("status.bad_link").into();
                cx.notify();
            }
        }
    }

    // ---- Drawing ---------------------------------------------------------------------

    /// The bar on top: Lage · Ticker · Dienst hinzufügen, a note, check now.
    pub(crate) fn render_health_top(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(h) = &self.health else {
            return div().into_any_element();
        };
        let worst = self.health_level.unwrap_or(Level::Ok);
        let row: Vec<AnyElement> = vec![
            self.space_chip(
                Chip {
                    id: "health-overview".into(),
                    icon: Ph::Pulse,
                    icon_color: Some(level_color(worst, cx)),
                    label: t!("health.tab.overview").into(),
                    count: Some(h.open.iter().filter(|o| !o.incident.maintenance).count()),
                    active: h.tab == Tab::Overview,
                },
                |this, cx| this.health_set_tab(Tab::Overview, cx),
                cx,
            ),
            self.space_chip(
                Chip {
                    id: "health-ticker".into(),
                    icon: Ph::Broadcast,
                    icon_color: None,
                    label: t!("health.tab.ticker").into(),
                    count: Some(self.ticker_unseen),
                    active: h.tab == Tab::Ticker,
                },
                |this, cx| this.health_set_tab(Tab::Ticker, cx),
                cx,
            ),
            self.space_chip(
                Chip {
                    id: "health-add".into(),
                    icon: Ph::Plus,
                    icon_color: None,
                    label: t!("health.tab.add").into(),
                    count: None,
                    active: h.tab == Tab::Add,
                },
                |this, cx| this.health_set_tab(Tab::Add, cx),
                cx,
            ),
        ];
        let theme = cx.theme();
        let note = if let Some(e) = &h.error {
            e.clone()
        } else if self.health_working {
            t!("health.checking").into()
        } else {
            String::new()
        };
        div()
            .debug_selector(|| "health-top".into())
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
                    .id("health-row")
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
                div().debug_selector(|| "health-refresh".into()).child(
                    Button::new("health-refresh")
                        .ghost()
                        .small()
                        .icon(Icon::new(Ph::ArrowClockwise))
                        .loading(self.health_working)
                        .tooltip(t!("health.refresh"))
                        .on_click(cx.listener(|this, _, _, cx| this.health_tick(true, cx))),
                ),
            )
            .into_any_element()
    }

    pub(crate) fn render_health(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(h) = &self.health else {
            return div().into_any_element();
        };
        let body = match h.tab {
            Tab::Overview => self.overview(h, cx),
            Tab::Ticker => self.ticker_list(h, cx),
            Tab::Add => self.add_page(h, cx),
        };
        div()
            .debug_selector(|| "health".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                div()
                    .id("health-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&h.scroll)
                    .child(
                        div()
                            .p(px(crate::start::PAD))
                            .max_w(px(1100.))
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(body),
                    ),
            )
            .into_any_element()
    }

    fn overview(&self, h: &HealthState, cx: &mut Context<Self>) -> AnyElement {
        if h.services.is_empty() {
            return empty(
                Ph::Pulse,
                t!("health.no_services"),
                t!("health.no_services_hint"),
                cx,
            );
        }
        let now = brisa_core::now();
        let tiles: Vec<AnyElement> = h
            .services
            .iter()
            .map(|s| self.service_tile(s, h.chosen == Some(s.id), now, cx))
            .collect();
        let mut out = div().flex().flex_col().gap_5().child(
            div()
                .debug_selector(|| "health-services".into())
                .flex()
                .flex_wrap()
                .gap_2()
                .children(tiles),
        );
        if let Some(service) = h
            .chosen
            .and_then(|id| h.services.iter().find(|s| s.id == id))
        {
            out = out.child(self.components_panel(service, &h.components, cx));
        }
        out = out.child(self.incidents(h, now, cx));
        out.child(self.history(h, now, cx)).into_any_element()
    }

    fn service_tile(
        &self,
        s: &Service,
        chosen: bool,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let level = s.level.unwrap_or(Level::Ok);
        let color = if s.last_error.is_some() && s.fails > 1 {
            theme.muted_foreground
        } else if s.has_light {
            level_color(level, cx)
        } else {
            theme.primary
        };
        let checked = match (&s.last_error, s.last_ok) {
            (Some(e), _) => t!("health.failed", error = e),
            (None, Some(at)) => t!("health.checked", age = brisa_core::time::age_label(at, now)),
            (None, None) => t!("health.not_checked").into(),
        };
        let tooltip = if s.has_light {
            format!("{} · {}\n{checked}", s.name, level.label())
        } else {
            format!("{} · {}\n{checked}", s.name, Platform::Feed.label())
        };
        let id = s.id;
        let muted = !s.muted.is_empty();
        let theme = cx.theme();
        div()
            .id(SharedString::from(format!("health-service-{id}")))
            .debug_selector(move || format!("health-service-{id}"))
            .flex()
            .items_center()
            .gap_2()
            .h(px(34.))
            .px_3()
            .rounded_md()
            .border_1()
            .border_color(if chosen { theme.primary } else { theme.border })
            .bg(if chosen {
                theme.list_active
            } else {
                theme.secondary
            })
            .cursor_pointer()
            .hover(|d| d.bg(theme.list_hover))
            .tooltip(tip(tooltip))
            .on_click(cx.listener(move |this, _, _, cx| this.health_choose(id, cx)))
            .child(if s.has_light {
                dot(color, 10.).into_any_element()
            } else {
                Icon::new(Ph::Rss)
                    .xsmall()
                    .text_color(color)
                    .into_any_element()
            })
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .whitespace_nowrap()
                    .child(s.name.clone()),
            )
            .when(muted, |d| {
                d.child(
                    Icon::new(Ph::BellSlash)
                        .xsmall()
                        .text_color(theme.muted_foreground),
                )
            })
            .into_any_element()
    }

    /// The components of the chosen service: a light each, a bell to mute.
    fn components_panel(
        &self,
        s: &Service,
        components: &[Component],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (muted_color, border) = (theme.muted_foreground, theme.border);
        let id = s.id;
        let chips: Vec<AnyElement> = components
            .iter()
            .enumerate()
            .map(|(ix, c)| {
                let muted = s.muted.iter().any(|m| m.eq_ignore_ascii_case(&c.name));
                let name = c.name.clone();
                let label = match &c.group {
                    Some(g) => format!("{g} · {}", c.name),
                    None => c.name.clone(),
                };
                div()
                    .id(SharedString::from(format!("health-component-{ix}")))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .h(px(28.))
                    .pl_2()
                    .pr_1()
                    .rounded_md()
                    .border_1()
                    .border_color(border)
                    .when(muted, |d| d.opacity(0.55))
                    .tooltip(tip(format!("{label} · {}", c.level.label())))
                    .child(dot(level_color(c.level, cx), 8.))
                    .child(div().text_xs().whitespace_nowrap().child(c.name.clone()))
                    .child(
                        div()
                            .debug_selector(move || format!("health-mute-{ix}"))
                            .child(
                                Button::new(SharedString::from(format!("health-mute-{ix}")))
                                    .ghost()
                                    .xsmall()
                                    .icon(
                                        Icon::new(if muted { Ph::BellSlash } else { Ph::Bell })
                                            .text_color(muted_color),
                                    )
                                    .tooltip(if muted {
                                        t!("health.unmute")
                                    } else {
                                        t!("health.mute")
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.health_toggle_mute(id, &name, cx)
                                    })),
                            ),
                    )
                    .into_any_element()
            })
            .collect();
        let page = s.page();
        div()
            .debug_selector(|| "health-components".into())
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded_lg()
            .bg(cx.theme().secondary)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(s.name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_color)
                            .child(s.platform.label()),
                    )
                    .child(
                        Button::new("health-open-page")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Ph::ArrowSquareOut))
                            .tooltip(t!("health.open_page"))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.open_status_link(&page, cx)),
                            ),
                    )
                    .child(
                        div().debug_selector(|| "health-remove".into()).child(
                            Button::new("health-remove")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(Ph::Trash))
                                .tooltip(t!("health.remove"))
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.health_remove(id, cx)),
                                ),
                        ),
                    ),
            )
            .child(if chips.is_empty() {
                div()
                    .text_xs()
                    .text_color(muted_color)
                    .child(t!("health.no_components"))
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1p5()
                    .children(chips)
                    .into_any_element()
            })
            .into_any_element()
    }

    fn incidents(&self, h: &HealthState, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        if h.open.is_empty() {
            return div()
                .debug_selector(|| "health-all-ok".into())
                .flex()
                .items_center()
                .gap_2()
                .text_color(theme.success)
                .child(Icon::new(Ph::CheckCircle).small())
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(t!("health.all_ok")),
                )
                .into_any_element();
        }
        let cards: Vec<AnyElement> = h
            .open
            .iter()
            .enumerate()
            .map(|(ix, o)| self.incident_card(ix, o, now, cx))
            .collect();
        div()
            .debug_selector(|| "health-incidents".into())
            .flex()
            .flex_col()
            .gap_2()
            .children(cards)
            .into_any_element()
    }

    fn incident_card(
        &self,
        ix: usize,
        o: &OpenIncident,
        now: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let i = &o.incident;
        let level = if i.maintenance {
            Level::Maintenance
        } else {
            i.level
        };
        let color = level_color(level, cx);
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let when = if i.updated_at > 0 {
            brisa_core::time::age_label(i.updated_at, now)
        } else {
            String::new()
        };
        let since = (i.started_at > 0).then(|| {
            t!(
                "health.since",
                age = brisa_core::time::age_label(i.started_at, now)
            )
        });
        let url = i.url.clone();
        div()
            .id(SharedString::from(format!("health-incident-{ix}")))
            .debug_selector(move || format!("health-incident-{ix}"))
            .flex()
            .gap_3()
            .p_3()
            .rounded_lg()
            .bg(theme.secondary)
            .border_l_4()
            .border_color(color)
            .when(url.is_some(), |d| {
                d.cursor_pointer().hover(|d| d.bg(theme.list_hover))
            })
            .when_some(url, |d, url| {
                d.on_click(cx.listener(move |this, _, _, cx| this.open_status_link(&url, cx)))
            })
            .child(
                Icon::new(level_icon(level))
                    .small()
                    .text_color(color)
                    .flex_none(),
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
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(muted)
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(color)
                                    .child(o.service.clone()),
                            )
                            .child(level.label())
                            .children(since)
                            .child(div().flex_1())
                            .child(when),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(i.title.clone()),
                    )
                    .when(!i.update.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .line_clamp(2)
                                .child(i.update.clone()),
                        )
                    })
                    .when(!i.components.is_empty(), |d| {
                        d.child(div().flex().flex_wrap().gap_1().children(
                            i.components.iter().take(6).map(|c| {
                                div()
                                    .px_1p5()
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(theme.border)
                                    .text_xs()
                                    .text_color(muted)
                                    .child(c.clone())
                            }),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn history(&self, h: &HealthState, now: i64, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let rows: Vec<AnyElement> = h
            .history
            .iter()
            .enumerate()
            .map(|(ix, e)| {
                let (icon, color) = match e.event.change {
                    Change::Resolved => (Ph::CheckCircle, cx.theme().success),
                    Change::Message => (Ph::Rss, cx.theme().primary),
                    Change::Worse => (Ph::ArrowUp, level_color(e.event.level, cx)),
                    Change::Opened if e.event.maintenance => {
                        (Ph::Wrench, level_color(Level::Maintenance, cx))
                    }
                    Change::Opened => (level_icon(e.event.level), level_color(e.event.level, cx)),
                };
                let url = e.event.url.clone();
                let theme = cx.theme();
                div()
                    .id(SharedString::from(format!("health-history-{ix}")))
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(26.))
                    .px_1()
                    .rounded_sm()
                    .when(e.event.muted, |d| d.opacity(0.5))
                    .when(url.is_some(), |d| {
                        d.cursor_pointer().hover(|d| d.bg(theme.list_hover))
                    })
                    .when_some(url, |d, url| {
                        d.on_click(
                            cx.listener(move |this, _, _, cx| this.open_status_link(&url, cx)),
                        )
                    })
                    .child(Icon::new(icon).xsmall().text_color(color))
                    .child(
                        div()
                            .flex_none()
                            .w(px(120.))
                            .text_xs()
                            .text_color(muted)
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(e.service.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(e.event.title.clone()),
                    )
                    .when(e.event.muted, |d| {
                        d.child(Icon::new(Ph::BellSlash).xsmall().text_color(muted))
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(muted)
                            .child(brisa_core::time::age_label(e.at, now)),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .debug_selector(|| "health-history".into())
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(Icon::new(Ph::CalendarBlank).xsmall())
                    .child(t!("health.history")),
            )
            .child(if rows.is_empty() {
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("health.history_empty"))
                    .into_any_element()
            } else {
                div().flex().flex_col().children(rows).into_any_element()
            })
            .into_any_element()
    }

    fn ticker_list(&self, h: &HealthState, cx: &mut Context<Self>) -> AnyElement {
        if h.ticker.is_empty() {
            return empty(
                Ph::Broadcast,
                t!("health.ticker_empty"),
                t!("health.ticker_empty_hint"),
                cx,
            );
        }
        let rows: Vec<AnyElement> = h
            .ticker
            .iter()
            .enumerate()
            .map(|(ix, l)| self.ticker_row(ix, l, cx))
            .collect();
        div()
            .debug_selector(|| "health-ticker-list".into())
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    }

    fn ticker_row(&self, ix: usize, l: &Line, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, warning, primary, border) = (
            theme.muted_foreground,
            theme.warning,
            theme.primary,
            theme.border,
        );
        let (icon, color) = match l.source {
            Source::Status => {
                let level = l.level.unwrap_or(Level::Minor);
                (Ph::Pulse, level_color(level, cx))
            }
            Source::Ticker => (Ph::Broadcast, primary),
            Source::Developer => (Ph::Code, primary),
            Source::Watch => (Ph::MagnifyingGlass, warning),
            Source::Articles => (Ph::Star, warning),
        };
        let prio_color = match l.prio {
            Prio::High => cx.theme().danger,
            Prio::Mid => warning,
            Prio::Low => border,
        };
        let url = l.url.clone();
        let theme = cx.theme();
        div()
            .id(SharedString::from(format!("health-line-{ix}")))
            .debug_selector(move || format!("health-line-{ix}"))
            .flex()
            .items_center()
            .gap_3()
            .min_h(px(34.))
            .py_1()
            .px_2()
            .border_b_1()
            .border_color(border)
            .when(url.is_some(), |d| {
                d.cursor_pointer().hover(|d| d.bg(theme.list_hover))
            })
            .when_some(url, |d, url| {
                d.on_click(cx.listener(move |this, _, _, cx| this.open_status_link(&url, cx)))
            })
            .child(
                div()
                    .flex_none()
                    .w(px(3.))
                    .h(px(20.))
                    .rounded_sm()
                    .bg(prio_color),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(44.))
                    .text_xs()
                    .text_color(muted)
                    .child(brisa_core::time::clock(l.at)),
            )
            .child(Icon::new(icon).xsmall().text_color(color).flex_none())
            .child(
                div()
                    .flex_none()
                    .max_w(px(220.))
                    .text_xs()
                    .text_color(muted)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(l.origin.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .when(!l.seen, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .child(l.title.clone()),
            )
            .when(!l.detail.is_empty(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .max_w(px(200.))
                        .text_xs()
                        .text_color(muted)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(l.detail.clone()),
                )
            })
            .into_any_element()
    }

    fn add_page(&self, h: &HealthState, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let followed: Vec<&str> = h.services.iter().map(|s| s.url.as_str()).collect();
        let presets: Vec<AnyElement> =
            presets::PRESETS
                .iter()
                .enumerate()
                .map(|(ix, p)| {
                    let have = followed.contains(&p.base);
                    let base = p.base.to_string();
                    div()
                        .debug_selector(move || format!("health-preset-{ix}"))
                        .child(
                            Button::new(SharedString::from(format!("health-preset-{ix}")))
                                .small()
                                .map(|b| if have { b.ghost() } else { b.outline() })
                                .icon(Icon::new(if have { Ph::Check } else { Ph::Plus }))
                                .label(p.name)
                                .disabled(have || h.adding)
                                .tooltip(p.platform.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.health_add(base.clone(), cx)
                                })),
                        )
                        .into_any_element()
                })
                .collect();
        div()
            .debug_selector(|| "health-add-page".into())
            .flex()
            .flex_col()
            .gap_4()
            .max_w(px(720.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .debug_selector(|| "health-address".into())
                            .child(Input::new(&h.address)),
                    )
                    .child(
                        div().debug_selector(|| "health-add-button".into()).child(
                            Button::new("health-add-button")
                                .primary()
                                .icon(Icon::new(Ph::Plus))
                                .label(t!("health.add"))
                                .loading(h.adding)
                                .on_click(cx.listener(|this, _, _, cx| this.health_add_typed(cx))),
                        ),
                    )
                    .child(
                        div()
                            .id("health-add-info")
                            .debug_selector(|| "health-add-info".into())
                            .tooltip(tip(t!("health.add_hint").into()))
                            .child(Icon::new(Ph::Info).small().text_color(muted)),
                    ),
            )
            .when_some(h.address_error.clone(), |d, e| {
                d.child(
                    div()
                        .debug_selector(|| "health-add-error".into())
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(e),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(Icon::new(Ph::Star).xsmall())
                    .child(t!("health.presets")),
            )
            .child(div().flex().flex_wrap().gap_2().children(presets))
            .into_any_element()
    }
}

fn empty(icon: Ph, title: &str, hint: &str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .debug_selector(|| "health-empty".into())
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

/// The count text of the rail's tooltip.
pub(crate) fn rail_tip(level: Option<Level>, unseen: usize) -> String {
    let mut out = t!("health.title").to_string();
    if let Some(level) = level {
        out.push_str(" · ");
        out.push_str(level.label());
    }
    if unseen > 0 {
        out.push_str(" · ");
        out.push_str(&tn!("health.unseen", unseen));
    }
    out
}

/// Notifications only written down (tests, screenshots).
pub fn recorder() -> (Notify, Arc<Recorder>) {
    let r = Arc::new(Recorder::default());
    (Notify::Record(r.clone()), r)
}
