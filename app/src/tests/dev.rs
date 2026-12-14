//! Stage 27: the Entwickler area. It loads only when opened; a preset is
//! followed with one click (its first look stays silent); a Breaking
//! entry later comes into the ticker and – only with notifications on –
//! as a notification; an entry opens as a card with its link; a channel
//! can be switched off. No network: a page made up for today.

use std::sync::{Arc, Mutex};

use brisa_core::fetch::{Fetched, Kind};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{click, window_with, write_settings};
use crate::dev::Tab;
use crate::status::Notify;
use crate::view::{Brisa, FetchFn};

const PAGE: &str = "https://docs.mistral.ai/getting-started/changelog/";

/// A changelog page with entries `days` ago (date heading, then text).
fn page(entries: &[(i64, &str)]) -> String {
    let now = brisa_core::now();
    let mut out = String::from("# Changelog\n\n");
    for (days, text) in entries {
        let day = brisa_core::dev::day_of(now - days * 86_400);
        out.push_str(&format!(
            "## {}\n\nFeature\n\n{text}\n\n",
            day.format("%B %-d, %Y")
        ));
    }
    out
}

/// Mistral's changelog from `answer`; everything else is missing.
fn dev_fetch(answer: Arc<Mutex<String>>, asked: Arc<Mutex<Vec<String>>>) -> FetchFn {
    Arc::new(move |url: &str, kind: Kind| {
        asked.lock().unwrap().push(url.to_string());
        match kind {
            Kind::Changelog if url == PAGE => Ok(Fetched {
                content_type: Some("text/markdown".into()),
                body: answer.lock().unwrap().as_bytes().to_vec(),
                ..Fetched::default()
            }),
            _ => Err("HTTP 404".into()),
        }
    })
}

fn wait(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) {
    for _ in 0..600 {
        cx.run_until_parked();
        let busy = cx.update(|_, cx| {
            let b = brisa.read(cx);
            b.dev_working || b.dev.as_ref().is_some_and(|d| d.adding)
        });
        if !busy {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("Entwickler wird nicht fertig");
}

fn notes(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> Vec<brisa_core::notify::Note> {
    cx.update(|_, cx| match &brisa.read(cx).notify {
        Notify::Record(r) => r.notes.lock().unwrap().clone(),
        Notify::System => panic!("Tests benachrichtigen nie wirklich"),
    })
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// Opens the area and follows Mistral (the fourth preset).
fn follow_mistral(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) {
    click(cx, "nav-dev");
    assert!(cx.debug_bounds("dev").is_some());
    // Noch nichts gefolgt: gleich „Hersteller“.
    assert!(cx.debug_bounds("dev-vendors-page").is_some());
    click(cx, "dev-follow-3");
    wait(brisa, cx);
}

#[gpui_kit::test]
fn bereich_laedt_erst_beim_oeffnen_und_folgt_einer_vorlage(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let answer = Arc::new(Mutex::new(page(&[
        (1, "Streaming is now available for agents."),
        (3, "Fixed a typo in the docs."),
    ])));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), dev_fetch(answer, asked.clone()), cx);
    cx.run_until_parked();
    assert!(cx.update(|_, cx| brisa.read(cx).dev.is_none()));
    assert!(asked.lock().unwrap().is_empty(), "nichts gefragt");

    follow_mistral(&brisa, cx);
    let (vendors, items) = cx.update(|_, cx| {
        let d = brisa.read(cx).dev.as_ref().unwrap();
        (d.vendors.len(), d.items.len())
    });
    assert_eq!(vendors, 1);
    assert_eq!(items, 2);
    assert!(asked.lock().unwrap().iter().any(|u| u == PAGE));
    assert!(notes(&brisa, cx).is_empty(), "der erste Blick bleibt still");
    assert_eq!(cx.update(|_, cx| brisa.read(cx).ticker_unseen), 0);

    // Die Kachel und eine Karte mit dem Link zum Original.
    click(cx, "dev-changes");
    let (vendor, item) = cx.update(|_, cx| {
        let d = brisa.read(cx).dev.as_ref().unwrap();
        (d.vendors[0].id, d.items[0].id)
    });
    assert!(
        cx.debug_bounds(leak(format!("dev-tile-{vendor}")))
            .is_some()
    );
    click(cx, leak(format!("dev-big-{item}")));
    assert!(cx.debug_bounds("dev-card").is_some());
    assert!(cx.debug_bounds("dev-card-open").is_some());
    click(cx, "dev-card-close");
    assert!(cx.debug_bounds("dev-card").is_none());

    // Den Kanal abwählen: seine Einträge verschwinden.
    click(cx, "dev-vendors");
    click(cx, "dev-channel-3-changelog");
    wait(&brisa, cx);
    let (items, off) = cx.update(|_, cx| {
        let d = brisa.read(cx).dev.as_ref().unwrap();
        (
            d.items.len(),
            d.channels
                .iter()
                .find(|c| c.key == "changelog")
                .unwrap()
                .off,
        )
    });
    assert!(off);
    assert_eq!(items, 0);

    // Eine Kategorie: zurück zu den Artikeln.
    click(cx, "nav-mine");
    assert!(cx.debug_bounds("dev").is_none());
}

#[gpui_kit::test]
fn breaking_kommt_in_den_ticker_und_eingeschaltet_als_meldung(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "\n[notify]\nenabled = true\n");
    let answer = Arc::new(Mutex::new(page(&[(2, "Agents can now call tools.")])));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), dev_fetch(answer.clone(), asked), cx);
    follow_mistral(&brisa, cx);
    assert!(notes(&brisa, cx).is_empty());

    *answer.lock().unwrap() = page(&[
        (0, "The v1 agents endpoint is removed. Move to v2."),
        (0, "Fixed a typo in the docs."),
        (2, "Agents can now call tools."),
    ]);
    // Auf den Artikeln: der Punkt zählt die neue Breaking-Änderung.
    click(cx, "nav-mine");
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.dev_tick(true, cx)));
    wait(&brisa, cx);
    let shown = notes(&brisa, cx);
    // Entwickler ab Hoch: nur Breaking wird zur Meldung.
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(shown[0].body.contains("removed"), "{shown:?}");
    assert!(shown[0].tag.starts_with("dev:"));
    let (unseen, ticker) = cx.update(|_, cx| {
        let b = brisa.read(cx);
        (b.dev_unseen, b.ticker_unseen)
    });
    assert_eq!(unseen, 1);
    assert_eq!(ticker, 2, "Breaking und Nebensache im Ticker");
    // Angeschaut: der Punkt geht weg.
    click(cx, "nav-dev");
    assert_eq!(cx.update(|_, cx| brisa.read(cx).dev_unseen), 0);
    assert_eq!(
        cx.update(|_, cx| brisa.read(cx).dev.as_ref().unwrap().tab),
        Tab::Changes
    );
}
