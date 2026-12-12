//! The settings page „Weiterfragen“ (0.6): default target, „Text
//! mitgeben“, the question templates and own targets (name + address
//! template; add, change, delete).

use crate::icons::Ph;
use brisa_core::ask::{self, AskSettings, CustomTarget};
use brisa_core::t;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{SettingsView, bare, group, line, segmented};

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
            segmented(cx).children(choices.into_iter().enumerate().map(|(ix, (key, name))| {
                let active = key.eq_ignore_ascii_case(&self.ask.target);
                div()
                    .debug_selector(move || format!("settings-ask-target-{ix}"))
                    .child(
                        Button::new(SharedString::from(format!("settings-ask-target-{ix}")))
                            .small()
                            .label(name)
                            .map(|b| if active { b.primary() } else { b.ghost() })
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
                                .icon(Icon::new(Ph::Trash))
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
        let send_text = div()
            .debug_selector(|| "settings-ask-send-text".into())
            .child(
                Switch::new("ask-send-text")
                    .checked(self.ask.send_text)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.ask.send_text = *checked;
                        cx.notify();
                    })),
            );
        let add = div().flex().child(
            div().debug_selector(|| "settings-ask-add".into()).child(
                Button::new("settings-ask-add")
                    .small()
                    .ghost()
                    .icon(Icon::new(Ph::Plus))
                    .label(t!("ask_page.add"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let new = row("", "", window, cx);
                        this.ask.rows.push(new);
                        cx.notify();
                    })),
            ),
        );
        div()
            .debug_selector(|| "settings-ask".into())
            .flex()
            .flex_col()
            .gap_6()
            .child(
                group(Ph::ArrowSquareOut, t!("ask_page.target"))
                    .tip("settings-ask", t!("ask_page.intro"))
                    .line(
                        line(t!("ask_page.default_target"))
                            .tip("settings-ask-target", t!("ask_page.default_target_hint"))
                            .control(targets),
                    )
                    .line(
                        div().debug_selector(|| "settings-ask-text".into()).child(
                            line(t!("ask_page.send_text"))
                                .tip(
                                    "settings-ask-send-text",
                                    t!("ask_page.send_text_hint", max = ask::MAX_TEXT_CHARS),
                                )
                                .control(send_text),
                        ),
                    ),
            )
            .child(
                group(Ph::PuzzlePiece, t!("ask_page.own_targets"))
                    .tip("settings-ask-own", hint(t!("ask_page.own_targets_hint")))
                    .lines(rows.map(bare))
                    .line(bare(add)),
            )
            .child(
                div()
                    .debug_selector(|| "settings-ask-questions".into())
                    .child(
                        group(Ph::ChatCircleDots, t!("ask_page.questions"))
                            .tip(
                                "settings-ask-questions",
                                hint(t!("ask_page.questions_hint")),
                            )
                            .line(bare(Textarea::new(&self.ask.questions))),
                    ),
            )
    }
}
