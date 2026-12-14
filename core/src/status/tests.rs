//! Tests of the status area: every adapter with real (shortened) answers,
//! detection, the light, the events and the round in the database. No
//! network.

use std::path::Path;

use super::events::{self, Before, Change};
use super::*;
use crate::db::Db;
use crate::fetch::{Fetched, Kind};
use crate::notify::Prio;

fn testdaten(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../testdaten/status")
            .join(name),
    )
    .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn answer(name: &str) -> Option<Fetched> {
    Some(Fetched {
        body: testdaten(name),
        ..Default::default()
    })
}

fn names(s: &Snapshot) -> Vec<(&str, Level)> {
    s.components
        .iter()
        .map(|c| (c.name.as_str(), c.level))
        .collect()
}

#[test]
fn statuspage_liest_komponenten_stoerung_und_wartung() {
    let s = Platform::Statuspage
        .adapter()
        .parse("https://status.claude.com", &[answer("statuspage.json")])
        .unwrap();
    assert_eq!(s.name.as_deref(), Some("Claude"));
    // Die Gruppe selbst ist keine Komponente, ihr Kind trägt ihren Namen.
    assert_eq!(s.components.len(), 4, "{:?}", names(&s));
    let konsole = s.components.iter().find(|c| c.name == "Konsole").unwrap();
    assert_eq!(konsole.group.as_deref(), Some("Plattform"));
    assert_eq!(konsole.level, Level::Maintenance);
    assert_eq!(s.components[1].level, Level::Minor);
    // Eine Störung und die laufende Wartung; die geplante kommt nicht.
    assert_eq!(s.incidents.len(), 2);
    let i = &s.incidents[0];
    assert_eq!(i.level, Level::Minor);
    assert!(!i.maintenance);
    assert!(i.update.starts_with("The issue has been identified"));
    assert!(i.url.as_deref().unwrap().starts_with("https://"));
    assert!(s.incidents[1].maintenance);
    assert_eq!(s.level(), Level::Minor);
    assert!(s.has_light);
}

#[test]
fn ruhige_seite_ist_gruen() {
    let s = Platform::Statuspage
        .adapter()
        .parse(
            "https://www.githubstatus.com",
            &[answer("statuspage-ruhig.json")],
        )
        .unwrap();
    assert_eq!(s.level(), Level::Ok);
    assert!(s.incidents.is_empty());
    assert_eq!(s.components.len(), 4);
}

#[test]
fn incident_io_mit_und_ohne_widget() {
    let base = "https://status.openai.com";
    let with = Platform::IncidentIo
        .adapter()
        .parse(
            base,
            &[
                answer("incidentio-proxy.json"),
                answer("incidentio-widget.json"),
            ],
        )
        .unwrap();
    assert!(!with.components.is_empty());
    assert!(with.components[0].group.is_some(), "Gruppen kommen mit");
    assert_eq!(with.components[0].level, Level::Minor);
    assert_eq!(with.incidents.len(), 1);
    // Das Widget weiss mehr: teilweiser Ausfall.
    assert_eq!(with.incidents[0].level, Level::Major);
    assert!(with.incidents[0].url.is_some());
    assert_eq!(with.incidents[0].components.len(), 1);
    // Widget abgeschaltet (404): die Störung aus dem Proxy.
    let without = Platform::IncidentIo
        .adapter()
        .parse(base, &[answer("incidentio-proxy.json"), None])
        .unwrap();
    assert_eq!(without.incidents.len(), 1);
    assert_eq!(without.incidents[0].level, Level::Minor);
}

#[test]
fn instatus_ordnet_stoerungen_den_komponenten_zu() {
    let s = Platform::Instatus
        .adapter()
        .parse(
            "https://instatus.instatus.com",
            &[
                answer("instatus-summary.json"),
                answer("instatus-components.json"),
            ],
        )
        .unwrap();
    assert_eq!(s.incidents.len(), 3, "zwei Störungen, eine Wartung");
    let partial = s.incidents.iter().find(|i| i.title == "partial").unwrap();
    assert_eq!(partial.level, Level::Major);
    assert!(partial.components.contains(&"Website".to_string()));
    assert!(s.incidents.iter().any(|i| i.maintenance));
    assert_eq!(s.components[0].group.as_deref(), Some("IT Dept"));
    assert_eq!(s.level(), Level::Major);
}

#[test]
fn google_nur_offene_vorfaelle() {
    let s = Platform::GoogleCloud
        .adapter()
        .parse("https://status.cloud.google.com", &[answer("google.json")])
        .unwrap();
    assert_eq!(s.incidents.len(), 1, "nur der ohne Ende");
    let i = &s.incidents[0];
    assert_eq!(i.level, Level::Major);
    assert!(
        i.url
            .as_deref()
            .unwrap()
            .starts_with("https://status.cloud.google.com/")
    );
    assert!(!i.components.is_empty());
    assert!(!i.update.contains("**") && !i.update.contains('#'));
}

#[test]
fn azure_leer_heisst_alles_gut() {
    let quiet = Platform::Azure
        .adapter()
        .parse(
            "https://azure.status.microsoft",
            &[answer("azure-ruhig.rss")],
        )
        .unwrap();
    assert_eq!(quiet.level(), Level::Ok);
    let loud = Platform::Azure
        .adapter()
        .parse("https://azure.status.microsoft", &[answer("azure.rss")])
        .unwrap();
    assert_eq!(loud.incidents.len(), 1);
    assert_eq!(loud.incidents[0].level, Level::Major);
    assert!(!loud.incidents[0].update.contains('<'), "kein Markup");
}

#[test]
fn m365_oeffentliche_seite() {
    let base = "https://status.cloud.microsoft";
    let quiet = Platform::Microsoft365
        .adapter()
        .parse(base, &[answer("m365.json")])
        .unwrap();
    assert_eq!(quiet.level(), Level::Ok);
    let loud = Platform::Microsoft365
        .adapter()
        .parse(base, &[answer("m365-stoerung.json")])
        .unwrap();
    assert_eq!(loud.level(), Level::Major);
    assert_eq!(loud.incidents[0].update, "We are investigating. More soon.");
}

#[test]
fn feed_liefert_meldungen_ohne_ampel() {
    let url = "https://status.openai.com/history.atom";
    let s = Platform::Feed
        .adapter()
        .parse(url, &[answer("verlauf.atom")])
        .unwrap();
    assert!(!s.has_light);
    assert_eq!(s.messages.len(), 3);
    assert!(s.messages.windows(2).all(|w| w[0].at >= w[1].at));
}

#[test]
fn kaputte_antwort_ist_ein_fehler() {
    let bad = Some(Fetched {
        body: b"<html>nope</html>".to_vec(),
        ..Default::default()
    });
    assert!(
        Platform::Statuspage
            .adapter()
            .parse("https://x.example", &[bad])
            .is_err()
    );
    assert!(
        Platform::Statuspage
            .adapter()
            .parse("https://x.example", &[None])
            .is_err()
    );
}

#[test]
fn plattform_aus_kopfzeilen_und_html() {
    let h = |k: &str, v: &str| vec![(k.to_string(), v.to_string())];
    assert_eq!(
        detect::from_answer(&h("x-statuspage-version", "abc"), b""),
        Some(Platform::Statuspage)
    );
    assert_eq!(
        detect::from_answer(
            &h(
                "content-security-policy",
                "connect-src status-page-1-incident-io-team.vercel.app"
            ),
            b""
        ),
        Some(Platform::IncidentIo)
    );
    for (file, want) in [
        ("seite-statuspage.html", Some(Platform::Statuspage)),
        ("seite-incidentio.html", Some(Platform::IncidentIo)),
        ("seite-instatus.html", Some(Platform::Instatus)),
        ("seite-unbekannt.html", None),
    ] {
        assert_eq!(detect::from_answer(&[], &testdaten(file)), want, "{file}");
    }
    assert_eq!(
        detect::from_answer(&[], &testdaten("verlauf.atom")),
        Some(Platform::IncidentIo),
        "<generator>incident.io"
    );
    assert_eq!(
        detect::known_host("status.cloud.google.com"),
        Some(Platform::GoogleCloud)
    );
    assert_eq!(
        detect::known_host("azure.status.microsoft"),
        Some(Platform::Azure)
    );
}

type Fake = Box<dyn Fn(&str, Kind) -> Result<Fetched, String> + Sync>;

/// A fake network: URL → test file.
fn fake(routes: &'static [(&'static str, &'static str)]) -> Fake {
    Box::new(move |url: &str, kind: Kind| {
        routes
            .iter()
            .find(|(u, _)| u.trim_end_matches('/') == url.trim_end_matches('/'))
            .map(|(_, file)| {
                // Discovery's last try asks like „Quelle hinzufügen“.
                assert!(kind == Kind::Status || kind == Kind::Check, "{url}");
                Ok(Fetched {
                    body: testdaten(file),
                    content_type: Some(
                        if file.ends_with(".html") {
                            "text/html"
                        } else {
                            "application/json"
                        }
                        .into(),
                    ),
                    ..Default::default()
                })
            })
            .unwrap_or_else(|| Err("HTTP 404".into()))
    })
}

#[test]
fn erkennen_mit_vorlage_und_unbekannter_seite() {
    // Eine Vorlage: ohne die Seite zu laden.
    let f = fake(&[(
        "https://status.claude.com/api/v2/summary.json",
        "statuspage.json",
    )]);
    let found = detect::find("status.anthropic.com", &*f).unwrap();
    assert_eq!(found.platform, Platform::Statuspage);
    assert_eq!(found.base, "https://status.claude.com");
    assert_eq!(found.name, "Claude");
    // Eine fremde Seite: Kopfzeilen sagen nichts, das HTML schon.
    let f = fake(&[
        ("https://status.firma.example", "seite-statuspage.html"),
        (
            "https://status.firma.example/api/v2/summary.json",
            "statuspage-ruhig.json",
        ),
    ]);
    let found = detect::find("https://status.firma.example", &*f).unwrap();
    assert_eq!(found.platform, Platform::Statuspage);
    assert_eq!(found.name, "GitHub", "Name der Seite");
    // instatus über das Ausprobieren.
    let f = fake(&[
        ("https://status.andere.example", "seite-unbekannt.html"),
        (
            "https://status.andere.example/summary.json",
            "instatus-summary.json",
        ),
        (
            "https://status.andere.example/v2/components.json",
            "instatus-components.json",
        ),
    ]);
    assert_eq!(
        detect::find("status.andere.example", &*f).unwrap().platform,
        Platform::Instatus
    );
    // Nichts zu finden.
    let f = fake(&[("https://blog.example", "seite-unbekannt.html")]);
    assert!(detect::find("blog.example", &*f).is_err());
    // Nie lokal.
    assert!(detect::find("http://127.0.0.1:8080", &*f).is_err());
}

#[test]
fn stufe_aus_vielen_woertern() {
    for (word, want) in [
        ("operational", Level::Ok),
        ("OPERATIONAL", Level::Ok),
        ("under_maintenance", Level::Maintenance),
        ("degraded_performance", Level::Minor),
        ("DEGRADEDPERFORMANCE", Level::Minor),
        ("partial_outage", Level::Major),
        ("major_outage", Level::Major),
        ("full_outage", Level::Major),
        ("SERVICE_OUTAGE", Level::Major),
        ("irgendwas", Level::Minor),
    ] {
        assert_eq!(Level::parse(word), want, "{word}");
    }
    assert!(Level::Major > Level::Minor && Level::Minor > Level::Maintenance);
}

fn incident(id: &str, level: Level, components: &[&str]) -> Incident {
    Incident {
        id: id.into(),
        title: format!("Vorfall {id}"),
        level,
        components: components.iter().map(|c| c.to_string()).collect(),
        ..Default::default()
    }
}

fn snap(incidents: Vec<Incident>) -> Snapshot {
    Snapshot {
        incidents,
        has_light: true,
        ..Default::default()
    }
}

#[test]
fn neu_schlimmer_behoben_und_erstes_mal_still() {
    let first = snap(vec![incident("a", Level::Minor, &["API"])]);
    assert!(events::diff(None, &first, &[]).is_empty(), "erster Blick");
    let before = Before {
        incidents: first.incidents.clone(),
        messages: Vec::new(),
    };
    let worse = snap(vec![
        incident("a", Level::Major, &["API"]),
        incident("b", Level::Minor, &["Web"]),
    ]);
    let e = events::diff(Some(&before), &worse, &[]);
    let kinds: Vec<(Change, &str)> = e.iter().map(|e| (e.change, e.id.as_str())).collect();
    assert!(kinds.contains(&(Change::Worse, "a")), "{kinds:?}");
    assert!(kinds.contains(&(Change::Opened, "b")), "{kinds:?}");
    assert_eq!(e.iter().find(|e| e.id == "a").unwrap().prio(), Prio::High);
    assert_eq!(e.iter().find(|e| e.id == "b").unwrap().prio(), Prio::Mid);
    // Besser ist kein Ereignis, verschwunden ist behoben.
    let before = Before {
        incidents: worse.incidents.clone(),
        messages: Vec::new(),
    };
    let e = events::diff(
        Some(&before),
        &snap(vec![incident("a", Level::Minor, &["API"])]),
        &[],
    );
    assert_eq!(e.len(), 1);
    assert_eq!((e[0].change, e[0].id.as_str()), (Change::Resolved, "b"));
    assert_eq!(e[0].prio(), Prio::Low);
}

#[test]
fn stumme_komponenten_melden_nichts() {
    let before = Before::default();
    let now = snap(vec![
        incident("a", Level::Major, &["Codespaces"]),
        incident("b", Level::Major, &["Codespaces", "API"]),
        incident("c", Level::Major, &[]),
    ]);
    let e = events::diff(Some(&before), &now, &["codespaces".to_string()]);
    let muted: Vec<(&str, bool)> = e.iter().map(|e| (e.id.as_str(), e.muted)).collect();
    assert_eq!(muted, [("a", true), ("b", false), ("c", false)]);
}

#[test]
fn takt_zufall_und_rueckzug() {
    // ±20 %, immer gleich für den gleichen Samen.
    for seed in 0..500 {
        let j = work::jitter(300, seed);
        assert!((240..=360).contains(&j), "{j}");
        assert_eq!(j, work::jitter(300, seed));
    }
    let spread: std::collections::HashSet<i64> = (0..100).map(|s| work::jitter(300, s)).collect();
    assert!(spread.len() > 20, "streut");
    let now = 1_000;
    assert!(work::next_ok(true, now, 1) - now <= 144);
    assert!(work::next_ok(false, now, 1) - now >= 240);
    // Retry-After wird befolgt.
    assert_eq!(
        work::next_error("HTTP 429 retry-after=600", 0, now, 1),
        now + 600
    );
    // Sonst wachsend, höchstens 30 Minuten (+20 %).
    let a = work::next_error("HTTP 503", 0, now, 7) - now;
    let b = work::next_error("HTTP 503", 3, now, 7) - now;
    let c = work::next_error("HTTP 503", 30, now, 7) - now;
    assert!(a < b && b <= c, "{a} {b} {c}");
    assert!(c <= work::MAX_BACKOFF_SECS * 6 / 5);
}

#[test]
fn runde_in_der_datenbank() {
    use std::sync::Mutex;
    let mut db = Db::open_in_memory().unwrap();
    let id = db
        .add_status_service(
            "https://status.claude.com",
            Platform::Statuspage,
            "Claude",
            1,
        )
        .unwrap();
    let file = Mutex::new("statuspage-ruhig.json");
    let fetch = |url: &str, _: Kind| -> Result<Fetched, String> {
        assert!(url.ends_with("/api/v2/summary.json"), "{url}");
        Ok(Fetched {
            body: testdaten(&file.lock().unwrap()),
            ..Default::default()
        })
    };
    // Erster Blick: still, grün.
    let r = work::step(&mut db, &fetch, 1_000, false).unwrap();
    assert_eq!((r.looked, r.failed, r.news.len()), (1, 0, 0));
    let s = db.status_service(id).unwrap().unwrap();
    assert_eq!(s.level, Some(Level::Ok));
    assert!(s.next_at.unwrap() >= 1_000 + 240);
    // Noch nicht fällig.
    assert_eq!(work::step(&mut db, &fetch, 1_010, false).unwrap().looked, 0);
    // Später: eine Störung und eine Wartung gehen auf.
    *file.lock().unwrap() = "statuspage.json";
    let r = work::step(&mut db, &fetch, 2_000, false).unwrap();
    assert_eq!(r.news.len(), 2, "{:?}", r.news);
    assert_eq!(db.status_open().unwrap().len(), 2);
    assert_eq!(db.status_history(10).unwrap().len(), 2);
    assert_eq!(db.ticker(10).unwrap().len(), 2);
    let s = db.status_service(id).unwrap().unwrap();
    assert_eq!(s.level, Some(Level::Minor));
    assert!(s.next_at.unwrap() - 2_000 <= 144, "offen: öfter");
    // Wieder ruhig: zweimal behoben.
    *file.lock().unwrap() = "statuspage-ruhig.json";
    let r = work::step(&mut db, &fetch, 3_000, true).unwrap();
    assert_eq!(r.news.len(), 2);
    assert!(db.status_open().unwrap().is_empty());
    // Stumm schalten: doppelt (gross/klein) nur einmal.
    db.set_status_muted(id, &["Claude API".to_string(), "claude api".to_string()])
        .unwrap();
    assert_eq!(db.status_service(id).unwrap().unwrap().muted.len(), 1);
    // Wieder gestört, aber stumm: im Verlauf, nicht im Ticker.
    *file.lock().unwrap() = "statuspage.json";
    let muted = db.status_service(id).unwrap().unwrap().muted;
    let stoerung = Platform::Statuspage
        .adapter()
        .parse("https://status.claude.com", &[answer("statuspage.json")])
        .unwrap();
    db.set_status_muted(id, &stoerung.incidents[0].components)
        .unwrap();
    let r = work::step(&mut db, &fetch, 4_000, true).unwrap();
    assert_eq!(r.news.len(), 1, "nur die Wartung");
    assert!(db.status_history(10).unwrap().iter().any(|h| h.event.muted));
    db.set_status_muted(id, &muted).unwrap();
}

#[test]
fn fehler_zaehlen_und_warten() {
    let mut db = Db::open_in_memory().unwrap();
    let id = db
        .add_status_service("https://status.x.example", Platform::Statuspage, "X", 1)
        .unwrap();
    let fetch =
        |_: &str, _: Kind| -> Result<Fetched, String> { Err("HTTP 429 retry-after=900".into()) };
    let r = work::step(&mut db, &fetch, 1_000, false).unwrap();
    assert_eq!(r.failed, 1);
    let s = db.status_service(id).unwrap().unwrap();
    assert_eq!(s.fails, 1);
    assert_eq!(s.next_at, Some(1_900));
    assert!(s.last_error.unwrap().contains("429"));
    // Entfernen nimmt Verlauf und Ticker mit.
    db.delete_status_service(id).unwrap();
    assert!(db.status_services().unwrap().is_empty());
}

#[test]
fn vorlagen_sind_gueltig() {
    for p in presets::PRESETS {
        assert_eq!(base_of(p.base).as_deref(), Some(p.base), "{}", p.name);
        assert_eq!(presets::by_base(p.base).map(|q| q.name), Some(p.name));
    }
    assert_eq!(
        presets::by_base("https://status.anthropic.com").map(|p| p.name),
        Some("Claude")
    );
}

#[test]
fn fremder_text_wird_gekuerzt_und_bereinigt() {
    let t = clean("<b>Hallo</b>\u{7}\n\n  Welt &amp; mehr", 100);
    assert_eq!(t, "Hallo Welt & mehr");
    let long = "a".repeat(500);
    assert!(clean(&long, 20).chars().count() <= 20);
}
