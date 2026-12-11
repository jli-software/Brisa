//! The command palette (Ctrl+K, on the Mac ⌘K): every action of the window
//! in one list, found by words, with its shortcut where it has one. With
//! an article open, „Weiterfragen“ adds one line per target and question.

use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _};
use gpui_kit::*;

use crate::view::Brisa;
use crate::{
    AddCategory, AddSource, ExportOpml, FocusSearch, ImportOpml, ManageSources, OpenSettings,
    Refresh, Rerate, ToggleLanguage, ToggleTheme,
};
use brisa_core::t;

/// One command: label, more words it is found by, the key after Ctrl/⌘.
pub struct Entry {
    /// In the interface language (asked each time: it can switch).
    pub label: fn() -> &'static str,
    pub words: fn() -> &'static str,
    pub key: Option<&'static str>,
    pub action: fn() -> Box<dyn Action>,
}

/// The commands, in this order.
pub const ENTRIES: &[Entry] = &[
    Entry {
        label: || t!("palette.refresh"),
        words: || t!("palette.refresh_words"),
        key: Some("r"),
        action: || Box::new(Refresh),
    },
    Entry {
        label: || t!("palette.add_source"),
        words: || t!("palette.add_source_words"),
        key: Some("n"),
        action: || Box::new(AddSource),
    },
    Entry {
        label: || t!("palette.manage"),
        words: || t!("palette.manage_words"),
        key: None,
        action: || Box::new(ManageSources),
    },
    Entry {
        label: || t!("palette.add_category"),
        words: || t!("palette.add_category_words"),
        key: None,
        action: || Box::new(AddCategory),
    },
    Entry {
        label: || t!("palette.search"),
        words: || t!("palette.search_words"),
        key: Some("f"),
        action: || Box::new(FocusSearch),
    },
    Entry {
        label: || t!("palette.settings"),
        words: || t!("palette.settings_words"),
        key: Some(","),
        action: || Box::new(OpenSettings),
    },
    Entry {
        label: || t!("palette.theme"),
        words: || t!("palette.theme_words"),
        key: None,
        action: || Box::new(ToggleTheme),
    },
    Entry {
        label: || t!("palette.language"),
        words: || t!("palette.language_words"),
        key: None,
        action: || Box::new(ToggleLanguage),
    },
    Entry {
        label: || t!("palette.import"),
        words: || t!("palette.import_words"),
        key: None,
        action: || Box::new(ImportOpml),
    },
    Entry {
        label: || t!("palette.export"),
        words: || t!("palette.export_words"),
        key: None,
        action: || Box::new(ExportOpml),
    },
    Entry {
        label: || t!("palette.rerate"),
        words: || t!("palette.rerate_words"),
        key: None,
        action: || Box::new(Rerate),
    },
];

/// What a line of the palette does.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    /// [`ENTRIES`]`[ix]`.
    Entry(usize),
    /// „Weiterfragen“: target key and question.
    Ask { target: String, question: String },
    /// „Prio dieser Quelle: …“ for the open article's source.
    Priority(brisa_core::sources::Priority),
    /// „Ansicht: Wand“ …
    View(brisa_core::settings::StartView),
    /// Sidebar in or out.
    Sidebar,
}

/// One line of the palette.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: SharedString,
    pub words: String,
    pub key: Option<&'static str>,
    pub run: Run,
}

/// The fixed commands, the views and the sidebar, then with an article
/// open its source's priority and „Weiterfragen“ per target and question.
pub fn items(
    ask: Option<&brisa_core::ask::AskSettings>,
    priority: Option<brisa_core::sources::Priority>,
) -> Vec<Item> {
    let mut out: Vec<Item> = ENTRIES
        .iter()
        .enumerate()
        .map(|(ix, e)| Item {
            label: (e.label)().into(),
            words: (e.words)().into(),
            key: e.key,
            run: Run::Entry(ix),
        })
        .collect();
    for view in brisa_core::settings::StartView::ALL {
        out.push(Item {
            label: format!("{}: {}", t!("start.setting"), view.label()).into(),
            words: t!("start.view_words").into(),
            key: None,
            run: Run::View(view),
        });
    }
    out.push(Item {
        label: t!("start.sidebar_toggle").into(),
        words: t!("start.view_words").into(),
        key: None,
        run: Run::Sidebar,
    });
    if let Some(current) = priority {
        for p in brisa_core::sources::Priority::ALL {
            let mark = if p == current { " ✓" } else { "" };
            out.push(Item {
                label: format!("{}{mark}", t!("priority.palette", priority = p.label())).into(),
                words: t!("priority.palette_words").into(),
                key: None,
                run: Run::Priority(p),
            });
        }
    }
    if let Some(ask) = ask {
        let first = ask.default_target().key;
        let mut targets = ask.targets();
        // The default target first.
        targets.sort_by_key(|t| !t.key.eq_ignore_ascii_case(&first));
        for target in targets {
            for question in ask.questions() {
                out.push(Item {
                    label: format!("{}: {question}", target.name).into(),
                    words: t!("palette.ask_words").into(),
                    key: None,
                    run: Run::Ask {
                        target: target.key.clone(),
                        question,
                    },
                });
            }
        }
    }
    out
}

/// The lines holding every typed word (label or words), in list order.
pub fn matching(items: &[Item], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    items
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            let hay = format!("{} {}", e.label, e.words).to_lowercase();
            query.split_whitespace().all(|w| hay.contains(w))
        })
        .map(|(i, _)| i)
        .collect()
}

pub struct PaletteView {
    pub(crate) state: Entity<CommandState>,
    items: Vec<Item>,
    hits: Vec<usize>,
    brisa: WeakEntity<Brisa>,
}

impl Brisa {
    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let brisa = cx.entity().downgrade();
        let source = self.current.as_ref().map(|a| a.source_id);
        let items = items(
            self.current.is_some().then_some(&self.settings.ask),
            source.map(|id| self.priority_of(id)),
        );
        let view = cx.new(|cx| PaletteView {
            state: cx.new(|cx| CommandState::new(window, cx)),
            hits: matching(&items, ""),
            items,
            brisa,
        });
        let focus = std::cell::Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if focus.replace(false) {
                let state = view.read(cx).state.clone();
                state.update(cx, |s, cx| s.focus(window, cx));
            }
            dialog.w(px(520.)).p_2().child(
                div()
                    .debug_selector(|| "palette".into())
                    .child(view.clone()),
            )
        });
    }

    /// Runs a line: back into the window, then the action as its
    /// shortcut would (or „Weiterfragen“).
    pub(crate) fn run_command(&mut self, run: Run, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        match run {
            Run::Entry(ix) => {
                if let Some(entry) = ENTRIES.get(ix) {
                    window.dispatch_action((entry.action)(), cx);
                }
            }
            Run::Ask { target, question } => self.ask_ai(Some(&target), Some(&question), cx),
            Run::Priority(p) => {
                if let Some(id) = self.current.as_ref().map(|a| a.source_id) {
                    self.set_priority(id, p, cx);
                }
            }
            Run::View(view) => self.set_view(view, cx),
            Run::Sidebar => self.toggle_sidebar(cx),
        }
    }
}

impl Render for PaletteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let items = self.hits.iter().map(|&i| {
            let entry = self.items[i].clone();
            let key = entry.key.map(crate::shortcut).unwrap_or_default();
            let label = entry.label.clone();
            CommandItem::new().label(entry.label).child(move |_, cx| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .w_full()
                    .child(label.clone())
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(key.clone()),
                    )
            })
        });
        let query_owner = cx.weak_entity();
        let confirm_owner = cx.weak_entity();
        Command::new(&self.state)
            .items(items)
            .filterable(false)
            .placeholder(t!("palette.placeholder"))
            .bordered(false)
            .large()
            .max_h(px(420.))
            .empty(|_, _, cx| {
                div()
                    .p_3()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("palette.empty"))
            })
            .on_query(move |query, _, cx| {
                let _ = query_owner.update(cx, |this, cx| {
                    this.hits = matching(&this.items, query);
                    cx.notify();
                });
            })
            .on_confirm(move |index, window, cx| {
                let Some((run, brisa)) = confirm_owner
                    .read_with(cx, |this, _| {
                        this.hits
                            .get(index.row)
                            .map(|&ix| (this.items[ix].run.clone(), this.brisa.clone()))
                    })
                    .ok()
                    .flatten()
                else {
                    return;
                };
                window.close_dialog(cx);
                let _ = brisa.update(cx, |b, cx| b.run_command(run, window, cx));
            })
    }
}

#[cfg(test)]
mod tests {
    // No `use super::*`: gpui-kit's glob would bring GPUI's `test` macro.
    use super::{ENTRIES, Run, items, matching};

    #[test]
    fn befehle_nach_woertern() {
        let all = items(None, None);
        assert_eq!(
            matching(&all, "").len(),
            ENTRIES.len() + 4,
            "+ 3 Ansichten, Seitenleiste"
        );
        let labels = |q: &str| -> Vec<String> {
            matching(&all, q)
                .iter()
                .map(|&i| all[i].label.to_string())
                .collect()
        };
        assert_eq!(labels("quelle hinz"), ["Quelle hinzufügen"]);
        assert_eq!(labels("OPML"), ["OPML importieren", "OPML exportieren"]);
        assert_eq!(labels("dunkel"), ["Hell oder dunkel wechseln"]);
        assert!(labels("gibt es nicht").is_empty());
        assert_eq!(labels("startansicht").len(), 3);
        // Mit offenem Artikel: Prio seiner Quelle, die aktuelle abgehakt.
        let all = items(None, Some(brisa_core::sources::Priority::Normal));
        let hits: Vec<String> = matching(&all, "prio")
            .iter()
            .map(|&i| all[i].label.to_string())
            .collect();
        assert_eq!(
            hits,
            [
                "Prio dieser Quelle: Hoch",
                "Prio dieser Quelle: Normal ✓",
                "Prio dieser Quelle: Tief"
            ]
        );
    }

    #[test]
    fn weiterfragen_pro_ziel_und_frage() {
        let mut ask = brisa_core::ask::AskSettings {
            target: "chatgpt".into(),
            ..Default::default()
        };
        ask.set_questions(vec!["Erklär".into(), "Was tun?".into()]);
        let all = items(Some(&ask), None);
        assert_eq!(all.len(), ENTRIES.len() + 4 + 4, "2 Ziele × 2 Fragen");
        let hits = matching(&all, "weiterfragen");
        assert_eq!(
            all[hits[0]].label.as_ref(),
            "ChatGPT: Erklär",
            "Standardziel zuerst"
        );
        assert_eq!(
            all[hits[0]].run,
            Run::Ask {
                target: "chatgpt".into(),
                question: "Erklär".into()
            }
        );
        let hits = matching(&all, "claude was");
        assert_eq!(hits.len(), 1);
        assert_eq!(all[hits[0]].label.as_ref(), "Claude: Was tun?");
    }
}
