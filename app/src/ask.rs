//! „Weiterfragen“ (0.6) in the window: the button next to „Im Browser
//! öffnen“ asks the default target with the first question; the arrow
//! next to it opens a small menu with the target and the question (and an
//! own question). The same with `a` and in the command palette.
//!
//! The addresses come from `brisa_core::ask`; opening goes through
//! `Brisa::open` (in tests a fake that only writes down). Nothing is sent:
//! the app fills its prompt field, the user sends it there.

use brisa_core::ask::{self as core_ask, Request, Target};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::view::Brisa;

/// The menu of the arrow: open, which target, the own question.
#[derive(Default)]
pub struct AskMenu {
    pub open: bool,
    /// The target chosen in the menu (`None`: the default target).
    pub target: Option<String>,
    pub input: Option<Entity<InputState>>,
    _input_events: Option<Subscription>,
}

impl Brisa {
    /// Asks `target` (default: the default target) `question` (default:
    /// the first template) about the open article.
    pub(crate) fn ask_ai(
        &mut self,
        target: Option<&str>,
        question: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(article) = &self.current else {
            self.status = "Kein Artikel offen".into();
            cx.notify();
            return;
        };
        let settings = &self.settings.ask;
        let target: Target = target
            .and_then(|k| settings.target(k))
            .unwrap_or_else(|| settings.default_target());
        let questions = settings.questions();
        let question = question
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(String::from)
            .unwrap_or_else(|| questions[0].clone());
        let text = article
            .reading_de
            .as_deref()
            .filter(|_| !self.show_original)
            .unwrap_or(&article.content);
        let title = article.title_de.as_deref().unwrap_or(&article.title);
        let request = core_ask::request(
            &target,
            &question,
            &core_ask::Article {
                title,
                link: article.link.as_deref(),
                text: Some(text),
            },
            settings.send_text,
        );
        self.ask_menu.open = false;
        self.status = format!("Öffne {} …", request.target).into();
        cx.notify();
        let open = self.open.clone();
        let urls = request.urls.clone();
        let job = cx.background_executor().spawn(async move {
            let mut last = String::from("keine Adresse");
            for (ix, url) in urls.iter().enumerate() {
                match open(url) {
                    Ok(()) => return Ok(ix),
                    Err(e) => last = e,
                }
            }
            Err(last)
        });
        self.ask_task = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                this.status = asked(&request, result, cx).into();
                cx.notify();
            });
        }));
    }

    /// The arrow: opens or closes the menu (with the default target and
    /// an empty own question).
    pub(crate) fn set_ask_menu(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.ask_menu.open = open && self.current.is_some();
        if self.ask_menu.open {
            self.ask_menu.target = None;
            let input = cx
                .new(|cx| InputState::new(window, cx).placeholder("Eigene Frage … (Enter fragt)"));
            let events = cx.subscribe_in(&input, window, |this, state, event, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    let question = state.read(cx).value().to_string();
                    if !question.trim().is_empty() {
                        let target = this.ask_menu.target.clone();
                        this.ask_ai(target.as_deref(), Some(&question), cx);
                    }
                }
            });
            self.ask_menu.input = Some(input);
            self.ask_menu._input_events = Some(events);
        } else {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn set_ask_target(&mut self, key: String, cx: &mut Context<Self>) {
        self.ask_menu.target = Some(key);
        cx.notify();
    }

    /// „Weiterfragen“ with its arrow, for the reader's buttons.
    pub(crate) fn render_ask(&self, cx: &mut Context<Self>) -> AnyElement {
        let main = Button::new("ask-ai")
            .outline()
            .small()
            .icon(Icon::new(Lucide::MessageCircleQuestionMark))
            .label("Weiterfragen (a)")
            .tooltip(format!(
                "In {} fragen: „{}“",
                self.settings.ask.default_target().name,
                self.settings.ask.questions()[0]
            ))
            .on_click(cx.listener(|this, _, _, cx| this.ask_ai(None, None, cx)));
        let arrow = Button::new("ask-more")
            .outline()
            .small()
            .icon(IconName::ChevronDown)
            .tooltip("Ziel und Frage wählen");
        let entity = cx.entity();
        // Above the arrow: the buttons sit low in the reader.
        let menu = Popover::new("ask-menu")
            .anchor(Anchor::BottomLeft)
            .trigger(arrow)
            .open(self.ask_menu.open)
            .on_open_change({
                let entity = entity.clone();
                move |open, window, cx| {
                    let open = *open;
                    entity.update(cx, |this, cx| this.set_ask_menu(open, window, cx));
                }
            })
            .content(move |_, _, cx| {
                entity
                    .read(cx)
                    .render_ask_menu(entity.clone(), cx)
                    .into_any_element()
            });
        div()
            .flex()
            .items_center()
            .gap_0p5()
            .child(div().debug_selector(|| "ask-ai".into()).child(main))
            .child(div().debug_selector(|| "ask-more".into()).child(menu))
            .into_any_element()
    }

    /// The menu: targets as a switch on top, the questions below, then the
    /// own question.
    fn render_ask_menu(&self, entity: Entity<Brisa>, cx: &App) -> Div {
        let settings = &self.settings.ask;
        let chosen = self
            .ask_menu
            .target
            .clone()
            .unwrap_or_else(|| settings.default_target().key);
        let theme = cx.theme();
        let hover = theme.accent;
        let targets = settings.targets().into_iter().enumerate().map(|(ix, t)| {
            let active = t.key.eq_ignore_ascii_case(&chosen);
            let entity = entity.clone();
            let key = t.key.clone();
            div()
                .debug_selector(move || format!("ask-target-{ix}"))
                .child(
                    Button::new(SharedString::from(format!("ask-target-{ix}")))
                        .small()
                        .label(t.name.clone())
                        .map(|b| if active { b.primary() } else { b.ghost() })
                        .on_click(move |_, _, cx| {
                            let key = key.clone();
                            entity.update(cx, |this, cx| this.set_ask_target(key, cx));
                        }),
                )
        });
        let questions = settings.questions().into_iter().enumerate().map(|(ix, q)| {
            let entity = entity.clone();
            let target = chosen.clone();
            let label = q.clone();
            div()
                .debug_selector(move || format!("ask-question-{ix}"))
                .id(SharedString::from(format!("ask-question-{ix}")))
                .px_2()
                .py_1p5()
                .rounded_md()
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .text_sm()
                .child(label)
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| this.ask_ai(Some(&target), Some(&q), cx));
                })
        });
        let send_text = if settings.send_text {
            "Mit Artikeltext (gekürzt) · ändern in den Einstellungen"
        } else {
            "Titel und Link gehen mit · Profil nie"
        };
        div()
            .debug_selector(|| "ask-menu".into())
            .w(px(340.))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_0p5()
                    .p_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .children(targets),
            )
            .child(div().flex().flex_col().children(questions))
            .children(self.ask_menu.input.as_ref().map(|input| {
                div()
                    .debug_selector(|| "ask-own".into())
                    .child(Input::new(input).small())
            }))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(send_text),
            )
    }
}

/// The status line after opening: where it went, and what to do.
fn asked(request: &Request, result: Result<usize, String>, cx: &mut App) -> String {
    let paste = format!("mit {} einfügen", crate::shortcut("v"));
    let cut = if request.cut { " · Text gekürzt" } else { "" };
    match result {
        Ok(_) if request.paste => {
            cx.write_to_clipboard(ClipboardItem::new_string(request.prompt.clone()));
            format!(
                "{} geöffnet – Frage in der Zwischenablage, {paste}{cut}",
                request.target
            )
        }
        Ok(ix) => {
            let web = request.urls.len() > 1 && ix + 1 == request.urls.len();
            format!(
                "{} {} – Frage prüfen und senden{cut}",
                request.target,
                if web && ix > 0 {
                    "im Browser geöffnet (keine App gefunden)"
                } else {
                    "geöffnet"
                }
            )
        }
        Err(e) => {
            cx.write_to_clipboard(ClipboardItem::new_string(request.prompt.clone()));
            format!(
                "{} nicht geöffnet ({e}) – Frage in der Zwischenablage, {paste}",
                request.target
            )
        }
    }
}
