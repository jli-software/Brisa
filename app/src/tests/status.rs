//! Stage 26: the Status area. It loads only when opened; a preset is
//! added with one click (its first look stays silent); a new incident
//! comes into the ticker and – only with notifications switched on – as
//! a notification; a component can be muted; a source can be a ticker.
//! No network: the answers saved in `testdaten/status/`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use brisa_core::fetch::{Fetched, Kind};
use brisa_core::status::Level;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{click, window_with, write_settings};
use crate::status::{Notify, Tab};
use crate::view::{Brisa, FetchFn};

fn file(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../testdaten/status")
            .join(name),
    )
    .unwrap()
}

/// Claude's status page from `testdaten/status/<answer>`; every address
/// asked is written down.
fn status_fetch(answer: Arc<Mutex<&'static str>>, asked: Arc<Mutex<Vec<String>>>) -> FetchFn {
    Arc::new(move |url: &str, kind: Kind| {
        asked.lock().unwrap().push(url.to_string());
        match kind {
            Kind::Status if url == "https://status.claude.com/api/v2/summary.json" => Ok(Fetched {
                content_type: Some("application/json".into()),
                body: file(&answer.lock().unwrap()),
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
            b.health_working || b.health.as_ref().is_some_and(|h| h.adding)
        });
        if !busy {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("Status wird nicht fertig");
}

fn notes(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> Vec<brisa_core::notify::Note> {
    cx.update(|_, cx| match &brisa.read(cx).notify {
        Notify::Record(r) => r.notes.lock().unwrap().clone(),
        Notify::System => panic!("Tests benachrichtigen nie wirklich"),
    })
}

/// Opens the area and adds Claude from the presets.
fn add_claude(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) {
    click(cx, "nav-health");
    assert!(cx.debug_bounds("health").is_some());
    // Noch nichts verfolgt: gleich „Dienst hinzufügen“.
    assert!(cx.debug_bounds("health-add-page").is_some());
    click(cx, "health-preset-0");
    wait(brisa, cx);
}

#[gpui_kit::test]
fn bereich_laedt_erst_beim_oeffnen_und_nimmt_eine_vorlage(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let answer = Arc::new(Mutex::new("statuspage.json"));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), status_fetch(answer, asked.clone()), cx);
    cx.run_until_parked();
    assert!(cx.update(|_, cx| brisa.read(cx).health.is_none()));
    assert!(asked.lock().unwrap().is_empty(), "nichts gefragt");
    assert!(cx.debug_bounds("health").is_none());

    add_claude(&brisa, cx);
    let (services, level, tab, history) = cx.update(|_, cx| {
        let b = brisa.read(cx);
        let h = b.health.as_ref().unwrap();
        (h.services.len(), b.health_level, h.tab, h.history.len())
    });
    assert_eq!(services, 1);
    assert_eq!(level, Some(Level::Minor), "eine Störung offen");
    assert_eq!(tab, Tab::Overview);
    assert_eq!(history, 0, "der erste Blick meldet nichts");
    assert!(cx.debug_bounds("health-incident-0").is_some());
    assert!(cx.debug_bounds("health-service-1").is_some());
    assert!(notes(&brisa, cx).is_empty());

    // Komponenten zeigen und eine stumm schalten.
    click(cx, "health-service-1");
    assert!(cx.debug_bounds("health-components").is_some());
    click(cx, "health-mute-0");
    let muted = cx.update(|_, cx| {
        brisa.read(cx).health.as_ref().unwrap().services[0]
            .muted
            .clone()
    });
    assert_eq!(muted.len(), 1);
    // Eine Kategorie: zurück zu den Artikeln.
    click(cx, "nav-mine");
    assert!(cx.debug_bounds("health").is_none());
}

#[gpui_kit::test]
fn neue_stoerung_kommt_in_den_ticker_und_nur_eingeschaltet_als_meldung(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "\n[notify]\nenabled = true\n");
    let answer = Arc::new(Mutex::new("statuspage-ruhig.json"));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), status_fetch(answer.clone(), asked), cx);
    add_claude(&brisa, cx);
    assert_eq!(
        cx.update(|_, cx| brisa.read(cx).health_level),
        Some(Level::Ok)
    );
    // Jetzt gestört: eine Störung (mittel) und eine Wartung (niedrig).
    *answer.lock().unwrap() = "statuspage.json";
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.health_tick(true, cx)));
    wait(&brisa, cx);
    let (ticker, unseen) = cx.update(|_, cx| {
        let b = brisa.read(cx);
        (b.health.as_ref().unwrap().ticker.len(), b.ticker_unseen)
    });
    assert_eq!(ticker, 2);
    assert_eq!(unseen, 2);
    // Statusdienste ab Mittel: nur die Störung wird zur Meldung.
    let shown = notes(&brisa, cx);
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(shown[0].title.contains("Claude"), "{shown:?}");
    // Der Ticker: angeschaut, nichts mehr neu.
    click(cx, "health-ticker");
    assert!(cx.debug_bounds("health-line-0").is_some());
    assert_eq!(cx.update(|_, cx| brisa.read(cx).ticker_unseen), 0);
}

#[gpui_kit::test]
fn ausgeschaltet_bleibt_es_still(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let answer = Arc::new(Mutex::new("statuspage-ruhig.json"));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), status_fetch(answer.clone(), asked), cx);
    add_claude(&brisa, cx);
    *answer.lock().unwrap() = "statuspage.json";
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.health_tick(true, cx)));
    wait(&brisa, cx);
    assert_eq!(cx.update(|_, cx| brisa.read(cx).ticker_unseen), 2);
    assert!(notes(&brisa, cx).is_empty(), "Vorgabe: aus");
}

#[gpui_kit::test]
fn quelle_als_ticker_markieren(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let answer = Arc::new(Mutex::new("statuspage.json"));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), status_fetch(answer, asked), cx);
    let id = cx.update(|_, cx| brisa.read(cx).sources[0].id);
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.toggle_source_ticker(id, cx)));
    assert!(cx.update(|_, cx| {
        brisa
            .read(cx)
            .sources
            .iter()
            .find(|s| s.id == id)
            .unwrap()
            .ticker
    }));
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.toggle_source_ticker(id, cx)));
    assert!(!cx.update(|_, cx| {
        brisa
            .read(cx)
            .sources
            .iter()
            .find(|s| s.id == id)
            .unwrap()
            .ticker
    }));
}
