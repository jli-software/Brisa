//! Stage 19: a click on a tile opens the article as a card over the wall;
//! ← → page in the order of the wall up to „Du bist durch“; Esc, × or a
//! click beside goes back to the same place; read tiles stay where they
//! are until something new comes in. The reader is tidied up (no rating
//! pill, no headings), the old views keep working. No network, fake AI.

use brisa_core::i18n::{self, Lang};
use brisa_core::start::Entry;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{Ai, ai_fetch, click, selector, wait_ai, window_ai, write_settings};
use crate::view::Brisa;

/// „Das Wichtigste“ with the test articles (they have no pictures, so
/// „Nur mit Bild“ is off), fetched and rated by the fake AI.
fn wall<'a>(
    dir: &std::path::Path,
    ai: &Ai,
    cx: &'a mut TestAppContext,
) -> (Entity<Brisa>, &'a mut VisualTestContext) {
    write_settings(
        dir,
        "\n[mix]\nonly_images = false\ntwo_per_source = false\n",
    );
    let (brisa, cx) = window_ai(dir, ai_fetch(), ai, cx);
    // The test settings start in the list with the sidebar.
    click(cx, "view-wall");
    click(cx, "space-top");
    click(cx, "empty-fetch");
    wait_ai(&brisa, cx);
    (brisa, cx)
}

/// Tiles are clicked on their title: a tile with a red frame carries
/// `alarm-N` instead of `article-N`.
/// The article ids in the order of the wall.
fn wall_order(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> Vec<i64> {
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        b.entries
            .iter()
            .filter_map(|e| match e {
                Entry::Article { row } => Some(b.articles[*row].id),
                _ => None,
            })
            .collect()
    })
}

fn current(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> Option<i64> {
    cx.update(|_, cx| brisa.read(cx).current.as_ref().map(|a| a.id))
}

#[gpui_kit::test]
fn karte_blaettert_in_wandreihenfolge_bis_zum_ende(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let ai = Ai::with_key(brisa_core::ai::fake::Fake::inventing());
    let (brisa, cx) = wall(dir.path(), &ai, cx);
    let order = wall_order(&brisa, cx);
    assert!(order.len() >= 4, "{order:?}");
    assert!(cx.debug_bounds("card").is_none());

    // Klick auf das Grosse oben: die Karte, kein Leser daneben.
    click(cx, "tile-title-0");
    assert!(cx.debug_bounds("card").is_some());
    assert!(cx.debug_bounds("reader").is_none());
    assert!(cx.debug_bounds("card-hint").is_some());
    assert_eq!(current(&brisa, cx), Some(order[0]), "das Grosse zuerst");
    // Aufgeräumt: kein Rating-Chip, keine Überschrift, Kopfzeile da.
    assert!(cx.debug_bounds("ai-rating").is_none());
    assert!(cx.debug_bounds("reader-meta").is_some());
    assert!(cx.debug_bounds("card-close").is_some());

    // → durch die ganze Wand, in ihrer Reihenfolge.
    for id in &order[1..] {
        cx.simulate_keystrokes("right");
        assert_eq!(current(&brisa, cx), Some(*id));
        assert!(cx.debug_bounds("card").is_some());
    }
    // Hinter dem letzten: „Du bist durch“ mit „Jetzt abrufen“.
    cx.simulate_keystrokes("right");
    assert!(cx.debug_bounds("card-done").is_some());
    assert!(cx.debug_bounds("card-fetch").is_some());
    // ← zurück zum letzten, k noch einen weiter zurück.
    cx.simulate_keystrokes("left");
    assert!(cx.debug_bounds("card-done").is_none());
    assert_eq!(current(&brisa, cx), order.last().copied());
    cx.simulate_keystrokes("k");
    assert_eq!(current(&brisa, cx), Some(order[order.len() - 2]));
    // Die Pfeile neben der Karte tun dasselbe.
    click(cx, "card-prev");
    assert_eq!(current(&brisa, cx), Some(order[order.len() - 3]));
    click(cx, "card-next");
    assert_eq!(current(&brisa, cx), Some(order[order.len() - 2]));
}

#[gpui_kit::test]
fn esc_x_und_klick_daneben_zurueck_an_dieselbe_stelle(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let ai = Ai::with_key(brisa_core::ai::fake::Fake::inventing());
    let (brisa, cx) = wall(dir.path(), &ai, cx);
    let top = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| brisa.read(cx).list_state.logical_scroll_top())
    };
    let before = top(cx);
    // Esc.
    click(cx, "tile-title-1");
    assert!(cx.debug_bounds("card").is_some());
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("card").is_none());
    assert_eq!(top(cx), before, "Wand an derselben Stelle");
    // Die gelesene Kachel ist markiert (Cursor), die Karte ist zu.
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.selected, Some(1));
        assert!(!b.reader_open);
    });
    // ×.
    click(cx, "tile-title-2");
    click(cx, "card-close");
    assert!(cx.debug_bounds("card").is_none());
    // Klick daneben (oben links auf den abgedunkelten Rand).
    click(cx, "tile-title-0");
    let backdrop = cx.debug_bounds("card-backdrop").unwrap();
    cx.simulate_click(
        backdrop.origin + gpui_kit::point(gpui_kit::px(8.), gpui_kit::px(8.)),
        gpui_kit::Modifiers::default(),
    );
    cx.run_until_parked();
    assert!(cx.debug_bounds("card").is_none());
    assert_eq!(top(cx), before);
    // Ein Klick in die Karte schliesst sie nicht.
    click(cx, "tile-title-0");
    click(cx, "reader-title");
    assert!(cx.debug_bounds("card").is_some());
}

#[gpui_kit::test]
fn gelesen_bleibt_stehen_bis_neues_kommt(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let ai = Ai::with_key(brisa_core::ai::fake::Fake::inventing());
    let (brisa, cx) = wall(dir.path(), &ai, cx);
    let order = wall_order(&brisa, cx);
    // Die ersten drei lesen (blättern), zurück zur Wand.
    click(cx, "tile-title-0");
    cx.simulate_keystrokes("right");
    cx.simulate_keystrokes("right");
    cx.simulate_keystrokes("escape");
    // Neu laden (wie nach einem Schritt der KI): nichts verschiebt sich.
    cx.update(|_, cx| brisa.update(cx, |b, _| b.reload()));
    cx.run_until_parked();
    assert_eq!(wall_order(&brisa, cx), order, "gelesen bleibt stehen");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let read: Vec<bool> = b.articles.iter().map(|a| a.read).collect();
        assert_eq!(read.iter().filter(|r| **r).count(), 3, "{read:?}");
    });
    // Ohne Halten stünde es anders (die Gelesenen sinken).
    let plain: Vec<i64> = cx.update(|_, cx| {
        let b = brisa.read(cx);
        let top = brisa_core::mix::top(&b.articles, b.hold.at(), &b.settings.mix);
        top.picks.iter().map(|p| b.articles[p.row].id).collect()
    });
    assert_ne!(plain, order, "ohne Halten verschoben");
    // Ein Abruf ohne Neues: bleibt.
    cx.update(|_, cx| {
        brisa.update(cx, |b, _| {
            let mix = b.settings.mix.clone();
            assert!(!b.hold.renew(brisa_core::now(), &mix, false));
            b.reload();
        })
    });
    assert_eq!(wall_order(&brisa, cx), order);
    // Ein Abruf mit Neuem: neu gemischt, die Gelesenen sinken nach hinten.
    cx.update(|_, cx| {
        brisa.update(cx, |b, _| {
            let mix = b.settings.mix.clone();
            assert!(b.hold.renew(brisa_core::now(), &mix, true));
            b.reload();
        })
    });
    let after = wall_order(&brisa, cx);
    assert_eq!(after, plain, "neu gemischt wie ohne Halten");
}

#[gpui_kit::test]
fn leser_aufgeraeumt_mit_links_in_beiden_groessen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let ai = Ai::with_key(brisa_core::ai::fake::Fake::inventing());
    let (brisa, cx) = wall(dir.path(), &ai, cx);
    // Der Artikel mit dem Advisory-Link (Exchange, betrifft dich).
    let ix = cx.update(|_, cx| {
        brisa
            .read(cx)
            .articles
            .iter()
            .position(|a| a.title.contains("Exchange") || a.original_title.contains("Exchange"))
            .expect("Exchange-Artikel auf der Wand")
    });
    click(cx, selector(format!("tile-title-{ix}")));
    wait_ai(&brisa, cx);
    assert!(cx.debug_bounds("reader-links").is_some());
    assert!(cx.debug_bounds("reader-link-0").is_some());
    assert!(
        cx.debug_bounds("ai-box").is_some(),
        "Betrifft dich: eine Zeile"
    );
    assert!(cx.debug_bounds("ai-heading-FÜR DICH").is_none());
    assert!(cx.debug_bounds("open-article").is_some());
    assert!(cx.debug_bounds("ask-ai").is_some());
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let a = b.current.as_ref().unwrap();
        let links = brisa_core::links::in_text(&a.content, a.link.as_deref(), 5);
        assert_eq!(links[0].url, "https://msrc.example/adv");
        assert_eq!(links[0].label.as_deref(), Some("Details im Advisory"));
    });
    // Dringend ist seit Etappe 21 eine Wand: auch dort die Karte.
    cx.simulate_keystrokes("escape");
    click(cx, "space-urgent");
    click(cx, "tile-title-0");
    assert!(cx.debug_bounds("card").is_some(), "Karte in Dringend");
    assert!(cx.debug_bounds("reader-links").is_some());
    // Leicht: der Leser daneben, gleich aufgebaut.
    cx.simulate_keystrokes("escape");
    click(cx, "space-light");
    click(cx, "light-title-0");
    assert!(cx.debug_bounds("card").is_none(), "keine Karte in Leicht");
    assert!(cx.debug_bounds("reader").is_some(), "Leser daneben bleibt");
    assert!(cx.debug_bounds("reader-meta").is_some());
}

#[gpui_kit::test]
fn karte_auf_englisch(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let ai = Ai::with_key(brisa_core::ai::fake::Fake::inventing());
    let (brisa, cx) = wall(dir.path(), &ai, cx);
    i18n::pin_thread(Lang::En);
    assert_eq!(brisa_core::t!("read.open"), "Open article");
    assert_eq!(
        brisa_core::t!("read.hint", at = 3, total = 40),
        "3 / 40 · click beside or Esc = back to the wall"
    );
    assert_eq!(brisa_core::t!("read.minutes", n = 2), "2 min");
    // Drawn in English without trouble, to the end.
    click(cx, "tile-title-0");
    assert!(cx.debug_bounds("card").is_some());
    let n = wall_order(&brisa, cx).len();
    for _ in 0..n {
        cx.simulate_keystrokes("right");
    }
    assert!(cx.debug_bounds("card-done").is_some());
    i18n::pin_thread(Lang::De);
    assert_eq!(
        brisa_core::t!("read.hint", at = 3, total = 40),
        "3 / 40 · Klick daneben oder Esc = zurück zur Wand"
    );
}
