//! The settings page „Weiterfragen“ (0.6): default target, „Text
//! mitgeben“, the question templates and own targets (name + address
//! template; add, change, delete).

use brisa_core::ask::{self, AskSettings, CustomTarget};
use brisa_core::t;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{SettingsView, field, note, section};

/// An own target's address, as an example.
fn template_example() -> String {
    format!("https://…/new?q={}", ask::question_placeholder())
}

/// `{frage}`, `{titel}`, `{link}` in the interface language, for the hints.
fn hint(template: &str) -> String {
    let (question, title, link) = match brisa_core::i18n::lang() {
        brisa_core::i18n::Lang::De => (ask::QUESTION, ask::TITLE, ask::LINK),
        brisa_core::i18n::Lang::En => (ask::QUESTION_EN, ask::TITLE_EN, ask::LINK),
    };
    brisa_core::i18n::fill(
        template,
        &[("question", &question), ("title", &title), ("link", &link)],
    )
}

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
                .placeholder(ask::default_questions().join("\n"))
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

    /// After a language switch: the placeholders.
    pub(super) fn relabel(&self, window: &mut Window, cx: &mut App) {
        self.questions.update(cx, |s, cx| {
            s.set_placeholder(ask::default_questions().join("\n"), window, cx)
        });
        for row in &self.rows {
            row.name.update(cx, |s, cx| {
                s.set_placeholder(t!("ask_page.name"), window, cx)
            });
            row.url.update(cx, |s, cx| {
                s.set_placeholder(template_example(), window, cx)
            });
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
                    t!("ask_page.target_n", n = ix + 1)
                } else {
                    t!("prefs.quoted", name = name.trim())
                };
                t!("ask_page.bad_target", label = label, error = e)
            })?;
            if out
                .targets
                .iter()
                .any(|t: &CustomTarget| t.name.eq_ignore_ascii_case(&target.name))
            {
                return Err(t!("ask_page.twice", name = target.name));
            }
            out.targets.push(target);
        }
        if out.targets.len() > ask::MAX_TARGETS {
            return Err(t!("ask_page.too_many", max = ask::MAX_TARGETS));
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
                .placeholder(t!("ask_page.name"))
        }),
        url: cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(url.to_string())
                .placeholder(template_example())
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
                                .tooltip(t!("ask_page.remove"))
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
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(t!("ask_page.intro")),
            )
            .child(field(
                t!("ask_page.default_target"),
                Some(t!("ask_page.default_target_hint").into()),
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
                        div()
                            .debug_selector(|| "settings-ask-send-text".into())
                            .flex()
                            .child(
                                Switch::new("ask-send-text")
                                    .checked(self.ask.send_text)
                                    .label(t!("ask_page.send_text"))
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        this.ask.send_text = *checked;
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(t!("ask_page.send_text_hint", max = ask::MAX_TEXT_CHARS)),
                    ),
            )
            .child(section(t!("ask_page.own_targets"), cx))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(hint(t!("ask_page.own_targets_hint"))),
            )
            .children(rows)
            .child(
                div().flex().child(
                    div().debug_selector(|| "settings-ask-add".into()).child(
                        Button::new("settings-ask-add")
                            .small()
                            .outline()
                            .icon(Icon::new(Lucide::Plus))
                            .label(t!("ask_page.add"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let new = row("", "", window, cx);
                                this.ask.rows.push(new);
                                cx.notify();
                            })),
                    ),
                ),
            )
            .child(section(t!("ask_page.questions"), cx))
            .child(
                div()
                    .debug_selector(|| "settings-ask-questions".into())
                    .child(field(
                        t!("ask_page.templates"),
                        Some(hint(t!("ask_page.questions_hint")).into()),
                        Textarea::new(&self.ask.questions).into_any_element(),
                        cx,
                    )),
            )
            .child(note(
                "settings-ask-privacy",
                Lucide::ShieldAlert,
                theme.warning,
                t!("ask_page.privacy"),
            ))
    }
}
