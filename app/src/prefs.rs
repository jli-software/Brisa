//! The settings dialog (Ctrl+,): the AI key, language, profile, budget,
//! per category its style („Sicherheit“ or „News“) and „Worauf achten“,
//! „Neu einstufen“.
//!
//! The key goes straight into the system keyring and is never shown again
//! (the field stays empty; a placeholder says one is saved). Everything
//! else lands in `settings.toml`, only where it differs from the defaults.
//! Nothing is saved before „Speichern“, except the key test, which only
//! tries the key.

use std::sync::Arc;

use brisa_core::ai::{self, work};
use brisa_core::db::Db;
use brisa_core::secret;
use brisa_core::settings::{AiSettings, DEFAULT_LANGUAGE, Style, UpdateSettings};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::view::Brisa;

/// Where the user creates the key, loads credit and sets a spending limit.
pub const CONSOLE_URL: &str = "https://platform.claude.com/";

const PRODUCTS_EXAMPLE: &str =
    "z. B.\nExchange Hybrid\nIntune\nEntra ID\nWindows 11\nFortinet\nVeeam\nProxmox";
const PRIORITIES_EXAMPLE: &str = "z. B. Zero-Days und aktiv ausgenutzte Lücken in meinen \
     Produkten, Microsoft-Ausfälle; nichts zu Krypto-Betrug";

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
    Asking { articles: usize, cost: f64 },
    Done(usize),
}

/// One category in the settings.
struct CategoryRow {
    name: String,
    style: Style,
    focus: Entity<InputState>,
}

pub struct SettingsView {
    brisa: WeakEntity<Brisa>,
    /// The settings as they were: kept for categories not in the list.
    base: AiSettings,
    categories: Vec<CategoryRow>,
    key: Entity<InputState>,
    language: Entity<InputState>,
    products: Entity<TextareaState>,
    priorities: Entity<TextareaState>,
    budget: Entity<InputState>,
    /// „Automatisch aktualisieren“ (and the rest of `[update]` as it was).
    update: UpdateSettings,
    /// Version and what the updater can do.
    update_line: SharedString,
    has_key: bool,
    /// No keyring on this system: why, and the key fields stay disabled.
    no_keyring: Option<SharedString>,
    test: Test,
    rerate: Rerate,
    error: Option<SharedString>,
    month: SharedString,
    scroll: ScrollHandle,
    _test_task: Option<Task<()>>,
}

impl Brisa {
    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let brisa = cx.entity().downgrade();
        let ai = self.settings.ai.clone();
        let has_key = self.ai.has_key;
        let no_keyring = self.ai.no_keyring.clone().map(SharedString::from);
        let month = self.month_line();
        let update = self.settings.update.clone();
        let update_line = self.update_line();
        let names: Vec<String> = self.categories.iter().map(|c| c.name.clone()).collect();
        let view = cx.new(|cx| {
            let mut view =
                SettingsView::new(brisa, &ai, &names, has_key, no_keyring, month, window, cx);
            view.update = update;
            view.update_line = update_line;
            view
        });
        #[cfg(feature = "screenshot")]
        if std::env::var("BRISA_SHOT_SETTINGS").as_deref() == Ok("unten") {
            view.read(cx).scroll_to_bottom();
        }
        #[cfg(feature = "screenshot")]
        if let Ok(name) = std::env::var("BRISA_SHOT_STYLE") {
            // Screenshot: this category switched to the other style.
            view.update(cx, |v, cx| v.toggle_style(&name, cx));
        }
        window.open_dialog(cx, move |dialog, _, _| {
            let save = view.clone();
            dialog
                .w(px(640.))
                .title(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(Icon::new(Lucide::Settings).size(px(18.)))
                        .child("Einstellungen"),
                )
                .child(view.clone())
                .on_ok(move |_, window, cx| save.update(cx, |v, cx| v.save(window, cx)))
                .footer(
                    DialogFooter::new()
                        .child(DialogClose::new().trigger(|b| b.ghost().label("Abbrechen")))
                        .child(
                            DialogAction::new()
                                .child(Button::new("settings-save").primary().label("Speichern")),
                        ),
                )
        });
    }

    /// „Bisher 0.42 Fr. diesen Monat“.
    pub(crate) fn month_line(&self) -> SharedString {
        format!("Bisher {} diesen Monat", ai::francs(self.ai.month_cost)).into()
    }
}

impl SettingsView {
    #[allow(clippy::too_many_arguments)]
    fn new(
        brisa: WeakEntity<Brisa>,
        ai: &AiSettings,
        categories: &[String],
        has_key: bool,
        no_keyring: Option<SharedString>,
        month: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(if has_key {
                    "Gespeichert – leer lassen, um ihn zu behalten"
                } else {
                    "sk-ant-…"
                })
        });
        let language = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(ai.language.clone())
                .placeholder(DEFAULT_LANGUAGE)
        });
        let products = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(5, 5)
                .placeholder(PRODUCTS_EXAMPLE)
                .default_value(ai.products.join("\n"))
        });
        let priorities = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(5, 5)
                .placeholder(PRIORITIES_EXAMPLE)
                .default_value(ai.priorities.clone())
        });
        let budget =
            cx.new(|cx| InputState::new(window, cx).default_value(format_budget(ai.budget_chf)));
        let categories = categories
            .iter()
            .map(|name| CategoryRow {
                name: name.clone(),
                style: ai.style(name),
                focus: cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(ai.focus(name))
                        .placeholder("Worauf achten (frei, optional)")
                }),
            })
            .collect();
        Self {
            brisa,
            base: ai.clone(),
            categories,
            key,
            language,
            products,
            priorities,
            budget,
            update: UpdateSettings::default(),
            update_line: SharedString::default(),
            has_key,
            no_keyring,
            test: Test::None,
            rerate: Rerate::None,
            error: None,
            month,
            scroll: ScrollHandle::new(),
            _test_task: None,
        }
    }

    /// Screenshots of the lower half (`BRISA_SHOT_SETTINGS=unten`).
    #[cfg(feature = "screenshot")]
    pub(crate) fn scroll_to_bottom(&self) {
        self.scroll.scroll_to_bottom();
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

    /// Categories whose style differs from the saved one.
    fn changed_styles(&self) -> Vec<&CategoryRow> {
        self.categories
            .iter()
            .filter(|r| r.style != self.base.style(&r.name))
            .collect()
    }

    /// The settings as typed; `Err` names the first wrong field.
    fn read(&self, cx: &App) -> Result<AiSettings, String> {
        let language = self.language.read(cx).value().trim().to_string();
        let budget = self.budget.read(cx).value().to_string();
        let budget_chf = AiSettings::parse_budget(&budget)
            .ok_or("Monatsbudget: eine Zahl zwischen 0 und 100 Franken")?;
        let mut ai = AiSettings {
            language: if language.is_empty() {
                DEFAULT_LANGUAGE.into()
            } else {
                language
            },
            products: AiSettings::parse_products(&self.products.read(cx).value()),
            priorities: self.priorities.read(cx).value().trim().to_string(),
            budget_chf,
            categories: self.base.categories.clone(),
        };
        for row in &self.categories {
            ai.set_category(&row.name, row.style, &row.focus.read(cx).value());
        }
        Ok(ai)
    }

    /// The typed key, checked; `Ok(None)` if the field is empty.
    fn typed_key(&self, cx: &App) -> Result<Option<String>, String> {
        if self.no_keyring.is_some() {
            return Ok(None);
        }
        let typed = self.key.read(cx).value().to_string();
        if typed.trim().is_empty() {
            return Ok(None);
        }
        secret::check_key(&typed)
            .map(Some)
            .map_err(|e| format!("API-Schlüssel: {e}"))
    }

    /// „Speichern“: `true` closes the dialog.
    fn save(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let result = self.read(cx).and_then(|ai| Ok((ai, self.typed_key(cx)?)));
        let (ai, key) = match result {
            Ok(v) => v,
            Err(e) => {
                self.error = Some(e.into());
                cx.notify();
                return false;
            }
        };
        let update = self.update.clone();
        let saved = self
            .brisa
            .update(cx, |brisa, cx| brisa.apply_settings(ai, update, key, cx));
        match saved {
            Ok(Ok(())) => true,
            Ok(Err(e)) => {
                self.error = Some(e.into());
                cx.notify();
                false
            }
            Err(_) => true,
        }
    }

    /// „Verbindung testen“ with the typed key, else the saved one.
    fn test_connection(&mut self, cx: &mut Context<Self>) {
        let typed = match self.typed_key(cx) {
            Ok(k) => k,
            Err(e) => {
                self.test = Test::Failed(e);
                cx.notify();
                return;
            }
        };
        let Ok((keys, make, path)) = self.brisa.read_with(cx, |b, _| b.ai_parts()) else {
            return;
        };
        self.test = Test::Running;
        self.error = None;
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            let key = match typed {
                Some(k) => k,
                None => match keys.get() {
                    Ok(Some(k)) => k,
                    Ok(None) => return Err("Kein Schlüssel gespeichert".to_string()),
                    Err(e) => return Err(e),
                },
            };
            let provider = make(&key)?;
            let db = Db::open(&path)?;
            work::ping(&db, &*provider, brisa_core::now()).map_err(|e| e.describe())
        });
        self._test_task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.test = match result {
                    Ok(()) => Test::Ok,
                    Err(e) => Test::Failed(e),
                };
                cx.notify();
            });
        }));
    }

    fn remove_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = self
            .brisa
            .update(cx, |brisa, cx| brisa.remove_key(cx))
            .unwrap_or(Ok(()));
        match result {
            Ok(()) => {
                self.has_key = false;
                self.test = Test::None;
                self.key.update(cx, |k, cx| {
                    k.set_value("", window, cx);
                    k.set_placeholder("sk-ant-…", window, cx);
                });
            }
            Err(e) => self.error = Some(e.into()),
        }
        cx.notify();
    }

    fn ask_rerate(&mut self, cx: &mut Context<Self>) {
        let articles = self
            .brisa
            .read_with(cx, |b, _| b.rerate_count())
            .unwrap_or(0);
        self.rerate = Rerate::Asking {
            articles,
            cost: ai::estimate_chf(articles),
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

fn format_budget(chf: f64) -> String {
    if chf.fract() == 0.0 {
        format!("{chf:.0}")
    } else {
        format!("{chf:.2}")
    }
}

/// One category: name, „Sicherheit“ | „News“, „Worauf achten“.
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
    let theme = cx.theme();
    let color = crate::theme::category_color(ix, cx);
    div()
        .debug_selector(move || format!("settings-category-{ix}"))
        .flex()
        .items_center()
        .gap_3()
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
            div()
                .flex_none()
                .flex()
                .gap_0p5()
                .p_0p5()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .child(toggle(Style::Security, cx))
                .child(toggle(Style::News, cx)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(&row.focus).small()),
        )
}

/// A label with a hint below it, then the field.
fn field(label: &'static str, hint: Option<SharedString>, input: AnyElement, cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
        .when_some(hint, |d, hint| {
            d.child(div().text_xs().text_color(muted).child(hint))
        })
        .child(input)
}

fn section(title: &'static str, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .pt_2()
        .pb_1()
        .border_b_1()
        .border_color(theme.border)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.muted_foreground)
        .child(title.to_uppercase())
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let changed = self
            .changed_styles()
            .iter()
            .map(|r| format!("„{}“", r.name))
            .collect::<Vec<_>>()
            .join(", ");
        let (key_icon, key_text, key_color) = match (&self.test, self.has_key) {
            _ if self.no_keyring.is_some() => (
                Lucide::CircleAlert,
                self.no_keyring
                    .as_ref()
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
                theme.danger,
            ),
            (Test::Running, _) => (
                Lucide::KeyRound,
                "Teste …".to_string(),
                theme.muted_foreground,
            ),
            (Test::Ok, _) => (
                Lucide::ShieldCheck,
                "Verbindung OK".to_string(),
                theme.success,
            ),
            (Test::Failed(e), _) => (Lucide::CircleAlert, e.clone(), theme.danger),
            (Test::None, true) => (
                Lucide::KeyRound,
                "Schlüssel im Schlüsselbund gespeichert".to_string(),
                theme.success,
            ),
            (Test::None, false) => (
                Lucide::KeyRound,
                "Kein Schlüssel – ohne ihn läuft Brisa ohne KI".to_string(),
                theme.warning,
            ),
        };
        let key_row = div()
            .flex()
            .gap_2()
            .child(
                div().flex_1().child(
                    Input::new(&self.key)
                        .mask_toggle()
                        .disabled(self.no_keyring.is_some()),
                ),
            )
            .child(
                Button::new("settings-test")
                    .label("Verbindung testen")
                    .loading(self.test == Test::Running)
                    .disabled(self.no_keyring.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.test_connection(cx))),
            )
            .when(self.has_key, |d| {
                d.child(
                    Button::new("settings-remove-key")
                        .ghost()
                        .label("Entfernen")
                        .on_click(cx.listener(|this, _, window, cx| this.remove_key(window, cx))),
                )
            });
        // Status on the left, the way to the Console on the right.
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
                        .label("Claude Console")
                        .tooltip("Schlüssel erstellen, Guthaben laden, Ausgabenlimit setzen")
                        .on_click(|_, _, cx| cx.open_url(CONSOLE_URL)),
                ),
            );
        let rerate = match &self.rerate {
            Rerate::None => div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_none()
                        .debug_selector(|| "settings-rerate".into())
                        .child(
                            Button::new("settings-rerate")
                                .label("Neu einstufen …")
                                .on_click(cx.listener(|this, _, _, cx| this.ask_rerate(cx))),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Nach einer Profiländerung: die letzten 7 Tage nochmals."),
                ),
            Rerate::Asking { articles, cost } => div()
                .debug_selector(|| "settings-rerate-ask".into())
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded_md()
                .bg(theme.secondary)
                .child(format!(
                    "{articles} Artikel der letzten {} Tage neu einstufen? Geschätzt {} \
                     (Titel, Einstufung und Lesehilfen mit deutscher Fassung für 🔴, 🟡 und ⭐).",
                    work::DAYS,
                    ai::francs(*cost)
                ))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            Button::new("settings-rerate-no")
                                .ghost()
                                .small()
                                .label("Abbrechen")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.rerate = Rerate::None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("settings-rerate-yes")
                                .primary()
                                .small()
                                .label("Neu einstufen")
                                .disabled(*articles == 0)
                                .on_click(cx.listener(|this, _, _, cx| this.rerate(cx))),
                        ),
                ),
            Rerate::Done(n) => div().text_sm().text_color(theme.success).child(format!(
                "{n} Artikel werden neu eingestuft (läuft im Hintergrund)."
            )),
        };
        div()
            .debug_selector(|| "settings".into())
            .id("settings-scroll")
            .max_h(px(620.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pr_2()
            .flex()
            .flex_col()
            .gap_4()
            .text_sm()
            .child(field(
                "API-Schlüssel für Claude Haiku 5.5 (Anthropic)",
                Some(
                    format!(
                        "Liegt nur {}. In der Claude Console erstellen, dort auch \
                         Guthaben laden und ein Ausgabenlimit setzen.",
                        secret::KEYRING_NAME
                    )
                    .into(),
                ),
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(key_row)
                    .child(key_status)
                    .into_any_element(),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(div().flex_1().child(field(
                        "Zielsprache",
                        Some("Für Titel, Begründung und Lesehilfe".into()),
                        Input::new(&self.language).into_any_element(),
                        cx,
                    )))
                    .child(div().w(px(200.)).child(field(
                        "Monatsbudget (Fr.)",
                        Some(self.month.clone()),
                        Input::new(&self.budget).into_any_element(),
                        cx,
                    ))),
            )
            .child(section("Mein Umfeld (für die Art Sicherheit)", cx))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(div().w(px(220.)).child(field(
                        "Was ich einsetze",
                        Some("Eines pro Zeile; im Titel → mind. 🟡".into()),
                        Textarea::new(&self.products).into_any_element(),
                        cx,
                    )))
                    .child(div().flex_1().child(field(
                        "Was für mich brisant ist",
                        Some("Was dringend ist, was dich nicht interessiert.".into()),
                        Textarea::new(&self.priorities).into_any_element(),
                        cx,
                    ))),
            )
            .child(
                div()
                    .debug_selector(|| "settings-privacy".into())
                    .flex()
                    .gap_2()
                    .p_3()
                    .rounded_md()
                    .bg(theme.warning.opacity(0.10))
                    .text_xs()
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.warning)
                            .child(Icon::new(Lucide::ShieldAlert).size(px(14.))),
                    )
                    .child(div().flex_1().min_w_0().child(
                        "Datenschutz: Dein Profil sowie Titel und Text der Artikel gehen mit \
                         jeder Anfrage an Anthropic. Keine internen Servernamen, IP-Adressen \
                         oder Personendaten eintragen.",
                    )),
            )
            .child(section("Kategorien", cx))
            .child(div().text_xs().text_color(theme.muted_foreground).child(
                "Sicherheit: nach deinem Profil (🔴 🟡 ⚪). News: in der Sache (⭐ \
                         Wichtig, Markierungen wie „Neues Modell“). Worauf achten: dein \
                         Hinweis an die KI für diese Kategorie.",
            ))
            .children(
                self.categories
                    .iter()
                    .enumerate()
                    .map(|(ix, row)| category_row(ix, row, cx)),
            )
            .when(!changed.is_empty(), |d| {
                d.child(
                    div()
                        .debug_selector(|| "settings-style-hint".into())
                        .flex()
                        .gap_2()
                        .p_3()
                        .rounded_md()
                        .bg(theme.primary.opacity(0.10))
                        .text_xs()
                        .child(
                            div()
                                .flex_none()
                                .text_color(theme.primary)
                                .child(Icon::new(Lucide::Sparkles).size(px(14.))),
                        )
                        .child(div().flex_1().min_w_0().child(format!(
                            "Neue Art für {}. Nach dem Speichern fragt Brisa über der Liste, ob \
                             die Artikel der letzten {} Tage neu aufbereitet werden sollen – \
                             mit Kostenschätzung. Ohne Ja bleibt alles, wie es ist.",
                            changed,
                            work::DAYS
                        ))),
                )
            })
            .child(rerate)
            .child(section("Updates", cx))
            .child(
                div()
                    .debug_selector(|| "settings-update".into())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        Switch::new("auto-update")
                            .checked(self.update.auto)
                            .label("Automatisch aktualisieren")
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.update.auto = *checked;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .debug_selector(|| "settings-update-line".into())
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(self.update_line.clone()),
                    ),
            )
            .when_some(self.error.clone(), |d, e| {
                d.child(
                    div()
                        .debug_selector(|| "settings-error".into())
                        .p_2()
                        .rounded_md()
                        .bg(theme.danger.opacity(0.12))
                        .text_color(theme.danger)
                        .child(e),
                )
            })
    }
}

/// What the settings need from the window for a key test.
pub type AiParts = (
    Arc<dyn secret::KeyStore>,
    crate::view::ProviderFn,
    std::path::PathBuf,
);
