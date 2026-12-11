//! Sources and categories: „Quelle hinzufügen“ (check the address, find
//! the feed, choose name and category), „Quellen verwalten“ (rename, move,
//! interval, order, delete) and OPML import and export.
//!
//! „Quellen verwalten“ acts at once, without „Speichern“ at the end: each
//! change goes to the database and the window reloads. Deleting asks first
//! and takes the articles with their AI results and images along.

use brisa_core::db::{Db, Filter};
use brisa_core::discover::{self, Found};
use brisa_core::opml;
use brisa_core::settings::Settings;
use brisa_core::{t, tn};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::view::Brisa;

/// The intervals to choose per source: minutes, `None` the default.
pub const INTERVALS: [Option<i64>; 5] = [None, Some(5), Some(30), Some(60), Some(360)];

/// „5 min“, „1 Std.“.
fn duration_label(minutes: i64) -> String {
    if minutes > 0 && minutes % 60 == 0 {
        t!("manage.hours", n = minutes / 60)
    } else {
        t!("manage.minutes", n = minutes)
    }
}

/// A button of [`INTERVALS`].
fn interval_choice(minutes: Option<i64>) -> String {
    match minutes {
        None => t!("manage.standard").to_string(),
        Some(m) => duration_label(m),
    }
}

/// „alle 5 min“ for a source with its own interval.
fn interval_label(minutes: i64) -> String {
    t!("manage.every", interval = duration_label(minutes))
}

fn db_error(e: brisa_core::db::DbError) -> String {
    t!("error.database", error = e)
}

// ---- Data -------------------------------------------------------------------

impl Brisa {
    fn db_mut(&mut self) -> Result<&mut Db, String> {
        self.db
            .as_mut()
            .ok_or_else(|| t!("manage.no_db").to_string())
    }

    /// Changes the settings and saves them.
    fn change_settings(&mut self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut settings = self.settings.clone();
        change(&mut settings);
        brisa_core::settings::save(&self.settings_path, &settings)?;
        self.settings = settings;
        // Into the sync folder with the next sync (`sources_changed`).
        self.sync.changed(crate::sync::Doc::Settings);
        Ok(())
    }

    /// After a change to sources or categories: the open article, the
    /// filter and the list follow.
    pub(crate) fn sources_changed(&mut self, cx: &mut Context<Self>) {
        if let (Some(db), Some(current)) = (&self.db, &self.current) {
            self.current = db.article(current.id).ok().flatten();
        }
        self.reload();
        let gone = match self.filter {
            Filter::Category(id) => !self.categories.iter().any(|c| c.id == id),
            Filter::Source(id) => !self.sources.iter().any(|s| s.id == id),
            _ => false,
        };
        let categories = &self.categories;
        self.open_folds
            .retain(|id| categories.iter().any(|c| c.id == *id));
        if gone {
            self.filter = Filter::All;
            self.reload();
        }
        self.update_ai_status();
        self.sync_local_change(crate::sync::Doc::Sources, cx);
        cx.notify();
    }

    /// Images no article needs any more go (in the background).
    fn prune_images(&self, cx: &mut Context<Self>) {
        let path = self.db_path.clone();
        let cache = self.images.clone();
        cx.background_executor()
            .spawn(async move {
                if let Ok(urls) =
                    Db::open(&path).and_then(|db| db.cached_image_urls().map_err(|e| e.to_string()))
                {
                    cache.prune(&urls);
                }
            })
            .detach();
    }

    pub(crate) fn add_category(
        &mut self,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<i64, String> {
        let id = self.db_mut()?.add_category(name)?;
        self.sources_changed(cx);
        Ok(id)
    }

    /// Renames a category; its settings (style, „Worauf achten“, „Nur
    /// Betroffenes zeigen“) go along under the new name.
    pub(crate) fn rename_category(
        &mut self,
        id: i64,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let new = brisa_core::db::clean_name(name)?;
        let old = self.db_mut()?.rename_category(id, &new)?;
        if old != new {
            self.change_settings(|s| s.ai.rename_category(&old, &new))?;
        }
        self.sources_changed(cx);
        Ok(())
    }

    pub(crate) fn move_category(&mut self, id: i64, up: bool, cx: &mut Context<Self>) {
        let moved = self
            .db_mut()
            .and_then(|db| db.move_category(id, up).map_err(db_error));
        if let Err(e) = moved {
            self.status = e.into();
        }
        self.sources_changed(cx);
    }

    /// Deletes a category with its sources and articles.
    pub(crate) fn delete_category(
        &mut self,
        id: i64,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let name = self.db_mut()?.delete_category(id).map_err(db_error)?;
        if let Some(name) = name {
            self.change_settings(|s| s.ai.remove_category(&name))?;
            self.status = t!("manage.category_deleted", name = name).into();
        }
        self.sources_changed(cx);
        self.prune_images(cx);
        Ok(())
    }

    /// Name, category and interval of a source.
    pub(crate) fn update_source(
        &mut self,
        id: i64,
        name: &str,
        category_id: i64,
        interval: Option<i64>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let before = self.sources.iter().find(|s| s.id == id).cloned();
        let db = self.db_mut()?;
        db.rename_source(id, name)?;
        if before
            .as_ref()
            .is_some_and(|s| s.category_id != category_id)
        {
            db.move_source(id, category_id).map_err(db_error)?;
        }
        db.set_source_interval(id, interval).map_err(db_error)?;
        self.sources_changed(cx);
        Ok(())
    }

    /// Deletes a source with its articles.
    pub(crate) fn delete_source(&mut self, id: i64, cx: &mut Context<Self>) -> Result<(), String> {
        let title = self
            .sources
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.title.clone())
            .unwrap_or_default();
        if self.db_mut()?.delete_source(id).map_err(db_error)? {
            self.status = t!("manage.source_deleted", title = title).into();
        }
        self.sources_changed(cx);
        self.prune_images(cx);
        Ok(())
    }

    /// „Hinzufügen“: the found source with its entries, then the list shows
    /// it and the AI and the images start.
    pub(crate) fn add_found_source(
        &mut self,
        category_id: i64,
        name: &str,
        found: &Found,
        cx: &mut Context<Self>,
    ) -> Result<i64, String> {
        let now = brisa_core::now();
        let rules = self.settings.feeds.rules(now);
        let (id, added) = discover::add(self.db_mut()?, category_id, name, found, rules, now)?;
        let title = self
            .db
            .as_ref()
            .and_then(|db| db.sources().ok())
            .and_then(|s| s.into_iter().find(|s| s.id == id))
            .map(|s| s.title)
            .unwrap_or_default();
        self.status = tn!("manage.source_added", added, title = title).into();
        self.filter = Filter::Source(id);
        self.sources_changed(cx);
        self.load_images(cx);
        self.run_ai(cx);
        Ok(id)
    }

    /// The read OPML file: new sources in, known ones skipped.
    pub(crate) fn finish_import(
        &mut self,
        folders: Result<Vec<opml::Folder>, String>,
        cx: &mut Context<Self>,
    ) -> Result<(usize, usize), String> {
        let result = folders.and_then(|f| self.db_mut()?.import(&f));
        self.status = match &result {
            Ok((new, known)) => t!("manage.imported", new = new, known = known),
            Err(e) => t!("manage.opml_error", error = e),
        }
        .into();
        self.sources_changed(cx);
        if matches!(result, Ok((new, _)) if new > 0) {
            // The new ones were never fetched: they are due.
            self.refresh_due(cx);
        }
        result
    }

    /// „OPML importieren“: a file from the system's file dialog.
    pub(crate) fn import_opml(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("manage.import").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let folders = cx
                .background_executor()
                .spawn(async move {
                    let text = std::fs::read_to_string(&path)
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    opml::parse(&text)
                })
                .await;
            let _ = this.update(cx, |this, cx| this.finish_import(folders, cx));
        })
        .detach();
    }

    /// The sources as OPML text, by category.
    pub(crate) fn opml_text(&self) -> Result<String, String> {
        let db = self.db.as_ref().ok_or(t!("manage.no_db"))?;
        Ok(opml::write(&opml::from_db(db).map_err(db_error)?))
    }

    /// „OPML exportieren“: where to, from the system's file dialog.
    pub(crate) fn export_opml(&mut self, cx: &mut Context<Self>) {
        let text = match self.opml_text() {
            Ok(t) => t,
            Err(e) => {
                self.status = e.into();
                cx.notify();
                return;
            }
        };
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let chosen = cx.prompt_for_new_path(&home, Some(t!("manage.export_file")));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let written = std::fs::write(&path, text);
            let _ = this.update(cx, |this, cx| {
                this.status = match written {
                    Ok(()) => t!(
                        "manage.exported",
                        file = path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default()
                    ),
                    Err(e) => t!("manage.not_exported", error = e),
                }
                .into();
                cx.notify();
            });
        })
        .detach();
    }

    /// The category a new source goes to: the one looked at, else the first.
    fn default_category(&self) -> Option<i64> {
        match self.filter {
            Filter::Category(id) => Some(id),
            Filter::Source(id) => self
                .sources
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.category_id),
            _ => None,
        }
        .or_else(|| self.categories.first().map(|c| c.id))
    }
}

// ---- „Quelle hinzufügen“ ----------------------------------------------------

/// Where the check of the typed address stands.
enum Probe {
    Idle,
    Checking,
    Found(Box<Found>),
    Failed(String),
}

pub struct AddSourceView {
    brisa: WeakEntity<Brisa>,
    pub(crate) address: Entity<InputState>,
    name: Entity<InputState>,
    category: Option<i64>,
    probe: Probe,
    error: Option<SharedString>,
    _task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Brisa {
    pub(crate) fn open_add_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_add_source_with(None, window, cx);
    }

    /// „Quelle hinzufügen“; with `address`: typed in and checked.
    pub(crate) fn open_add_source_with(
        &mut self,
        address: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let brisa = cx.entity().downgrade();
        let category = self.default_category();
        let view = cx.new(|cx| AddSourceView::new(brisa, category, window, cx));
        if let Some(address) = address {
            let address = address.to_string();
            let view = view.clone();
            // After this update: the check reads Brisa.
            window.defer(cx, move |window, cx| {
                view.update(cx, |v, cx| {
                    v.address
                        .update(cx, |a, cx| a.set_value(address, window, cx));
                    v.check(window, cx);
                })
            });
        }
        let focus = std::cell::Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if focus.replace(false) {
                let address = view.read(cx).address.clone();
                address.update(cx, |s, cx| s.focus(window, cx));
            }
            let add = view.clone();
            dialog
                .w(px(560.))
                .title(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(Lucide::Rss).size(px(18.)))
                        .child(t!("manage.add_source")),
                )
                .child(view.clone())
                .on_ok(move |_, window, cx| add.update(cx, |v, cx| v.confirm(window, cx)))
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|b| b.ghost().label(t!("manage.cancel"))))
                        .child(
                            DialogAction::new().child(
                                div().debug_selector(|| "add-source-ok".into()).child(
                                    Button::new("add-source-ok")
                                        .primary()
                                        .label(t!("manage.add")),
                                ),
                            ),
                        ),
                )
        });
    }
}

impl AddSourceView {
    fn new(
        brisa: WeakEntity<Brisa>,
        category: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder(t!("manage.address")));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(t!("manage.list_name")));
        let subscriptions = vec![cx.subscribe_in(
            &address,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                // Another address: check again.
                InputEvent::Change => {
                    if !matches!(this.probe, Probe::Idle | Probe::Checking) {
                        this.probe = Probe::Idle;
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm(window, cx);
                }
                _ => {}
            },
        )];
        Self {
            brisa,
            address,
            name,
            category,
            probe: Probe::Idle,
            error: None,
            _task: None,
            _subscriptions: subscriptions,
        }
    }

    /// Checks the typed address in the background.
    pub(crate) fn check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.address.read(cx).value().trim().to_string();
        if input.is_empty() {
            self.probe = Probe::Failed(t!("manage.enter_address").into());
            cx.notify();
            return;
        }
        let Ok(fetch) = self.brisa.read_with(cx, |b, _| b.fetch.clone()) else {
            return;
        };
        self.probe = Probe::Checking;
        self.error = None;
        cx.notify();
        let job = cx
            .background_executor()
            .spawn(async move { discover::probe(&input, &*fetch) });
        self._task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| this.checked(result, window, cx));
        }));
    }

    fn checked(
        &mut self,
        result: Result<Found, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.probe = match result {
            Ok(found) => {
                let title = found.title.clone();
                self.name.update(cx, |n, cx| n.set_value(title, window, cx));
                Probe::Found(Box::new(found))
            }
            Err(e) => Probe::Failed(e),
        };
        cx.notify();
    }

    /// Enter or „Hinzufügen“: checks first, adds once found; `true` closes.
    pub(crate) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Probe::Found(found) = &self.probe else {
            if !matches!(self.probe, Probe::Checking) {
                self.check(window, cx);
            }
            return false;
        };
        let Some(category) = self.category else {
            self.error = Some(t!("manage.category_first").into());
            cx.notify();
            return false;
        };
        let name = self.name.read(cx).value().to_string();
        let found = found.clone();
        let added = self
            .brisa
            .update(cx, |b, cx| b.add_found_source(category, &name, &found, cx));
        match added {
            Ok(Ok(_)) | Err(_) => true,
            Ok(Err(e)) => {
                self.error = Some(e.into());
                cx.notify();
                false
            }
        }
    }
}

impl Render for AddSourceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let categories: Vec<(i64, String)> = self
            .brisa
            .read_with(cx, |b, _| {
                b.categories
                    .iter()
                    .map(|c| (c.id, c.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let checking = matches!(self.probe, Probe::Checking);
        let address_row = div()
            .flex()
            .gap_2()
            .child(div().flex_1().child(Input::new(&self.address)))
            .child(
                div().debug_selector(|| "add-source-check".into()).child(
                    Button::new("add-source-check")
                        .label(t!("manage.check"))
                        .loading(checking)
                        .on_click(cx.listener(|this, _, window, cx| this.check(window, cx))),
                ),
            );
        let result =
            match &self.probe {
                Probe::Idle => div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t!("manage.check_hint"))
                    .into_any_element(),
                Probe::Checking => div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t!("manage.checking"))
                    .into_any_element(),
                Probe::Failed(e) => div()
                    .debug_selector(|| "add-source-failed".into())
                    .flex()
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .bg(theme.danger.opacity(0.10))
                    .text_color(theme.danger)
                    .text_xs()
                    .child(
                        div()
                            .flex_none()
                            .child(Icon::new(Lucide::CircleAlert).size(px(13.))),
                    )
                    .child(div().flex_1().min_w_0().child(e.clone()))
                    .into_any_element(),
                Probe::Found(found) => {
                    let newest = found
                        .feed
                        .items
                        .iter()
                        .filter_map(|i| i.published)
                        .max()
                        .map(|t| t!("manage.newest", date = brisa_core::time::date_time(t)))
                        .unwrap_or_default();
                    let n = found.feed.items.len();
                    div()
                        .debug_selector(|| "add-source-found".into())
                        .flex()
                        .gap_2()
                        .p_2()
                        .rounded_md()
                        .bg(theme.success.opacity(0.10))
                        .text_xs()
                        .child(
                            div()
                                .flex_none()
                                .text_color(theme.success)
                                .child(Icon::new(Lucide::ShieldCheck).size(px(13.))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_0p5()
                                .child(div().text_color(theme.foreground).child(
                                    if found.from_page {
                                        t!("manage.found_on_page")
                                    } else {
                                        t!("manage.found")
                                    },
                                ))
                                .child(
                                    div()
                                        .text_color(theme.muted_foreground)
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(found.url.clone()),
                                )
                                .child(div().text_color(theme.muted_foreground).child(tn!(
                                    "manage.entries",
                                    n,
                                    newest = newest
                                ))),
                        )
                        .into_any_element()
                }
            };
        let found = matches!(self.probe, Probe::Found(_));
        let category_buttons = categories.iter().map(|(id, name)| {
            let id = *id;
            let active = self.category == Some(id);
            div()
                .debug_selector(move || format!("add-source-category-{id}"))
                .child(
                    Button::new(SharedString::from(format!("add-source-category-{id}")))
                        .small()
                        .label(name.clone())
                        .map(|b| if active { b.primary() } else { b.outline() })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.category = Some(id);
                            cx.notify();
                        })),
                )
        });
        div()
            .debug_selector(|| "add-source".into())
            .flex()
            .flex_col()
            .gap_3()
            .text_sm()
            .child(address_row)
            .child(result)
            .when(found, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t!("manage.name")),
                        )
                        .child(Input::new(&self.name)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(t!("manage.category")),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_1p5()
                                .children(category_buttons),
                        ),
                )
            })
            .when_some(self.error.clone(), |d, e| {
                d.child(
                    div()
                        .debug_selector(|| "add-source-error".into())
                        .p_2()
                        .rounded_md()
                        .bg(theme.danger.opacity(0.12))
                        .text_color(theme.danger)
                        .child(e),
                )
            })
    }
}

// ---- „Quellen verwalten“ ----------------------------------------------------

/// What is being edited or asked in „Quellen verwalten“ (one at a time).
enum Edit {
    None,
    NewCategory(Entity<InputState>),
    Category {
        id: i64,
        name: Entity<InputState>,
    },
    DeleteCategory {
        id: i64,
        name: String,
        sources: usize,
        articles: usize,
    },
    Source {
        id: i64,
        name: Entity<InputState>,
        category: i64,
        interval: Option<i64>,
    },
    DeleteSource {
        id: i64,
        name: String,
        articles: usize,
    },
}

pub struct ManageView {
    brisa: WeakEntity<Brisa>,
    edit: Edit,
    /// A new text field: focused when it is drawn (in the dialog).
    focus_next: Option<Entity<InputState>>,
    error: Option<SharedString>,
    scroll: ScrollHandle,
    _edit_subscription: Option<Subscription>,
    _observe: Subscription,
}

impl Brisa {
    /// „Quellen verwalten“; `new_category`: with the field for a new
    /// category open.
    pub(crate) fn open_manage(
        &mut self,
        new_category: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let brisa = cx.entity();
        let view = cx.new(|cx| {
            let mut view = ManageView::new(&brisa, cx);
            if new_category {
                view.start_new_category(window, cx);
            }
            view
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                // Enter applies the open field; only „Fertig“ closes.
                .on_ok(|_, _, _| false)
                .w(px(720.))
                .title(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(Lucide::Rss).size(px(18.)))
                        .child(t!("manage.title")),
                )
                .child(view.clone())
                .footer(
                    DialogFooter::new().child(
                        DialogClose::new().trigger(|b| b.primary().label(t!("manage.done"))),
                    ),
                )
        });
    }
}

impl ManageView {
    fn new(brisa: &Entity<Brisa>, cx: &mut Context<Self>) -> Self {
        Self {
            brisa: brisa.downgrade(),
            edit: Edit::None,
            focus_next: None,
            error: None,
            scroll: ScrollHandle::new(),
            _edit_subscription: None,
            // A refresh or another change: draw again.
            _observe: cx.observe(brisa, |_, _, cx| cx.notify()),
        }
    }

    /// A text field that applies with Enter.
    fn field(
        &mut self,
        value: &str,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let value = value.to_string();
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value)
        });
        self._edit_subscription =
            Some(
                cx.subscribe_in(&state, window, |this, _, event: &InputEvent, _, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.apply(cx);
                    }
                }),
            );
        self.focus_next = Some(state.clone());
        state
    }

    fn set_edit(&mut self, edit: Edit, cx: &mut Context<Self>) {
        self.edit = edit;
        self.error = None;
        cx.notify();
    }

    pub(crate) fn start_new_category(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.field("", t!("manage.new_category"), window, cx);
        self.set_edit(Edit::NewCategory(name), cx);
    }

    pub(crate) fn start_rename_category(
        &mut self,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .brisa
            .read_with(cx, |b, _| {
                b.categories
                    .iter()
                    .find(|c| c.id == id)
                    .map(|c| c.name.clone())
            })
            .ok()
            .flatten()
            .unwrap_or_default();
        let name = self.field(&current, t!("manage.name"), window, cx);
        self.set_edit(Edit::Category { id, name }, cx);
    }

    pub(crate) fn ask_delete_category(&mut self, id: i64, cx: &mut Context<Self>) {
        let Ok(edit) = self.brisa.read_with(cx, |b, _| {
            let name = b
                .categories
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            Edit::DeleteCategory {
                id,
                name,
                sources: b.sources.iter().filter(|s| s.category_id == id).count(),
                articles: b
                    .db
                    .as_ref()
                    .and_then(|db| db.category_article_count(id).ok())
                    .unwrap_or(0),
            }
        }) else {
            return;
        };
        self.set_edit(edit, cx);
    }

    pub(crate) fn start_edit_source(
        &mut self,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = self
            .brisa
            .read_with(cx, |b, _| b.sources.iter().find(|s| s.id == id).cloned())
            .ok()
            .flatten()
        else {
            return;
        };
        let name = self.field(&source.title, t!("manage.name"), window, cx);
        self.set_edit(
            Edit::Source {
                id,
                name,
                category: source.category_id,
                interval: source.interval_min,
            },
            cx,
        );
    }

    pub(crate) fn ask_delete_source(&mut self, id: i64, cx: &mut Context<Self>) {
        let Ok(edit) = self.brisa.read_with(cx, |b, _| Edit::DeleteSource {
            id,
            name: b
                .sources
                .iter()
                .find(|s| s.id == id)
                .map(|s| s.title.clone())
                .unwrap_or_default(),
            articles: b
                .db
                .as_ref()
                .and_then(|db| db.source_article_count(id).ok())
                .unwrap_or(0),
        }) else {
            return;
        };
        self.set_edit(edit, cx);
    }

    /// „Anlegen“, „Umbenennen“, „Übernehmen“, „Löschen“: whatever is open.
    pub(crate) fn apply(&mut self, cx: &mut Context<Self>) {
        let edit = std::mem::replace(&mut self.edit, Edit::None);
        let result: Result<(), String> = match &edit {
            Edit::None => Ok(()),
            Edit::NewCategory(name) => {
                let name = name.read(cx).value().to_string();
                self.brisa
                    .update(cx, |b, cx| b.add_category(&name, cx).map(|_| ()))
                    .unwrap_or(Ok(()))
            }
            Edit::Category { id, name } => {
                let (id, name) = (*id, name.read(cx).value().to_string());
                self.brisa
                    .update(cx, |b, cx| b.rename_category(id, &name, cx))
                    .unwrap_or(Ok(()))
            }
            Edit::DeleteCategory { id, .. } => {
                let id = *id;
                self.brisa
                    .update(cx, |b, cx| b.delete_category(id, cx))
                    .unwrap_or(Ok(()))
            }
            Edit::Source {
                id,
                name,
                category,
                interval,
            } => {
                let (id, category, interval) = (*id, *category, *interval);
                let name = name.read(cx).value().to_string();
                self.brisa
                    .update(cx, |b, cx| {
                        b.update_source(id, &name, category, interval, cx)
                    })
                    .unwrap_or(Ok(()))
            }
            Edit::DeleteSource { id, .. } => {
                let id = *id;
                self.brisa
                    .update(cx, |b, cx| b.delete_source(id, cx))
                    .unwrap_or(Ok(()))
            }
        };
        match result {
            Ok(()) => {
                self.error = None;
                self._edit_subscription = None;
            }
            Err(e) => {
                // Keep the field open with the message.
                self.edit = edit;
                self.error = Some(e.into());
            }
        }
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self._edit_subscription = None;
        self.set_edit(Edit::None, cx);
    }

    fn move_category(&mut self, id: i64, up: bool, cx: &mut Context<Self>) {
        let _ = self.brisa.update(cx, |b, cx| b.move_category(id, up, cx));
        cx.notify();
    }

    /// „Abbrechen“ and the action button at the end of an edit row.
    fn edit_buttons(
        &self,
        key: &str,
        action: &'static str,
        danger: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let ok_id = format!("manage-{key}-ok");
        let cancel_id = format!("manage-{key}-cancel");
        div()
            .flex_none()
            .flex()
            .gap_1()
            .child(
                div().debug_selector(move || cancel_id.clone()).child(
                    Button::new(SharedString::from(format!("manage-{key}-cancel")))
                        .ghost()
                        .small()
                        .label(t!("manage.cancel"))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                ),
            )
            .child(
                div().debug_selector(move || ok_id.clone()).child(
                    Button::new(SharedString::from(format!("manage-{key}-ok")))
                        .small()
                        .label(action)
                        .map(|b| if danger { b.danger() } else { b.primary() })
                        .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                ),
            )
    }
}

/// A small icon button.
fn icon_button(
    id: String,
    icon: Lucide,
    tooltip: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let selector = id.clone();
    div()
        .flex_none()
        .debug_selector(move || selector.clone())
        .child(
            Button::new(SharedString::from(id))
                .ghost()
                .xsmall()
                .icon(Icon::new(icon).size(px(14.)))
                .tooltip(tooltip)
                .disabled(!enabled)
                .on_click(on_click),
        )
}

impl Render for ManageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A new field: focused after this frame (the dialog sets its own
        // focus while it opens).
        if let Some(state) = self.focus_next.take() {
            window.defer(cx, move |window, cx| {
                state.update(cx, |s, cx| s.focus(window, cx))
            });
        }
        let Ok((categories, sources)) = self
            .brisa
            .read_with(cx, |b, _| (b.categories.clone(), b.sources.clone()))
        else {
            return div();
        };
        let theme = cx.theme().clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        // The open edit of a source or the new category: below the list,
        // always in view.
        let mut panel: Option<AnyElement> = None;
        let last = categories.len().saturating_sub(1);
        for (position, category) in categories.iter().enumerate() {
            let id = category.id;
            let color = crate::theme::category_color(position, cx);
            let own: Vec<_> = sources.iter().filter(|s| s.category_id == id).collect();
            let category_row = match &self.edit {
                Edit::Category { id: editing, name } if *editing == id => div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_none().size(px(9.)).rounded_full().bg(color))
                    .child(div().flex_1().child(Input::new(name).small()))
                    .child(self.edit_buttons(
                        &format!("category-{id}"),
                        t!("manage.rename"),
                        false,
                        cx,
                    )),
                _ => div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_none().size(px(9.)).rounded_full().bg(color))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(category.name.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tn!("count.sources", own.len())),
                    )
                    .child(icon_button(
                        format!("manage-up-{id}"),
                        Lucide::ArrowUp,
                        t!("manage.up"),
                        position > 0,
                        cx.listener(move |this, _, _, cx| this.move_category(id, true, cx)),
                    ))
                    .child(icon_button(
                        format!("manage-down-{id}"),
                        Lucide::ArrowDown,
                        t!("manage.down"),
                        position < last,
                        cx.listener(move |this, _, _, cx| this.move_category(id, false, cx)),
                    ))
                    .child(icon_button(
                        format!("manage-rename-{id}"),
                        Lucide::Pencil,
                        t!("manage.rename"),
                        true,
                        cx.listener(move |this, _, window, cx| {
                            this.start_rename_category(id, window, cx)
                        }),
                    ))
                    .child(icon_button(
                        format!("manage-delete-{id}"),
                        Lucide::Trash,
                        t!("manage.delete_ask"),
                        true,
                        cx.listener(move |this, _, _, cx| this.ask_delete_category(id, cx)),
                    )),
            };
            rows.push(
                category_row
                    .debug_selector(move || format!("manage-category-{id}"))
                    .h(px(34.))
                    .mt_2()
                    .into_any_element(),
            );
            if let Edit::DeleteCategory {
                id: asked,
                name,
                sources,
                articles,
            } = &self.edit
                && *asked == id
            {
                let text = if *sources == 0 {
                    t!("manage.delete_empty_category", name = name)
                } else {
                    tn!(
                        "manage.delete_category",
                        *sources,
                        name = name,
                        articles = articles
                    )
                };
                rows.push(
                    confirm_box(text, &theme)
                        .child(self.edit_buttons(
                            &format!("delete-category-{id}"),
                            t!("manage.delete"),
                            true,
                            cx,
                        ))
                        .into_any_element(),
                );
            }
            for source in own {
                let sid = source.id;
                let editing = match &self.edit {
                    Edit::Source {
                        id,
                        name,
                        category,
                        interval,
                    } if *id == sid => Some((name.clone(), *category, *interval)),
                    _ => None,
                };
                let is_editing = editing.is_some();
                if let Some((name, chosen, interval)) = editing {
                    let category_buttons = categories.iter().map(|c| {
                        let cid = c.id;
                        div()
                            .debug_selector(move || format!("manage-move-{sid}-{cid}"))
                            .child(
                                Button::new(SharedString::from(format!("manage-move-{sid}-{cid}")))
                                    .xsmall()
                                    .label(c.name.clone())
                                    .map(|b| {
                                        if chosen == cid {
                                            b.primary()
                                        } else {
                                            b.outline()
                                        }
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Edit::Source { category, .. } = &mut this.edit {
                                            *category = cid;
                                        }
                                        cx.notify();
                                    })),
                            )
                    });
                    let interval_buttons =
                        INTERVALS.iter().enumerate().map(|(i, minutes)| {
                            let minutes = *minutes;
                            div()
                                .debug_selector(move || format!("manage-interval-{sid}-{i}"))
                                .child(
                                    Button::new(SharedString::from(format!(
                                        "manage-interval-{sid}-{i}"
                                    )))
                                    .xsmall()
                                    .label(interval_choice(minutes))
                                    .map(|b| {
                                        if interval == minutes {
                                            b.primary()
                                        } else {
                                            b.outline()
                                        }
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Edit::Source { interval, .. } = &mut this.edit {
                                            *interval = minutes;
                                        }
                                        cx.notify();
                                    })),
                                )
                        });
                    let label = |text: &'static str| {
                        div()
                            .w(px(80.))
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(text)
                    };
                    panel = Some(
                        div()
                            .debug_selector(move || format!("manage-source-edit-{sid}"))
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.secondary)
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(t!("manage.edit_title", name = source.title)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(label(t!("manage.name")))
                                    .child(div().flex_1().child(Input::new(&name).small())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(label(t!("manage.category")))
                                    .child(
                                        div().flex().flex_wrap().gap_1().children(category_buttons),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(label(t!("manage.fetching")))
                                    .child(
                                        div().flex().flex_wrap().gap_1().children(interval_buttons),
                                    ),
                            )
                            .child(div().flex().justify_end().child(self.edit_buttons(
                                &format!("source-{sid}"),
                                t!("manage.apply"),
                                false,
                                cx,
                            )))
                            .into_any_element(),
                    );
                }
                rows.push(
                    div()
                        .debug_selector(move || format!("manage-source-{sid}"))
                        .h(px(30.))
                        .pl_5()
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded_md()
                        .when(is_editing, |d| d.bg(theme.list_active))
                        .when(!is_editing, |d| d.hover(|s| s.bg(theme.secondary)))
                        .child(
                            div()
                                .flex_none()
                                .max_w(px(220.))
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(source.title.clone()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(source.url.clone()),
                        )
                        .when_some(source.interval_min, |d, m| {
                            d.child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(interval_label(m)),
                            )
                        })
                        .when(source.last_error.is_some(), |d| {
                            d.child(
                                div()
                                    .flex_none()
                                    .text_color(theme.warning)
                                    .child(Icon::new(Lucide::TriangleAlert).size(px(13.))),
                            )
                        })
                        .child(icon_button(
                            format!("manage-edit-{sid}"),
                            Lucide::Pencil,
                            t!("manage.edit"),
                            true,
                            cx.listener(move |this, _, window, cx| {
                                this.start_edit_source(sid, window, cx)
                            }),
                        ))
                        .child(icon_button(
                            format!("manage-remove-{sid}"),
                            Lucide::Trash,
                            t!("manage.delete_ask"),
                            true,
                            cx.listener(move |this, _, _, cx| this.ask_delete_source(sid, cx)),
                        ))
                        .into_any_element(),
                );
                if let Edit::DeleteSource { id, name, articles } = &self.edit
                    && *id == sid
                {
                    rows.push(
                        confirm_box(
                            t!("manage.delete_source", name = name, articles = articles),
                            &theme,
                        )
                        .child(self.edit_buttons(
                            &format!("delete-source-{sid}"),
                            t!("manage.delete"),
                            true,
                            cx,
                        ))
                        .into_any_element(),
                    );
                }
            }
        }
        if let Edit::NewCategory(name) = &self.edit {
            panel = Some(
                div()
                    .debug_selector(|| "manage-new-category".into())
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.secondary)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(name).small()))
                    .child(self.edit_buttons("new-category", t!("manage.create"), false, cx))
                    .into_any_element(),
            );
        }
        let toolbar = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                div().debug_selector(|| "manage-add-source".into()).child(
                    Button::new("manage-add-source")
                        .small()
                        .icon(Icon::new(Lucide::Plus))
                        .label(t!("manage.add_source"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            window.close_dialog(cx);
                            let _ = this.brisa.update(cx, |b, cx| b.open_add_source(window, cx));
                        })),
                ),
            )
            .child(
                div().debug_selector(|| "manage-add-category".into()).child(
                    Button::new("manage-add-category")
                        .small()
                        .icon(Icon::new(Lucide::FolderPlus))
                        .label(t!("manage.add_category"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.start_new_category(window, cx)),
                        ),
                ),
            )
            .child(div().flex_1())
            .child(
                Button::new("manage-import")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::FileUp))
                    .label(t!("manage.import_opml"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let _ = this.brisa.update(cx, |b, cx| b.import_opml(window, cx));
                    })),
            )
            .child(
                Button::new("manage-export")
                    .ghost()
                    .small()
                    .icon(Icon::new(Lucide::FileDown))
                    .label(t!("manage.export_opml"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.brisa.update(cx, |b, cx| b.export_opml(cx));
                    })),
            );
        div()
            .debug_selector(|| "manage".into())
            .flex()
            .flex_col()
            .gap_2()
            .text_sm()
            .child(toolbar)
            .child(
                div()
                    .id("manage-scroll")
                    .max_h(px(480.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .pr_2()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(rows),
            )
            .children(panel)
            .when_some(self.error.clone(), |d, e| {
                d.child(
                    div()
                        .debug_selector(|| "manage-error".into())
                        .p_2()
                        .rounded_md()
                        .bg(theme.danger.opacity(0.12))
                        .text_color(theme.danger)
                        .child(e),
                )
            })
    }
}

/// The question before deleting.
fn confirm_box(text: String, theme: &gpui_kit::component::Theme) -> Div {
    div()
        .ml_5()
        .p_2()
        .flex()
        .items_center()
        .gap_3()
        .rounded_md()
        .bg(theme.danger.opacity(0.10))
        .text_xs()
        .child(
            div()
                .flex_none()
                .text_color(theme.danger)
                .child(Icon::new(Lucide::TriangleAlert).size(px(14.))),
        )
        .child(div().flex_1().min_w_0().child(text))
}

#[cfg(test)]
mod tests {
    #[test]
    fn intervall_als_text() {
        assert_eq!(super::interval_label(5), "alle 5 min");
        assert_eq!(super::interval_label(60), "alle 1 Std.");
        assert_eq!(super::interval_label(120), "alle 2 Std.");
        assert_eq!(super::interval_label(45), "alle 45 min");
    }
}
