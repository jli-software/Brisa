//! The command palette (Ctrl+K, on the Mac ⌘K): every action of the window
//! in one list, found by words, with its shortcut where it has one.

use gpui_kit::component::command::{Command, CommandItem, CommandState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _};
use gpui_kit::*;

use crate::view::Brisa;
use crate::{
    AddCategory, AddSource, ExportOpml, FocusSearch, ImportOpml, ManageSources, OpenSettings,
    Refresh, Rerate, ToggleTheme,
};

/// One command: label, more words it is found by, the key after Ctrl/⌘.
pub struct Entry {
    pub label: &'static str,
    pub words: &'static str,
    pub key: Option<&'static str>,
    pub action: fn() -> Box<dyn Action>,
}

/// The commands, in this order.
pub const ENTRIES: &[Entry] = &[
    Entry {
        label: "Aktualisieren",
        words: "abrufen neu holen refresh laden",
        key: Some("r"),
        action: || Box::new(Refresh),
    },
    Entry {
        label: "Quelle hinzufügen",
        words: "feed rss atom adresse neu abonnieren",
        key: Some("n"),
        action: || Box::new(AddSource),
    },
    Entry {
        label: "Quellen verwalten",
        words: "umbenennen löschen verschieben intervall kategorien ordnen",
        key: None,
        action: || Box::new(ManageSources),
    },
    Entry {
        label: "Kategorie hinzufügen",
        words: "neu ordner gruppe",
        key: None,
        action: || Box::new(AddCategory),
    },
    Entry {
        label: "Suchen",
        words: "finden suche volltext",
        key: Some("f"),
        action: || Box::new(FocusSearch),
    },
    Entry {
        label: "Einstellungen",
        words: "optionen profil ki schlüssel stichwörter aufbewahrung",
        key: Some(","),
        action: || Box::new(OpenSettings),
    },
    Entry {
        label: "Hell oder dunkel wechseln",
        words: "theme farbe darstellung hell dunkel modus",
        key: None,
        action: || Box::new(ToggleTheme),
    },
    Entry {
        label: "OPML importieren",
        words: "import datei quellen übernehmen",
        key: None,
        action: || Box::new(ImportOpml),
    },
    Entry {
        label: "OPML exportieren",
        words: "export datei quellen sichern",
        key: None,
        action: || Box::new(ExportOpml),
    },
    Entry {
        label: "Neu einstufen",
        words: "ki bewertung profil nochmals einschätzung",
        key: None,
        action: || Box::new(Rerate),
    },
];

/// The commands holding every typed word (label or words), in table order.
pub fn matching(query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    ENTRIES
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
    hits: Vec<usize>,
    brisa: WeakEntity<Brisa>,
}

impl Brisa {
    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let brisa = cx.entity().downgrade();
        let view = cx.new(|cx| PaletteView {
            state: cx.new(|cx| CommandState::new(window, cx)),
            hits: matching(""),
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

    /// Runs command `ix`: back into the window, then the action as its
    /// shortcut would.
    pub(crate) fn run_command(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = ENTRIES.get(ix) else {
            return;
        };
        window.focus(&self.focus, cx);
        window.dispatch_action((entry.action)(), cx);
    }
}

impl Render for PaletteView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let items = self.hits.iter().map(|&i| {
            let entry = &ENTRIES[i];
            let key = entry.key.map(crate::shortcut).unwrap_or_default();
            CommandItem::new().label(entry.label).child(move |_, cx| {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .w_full()
                    .child(entry.label)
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
            .placeholder("Befehl suchen …")
            .bordered(false)
            .large()
            .max_h(px(420.))
            .empty(|_, _, cx| {
                div()
                    .p_3()
                    .text_color(cx.theme().muted_foreground)
                    .child("Kein passender Befehl")
            })
            .on_query(move |query, _, cx| {
                let _ = query_owner.update(cx, |this, cx| {
                    this.hits = matching(query);
                    cx.notify();
                });
            })
            .on_confirm(move |index, window, cx| {
                let Some((ix, brisa)) = confirm_owner
                    .read_with(cx, |this, _| {
                        this.hits.get(index.row).map(|&ix| (ix, this.brisa.clone()))
                    })
                    .ok()
                    .flatten()
                else {
                    return;
                };
                window.close_dialog(cx);
                let _ = brisa.update(cx, |b, cx| b.run_command(ix, window, cx));
            })
    }
}

#[cfg(test)]
mod tests {
    // No `use super::*`: gpui-kit's glob would bring GPUI's `test` macro.
    use super::{ENTRIES, matching};

    #[test]
    fn befehle_nach_woertern() {
        assert_eq!(matching("").len(), ENTRIES.len());
        let labels =
            |q: &str| -> Vec<&str> { matching(q).iter().map(|&i| ENTRIES[i].label).collect() };
        assert_eq!(labels("quelle hinz"), ["Quelle hinzufügen"]);
        assert_eq!(labels("OPML"), ["OPML importieren", "OPML exportieren"]);
        assert_eq!(labels("dunkel"), ["Hell oder dunkel wechseln"]);
        assert!(labels("gibt es nicht").is_empty());
    }
}
