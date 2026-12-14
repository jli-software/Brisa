//! Colors (stage 28): five fixed colors for articles and GitHub projects.
//!
//! - On a tile, a card and the large tile: round dots top right on the
//!   picture (white ring, a little shadow), one per color.
//! - Right click on a tile or card: a row of five circles above the menu
//!   (set: check mark and ring).
//! - Keys `1`–`5` switch a color of the chosen item, `b` the color used
//!   last (red at first).
//! - The rail: a dot per used color below the areas; a click opens the
//!   color wall (articles and projects, the newest coloring first).
//!
//! The colors belong to the user: „Betrifft dich“ of the AI stays apart.

use brisa_core::github::store::Repo;
use brisa_core::marks::{Color, Colored, Colors, Item, Names};
use brisa_core::start::Entry;
use brisa_core::t;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::icons::Ph;
use crate::start::{GAP, PAD};
use crate::theme::mark_color;
use crate::view::Brisa;

/// One place on the color wall.
#[derive(Debug, Clone)]
pub enum ColorEntry {
    /// Position in `Brisa::articles` (the wall's articles while it is open).
    Article(usize),
    Repo(Box<Repo>),
}

/// The tooltip of a color: „Beobachten · 1“.
fn tip(names: &Names, color: Color) -> String {
    t!(
        "colors.tip",
        name = names.label(color),
        key = color.number()
    )
}

fn tooltip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

/// The right-click menu's first row: five circles, then the rest of the
/// menu. It reads the item's colors at every frame: a click changes them
/// while the menu stays open.
pub(crate) fn color_menu(this: &WeakEntity<Brisa>, item: Item, menu: PopupMenu) -> PopupMenu {
    let this = this.clone();
    let row = PopupMenuItem::element(move |_, cx| {
        let Some(brisa) = this.upgrade() else {
            return div().into_any_element();
        };
        let (colors, names) = {
            let b = brisa.read(cx);
            (b.item_colors(&item), b.color_names.clone())
        };
        let ring = cx.theme().popover;
        let circles = Color::ALL.map(|color| {
            let on = colors.contains(color);
            let mark = mark_color(color, cx);
            let brisa = brisa.clone();
            let item = item.clone();
            let n = color.number();
            div()
                .id(("menu-color", u64::from(n)))
                .debug_selector(move || format!("menu-color-{n}"))
                .size(px(34.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_2()
                .border_color(if on { mark } else { mark.opacity(0.) })
                .cursor_pointer()
                .tooltip(tooltip(tip(&names, color)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    brisa.update(cx, |b, cx| b.toggle_color(item.clone(), color, cx));
                    window.refresh();
                })
                .child(
                    div()
                        .size(px(26.))
                        .rounded_full()
                        .border_2()
                        .border_color(if on { ring } else { mark })
                        .bg(mark)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(on, |d| {
                            d.child(Icon::new(Ph::Check).size(px(14.)).text_color(white()))
                        }),
                )
        });
        div()
            .debug_selector(|| "menu-colors".into())
            .flex()
            .gap(px(4.))
            .py_1()
            .children(circles)
            .into_any_element()
    })
    .disabled(true);
    menu.item(row).separator()
}

impl Brisa {
    // ---- State ---------------------------------------------------------------

    /// The color wall is open instead of the articles.
    pub(crate) fn colors_open(&self) -> bool {
        self.color_wall.is_some()
    }

    /// Counts and names from the database (after each change, not each
    /// frame).
    pub(crate) fn reload_colors(&mut self) {
        let Some(db) = &self.db else {
            return;
        };
        if let Ok(counts) = db.color_counts() {
            self.color_counts = counts;
        }
        if let Ok(names) = db.color_names() {
            self.color_names = names;
        }
    }

    /// The color wall's articles and projects (from [`Brisa::reload`]): its
    /// articles stand in `articles`, so tiles, card and paging work as on
    /// any wall.
    pub(crate) fn load_color_wall(&mut self) {
        let (Some(color), Some(db)) = (self.color_wall, &self.db) else {
            return;
        };
        let colored = match db.colored(color) {
            Ok(c) => c,
            Err(e) => {
                self.status = t!("error.database", error = e).into();
                Vec::new()
            }
        };
        let mut articles = Vec::new();
        let mut entries = Vec::new();
        for c in colored {
            match c {
                Colored::Article(row) => {
                    entries.push(ColorEntry::Article(articles.len()));
                    articles.push(*row);
                }
                Colored::Repo(repo) => entries.push(ColorEntry::Repo(repo)),
            }
        }
        self.entries = (0..articles.len())
            .map(|row| Entry::Article { row })
            .collect();
        self.articles = articles;
        self.color_entries = entries;
        self.folded.clear();
        self.fresh = 0;
        let current = self.current.as_ref().map(|a| a.id);
        self.selected = current.and_then(|id| self.articles.iter().position(|a| a.id == id));
        self.rebuild_items();
    }

    /// Opens the wall of `color`.
    pub(crate) fn open_colors(&mut self, color: Color, cx: &mut Context<Self>) {
        self.leave_github();
        self.color_wall = Some(color);
        self.color_rename = None;
        self.reader_open = false;
        self.current = None;
        self.selected = None;
        self.bundle_cursor = None;
        self.mix_panel = None;
        self.focus_done = false;
        self.color_scroll.set_offset(point(px(0.), px(0.)));
        self.reload();
        cx.notify();
    }

    /// Back to the articles or into another area.
    pub(crate) fn leave_colors(&mut self) {
        if self.color_wall.take().is_some() {
            self.color_entries.clear();
            self.color_rename = None;
            self.current = None;
            self.selected = None;
            self.reader_open = false;
            if let Some(g) = &mut self.github {
                g.card = None;
            }
        }
    }

    /// A project of the color wall: its card over the wall.
    pub(crate) fn colors_open_repo(
        &mut self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_github(window, cx);
        if let Some(g) = &mut self.github {
            g.card = Some(crate::github::CardOf::Repo(name.to_string()));
        }
        cx.notify();
    }

    /// The tile under the pointer (keys 1–5 and `b` without a cursor).
    pub(crate) fn hover_item(&mut self, item: Item, hovered: bool) {
        if hovered {
            self.color_hover = Some(item);
        } else if self.color_hover.as_ref() == Some(&item) {
            self.color_hover = None;
        }
    }

    /// The colors of an article (from its row, else the database).
    pub(crate) fn article_colors(&self, id: i64) -> Colors {
        self.item_colors(&Item::Article(id))
    }

    pub(crate) fn item_colors(&self, item: &Item) -> Colors {
        self.db
            .as_ref()
            .and_then(|db| db.colors_of(item).ok())
            .unwrap_or_default()
    }

    /// What keys 1–5 and `b` color: the project in the open card, the
    /// article in the open card or under the cursor, else the tile under
    /// the pointer.
    pub(crate) fn color_target(&self) -> Option<Item> {
        let github_card = (self.github_open() || self.colors_open())
            .then(|| self.github.as_ref()?.card.as_ref())
            .flatten();
        if let Some(card) = github_card {
            return match card {
                crate::github::CardOf::Repo(name) => Some(Item::Repo(name.clone())),
                crate::github::CardOf::Releases(_) => None,
            };
        }
        if self.github_open() || self.health_open() {
            return self
                .color_hover
                .clone()
                .filter(|i| matches!(i, Item::Repo(_)));
        }
        if self.reader_open
            && let Some(article) = &self.current
        {
            return Some(Item::Article(article.id));
        }
        if let Some(row) = self.selected.and_then(|ix| self.articles.get(ix))
            && self.bundle_cursor.is_none()
        {
            return Some(Item::Article(row.id));
        }
        self.color_hover.clone()
    }

    /// Puts a color on an item or takes it away.
    pub(crate) fn toggle_color(&mut self, item: Item, color: Color, cx: &mut Context<Self>) {
        let Some(db) = &mut self.db else {
            return;
        };
        let now = brisa_core::now();
        let result = db
            .toggle_color(&item, color, now)
            .and_then(|_| db.set_last_color(color));
        if let Err(e) = result {
            self.status = t!("error.database", error = e).into();
            cx.notify();
            return;
        }
        self.colors_changed(cx);
        self.sync_colors(cx);
    }

    /// After a change here or from the sync folder: counts, rows, walls.
    pub(crate) fn colors_changed(&mut self, cx: &mut Context<Self>) {
        self.reload_colors();
        if self.colors_open() {
            self.reload();
        } else if let Some(db) = &self.db {
            // The rows keep their place: only their colors change.
            let ids: Vec<i64> = self.articles.iter().map(|a| a.id).collect();
            if let Ok(rows) = db.article_rows(&ids) {
                for row in rows {
                    if let Some(a) = self.articles.iter_mut().find(|a| a.id == row.id) {
                        a.colors = row.colors;
                    }
                }
            }
        }
        if self.github.is_some() {
            self.github_reload();
        }
        cx.notify();
    }

    /// Keys 1–5.
    pub(crate) fn color_key(&mut self, color: Color, cx: &mut Context<Self>) -> bool {
        let Some(item) = self.color_target() else {
            return false;
        };
        self.toggle_color(item, color, cx);
        true
    }

    /// `b`: the color used last, on or off.
    pub(crate) fn mark_last(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(item) = self.color_target() else {
            return false;
        };
        let color = self
            .db
            .as_ref()
            .and_then(|db| db.last_color().ok())
            .unwrap_or(Color::Red);
        self.toggle_color(item, color, cx);
        true
    }

    // ---- Renaming ------------------------------------------------------------

    /// A click on the color's name: a field in its place.
    fn start_rename(&mut self, color: Color, window: &mut Window, cx: &mut Context<Self>) {
        let own = self.color_names.own(color).to_string();
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(color.default_name())
                .default_value(own)
        });
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |this, state, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let name = state.read(cx).value().to_string();
                    this.finish_rename(color, Some(name), window, cx);
                }
                InputEvent::Blur => {
                    let name = state.read(cx).value().to_string();
                    this.finish_rename(color, Some(name), window, cx);
                }
                _ => {}
            },
        );
        state.update(cx, |s, cx| s.focus(window, cx));
        self.color_rename = Some((state, subscription));
        cx.notify();
    }

    /// The screenshot of renaming (`BRISA_SHOT_COLORS=umbenennen`).
    #[cfg(feature = "screenshot")]
    pub(crate) fn shot_rename(
        &mut self,
        color: Color,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_rename(color, window, cx);
    }

    fn finish_rename(
        &mut self,
        color: Color,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.color_rename.take().is_none() {
            return;
        }
        if let (Some(name), Some(db)) = (name, &mut self.db)
            && name.trim() != self.color_names.own(color)
        {
            if let Err(e) = db.set_color_name(color, &name, brisa_core::now()) {
                self.status = t!("error.database", error = e).into();
            }
            self.reload_colors();
            self.sync_colors(cx);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    // ---- Drawing -------------------------------------------------------------

    /// Round dots top right on a picture; `None` without a color.
    pub(crate) fn color_dots(&self, colors: Colors, cx: &App) -> Option<AnyElement> {
        self.dots_at(colors, 8., 8., cx)
    }

    /// On a project's card: left of its × button.
    pub(crate) fn card_dots(&self, colors: Colors, cx: &App) -> Option<AnyElement> {
        self.dots_at(colors, 16., 58., cx)
    }

    fn dots_at(&self, colors: Colors, top: f32, right: f32, cx: &App) -> Option<AnyElement> {
        if colors.is_empty() {
            return None;
        }
        let dots = colors.iter().map(|color| {
            let n = color.number();
            div()
                .id(("color-dot", u64::from(n)))
                .size(px(18.))
                .rounded_full()
                .bg(mark_color(color, cx))
                .border_2()
                .border_color(white().opacity(0.92))
                .shadow(vec![BoxShadow {
                    color: black().opacity(0.35),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(4.),
                    spread_radius: px(0.),
                    inset: false,
                }])
                .tooltip(tooltip(self.color_names.label(color)))
        });
        Some(
            div()
                .debug_selector(|| "color-dots".into())
                .absolute()
                .top(px(top))
                .right(px(right))
                .flex()
                .gap(px(4.))
                .children(dots)
                .into_any_element(),
        )
    }

    /// The rail's part: a line, then a dot per used color (and the open
    /// one, even when it emptied).
    pub(crate) fn rail_colors(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let used: Vec<Color> = Color::ALL
            .into_iter()
            .filter(|c| self.color_counts[*c as usize] > 0 || self.color_wall == Some(*c))
            .collect();
        if used.is_empty() {
            return Vec::new();
        }
        let theme = cx.theme();
        let line = div()
            .flex_none()
            .w(px(24.))
            .h(px(1.))
            .my_1()
            .bg(theme.border)
            .into_any_element();
        let hover = theme.list_hover;
        let mut out = vec![line];
        for color in used {
            let n = color.number();
            let open = self.color_wall == Some(color);
            let empty = self.color_counts[color as usize] == 0;
            let mark = mark_color(color, cx);
            out.push(
                div()
                    .id(("nav-color", u64::from(n)))
                    .debug_selector(move || format!("nav-color-{n}"))
                    .flex_none()
                    .size(px(34.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(9.))
                    .when(open, |d| d.bg(mark.opacity(0.18)))
                    .when(!open, |d| d.hover(|s| s.bg(hover)))
                    .cursor_pointer()
                    .tooltip(tooltip(tip(&self.color_names, color)))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_colors(color, cx)))
                    .child(
                        div()
                            .size(px(if open { 17. } else { 14. }))
                            .rounded_full()
                            .when(!empty, |d| d.bg(mark))
                            .when(empty, |d| d.border_2().border_color(mark.opacity(0.55))),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    /// The sidebar's part (list view): a row per used color with how many.
    pub(crate) fn sidebar_colors(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = Vec::new();
        for color in Color::ALL {
            let count = self.color_counts[color as usize];
            let open = self.color_wall == Some(color);
            if count == 0 && !open {
                continue;
            }
            if out.is_empty() {
                out.push(div().h(px(8.)).into_any_element());
            }
            let n = color.number();
            let mark = mark_color(color, cx);
            let theme = cx.theme();
            out.push(
                div()
                    .id(("nav-color", u64::from(n)))
                    .debug_selector(move || format!("nav-color-{n}"))
                    .flex()
                    .items_center()
                    .gap_2()
                    .mx_2()
                    .h(px(30.))
                    .pl(px(12.))
                    .pr_2()
                    .rounded_md()
                    .cursor_pointer()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.sidebar_foreground)
                    .when(open, |d| {
                        d.bg(theme.list_active).text_color(theme.foreground)
                    })
                    .when(!open, |d| d.hover(|s| s.bg(theme.sidebar_accent)))
                    .tooltip(tooltip(tip(&self.color_names, color)))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_colors(color, cx)))
                    .child(div().flex_none().size(px(10.)).rounded_full().bg(mark))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.color_names.label(color)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(count.to_string()),
                    )
                    .into_any_element(),
            );
        }
        out
    }

    /// Above the color wall: a pill per used color with how many.
    pub(crate) fn render_colors_top(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (fg, muted, border, raised, hover) = (
            theme.foreground,
            theme.muted_foreground,
            theme.border,
            theme.secondary,
            theme.list_hover,
        );
        let pills = Color::ALL
            .into_iter()
            .filter(|c| self.color_counts[*c as usize] > 0 || self.color_wall == Some(*c))
            .map(|color| {
                let n = color.number();
                let active = self.color_wall == Some(color);
                let mark = mark_color(color, cx);
                div()
                    .id(("color-pill", u64::from(n)))
                    .debug_selector(move || format!("color-pill-{n}"))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .h(px(32.))
                    .px_3()
                    .rounded_full()
                    .border_1()
                    .border_color(if active { mark } else { border })
                    .bg(if active {
                        mark.opacity(0.18)
                    } else {
                        raised.opacity(0.6)
                    })
                    .text_color(fg)
                    .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .when(!active, |d| d.hover(|s| s.bg(hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.open_colors(color, cx)))
                    .child(div().size(px(11.)).rounded_full().bg(mark))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .child(self.color_names.label(color)),
                    )
                    .child(
                        div()
                            .text_color(muted)
                            .font_weight(FontWeight::NORMAL)
                            .child(self.color_counts[color as usize].to_string()),
                    )
                    .into_any_element()
            });
        div()
            .debug_selector(|| "color-top".into())
            .flex_none()
            .h(px(56.))
            .flex()
            .items_center()
            .gap_2()
            .px(px(PAD))
            .border_b_1()
            .border_color(border)
            .children(pills)
            .into_any_element()
    }

    /// The color wall: its name (a click renames), the tiles, the cards.
    pub(crate) fn render_colors(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(color) = self.color_wall else {
            return div().into_any_element();
        };
        let mark = mark_color(color, cx);
        let theme = cx.theme();
        let (fg, muted) = (theme.foreground, theme.muted_foreground);
        let name: AnyElement = match &self.color_rename {
            Some((state, _)) => div()
                .debug_selector(|| "color-rename".into())
                .w(px(280.))
                .child(Input::new(state))
                .into_any_element(),
            None => div()
                .id("color-name")
                .debug_selector(|| "color-name".into())
                .px_0p5()
                .border_b_1()
                .border_color(muted.opacity(0.))
                .hover(|s| s.border_color(muted))
                .cursor_text()
                .tooltip(tooltip(t!("colors.rename").into()))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.start_rename(color, window, cx)),
                )
                .child(self.color_names.label(color))
                .into_any_element(),
        };
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(PAD))
            .pt(px(16.))
            .text_size(px(20.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(fg)
            .child(div().flex_none().size(px(16.)).rounded_full().bg(mark))
            .child(name);
        let columns = self.wall_columns.max(1);
        let tiles: Vec<AnyElement> = self
            .color_entries
            .iter()
            .enumerate()
            .map(|(k, entry)| match entry {
                ColorEntry::Article(ix) => self.tile(*ix, false, cx),
                ColorEntry::Repo(repo) => {
                    self.repo_tile(k, repo, crate::github::TileFoot::Follow, cx)
                }
            })
            .collect();
        let body: AnyElement = if tiles.is_empty() {
            div()
                .debug_selector(|| "color-empty".into())
                .flex()
                .justify_center()
                .py(px(60.))
                .child(
                    div()
                        .size(px(44.))
                        .rounded_full()
                        .border_2()
                        .border_dashed()
                        .border_color(mark),
                )
                .into_any_element()
        } else {
            let mut lines = Vec::new();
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
                .debug_selector(|| "color-wall".into())
                .flex()
                .flex_col()
                .gap(px(GAP))
                .px(px(PAD))
                .py(px(GAP))
                .children(lines)
                .into_any_element()
        };
        let article_card = self.render_card(cx);
        let repo_card = self.github.as_ref().and_then(|g| self.github_card(g, cx));
        div()
            .debug_selector(|| "colors".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(cx.theme().background)
            .child(
                div()
                    .image_cache(self.tiles.clone())
                    .id("color-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.color_scroll)
                    .child(head)
                    .child(body),
            )
            .children(article_card)
            .children(repo_card)
            .into_any_element()
    }
}
