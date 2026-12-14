//! Stage 25: „Stöbern“ in the GitHub area. Stöbern searches only once it
//! is opened, shows pills per area and a mixed wall; the settings hide
//! areas. Stage 28: „Gemerkt“ became the colors (right click, `b`, keys
//! 1–5 on the tile under the pointer or in the card; projects on the color
//! wall with „Folgen“). No network: `testdaten/github/` (every search the
//! same answer).

use std::sync::{Arc, Mutex};

use brisa_core::github::browse::Area;
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use brisa_core::marks::Color;

use super::colors::right_click;
use super::github::{github_fetch, wait_github};
use super::{click, primary, window_with};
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

fn colored(brisa: &Entity<Brisa>, cx: &mut VisualTestContext, color: Color) -> Vec<String> {
    cx.update(|_, cx| {
        brisa
            .read(cx)
            .db
            .as_ref()
            .unwrap()
            .gh_colored(color)
            .unwrap()
            .into_iter()
            .map(|(r, _)| r.name)
            .collect()
    })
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
    assert!(
        cx.debug_bounds("github-saved").is_none(),
        "Gemerkt ging in den Farben auf"
    );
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
fn projekte_farbig_rechtsklick_b_und_karte(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    super::write_settings(dir.path(), "\n[github]\nonly_software = false\n");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), github_fetch(asked), cx);
    click(cx, "nav-github");
    wait_github(&brisa, cx);
    // Rechtsklick auf eine Kachel von Entdecken: Rot, die Karte geht nicht auf.
    right_click(cx, "github-tile-0");
    click(cx, "menu-color-1");
    assert_eq!(
        colored(&brisa, cx, Color::Red),
        ["magnitudedev/magnitude".to_string()]
    );
    assert!(cx.debug_bounds("github-card").is_none());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("color-dots").is_some(),
        "Punkt auf der Kachel"
    );
    // In Stöbern: b auf der Kachel unter dem Zeiger (zuletzt Rot).
    click(cx, "github-browse");
    wait_github(&brisa, cx);
    let tile = cx.debug_bounds("github-tile-1").unwrap().center();
    cx.simulate_mouse_move(tile, None, gpui_kit::Modifiers::default());
    cx.run_until_parked();
    cx.simulate_keystrokes("b");
    cx.run_until_parked();
    assert_eq!(colors_count(&brisa, cx), [2, 0, 0, 0, 0]);
    // In der Karte: 4 färbt grün.
    click(cx, "github-tile-2");
    assert!(cx.debug_bounds("github-card").is_some());
    cx.simulate_keystrokes("4");
    cx.run_until_parked();
    assert_eq!(colors_count(&brisa, cx), [2, 0, 0, 1, 0]);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    // Die Farb-Wand mischt Projekte hinein, mit „Folgen“ auf der Kachel.
    click(cx, "nav-color-1");
    assert!(cx.debug_bounds("colors").is_some());
    assert!(cx.debug_bounds("github-tile-0").is_some());
    click(cx, "github-tile-follow-0");
    wait_github(&brisa, cx);
    assert_eq!(super::github::follows(&brisa, cx).len(), 1);
    assert!(cx.debug_bounds("github-following-0").is_some());
    // Die Karte eines Projekts über der Farb-Wand; 1 nimmt Rot weg.
    click(cx, "github-tile-1");
    assert!(cx.debug_bounds("github-card").is_some());
    cx.simulate_keystrokes("1");
    cx.run_until_parked();
    assert_eq!(colors_count(&brisa, cx), [1, 0, 0, 1, 0]);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("github-card").is_none());
    assert!(cx.debug_bounds("colors").is_some());
}

fn colors_count(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> [usize; 5] {
    cx.update(|_, cx| brisa.read(cx).color_counts)
}

#[gpui_kit::test]
fn einstellungen_bereiche(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (brisa, cx) = window_with(dir.path(), github_fetch(asked), cx);
    click(cx, "nav-github");
    wait_github(&brisa, cx);
    click(cx, "github-browse");
    wait_github(&brisa, cx);
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-github");
    assert!(cx.debug_bounds("settings-github-area-agents").is_some());
    assert!(cx.debug_bounds("settings-saved-0-remove").is_none());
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
}
