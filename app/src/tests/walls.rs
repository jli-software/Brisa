//! Stage 21: the walls. „Start“ never moves by itself – what a refresh
//! nobody asked for brings waits behind the pill „N neue – zeigen“ (a
//! click or `r` mixes it in); „Jetzt abrufen“ shows it at once. A
//! category is an endless wall, strictly by time with a line per day and
//! no bundles. No network, fake AI.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use brisa_core::mix::Space;
use brisa_core::start::Entry;
use gpui_kit::{Entity, ListOffset, TestAppContext, VisualTestContext};

use super::{
    Ai, ai_fetch_when, click, fake_fetch, refresh, selector, wait_ai, window_ai, write_settings,
};
use crate::view::Brisa;

/// „Start“ as a wall with heise only (Simon Willison answers later).
fn start<'a>(
    dir: &std::path::Path,
    simon: Arc<AtomicBool>,
    cx: &'a mut TestAppContext,
) -> (Entity<Brisa>, &'a mut VisualTestContext) {
    write_settings(dir, "\n[mix]\nonly_images = false\n");
    let ai = Ai::with_key(brisa_core::ai::fake::Fake::inventing());
    let (brisa, cx) = window_ai(dir, ai_fetch_when(simon), &ai, cx);
    click(cx, "view-wall");
    click(cx, "space-top");
    click(cx, "empty-fetch");
    wait_ai(&brisa, cx);
    (brisa, cx)
}

fn wall_ids(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> Vec<i64> {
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

/// A refresh nobody asked for, and the AI after it.
fn refresh_unasked(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.refresh_unasked(cx)));
    for _ in 0..400 {
        cx.run_until_parked();
        if !cx.update(|_, cx| brisa.read(cx).refreshing) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    wait_ai(brisa, cx);
}

#[gpui_kit::test]
fn neues_wartet_hinter_der_pille(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let simon = Arc::new(AtomicBool::new(false));
    let (brisa, cx) = start(dir.path(), simon.clone(), cx);
    let before = wall_ids(&brisa, cx);
    assert_eq!(before.len(), 3, "nur heise");
    assert!(cx.debug_bounds("fresh").is_none(), "keine Pille ohne Neues");

    // Der Abruf im Hintergrund bringt zwei von Simon: die Wand bleibt.
    simon.store(true, Ordering::SeqCst);
    refresh_unasked(&brisa, cx);
    assert_eq!(wall_ids(&brisa, cx), before, "die Wand bewegt sich nicht");
    assert_eq!(cx.update(|_, cx| brisa.read(cx).fresh), 2);
    assert!(
        cx.debug_bounds("fresh").is_some(),
        "Pille „2 neue – zeigen“"
    );

    // Gelesenes bleibt auch jetzt stehen.
    click(cx, "tile-title-1");
    cx.simulate_keystrokes("escape");
    assert_eq!(wall_ids(&brisa, cx), before);

    // `r` holt sie hinein: neu gemischt, die Pille ist weg.
    cx.simulate_keystrokes("r");
    let after = wall_ids(&brisa, cx);
    assert_eq!(after.len(), 5, "{after:?}");
    assert!(before.iter().all(|id| after.contains(id)));
    assert_eq!(cx.update(|_, cx| brisa.read(cx).fresh), 0);
    assert!(cx.debug_bounds("fresh").is_none());
    // `r` ohne Neues tut nichts.
    cx.simulate_keystrokes("r");
    assert_eq!(wall_ids(&brisa, cx), after);
}

#[gpui_kit::test]
fn klick_auf_die_pille(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let simon = Arc::new(AtomicBool::new(false));
    let (brisa, cx) = start(dir.path(), simon.clone(), cx);
    simon.store(true, Ordering::SeqCst);
    refresh_unasked(&brisa, cx);
    assert_eq!(wall_ids(&brisa, cx).len(), 3);
    click(cx, "fresh");
    assert_eq!(wall_ids(&brisa, cx).len(), 5);
    assert!(cx.debug_bounds("fresh").is_none());
}

/// An empty wall has nothing that could jump: what comes in shows at once.
#[gpui_kit::test]
fn leere_wand_fuellt_sich_gleich(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let simon = Arc::new(AtomicBool::new(false));
    let (brisa, cx) = start(dir.path(), simon.clone(), cx);
    // Simon schreibt in „KI“: die Kategorie ist noch leer.
    let ki = cx.update(|_, cx| {
        let b = brisa.read(cx);
        b.categories.iter().find(|c| c.name == "KI").unwrap().id
    });
    click(cx, selector(format!("space-cat-{ki}")));
    assert!(cx.update(|_, cx| brisa.read(cx).articles.is_empty()));
    simon.store(true, Ordering::SeqCst);
    refresh_unasked(&brisa, cx);
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.space(), Some(Space::Category(ki)));
        assert_eq!(b.articles.len(), 2);
        assert_eq!(b.fresh, 0);
    });
}

#[gpui_kit::test]
fn jetzt_abrufen_zeigt_sofort(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let simon = Arc::new(AtomicBool::new(false));
    let (brisa, cx) = start(dir.path(), simon.clone(), cx);
    simon.store(true, Ordering::SeqCst);
    // Ctrl+R: gewollt, also gleich drin, ohne Pille.
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    assert_eq!(wall_ids(&brisa, cx).len(), 5);
    assert!(cx.debug_bounds("fresh").is_none());
}

/// A category: newest first, a line per day, no bundles, scrollable to
/// the end; old vulnerabilities without the red frame.
#[gpui_kit::test]
fn kategorie_endlos_nach_zeit_mit_tagen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let ai = Ai::with_key(brisa_core::ai::fake::Fake::inventing());
    let (brisa, cx) = window_ai(dir.path(), fake_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    click(cx, "view-wall");
    let security = cx.update(|_, cx| {
        let b = brisa.read(cx);
        b.categories
            .iter()
            .find(|c| c.name == "Security")
            .unwrap()
            .id
    });
    click(cx, selector(format!("space-cat-{security}")));
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(matches!(b.entries.first(), Some(Entry::Day(_))));
        assert!(b.entries.iter().all(|e| !matches!(e, Entry::Bundle(_))));
        let days = b
            .entries
            .iter()
            .filter(|e| matches!(e, Entry::Day(_)))
            .count();
        assert!(days >= 2, "Tagestrenner: {days}");
        let times: Vec<i64> = b
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Article { row } => Some(b.articles[*row].published),
                _ => None,
            })
            .collect();
        assert!(!times.is_empty());
        assert!(times.windows(2).all(|w| w[0] >= w[1]), "{times:?}");
        // The test feeds are from 2025: brisant or not, no frame.
        let now = brisa_core::now();
        assert!(
            b.articles
                .iter()
                .all(|a| !brisa_core::mix::alarm(a, &b.settings.ai, now))
        );
    });
    assert!(cx.debug_bounds("alarm-0").is_none());
    // Gelesenes bleibt an seinem Platz (Etappe 19: Bündel schoben es nach
    // hinten).
    let order = wall_ids(&brisa, cx);
    click(cx, "tile-title-0");
    cx.simulate_keystrokes("escape");
    cx.update(|_, cx| brisa.update(cx, |b, _| b.reload()));
    assert_eq!(wall_ids(&brisa, cx), order);
    assert!(cx.update(|_, cx| brisa.read(cx).articles[0].read));
    // Bis ans Ende gescrollt: die letzte Kachel wird gebaut.
    let (last, lines) = cx.update(|_, cx| {
        let b = brisa.read(cx);
        (b.articles.len() - 1, b.items.len())
    });
    cx.update(|_, cx| {
        brisa.update(cx, |b, cx| {
            b.list_state.scroll_to(ListOffset {
                item_ix: lines - 1,
                offset_in_item: gpui_kit::px(0.),
            });
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds(selector(format!("tile-title-{last}")))
            .is_some()
    );
}

/// `r` still works after the search field had the focus and the user
/// clicked back onto the wall.
#[gpui_kit::test]
fn r_nach_der_suche(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let simon = Arc::new(AtomicBool::new(false));
    let (brisa, cx) = start(dir.path(), simon.clone(), cx);
    simon.store(true, Ordering::SeqCst);
    refresh_unasked(&brisa, cx);
    click(cx, "search");
    click(cx, "content");
    cx.simulate_keystrokes("r");
    assert_eq!(wall_ids(&brisa, cx).len(), 5, "r nach Klick in die Suche");
}
