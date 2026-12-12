//! The settings dialog in small windows (stage 22): it stays inside the
//! window, „Speichern“ is always visible and clickable, only the page
//! scrolls; the privacy line opens with „mehr“.

use super::*;
use gpui_kit::{Bounds, Pixels, ScrollDelta, ScrollEvent, point, px, size};

/// The settings open in a window of `w`×`h`.
fn open_in(w: f32, h: f32, cx: &mut TestAppContext) -> (tempfile::TempDir, &mut VisualTestContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_, cx) = window(dir.path(), cx);
    cx.simulate_resize(size(px(w), px(h)));
    cx.run_until_parked();
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    (dir, cx)
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} fehlt"))
}

/// The dialog fits: the page above the buttons, the buttons in the window.
fn fits(cx: &mut VisualTestContext, h: f32) {
    let page = bounds(cx, "settings");
    let save = bounds(cx, "settings-save");
    assert!(
        page.bottom() <= save.top(),
        "Seite {page:?} überdeckt Speichern {save:?}"
    );
    assert!(
        save.bottom() <= px(h),
        "Speichern {save:?} unter dem Fenster"
    );
    assert!(page.top() >= px(0.), "Seite {page:?} über dem Fenster");
}

#[gpui_kit::test]
fn passt_in_kleine_fenster(cx: &mut TestAppContext) {
    for (w, h) in [(900., 480.), (1200., 640.), (1280., 720.), (1600., 1000.)] {
        let (_dir, cx) = open_in(w, h, cx);
        for page in [
            "allgemein",
            "radar",
            "ki",
            "kategorien",
            "weiterfragen",
            "sync",
        ] {
            click(cx, super::selector(format!("settings-tab-{page}")));
            fits(cx, h);
        }
        // Speichern schliesst den Dialog.
        click(cx, "settings-save");
        assert!(cx.debug_bounds("settings").is_none(), "{w}×{h}: offen");
    }
}

#[gpui_kit::test]
fn seite_scrollt_bis_ans_ende(cx: &mut TestAppContext) {
    let (_dir, cx) = open_in(900., 480., cx);
    let page = bounds(cx, "settings");
    // „Allgemein“: Updates zuunterst, erst nach dem Scrollen zu sehen.
    let before = bounds(cx, "settings-update-check");
    assert!(before.bottom() > page.bottom(), "{before:?} schon sichtbar");
    cx.simulate_event(ScrollEvent {
        position: page.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    let after = bounds(cx, "settings-update-check");
    assert!(after.bottom() <= page.bottom(), "{after:?} unter {page:?}");
    click(cx, "settings-update-check");
    fits(cx, 480.);
}

#[gpui_kit::test]
fn datenschutz_mit_mehr(cx: &mut TestAppContext) {
    let (_dir, cx) = open_in(1200., 640., cx);
    assert!(cx.debug_bounds("settings-privacy").is_none());
    click(cx, "settings-tab-radar");
    let short = bounds(cx, "settings-privacy");
    click(cx, "settings-privacy-more");
    let long = bounds(cx, "settings-privacy");
    assert!(long.size.height > short.size.height, "{short:?} → {long:?}");
    fits(cx, 640.);
    click(cx, "settings-privacy-more");
    click(cx, "settings-tab-weiterfragen");
    assert!(cx.debug_bounds("settings-ask-privacy").is_some());
    assert!(cx.debug_bounds("settings-privacy-more").is_none());
    click(cx, "settings-tab-sync");
    assert!(cx.debug_bounds("settings-ask-privacy").is_none());
    assert!(cx.debug_bounds("settings-sync-folder").is_some());
}

#[gpui_kit::test]
fn ohne_platz_reiter_oben(cx: &mut TestAppContext) {
    // Schmaler als die Seitenleiste braucht (nur ohne Mindestgrösse).
    let (_dir, cx) = open_in(700., 480., cx);
    let radar = bounds(cx, "settings-tab-radar");
    let general = bounds(cx, "settings-tab-allgemein");
    assert_eq!(radar.top(), general.top(), "Reiter nebeneinander");
    let page = bounds(cx, "settings");
    assert!(page.right() <= px(700.), "{page:?}");
}
