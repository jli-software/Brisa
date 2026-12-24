//! Stage 24: the GitHub area. It loads only when opened (no request
//! before), shows the trending projects as a wall, a project as a card
//! with „Auf GitHub“ and „Folgen“; followed projects bring their
//! important versions to „Folgen“; a pasted project address offers to
//! follow; the settings page lists the followed projects. No network:
//! the pages saved in `testdaten/github/`.

use std::path::Path;
use std::sync::{Arc, Mutex};

use brisa_core::fetch::{Fetched, Kind};
use brisa_core::github::Level;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{click, primary, window_with, write_settings};
use crate::view::{Brisa, FetchFn};

const ZED: &str = "zed-industries/zed";

fn file(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../testdaten/github")
            .join(name),
    )
    .unwrap()
}

/// Zed's releases, moved so that the newest is from yesterday: only those of
/// the last days start as unread.
fn zed_releases() -> Vec<u8> {
    let text = String::from_utf8(file("releases-zed.atom")).unwrap();
    let date = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap();
    let mut parts = text.split("<updated>");
    let mut moved = parts.next().unwrap().to_string();
    let mut by = None;
    for part in parts {
        let (at, rest) = part.split_once('<').unwrap();
        let by = *by
            .get_or_insert_with(|| chrono::Utc::now().timestamp() - 86_400 - date(at).timestamp());
        let at = date(at) + chrono::TimeDelta::seconds(by);
        moved += &format!("<updated>{}<{rest}", at.to_rfc3339());
    }
    moved.into_bytes()
}

fn ok(body: Vec<u8>, content_type: &str) -> Result<Fetched, String> {
    Ok(Fetched {
        content_type: Some(content_type.into()),
        body,
        ..Fetched::default()
    })
}

/// GitHub from `testdaten/github/` (Zed in full, the rest only its list
/// entry); every address asked is written down.
pub(super) fn github_fetch(asked: Arc<Mutex<Vec<String>>>) -> FetchFn {
    Arc::new(move |url: &str, kind: Kind| {
        asked.lock().unwrap().push(url.to_string());
        let zed = format!("https://github.com/{ZED}");
        match kind {
            Kind::Github if url == "https://github.com/trending?since=weekly" => {
                ok(file("trending-weekly.html"), "text/html")
            }
            // „Stöbern“ (stage 25): every topic the same saved answer.
            Kind::Github
                if url.starts_with("https://api.github.com/search/repositories?q=topic:") =>
            {
                ok(file("suche-stoebern-mcp.json"), "application/json")
            }
            Kind::Github if url == zed => ok(file("seite-zed.html"), "text/html"),
            Kind::Github | Kind::Feed if url == format!("{zed}/releases.atom") => {
                ok(zed_releases(), "application/atom+xml")
            }
            Kind::Github if url.starts_with(&format!("{zed}/releases/expanded_assets/")) => {
                ok(file("assets-zed.html"), "text/html")
            }
            Kind::Image => ok(
                std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdaten/bild.png"))
                    .unwrap(),
                "image/png",
            ),
            _ => Err("HTTP 404".into()),
        }
    })
}

/// Until the area and the check of followed projects are done.
pub(super) fn wait_github(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) {
    for _ in 0..600 {
        cx.run_until_parked();
        let busy = cx.update(|_, cx| {
            let b = brisa.read(cx);
            b.github_checking || b.github.as_ref().is_some_and(|g| g.working)
        });
        if !busy {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("GitHub wird nicht fertig");
}

pub(super) fn follows(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> Vec<(String, Level)> {
    cx.update(|_, cx| {
        brisa
            .read(cx)
            .github_follows()
            .into_iter()
            .map(|f| (f.name, f.level))
            .collect()
    })
}

#[gpui_kit::test]
fn bereich_laedt_erst_beim_oeffnen_und_zeigt_die_wand(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "\n[github]\nonly_software = false\n");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), github_fetch(asked.clone()), cx);
    cx.run_until_parked();
    // Start: nichts von GitHub geladen, nichts gefragt.
    assert!(cx.update(|_, cx| brisa.read(cx).github.is_none()));
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .all(|u| !u.contains("github.com"))
    );
    assert!(cx.debug_bounds("nav-github").is_some());
    assert!(cx.debug_bounds("github").is_none());

    click(cx, "nav-github");
    wait_github(&brisa, cx);
    assert!(cx.debug_bounds("github").is_some());
    assert!(cx.debug_bounds("github-top").is_some());
    assert!(cx.debug_bounds("github-period-weekly").is_some());
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .any(|u| u == "https://github.com/trending?since=weekly")
    );
    // Die Wand: die fünf Projekte der Woche in ihrer Reihenfolge.
    let names: Vec<String> = cx.update(|_, cx| {
        brisa
            .read(cx)
            .github
            .as_ref()
            .unwrap()
            .repos
            .iter()
            .map(|r| r.name.clone())
            .collect()
    });
    assert_eq!(names.len(), 5, "{names:?}");
    assert_eq!(names[0], "magnitudedev/magnitude");
    assert!(cx.debug_bounds("github-tile-0").is_some());

    // Karte mit „Auf GitHub“ und „Folgen“; Folgen = wichtige Versionen.
    click(cx, "github-tile-0");
    assert!(cx.debug_bounds("github-card").is_some());
    assert!(cx.debug_bounds("github-card-open").is_some());
    click(cx, "github-card-follow");
    wait_github(&brisa, cx);
    assert_eq!(
        follows(&brisa, cx),
        [("magnitudedev/magnitude".to_string(), Level::Important)]
    );
    // Gefolgt: die Stufe lässt sich in der Karte ändern.
    click(cx, "github-card-level-major");
    assert_eq!(follows(&brisa, cx)[0].1, Level::Major);
    // Esc schliesst die Karte, die Wand bleibt.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("github-card").is_none());
    assert!(cx.debug_bounds("github").is_some());

    // „Nur Software“: Projekte ohne Downloads fallen weg.
    click(cx, "github-only-software");
    let shown = cx.update(|_, cx| brisa.read(cx).github.as_ref().unwrap().repos.len());
    assert!(shown < 5, "{shown}");
    // Eine Kategorie: zurück zu den Artikeln.
    click(cx, "nav-mine");
    assert!(cx.debug_bounds("github").is_none());
}

#[gpui_kit::test]
fn folgen_zeigt_wichtige_versionen_und_markiert_gelesen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), github_fetch(asked), cx);
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.github_follow(ZED, Level::Important, cx)));
    wait_github(&brisa, cx);
    let unread = cx.update(|_, cx| brisa.read(cx).github_unread);
    assert!(unread > 0, "neue Versionen von Zed");
    click(cx, "nav-github");
    wait_github(&brisa, cx);
    click(cx, "github-follow");
    assert!(cx.debug_bounds("github-follow-wall").is_some());
    let (tags, series) = cx.update(|_, cx| {
        let g = brisa.read(cx).github.as_ref().unwrap();
        (
            g.releases.iter().map(|r| r.tag.clone()).collect::<Vec<_>>(),
            g.series.len(),
        )
    });
    // Nie Vorabversionen, nie Deploy-Tags, nie Patches.
    assert!(!tags.is_empty());
    assert!(
        tags.iter()
            .all(|t| !t.contains("pre") && !t.contains("nightly") && !t.starts_with("collab")),
        "{tags:?}"
    );
    assert!(series <= tags.len());
    click(cx, "github-release-0");
    assert!(cx.debug_bounds("github-card").is_some());
    assert!(cx.debug_bounds("github-card-title").is_some());
    let after = cx.update(|_, cx| brisa.read(cx).github_unread);
    assert!(after < unread, "{after} < {unread}");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    click(cx, "github-all-read");
    assert_eq!(cx.update(|_, cx| brisa.read(cx).github_unread), 0);
}

#[gpui_kit::test]
fn eingefuegte_projektadresse_bietet_folgen_an(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), github_fetch(asked), cx);
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
        "https://github.com/zed-industries/zed/releases".into(),
    ));
    cx.simulate_keystrokes(&primary("v"));
    cx.run_until_parked();
    assert!(cx.debug_bounds("add-source-github").is_some());
    click(cx, "add-source-github-follow");
    wait_github(&brisa, cx);
    assert_eq!(follows(&brisa, cx), [(ZED.to_string(), Level::Important)]);
    assert!(cx.debug_bounds("add-source-github").is_none(), "Dialog zu");
}

#[gpui_kit::test]
fn einstellungen_listen_gefolgte_projekte(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), github_fetch(asked), cx);
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.github_follow(ZED, Level::Important, cx)));
    wait_github(&brisa, cx);
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-github");
    assert!(cx.debug_bounds("settings-github-show").is_some());
    click(cx, "settings-github-0-all");
    assert_eq!(follows(&brisa, cx), [(ZED.to_string(), Level::All)]);
    click(cx, "settings-github-0-remove");
    assert!(follows(&brisa, cx).is_empty());
    // Bereich ausschalten und speichern: weg aus der Seitenleiste.
    click(cx, "settings-github-show");
    click(cx, "settings-save");
    assert!(!cx.update(|_, cx| brisa.read(cx).settings.github.show));
    assert!(cx.debug_bounds("nav-github").is_none());
}
