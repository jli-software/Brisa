//! The settings page „Weiterfragen“ (0.6): default target, „Text
//! mitgeben“, the question templates and own targets (name + address
//! template; add, change, delete).

use brisa_core::ask::{self, AskSettings, CustomTarget};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{SettingsView, field, note, section};

const QUESTIONS_HINT: &str = "Eine pro Zeile, die erste gilt für Klick und Taste a. \
     {titel} und {link} setzen Titel und Link ein, sonst stehen sie darunter. Leer = Vorgaben.";
const TEMPLATE_EXAMPLE: &str = "https://…/new?q={frage}";

/// One own target as typed.
pub(super) struct TargetRow {
    name: Entity<InputState>,
    url: Entity<InputState>,
}

pub(super) struct AskPage {
    /// The default target's key.
    target: String,
    send_text: bool,
    questions: Entity<TextareaState>,
    rows: Vec<TargetRow>,
}

impl AskPage {
    pub(super) fn new(settings: &AskSettings, window: &mut Window, cx: &mut App) -> Self {
        let questions = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 6)
                .placeholder(ask::DEFAULT_QUESTIONS.join("\n"))
                .default_value(settings.questions().join("\n"))
        });
        let rows = settings
            .targets
            .iter()
            .map(|t| row(&t.name, &t.url, window, cx))
            .collect();
        Self {
            target: settings.default_target().key,
            send_text: settings.send_text,
            questions,
            rows,
        }
    }

    /// `[ask]` as typed; `Err` says which own target is wrong.
    pub(super) fn read(&self, cx: &App) -> Result<AskSettings, String> {
        let mut out = AskSettings {
            send_text: self.send_text,
            ..Default::default()
        };
        out.set_questions(
            self.questions
                .read(cx)
                .value()
                .lines()
                .map(String::from)
                .collect(),
        );
        for (ix, row) in self.rows.iter().enumerate() {
            let name = row.name.read(cx).value().to_string();
            let url = row.url.read(cx).value().to_string();
            if name.trim().is_empty() && url.trim().is_empty() {
                continue;
            }
            let target = ask::check_target(&name, &url).map_err(|e| {
                let label = if name.trim().is_empty() {
                    format!("Ziel {}", ix + 1)
                } else {
                    format!("„{}“", name.trim())
                };
                format!("Weiterfragen, {label}: {e}")
            })?;
            if out
                .targets
                .iter()
                .any(|t: &CustomTarget| t.name.eq_ignore_ascii_case(&target.name))
            {
                return Err(format!("Weiterfragen: „{}“ gibt es zweimal", target.name));
            }
            out.targets.push(target);
        }
        if out.targets.len() > ask::MAX_TARGETS {
            return Err(format!(
                "Weiterfragen: höchstens {} eigene Ziele",
                ask::MAX_TARGETS
            ));
        }
        // The default target only if it still exists (else Claude).
        if let Some(t) = out.target(&self.target) {
            out.target = if t.key == ask::CLAUDE.key {
                String::new()
            } else {
                t.key
            };
        }
        Ok(out)
    }
}

fn row(name: &str, url: &str, window: &mut Window, cx: &mut App) -> TargetRow {
    TargetRow {
        name: cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(name.to_string())
                .placeholder("Name")
        }),
        url: cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(url.to_string())
                .placeholder(TEMPLATE_EXAMPLE)
        }),
    }
}

impl SettingsView {
    pub(super) fn render_ask(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        // The targets to choose from: built in, then the own ones by
        // their typed names.
        let mut choices: Vec<(String, String)> = ask::BUILTIN
            .iter()
            .map(|b| (b.key.to_string(), b.name.to_string()))
            .collect();
        for row in &self.ask.rows {
            let name = row.name.read(cx).value().trim().to_string();
            if !name.is_empty() && !choices.iter().any(|(k, _)| k.eq_ignore_ascii_case(&name)) {
                choices.push((name.clone(), name));
            }
        }
        let targets =
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(choices.into_iter().enumerate().map(|(ix, (key, name))| {
                    let active = key.eq_ignore_ascii_case(&self.ask.target);
                    div()
                        .debug_selector(move || format!("settings-ask-target-{ix}"))
                        .child(
                            Button::new(SharedString::from(format!("settings-ask-target-{ix}")))
                                .small()
                                .label(name)
                                .map(|b| if active { b.primary() } else { b.outline() })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.ask.target = key.clone();
                                    cx.notify();
                                })),
                        )
                }));
        let rows = self.ask.rows.iter().enumerate().map(|(ix, row)| {
            div()
                .debug_selector(move || format!("settings-ask-row-{ix}"))
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .debug_selector(move || format!("settings-ask-name-{ix}"))
                        .w(px(140.))
                        .child(Input::new(&row.name).small()),
                )
                .child(
                    div()
                        .debug_selector(move || format!("settings-ask-url-{ix}"))
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&row.url).small()),
                )
                .child(
                    div()
                        .debug_selector(move || format!("settings-ask-remove-{ix}"))
                        .child(
                            Button::new(SharedString::from(format!("settings-ask-remove-{ix}")))
                                .ghost()
                                .small()
                                .icon(Icon::new(Lucide::Trash))
                                .tooltip("Ziel löschen")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if ix < this.ask.rows.len() {
                                        this.ask.rows.remove(ix);
                                    }
                                    cx.notify();
                                })),
                        ),
                )
        });
        div()
            .debug_selector(|| "settings-ask".into())
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_xs().text_color(theme.muted_foreground).child(
                "Aus einem Artikel heraus eine KI-App mit Frage, Titel und Link öffnen. Die App \
                 füllt nur ihr Eingabefeld, du sendest selbst. Claude und ChatGPT: zuerst die \
                 Desktop-App, ohne sie die Web-Seite.",
            ))
            .child(field(
                "Standardziel",
                Some("Für den Knopf „Weiterfragen“ und die Taste a.".into()),
                targets.into_any_element(),
                cx,
            ))
            .child(
                div()
                    .debug_selector(|| "settings-ask-text".into())
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div().debug_selector(|| "settings-ask-send-text".into()).flex().child(
                        Switch::new("ask-send-text")
                            .checked(self.ask.send_text)
                            .label("Text mitgeben")
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.ask.send_text = *checked;
                                cx.notify();
                            })),
                        ),
                    )
                    .child(div().text_xs().text_color(theme.muted_foreground).child(format!(
                        "Für Paywall oder gesperrte Seiten: die Lesefassung geht mit, gekürzt auf \
                         höchstens {} Zeichen. Sonst holt die KI den Artikel über den Link.",
                        ask::MAX_TEXT_CHARS
                    ))),
            )
            .child(section("Eigene Ziele", cx))
            .child(div().text_xs().text_color(theme.muted_foreground).child(
                "Name und Adresse mit {frage} (auch {titel}, {link}). Nur https://, claude:// \
                 und codex://. Ohne {frage} öffnet Brisa die Adresse und legt die Frage in die \
                 Zwischenablage.",
            ))
            .children(rows)
            .child(
                div().flex().child(
                    div().debug_selector(|| "settings-ask-add".into()).child(
                        Button::new("settings-ask-add")
                            .small()
                            .outline()
                            .icon(Icon::new(Lucide::Plus))
                            .label("Ziel hinzufügen")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let new = row("", "", window, cx);
                                this.ask.rows.push(new);
                                cx.notify();
                            })),
                    ),
                ),
            )
            .child(section("Fragen", cx))
            .child(
                div()
                    .debug_selector(|| "settings-ask-questions".into())
                    .child(field(
                        "Vorlagen",
                        Some(QUESTIONS_HINT.into()),
                        Textarea::new(&self.ask.questions).into_any_element(),
                        cx,
                    )),
            )
            .child(note(
                "settings-ask-privacy",
                Lucide::ShieldAlert,
                theme.warning,
                "Was mitgeht: deine Frage, Titel und Link (mit „Text mitgeben“ die Lesefassung). \
                 Nie dabei: „Was ich einsetze“, „Was für mich brisant ist“, eigene Stichwörter.",
            ))
    }
}
