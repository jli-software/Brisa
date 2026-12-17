//! The start view of stage 9 (without bands since stage 18): wall with the
//! rail, bundles, j/k over bundles, Enter opens one, priority per source,
//! the focus, English.
//! No network: a fake serves a flood of one source.

use std::sync::Arc;

use brisa_core::db::Db;
use brisa_core::fetch::{Fetched, Kind};
use brisa_core::i18n::{self, Lang};
use brisa_core::settings::StartView;
use brisa_core::sources::Priority;
use brisa_core::start::Entry;
use gpui_kit::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

use super::{click, refresh, selector, window_with};
use crate::view::{Brisa, FetchFn};

/// heise Security with eight undated items (all „Gerade eben“), Simon
/// Willison with one; everything else 404.
pub(super) fn flood_fetch() -> FetchFn {
    Arc::new(move |url: &str, _kind: Kind| {
        let items = |n: usize, name: &str| -> String {
            (0..n)
                .map(|i| {
                    format!(
                        "<item><title>{name} Meldung {i}</title>\
                         <link>https://{name}.example/{i}</link>\
                         <guid>{name}-{i}</guid>\
                         <description>Erster Satz zu Meldung {i}. Mehr Text.</description></item>"
                    )
                })
                .collect()
        };
        let feed = |body: String| {
            Ok(Fetched {
                content_type: Some("application/rss+xml".into()),
                body: format!(
                    "<?xml version=\"1.0\"?><rss version=\"2.0\"><channel><title>T</title>{body}</channel></rss>"
                )
                .into_bytes(),
                not_modified: false,
                final_url: None,
                ..Default::default()
            })
        };
        if url.contains("heise.de/security") {
            feed(items(8, "heise"))
        } else if url.contains("simonwillison") {
            feed(items(1, "simon"))
        } else {
            Err("HTTP 404".into())
        }
    })
}

/// A window as after the update to 0.10: wall and rail (no `[view]`).
pub(super) fn wall_window<'a>(
    dir: &std::path::Path,
    cx: &'a mut TestAppContext,
) -> (Entity<Brisa>, &'a mut VisualTestContext) {
    std::fs::write(
        dir.join("settings.toml"),
        "[feeds]\nkeep_days = 0\nfirst_read_days = 0\n",
    )
    .unwrap();
    let (brisa, cx) = window_with(dir, flood_fetch(), cx);
    refresh(&brisa, cx);
    (brisa, cx)
}

fn heise(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> i64 {
    cx.update(|_, cx| {
        brisa
            .read(cx)
            .sources
            .iter()
            .find(|s| s.title == "heise Security")
            .unwrap()
            .id
    })
}

/// The bundles as (source, hidden, open).
fn bundles(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> Vec<(i64, usize, bool)> {
    cx.update(|_, cx| {
        brisa
            .read(cx)
            .entries
            .iter()
            .filter_map(|e| match e {
                Entry::Bundle(b) => Some((b.source_id, b.rows.len(), b.open)),
                _ => None,
            })
            .collect()
    })
}

#[gpui_kit::test]
fn wand_mit_leiste_und_seitenleiste_zum_hereinholen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = wall_window(dir.path(), cx);
    cx.update(|_, cx| assert_eq!(brisa.read(cx).view_mode, StartView::Wall));
    assert!(cx.debug_bounds("rail").is_some(), "schmale Leiste");
    assert!(cx.debug_bounds("hide-sidebar").is_none());
    assert!(cx.debug_bounds("spaces").is_some(), "Knopfreihe");
    assert!(cx.debug_bounds("article-0").is_some(), "Kachel");
    assert!(cx.debug_bounds("reader").is_none(), "Wand ohne Leser");
    // Klick auf eine Kachel: die Karte kommt über die Wand (Etappe 19),
    // Esc schliesst sie.
    click(cx, "article-0");
    assert!(cx.debug_bounds("card").is_some());
    assert!(cx.debug_bounds("reader").is_none(), "kein Leser daneben");
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("card").is_none());
    // Seitenleiste herein und wieder hinaus; bleibt auf dem Gerät.
    click(cx, "show-sidebar");
    assert!(cx.debug_bounds("hide-sidebar").is_some());
    assert!(cx.debug_bounds("rail").is_none());
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("sidebar = true"), "{text}");
    click(cx, "hide-sidebar");
    assert!(cx.debug_bounds("rail").is_some());
    // Umschalten auf die Liste: Karten mit Kernsatz, Leser daneben.
    click(cx, "view-list");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).view_mode, StartView::List));
    assert!(cx.debug_bounds("gist-0").is_some(), "Satz auf der Karte");
    assert!(cx.debug_bounds("reader").is_some());
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("start = \"list\""), "{text}");
}

#[gpui_kit::test]
fn buendel_jk_und_enter(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = wall_window(dir.path(), cx);
    let heise = heise(&brisa, cx);
    // Acht von heise: drei gezeigt, fünf gebündelt.
    assert_eq!(bundles(&brisa, cx), [(heise, 5, false)]);
    let bundle = selector(format!("bundle-{heise}"));
    assert!(cx.debug_bounds(bundle).is_some());
    // j über die Kacheln bis aufs Bündel; Enter öffnet es.
    let heise_rows = |brisa: &Entity<Brisa>, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let b = brisa.read(cx);
            b.entries
                .iter()
                .take_while(|e| !matches!(e, Entry::Bundle(_)))
                .filter(|e| matches!(e, Entry::Article { row, .. } if b.articles[*row].source_id == heise))
                .count()
        })
    };
    assert_eq!(heise_rows(&brisa, cx), 3);
    for _ in 0..8 {
        cx.simulate_keystrokes("j");
        if cx.update(|_, cx| brisa.read(cx).bundle_cursor.is_some()) {
            break;
        }
    }
    cx.update(|_, cx| {
        assert_eq!(
            brisa.read(cx).bundle_cursor,
            Some(heise),
            "j steht auf dem Bündel"
        )
    });
    cx.simulate_keystrokes("enter");
    assert_eq!(bundles(&brisa, cx), [(heise, 5, true)]);
    // Weiter mit j: das erste Gebündelte öffnet sich.
    cx.simulate_keystrokes("j");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(b.bundle_cursor.is_none());
        let current = b.current.as_ref().unwrap();
        assert_eq!(current.source_id, heise);
    });
    // k zurück aufs Bündel, Enter klappt es wieder zu.
    cx.simulate_keystrokes("k");
    cx.simulate_keystrokes("enter");
    assert_eq!(bundles(&brisa, cx), [(heise, 5, false)]);
    // Klick aufs Bündel öffnet es ebenso.
    click(cx, bundle);
    assert_eq!(bundles(&brisa, cx), [(heise, 5, true)]);
}

#[gpui_kit::test]
fn prio_per_rechtsklick_und_palette(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = wall_window(dir.path(), cx);
    let heise = heise(&brisa, cx);
    // Rechtsklick auf eine Kachel öffnet das Menü (ohne Absturz), Esc zu.
    let tile = cx.debug_bounds("article-0").unwrap();
    cx.simulate_mouse_down(tile.center(), MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(tile.center(), MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    // Das Menü ruft dies auf: Hoch zeigt alles, als wichtig.
    cx.update(|_, cx| {
        brisa.update(cx, |b, cx| {
            let menu_has = b.priority_of(heise);
            assert_eq!(menu_has, Priority::Normal, "Häkchen bei Normal");
            b.set_priority(heise, Priority::High, cx);
        })
    });
    cx.run_until_parked();
    assert!(bundles(&brisa, cx).is_empty(), "Prio hoch: nie gebündelt");
    let db = Db::open(&dir.path().join("brisa.db")).unwrap();
    let source = db.sources().unwrap().into_iter().find(|s| s.id == heise);
    assert_eq!(source.unwrap().priority, Priority::High);
    cx.update(|_, cx| {
        let status = brisa.read(cx).status.to_string();
        assert!(status.contains("Prio Hoch"), "{status}");
    });
    // Tief: nur noch eine.
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.set_priority(heise, Priority::Low, cx)));
    cx.run_until_parked();
    assert_eq!(bundles(&brisa, cx), [(heise, 7, false)]);
    // Die Palette kennt die Prio der offenen Quelle.
    click(cx, "article-0");
    let source = cx.update(|_, cx| brisa.read(cx).current.as_ref().unwrap().source_id);
    let prio = cx.update(|_, cx| brisa.read(cx).priority_of(source));
    let all = crate::palette::items(None, Some(prio));
    assert!(
        all.iter()
            .any(|i| i.run == crate::palette::Run::Priority(Priority::High))
    );
}

#[gpui_kit::test]
fn fokus_blaettert_einzeln(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = wall_window(dir.path(), cx);
    click(cx, "view-focus");
    cx.run_until_parked();
    assert!(cx.debug_bounds("focus").is_some());
    assert!(cx.debug_bounds("focus-progress").is_some());
    assert!(cx.debug_bounds("reader").is_none(), "Fokus ohne Leser");
    let first = cx.update(|_, cx| brisa.read(cx).selected);
    assert_eq!(first, Some(0), "der erste ist offen");
    assert!(cx.debug_bounds("focus-card-0").is_some());
    cx.simulate_keystrokes("right");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).selected, Some(1)));
    assert!(cx.debug_bounds("focus-card-1").is_some());
    cx.simulate_keystrokes("left");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).selected, Some(0)));
    // „Ganz lesen“: der Leser kommt daneben.
    click(cx, "read-full");
    assert!(cx.debug_bounds("reader").is_some());
    click(cx, "close-reader");
    assert!(cx.debug_bounds("reader").is_none());
}

#[gpui_kit::test]
fn startansicht_englisch(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = wall_window(dir.path(), cx);
    let heise = heise(&brisa, cx);
    i18n::pin_thread(Lang::En);
    assert_eq!(brisa_core::t!("space.urgent"), "Urgent");
    assert_eq!(StartView::Focus.label(), "Focus");
    assert_eq!(Priority::Low.label(), "Low");
    assert_eq!(
        brisa_core::tn!("bundle.more", 5, source = "heise Security"),
        "+5 more from heise Security"
    );
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.set_priority(heise, Priority::High, cx)));
    cx.update(|_, cx| {
        let status = brisa.read(cx).status.to_string();
        assert_eq!(status, "heise Security: priority High");
    });
    // Drawn in English without trouble.
    cx.run_until_parked();
    assert!(cx.debug_bounds("space-light").is_some());
    i18n::pin_thread(Lang::De);
}

/// The rail: „Start“ next to „Betrifft mich“, and a waiting update shows
/// as a button that restarts (the wide sidebar has the same with text).
#[gpui_kit::test]
fn leiste_mit_start_und_neustart(cx: &mut TestAppContext) {
    use brisa_core::mix::Space;
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = wall_window(dir.path(), cx);
    click(cx, "nav-mine");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).space(), None));
    click(cx, "nav-top");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).space(), Some(Space::Top)));

    assert!(cx.debug_bounds("rail-restart").is_none(), "kein Update");
    cx.update(|_, cx| {
        brisa.update(cx, |b, cx| {
            b.update.installed = Some("0.4.1".into());
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("rail-restart").is_some());
}
