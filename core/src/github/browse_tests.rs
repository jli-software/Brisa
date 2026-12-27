//! Tests of „Stöbern“ and „Gemerkt“ (stage 25) with a search answer saved
//! on 14.12.2026 (`testdaten/github/suche-stoebern-mcp.json`, trimmed,
//! with a fork, an archived project, adult content, a bad name and a
//! minimal entry added). Never the real network.

use std::path::Path;
use std::sync::Mutex;

use super::browse::{self, Area};
use super::*;
use crate::db::Db;
use crate::fetch::{Fetched, Kind};
use crate::marks::{Color, Item};

/// 14.12.2026, morning.
const NOW: i64 = 1_797_235_200;

fn search_answer() -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdaten/github/suche-stoebern-mcp.json"),
    )
    .unwrap()
}

fn topics(list: &[&str]) -> Vec<String> {
    list.iter().map(|t| t.to_string()).collect()
}

#[test]
fn suche_wird_gelesen_und_geprueft() {
    let found = browse::parse(&search_answer()).unwrap();
    let names: Vec<&str> = found.iter().map(|f| f.listed.name.as_str()).collect();
    assert_eq!(found.len(), 9, "{names:?}");
    assert_eq!(names[0], "BaaRai/ARTEX");
    for gone in [
        "someone/fork-of-sculta",
        "someone/old-thing",
        "someone/hot-stuff",
        "../evil",
    ] {
        assert!(!names.contains(&gone), "{gone}");
    }
    let artex = &found[0];
    assert!(artex.listed.stars > 10_000);
    assert!(artex.topics.contains(&"mcp".to_string()));
    assert_eq!(artex.license.as_deref(), Some("AGPL-3.0"));
    assert!(
        artex
            .created
            .is_some_and(|c| c > NOW - 120 * 86_400 && c < NOW)
    );
    assert!(
        artex
            .avatar
            .as_deref()
            .is_some_and(|a| a.starts_with("https://avatars.githubusercontent.com/"))
    );
    let solidcraft = found
        .iter()
        .find(|f| f.listed.name == "tangency-labs/solidcraft")
        .unwrap();
    assert_eq!(
        solidcraft.website.as_deref(),
        Some("https://solidcraft.io/")
    );
    // Leer, ohne Lizenz, fremdes Bild: nichts davon kommt durch.
    let minimal = found
        .iter()
        .find(|f| f.listed.name == "plain/minimal")
        .unwrap();
    assert_eq!(minimal.listed.description, "");
    assert_eq!(minimal.license.as_deref(), Some("Other"));
    assert_eq!(minimal.avatar, None);
    assert_eq!(minimal.website, None);
    assert!(browse::parse(b"kein json").is_err());
}

#[test]
fn suche_fragt_frische_beliebte_projekte() {
    let url = browse::url("mcp", NOW);
    assert!(url.starts_with("https://api.github.com/search/repositories?q=topic:mcp+"));
    // 90 Tage zurück, mindestens 100 Sterne, die meisten Sterne zuerst.
    assert!(url.contains("created:%3E2026-09-15"), "{url}");
    assert!(url.contains("stars:%3E%3D100"), "{url}");
    assert!(url.contains("sort=stars") && url.contains("per_page=100"));
    // Jeder Bereich hat Suchen; die erste Runde deckt alle Bereiche ab.
    let first: Vec<Area> = browse::QUERIES[..6].iter().map(|(a, _)| *a).collect();
    for area in Area::ALL {
        assert!(first.contains(&area), "{area:?}");
        assert_eq!(Area::from_key(area.key()), Some(area));
        assert!(!area.label().is_empty());
    }
}

#[test]
fn bereich_aus_themen_sonst_beschreibung() {
    let of = |t: &[&str], d: &str| browse::area_of(&topics(t), d, "o/r");
    // Mehr passende Themen gewinnen.
    assert_eq!(
        of(&["ai-agents", "autonomous-agents", "mcp", "llm"], ""),
        Some(Area::Agents)
    );
    assert_eq!(
        of(&["llm", "mcp", "self-hosted", "docker-compose"], ""),
        Some(Area::SelfHosted)
    );
    // Gleich viele: das Speziellere (Skills vor Agenten vor …).
    assert_eq!(of(&["mcp", "ai-agents"], ""), Some(Area::Skills));
    assert_eq!(of(&["cli", "llm"], ""), Some(Area::Tools));
    assert_eq!(of(&["tauri", "cli"], ""), Some(Area::Apps));
    assert_eq!(of(&["MCP"], ""), Some(Area::Skills), "gross geschrieben");
    // Ohne Themen: Wörter der Beschreibung.
    assert_eq!(
        of(&[], "A server for the Model Context Protocol"),
        Some(Area::Skills)
    );
    assert_eq!(
        of(&[], "Your photos, self-hosted and private"),
        Some(Area::SelfHosted)
    );
    assert_eq!(of(&[], "A fast terminal file manager"), Some(Area::Tools));
    assert_eq!(of(&["rust"], "Notes for everyone"), None, "unklar: KI");
    // Keine Teilwörter: „cliché“ ist kein CLI, „appetite“ keine App.
    assert_eq!(of(&[], "A cliché with appetite"), None);
}

#[test]
fn mischen_fest_mit_samen_beliebte_eher_vorne() {
    let items: Vec<(String, u64)> = (1..=60).map(|i| (format!("o/p{i}"), i * 1_000)).collect();
    let mix = |items: Vec<(String, u64)>, seed| {
        browse::mix(items, |p| p.0.as_str(), |p| browse::weight(p.1), seed)
    };
    let a = mix(items.clone(), 7);
    let b = mix(items.clone(), 7);
    let c = mix(items.clone(), 8);
    assert_eq!(a, b, "gleicher Samen, gleiche Reihe");
    assert_ne!(a, c, "neu mischen gibt eine andere Reihe");
    let mut sorted = a.clone();
    sorted.sort_by_key(|p| p.1);
    assert_eq!(sorted, items, "nichts verloren, nichts doppelt");
    // Ein neues Projekt schiebt sich ein, die anderen bleiben in ihrer Reihe.
    let mut more = items.clone();
    more.push(("neu/dazu".into(), 5_000));
    let with: Vec<(String, u64)> = mix(more, 7)
        .into_iter()
        .filter(|p| p.0 != "neu/dazu")
        .collect();
    assert_eq!(with, a);
    // Über viele Samen stehen die grossen im Schnitt weiter vorne.
    let (mut big, mut small) = (0usize, 0usize);
    for seed in 0..200 {
        let mixed = mix(items.clone(), seed);
        big += mixed.iter().position(|p| p.1 == 60_000).unwrap();
        small += mixed.iter().position(|p| p.1 == 1_000).unwrap();
    }
    assert!(big < small, "{big} < {small}");
    assert!(browse::weight(100) >= 1.0 && browse::weight(300_000) > browse::weight(1_000));
}

#[test]
fn fund_speichern_mit_avatar_bereich_und_grenze() {
    let mut db = Db::open_in_memory().unwrap();
    let found = browse::parse(&search_answer()).unwrap();
    db.gh_store_found("mcp", Area::Skills, &found, NOW).unwrap();
    let list = db.gh_browse_list().unwrap();
    assert_eq!(list.len(), found.len());
    assert!(list.windows(2).all(|w| w[0].stars >= w[1].stars));
    let artex = list.iter().find(|r| r.name == "BaaRai/ARTEX").unwrap();
    assert_eq!(artex.area, Some(Area::Agents), "Themen vor dem Hinweis");
    assert_eq!(
        artex.picture.as_ref().map(|p| p.1),
        Some(PictureKind::Avatar)
    );
    assert!(artex.topics.contains(&"mcp".to_string()));
    let minimal = list.iter().find(|r| r.name == "plain/minimal").unwrap();
    assert_eq!(
        minimal.area,
        Some(Area::Skills),
        "unklar: der Hinweis der Suche"
    );
    assert_eq!(minimal.picture, None);
    // Die KI ändert den Bereich nur, wo der Code keinen fand.
    db.gh_store_repo_ai("BaaRai/ARTEX", "x", "y", Some(Area::Apps))
        .unwrap();
    assert_eq!(
        db.gh_repo("BaaRai/ARTEX").unwrap().unwrap().area,
        Some(Area::Agents)
    );
    db.gh_ensure_repo("neu/unklar").unwrap();
    db.gh_store_repo_ai("neu/unklar", "x", "y", Some(Area::Apps))
        .unwrap();
    assert_eq!(
        db.gh_repo("neu/unklar").unwrap().unwrap().area,
        Some(Area::Apps)
    );

    // Mehr als PER_AREA in einem Bereich: die mit den meisten Sternen bleiben.
    let many: Vec<browse::Found> = (0..browse::PER_AREA + 5)
        .map(|i| browse::Found {
            listed: Listed {
                name: format!("viele/p{i}"),
                stars: 200 + i as u64,
                ..Listed::default()
            },
            topics: topics(&["tui"]),
            ..browse::Found::default()
        })
        .collect();
    db.gh_store_found("tui", Area::Tools, &many, NOW + 60)
        .unwrap();
    let tools: Vec<_> = db
        .gh_browse_list()
        .unwrap()
        .into_iter()
        .filter(|r| r.area == Some(Area::Tools))
        .collect();
    assert_eq!(tools.len(), browse::PER_AREA);
    assert!(
        !tools.iter().any(|r| r.name == "viele/p0"),
        "die kleinsten gehen"
    );
    // Was lange keine Suche mehr fand, geht.
    db.gh_store_found("mcp", Area::Skills, &[], NOW + browse::FORGET_AFTER + 120)
        .unwrap();
    assert!(
        db.gh_browse_list()
            .unwrap()
            .iter()
            .all(|r| r.name.starts_with("viele/"))
    );
    assert!(
        db.gh_repo("BaaRai/ARTEX").unwrap().is_some(),
        "das Projekt bleibt bekannt"
    );
}

#[test]
fn suchen_mit_abstand_und_eigener_pause() {
    let mut db = Db::open_in_memory().unwrap();
    let asked: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let limited = Mutex::new(false);
    let net = |url: &str, kind: Kind| -> Result<Fetched, String> {
        asked.lock().unwrap().push(url.to_string());
        assert_eq!(kind, Kind::Github);
        if *limited.lock().unwrap() {
            return Err("HTTP 403 reset=1797240000".into());
        }
        Ok(Fetched {
            body: search_answer(),
            content_type: Some("application/json".into()),
            ..Fetched::default()
        })
    };
    // Die erste Suche: der bevorzugte Bereich zuerst.
    let r = work::browse_step(&mut db, &net, NOW, Some(Area::Apps), browse::SEARCH_GAP).unwrap();
    assert!(r.changed && r.more);
    assert_eq!(r.wait_until, Some(NOW + browse::SEARCH_GAP));
    assert!(asked.lock().unwrap()[0].contains("topic:desktop-app+"));
    // Zu früh: nichts gefragt, nur „warte bis“.
    let r = work::browse_step(&mut db, &net, NOW + 3, None, browse::SEARCH_GAP).unwrap();
    assert!(!r.changed && r.more);
    assert_eq!(r.wait_until, Some(NOW + browse::SEARCH_GAP));
    assert_eq!(asked.lock().unwrap().len(), 1);
    // Danach die Reihe von QUERIES.
    let r = work::browse_step(&mut db, &net, NOW + 7, None, browse::SEARCH_GAP).unwrap();
    assert!(r.changed);
    assert!(asked.lock().unwrap()[1].contains("topic:ai-agents+"));
    // „Zu viele“: nur die Suche wartet, die allgemeine Pause bleibt frei.
    *limited.lock().unwrap() = true;
    let r = work::browse_step(&mut db, &net, NOW + 14, None, browse::SEARCH_GAP).unwrap();
    assert_eq!(r.search_paused_until, Some(1_797_240_000));
    assert_eq!(db.gh_paused_until().unwrap(), None);
    *limited.lock().unwrap() = false;
    let r = work::browse_step(&mut db, &net, NOW + 60, None, browse::SEARCH_GAP).unwrap();
    assert_eq!(r.search_paused_until, Some(1_797_240_000));
    assert_eq!(asked.lock().unwrap().len(), 3);
    // Nach der Pause alle Themen der Reihe nach, dann ist für 12 h Ruhe.
    let mut at = 1_797_240_000;
    let mut rounds = 0;
    loop {
        let r = work::browse_step(&mut db, &net, at, None, browse::SEARCH_GAP).unwrap();
        rounds += 1;
        assert!(rounds < 40);
        if !r.more {
            break;
        }
        at = r.wait_until.unwrap_or(at + browse::SEARCH_GAP);
    }
    let searches = asked
        .lock()
        .unwrap()
        .iter()
        .filter(|u| u.contains("/search/"))
        .count();
    assert_eq!(
        searches,
        browse::QUERIES.len() + 1,
        "eine nach der Pause nochmals"
    );
    let r = work::browse_step(&mut db, &net, at + 3_600, None, browse::SEARCH_GAP).unwrap();
    assert!(!r.more && !r.changed);
}

fn red(db: &mut Db, name: &str, on: bool, at: i64) {
    db.set_color(&Item::Repo(name.into()), Color::Red, on, at)
        .unwrap();
}

fn red_names(db: &Db) -> Vec<String> {
    db.gh_colored(Color::Red)
        .unwrap()
        .into_iter()
        .map(|(r, _)| r.name)
        .collect()
}

#[test]
fn farbige_bleiben_und_bekommen_details() {
    let mut db = Db::open_in_memory().unwrap();
    let found = browse::parse(&search_answer()).unwrap();
    db.gh_store_found("mcp", Area::Skills, &found, NOW).unwrap();
    red(&mut db, "BaaRai/ARTEX", true, NOW);
    red(&mut db, "ganz/neu", true, NOW + 1);
    // Gross/klein egal: das bekannte Projekt.
    red(&mut db, "baarai/artex", true, NOW + 2);
    let mut names = red_names(&db);
    names.sort();
    assert_eq!(names, ["BaaRai/ARTEX".to_string(), "ganz/neu".to_string()]);
    let wall = db.colored(Color::Red).unwrap();
    assert!(
        matches!(&wall[0], crate::marks::Colored::Repo(r) if r.name == "BaaRai/ARTEX"),
        "die neueste Markierung zuerst"
    );
    assert!(
        db.gh_browse_list()
            .unwrap()
            .iter()
            .any(|r| r.name == "BaaRai/ARTEX" && r.colors.contains(Color::Red))
    );
    // Aus allen Listen gefallen: farbig bleibt es, mit Details.
    db.gh_drop_from_lists("BaaRai/ARTEX").unwrap();
    db.gh_store_found("mcp", Area::Skills, &[], NOW + browse::FORGET_AFTER + 60)
        .unwrap();
    assert!(db.gh_browse_list().unwrap().is_empty());
    assert_eq!(red_names(&db).len(), 2);
    let jobs = db
        .gh_detail_jobs(NOW, rate::PAGE_EVERY, rate::ASSETS_EVERY, 50, None)
        .unwrap();
    let artex = jobs.iter().find(|j| j.name == "BaaRai/ARTEX").unwrap();
    assert!(artex.page && artex.assets, "Farbige mit Downloads");
    assert!(jobs.iter().any(|j| j.name == "ganz/neu"));
    red(&mut db, "ganz/neu", false, NOW + 3);
    assert_eq!(red_names(&db), ["BaaRai/ARTEX".to_string()]);
    assert!(db.gh_repo("ganz/neu").unwrap().is_some());
}

#[test]
fn stoebern_braucht_nur_die_seite_der_gewaehlte_bereich_zuerst() {
    let mut db = Db::open_in_memory().unwrap();
    let found = browse::parse(&search_answer()).unwrap();
    db.gh_store_found("mcp", Area::Skills, &found, NOW).unwrap();
    let jobs = db
        .gh_detail_jobs(NOW, rate::PAGE_EVERY, rate::ASSETS_EVERY, 50, None)
        .unwrap();
    assert_eq!(jobs.len(), found.len());
    assert!(jobs.iter().all(|j| j.page && !j.assets), "{jobs:?}");
    let jobs = db
        .gh_detail_jobs(
            NOW,
            rate::PAGE_EVERY,
            rate::ASSETS_EVERY,
            3,
            Some(Area::SelfHosted),
        )
        .unwrap();
    assert_eq!(jobs[0].name, "KKKKhazix/AIHOT", "{jobs:?}");
    // Bilder und KI auch für Gefundene.
    assert!(!db.gh_picture_jobs(50).unwrap().is_empty());
    assert_eq!(db.gh_repo_ai_jobs(50).unwrap().len(), found.len());
}

#[test]
fn seite_bestimmt_den_bereich_neu() {
    let mut db = Db::open_in_memory().unwrap();
    red(&mut db, "a/b", true, NOW);
    assert_eq!(db.gh_repo("a/b").unwrap().unwrap().area, None);
    let about = page::About {
        description: "Run your own photo library".into(),
        topics: topics(&["self-hosted", "photos"]),
        ..page::About::default()
    };
    db.gh_store_about("a/b", &about, NOW).unwrap();
    assert_eq!(
        db.gh_repo("a/b").unwrap().unwrap().area,
        Some(Area::SelfHosted)
    );
}

#[test]
fn migration_von_schema_12() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("brisa.db");
    {
        let mut db = Db::open(&path).unwrap();
        db.gh_follow("zed-industries/zed", Level::Major, NOW)
            .unwrap();
    }
    {
        // Zurück auf 12, wie eine Datenbank von 0.18.0.
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "DROP TABLE gh_browse; DROP TABLE gh_browse_state; DROP TABLE gh_browse_pause;
             DROP TABLE gh_saved; ALTER TABLE gh_repos DROP COLUMN area;
             ALTER TABLE gh_repos DROP COLUMN ai_area;",
        )
        .unwrap();
        conn.execute_batch(crate::db::UNDO_18).unwrap();
        conn.execute_batch(crate::db::UNDO_16).unwrap();
        conn.execute_batch(crate::db::UNDO_15).unwrap();
        conn.execute_batch(crate::db::UNDO_14).unwrap();
        conn.execute_batch("PRAGMA user_version = 12;").unwrap();
    }
    let mut db = Db::open(&path).unwrap();
    assert_eq!(db.gh_follows().unwrap().len(), 1);
    red(&mut db, "zed-industries/zed", true, NOW);
    let zed = db.gh_repo("zed-industries/zed").unwrap().unwrap();
    assert!(
        zed.colors.contains(Color::Red) && zed.followed == Some(Level::Major) && zed.area.is_none()
    );
}
