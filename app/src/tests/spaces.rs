//! The spaces of stage 18: the row of buttons, „Das Wichtigste“ with
//! „Mischung“ (sliders, switches), „Leicht“, „Dringend“, a category,
//! „Jetzt abrufen“ when empty, at the end and after the focus, English.
//! No network: the feeds come from the test data, the AI is a fake.

use brisa_core::i18n::{self, Lang};
use brisa_core::mix::{Amount, Space};
use gpui_kit::component::slider::{SliderEvent, SliderValue};
use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};

use super::{Ai, ai_fetch, click, selector, wait_ai, window_ai, write_settings};
use crate::start::{Item, Layout};
use crate::view::Brisa;

/// A window with the profile „Exchange“ and the fake AI, on „Das
/// Wichtigste“ as after the start (the other tests begin on „Alle“).
fn top_window<'a>(
    dir: &std::path::Path,
    ai: &Ai,
    cx: &'a mut TestAppContext,
) -> (Entity<Brisa>, &'a mut VisualTestContext) {
    write_settings(dir, "");
    let (brisa, cx) = window_ai(dir, ai_fetch(), ai, cx);
    click(cx, "space-top");
    (brisa, cx)
}

/// A switch sits at the right end of its line.
fn flip(cx: &mut VisualTestContext, line: &'static str) {
    let b = cx
        .debug_bounds(line)
        .unwrap_or_else(|| panic!("{line} nicht sichtbar"));
    let at = point(b.right() - px(14.), b.center().y);
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn settings_text(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("settings.toml")).unwrap()
}

fn slide(
    brisa: &Entity<Brisa>,
    cx: &mut VisualTestContext,
    pick: impl Fn(&crate::spaces::MixPanel) -> Entity<gpui_kit::component::slider::SliderState>,
    event: SliderEvent,
) {
    let state = cx.update(|_, cx| pick(brisa.read(cx).mix_panel.as_ref().expect("Mischung offen")));
    cx.update(|_, cx| state.update(cx, |_, cx| cx.emit(event)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn wichtigstes_mischung_und_jetzt_abrufen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let ai = Ai::with_key(brisa_core::ai::fake::Fake::inventing());
    let (brisa, cx) = top_window(dir.path(), &ai, cx);
    // Noch nichts da: „Jetzt abrufen“ mitten im leeren Raum.
    assert!(cx.debug_bounds("spaces").is_some());
    assert!(cx.debug_bounds("space-empty").is_some());
    assert!(
        cx.debug_bounds("urgent-count").is_none(),
        "Zahl nur bei > 0"
    );
    click(cx, "empty-fetch");
    wait_ai(&brisa, cx);
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.space(), Some(Space::Top));
        // „Nur mit Bild“ (Standard): die Testdaten haben keine Bilder.
        assert!(b.articles.is_empty());
        assert_eq!(b.urgent, 1, "Exchange betrifft das Profil");
    });
    assert!(cx.debug_bounds("urgent-count").is_some());

    // Mischung: „Nur mit Bild“ aus, die Kacheln kommen.
    click(cx, "mix");
    assert!(cx.debug_bounds("mix-panel").is_some());
    flip(cx, "mix-only-images");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(!b.settings.mix.only_images);
        // 3 von heise, 2 von Simon: alle fünf (Vorgabe 60 Kacheln), die
        // Quellen abwechselnd.
        assert_eq!(b.articles.len(), 5);
        assert!(b.articles.iter().all(|a| a.short.is_some()), "KI-Kurztitel");
        assert_eq!(b.items.last(), Some(&Item::End), "am Ende „Jetzt abrufen“");
    });
    assert!(settings_text(dir.path()).contains("only_images = false"));

    // „Quellen abwechseln“ aus: weiter alle fünf.
    flip(cx, "mix-two-per-source");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).articles.len(), 5));
    assert!(settings_text(dir.path()).contains("two_per_source = false"));

    // Regler „Kacheln“: beim Ziehen sofort, gespeichert erst beim Loslassen.
    slide(
        &brisa,
        cx,
        |p| p.tiles.clone(),
        SliderEvent::Release(SliderValue::Single(4.)),
    );
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.settings.mix.tiles, 4);
        assert_eq!(b.articles.len(), 4);
    });
    assert!(settings_text(dir.path()).contains("tiles = 4"));
    slide(
        &brisa,
        cx,
        |p| p.tiles.clone(),
        SliderEvent::Change(SliderValue::Single(9.)),
    );
    cx.update(|_, cx| assert_eq!(brisa.read(cx).articles.len(), 5));
    assert!(
        settings_text(dir.path()).contains("tiles = 4"),
        "erst beim Loslassen"
    );
    slide(
        &brisa,
        cx,
        |p| p.tiles.clone(),
        SliderEvent::Release(SliderValue::Single(15.)),
    );

    // „Wie viel davon“: eine Kategorie auf kaum.
    let name = cx.update(|_, cx| {
        brisa.read(cx).mix_panel.as_ref().unwrap().amounts[0]
            .0
            .clone()
    });
    slide(
        &brisa,
        cx,
        |p| p.amounts[0].1.clone(),
        SliderEvent::Release(SliderValue::Single(0.)),
    );
    cx.update(|_, cx| assert_eq!(brisa.read(cx).settings.mix.amount(&name), Amount::Barely));
    assert!(settings_text(dir.path()).contains("barely"));
    // Esc schliesst die Mischung.
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("mix-panel").is_none());

    // Wand: das Wichtigste gross.
    click(cx, "view-wall");
    assert!(cx.debug_bounds("hero").is_some());
    assert!(
        cx.debug_bounds("alarm-0").is_some(),
        "Lücke: feiner roter Rahmen"
    );

    // Fokus: am Ende „Du bist durch“ mit „Jetzt abrufen“.
    click(cx, "view-focus");
    for _ in 0..8 {
        cx.simulate_keystrokes("right");
    }
    assert!(cx.update(|_, cx| brisa.read(cx).focus_done));
    assert!(cx.debug_bounds("focus-fetch").is_some());
    cx.simulate_keystrokes("left");
    assert!(
        cx.debug_bounds("focus-card-4").is_some(),
        "zurück zur letzten"
    );
}

#[gpui_kit::test]
fn leicht_dringend_und_kategorie(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let ai = Ai::with_key(brisa_core::ai::fake::Fake::inventing());
    let (brisa, cx) = top_window(dir.path(), &ai, cx);
    click(cx, "empty-fetch");
    wait_ai(&brisa, cx);

    // Leicht: Zeilen unter „Heute“, ohne Lücken, ohne Mischung.
    click(cx, "space-light");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.layout(), Layout::Light);
        assert!(!b.articles.is_empty());
        let now = brisa_core::now();
        assert!(
            b.articles
                .iter()
                .all(|a| !brisa_core::mix::alarm(a, &b.settings.ai, now))
        );
    });
    assert!(cx.debug_bounds("day-0").is_some());
    assert!(cx.debug_bounds("light-title-0").is_some());
    assert!(cx.debug_bounds("mix").is_none());
    assert!(
        cx.debug_bounds("view-wall").is_none(),
        "Leicht hat keine Ansichten"
    );
    click(cx, "light-title-0");
    assert!(cx.debug_bounds("reader").is_some(), "Leser daneben");

    // Dringend: dieselbe Wand wie „Start“, die Lücke mit rotem Rahmen
    // (stage 21). Die Testeinstellungen starten in der Liste.
    click(cx, "space-urgent");
    click(cx, "view-wall");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.layout(), Layout::Wall);
        assert_eq!(b.articles.len(), 1);
        assert_eq!(b.articles[0].title, "Exchange: Lücke wird aktiv ausgenutzt");
        assert_eq!(b.items.last(), Some(&Item::End));
    });
    assert!(cx.debug_bounds("alarm-0").is_some());

    // Eine Kategorie: alles von ihr, mit den Ansichten.
    let (id, ki) = cx.update(|_, cx| {
        let b = brisa.read(cx);
        let c = b.categories.iter().find(|c| c.name == "KI").unwrap();
        (c.id, c.id)
    });
    click(cx, selector(format!("space-cat-{id}")));
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.space(), Some(Space::Category(ki)));
        assert!(b.articles.iter().all(|a| a.category_id == ki));
    });
    assert!(cx.debug_bounds("view-wall").is_some());
    // Zurück aufs Wichtigste.
    click(cx, "space-top");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).space(), Some(Space::Top)));
}

#[gpui_kit::test]
fn raeume_englisch(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let ai = Ai::with_key(brisa_core::ai::fake::Fake::inventing());
    let (brisa, cx) = top_window(dir.path(), &ai, cx);
    i18n::pin_thread(Lang::En);
    assert_eq!(brisa_core::t!("space.top"), "Home");
    assert_eq!(brisa_core::t!("space.fresh", n = 7), "7 new – show");
    assert_eq!(brisa_core::t!("space.fetch_now"), "Fetch now");
    assert_eq!(brisa_core::t!("mix.only_images"), "Only with a picture");
    assert_eq!(
        brisa_core::tn!("space.elsewhere", 3),
        "3 more exploited vulnerabilities do not concern you"
    );
    assert_eq!(Amount::Much.label(), "a lot");
    // Drawn in English without trouble.
    click(cx, "empty-fetch");
    wait_ai(&brisa, cx);
    click(cx, "space-urgent");
    click(cx, "view-wall");
    assert!(cx.debug_bounds("tile-title-0").is_some());
    click(cx, "space-light");
    assert!(cx.debug_bounds("day-0").is_some());
    i18n::pin_thread(Lang::De);
}
