//! Stage 25: „Stöbern“ and „Gemerkt“ in the GitHub area. Stöbern searches
//! only once it is opened, shows pills per area and a mixed wall;
//! the bookmark (tile, card, `b`) saves; „Gemerkt“ keeps an unsaved tile
//! until the tab is left; the settings hide areas and list the saved
//! projects. No network: `testdaten/github/` (every search the same
//! answer).

use std::sync::{Arc, Mutex};

use brisa_core::github::browse::Area;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::github::{github_fetch, wait_github};
use super::{click, primary, window_with};
use crate::github::Tab;
use crate::view::Brisa;

fn browse_names(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| {
        let g = brisa.read(cx).github.as_ref().unwrap();
        g.browse
            .iter()
            .filter(|r| g.browse_area.is_none() || r.area == g.browse_area)
            .map(|r| r.name.clone())
            .collect()
    })
}

fn saved(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| brisa.read(cx).github_saved_names())
}

/// The selector of an area's pill.
fn pill(area: Area) -> &'static str {
    match area {
        Area::Agents => "github-area-agents",
        Area::Skills => "github-area-skills",
        Area::Frameworks => "github-area-frameworks",
        Area::Tools => "github-area-tools",
        Area::SelfHosted => "github-area-selfhosted",
        Area::Apps => "github-area-apps",
    }
}

fn searches(asked: &Arc<Mutex<Vec<String>>>) -> usize {
    asked
        .lock()
        .unwrap()
        .iter()
        .filter(|u| u.contains("api.github.com/search/repositories?q=topic:"))
        .count()
}

#[gpui_kit::test]
fn stoebern_sucht_erst_beim_oeffnen_mit_bereichen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), github_fetch(asked.clone()), cx);
    click(cx, "nav-github");
    wait_github(&brisa, cx);
    // Entdecken offen: noch keine Suche.
    assert_eq!(searches(&asked), 0);
    assert!(cx.debug_bounds("github-browse").is_some());
    assert!(cx.debug_bounds("github-saved").is_some());
    assert!(cx.debug_bounds("github-pills").is_none());

    click(cx, "github-browse");
    wait_github(&brisa, cx);
    assert_eq!(
        searches(&asked),
        brisa_core::github::browse::QUERIES.len(),
        "jedes Thema einmal"
    );
    assert!(cx.debug_bounds("github-pills").is_some());
    assert!(cx.debug_bounds("github-browse-wall").is_some());
    assert!(cx.debug_bounds("github-shuffle").is_some());
    for area in Area::ALL {
        assert!(cx.debug_bounds(pill(area)).is_some(), "{area:?}");
    }
    let all = browse_names(&brisa, cx);
    assert_eq!(all.len(), 9, "{all:?}");
    assert!(cx.debug_bounds("github-bookmark-0").is_some());
    // Ein Bereich: nur seine Projekte.
    click(cx, "github-area-agents");
    let agents = browse_names(&brisa, cx);
    assert!(!agents.is_empty() && agents.len() < all.len());
    assert!(agents.contains(&"BaaRai/ARTEX".to_string()));
    click(cx, "github-area-all");
    // Neu mischen: dieselben Projekte, andere Reihe.
    let before = browse_names(&brisa, cx);
    let mut changed = false;
    for _ in 0..5 {
        click(cx, "github-shuffle");
        let after = browse_names(&brisa, cx);
        let (mut a, mut b) = (before.clone(), after.clone());
        a.sort();
        b.sort();
        assert_eq!(a, b);
        changed |= after != before;
    }
    assert!(changed, "die Reihe ändert sich");
    // Zurück und wieder hin: keine neue Suche (12 h Ruhe).
    click(cx, "github-discover");
    click(cx, "github-browse");
    wait_github(&brisa, cx);
    assert_eq!(searches(&asked), brisa_core::github::browse::QUERIES.len());
}

#[gpui_kit::test]
fn lesezeichen_merkt_und_gemerkt_haelt_bis_zum_verlassen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    super::write_settings(dir.path(), "\n[github]\nonly_software = false\n");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), github_fetch(asked), cx);
    click(cx, "nav-github");
    wait_github(&brisa, cx);
    // Merken auf einer Kachel von Entdecken: die Karte geht nicht auf.
    click(cx, "github-bookmark-0");
    wait_github(&brisa, cx);
    assert_eq!(saved(&brisa, cx), ["magnitudedev/magnitude".to_string()]);
    assert!(cx.debug_bounds("github-card").is_none());
    // In Stöbern zwei weitere, eines über die Karte mit `b`.
    click(cx, "github-browse");
    wait_github(&brisa, cx);
    click(cx, "github-bookmark-1");
    click(cx, "github-tile-2");
    assert!(cx.debug_bounds("github-card-save").is_some());
    cx.simulate_keystrokes("b");
    cx.run_until_parked();
    wait_github(&brisa, cx);
    assert_eq!(saved(&brisa, cx).len(), 3);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // Gemerkt: neueste zuerst, Pillen nur für Bereiche mit Einträgen.
    click(cx, "github-saved");
    assert!(cx.debug_bounds("github-saved-wall").is_some());
    let wall: Vec<(String, bool)> = cx.update(|_, cx| {
        let g = brisa.read(cx).github.as_ref().unwrap();
        g.saved.iter().map(|r| (r.name.clone(), r.saved)).collect()
    });
    assert_eq!(wall.len(), 3);
    assert_eq!(
        wall[2].0, "magnitudedev/magnitude",
        "zuerst gemerkt, zuletzt"
    );
    let areas: Vec<Area> = cx.update(|_, cx| {
        let g = brisa.read(cx).github.as_ref().unwrap();
        g.saved.iter().filter_map(|r| r.area).collect()
    });
    for area in Area::ALL {
        let shown = cx.debug_bounds(pill(area));
        assert_eq!(shown.is_some(), areas.contains(&area), "{area:?}");
    }
    // Folgen direkt auf der Kachel.
    click(cx, "github-tile-follow-0");
    wait_github(&brisa, cx);
    assert_eq!(super::github::follows(&brisa, cx).len(), 1);
    assert!(cx.debug_bounds("github-following-0").is_some());
    // Lesezeichen weg: die Kachel bleibt, leer, bis der Reiter wechselt.
    click(cx, "github-bookmark-1");
    wait_github(&brisa, cx);
    assert_eq!(saved(&brisa, cx).len(), 2);
    let still: Vec<(String, bool)> = cx.update(|_, cx| {
        let g = brisa.read(cx).github.as_ref().unwrap();
        g.saved.iter().map(|r| (r.name.clone(), r.saved)).collect()
    });
    assert_eq!(still.len(), 3);
    assert_eq!(still[1], (wall[1].0.clone(), false), "am selben Platz");
    // Nochmals tippen: wieder gemerkt.
    click(cx, "github-bookmark-1");
    wait_github(&brisa, cx);
    assert_eq!(saved(&brisa, cx).len(), 3);
    click(cx, "github-bookmark-1");
    wait_github(&brisa, cx);
    click(cx, "github-follow");
    click(cx, "github-saved");
    let after = cx.update(|_, cx| brisa.read(cx).github.as_ref().unwrap().saved.len());
    assert_eq!(after, 2, "nach dem Wechsel weg");
    assert_eq!(
        cx.update(|_, cx| brisa.read(cx).github.as_ref().unwrap().tab),
        Tab::Saved
    );
}

#[gpui_kit::test]
fn einstellungen_bereiche_und_gemerkte(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), github_fetch(asked), cx);
    click(cx, "nav-github");
    wait_github(&brisa, cx);
    click(cx, "github-browse");
    wait_github(&brisa, cx);
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.github_toggle_saved("BaaRai/ARTEX", cx)));
    wait_github(&brisa, cx);
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-github");
    assert!(cx.debug_bounds("settings-github-area-agents").is_some());
    assert!(cx.debug_bounds("settings-saved-0-remove").is_some());
    // Agenten ausblenden und speichern: weg aus Stöbern und „Alles“.
    click(cx, "settings-github-area-agents");
    click(cx, "settings-save");
    assert_eq!(
        cx.update(|_, cx| brisa.read(cx).settings.github.hidden_areas.clone()),
        ["agents".to_string()]
    );
    assert!(cx.debug_bounds("github-area-agents").is_none());
    let names = browse_names(&brisa, cx);
    assert!(!names.contains(&"BaaRai/ARTEX".to_string()), "{names:?}");
    // Gemerkt bleibt es trotzdem; in den Einstellungen entfernen.
    assert_eq!(saved(&brisa, cx), ["BaaRai/ARTEX".to_string()]);
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-github");
    // Die Liste steht unten auf der Seite: hinunter rollen.
    let area = cx.debug_bounds("settings-github-area-agents").unwrap();
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: area.center(),
        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
            gpui_kit::px(0.),
            gpui_kit::px(-2000.),
        )),
        ..Default::default()
    });
    cx.run_until_parked();
    click(cx, "settings-saved-0-remove");
    assert!(saved(&brisa, cx).is_empty());
}
