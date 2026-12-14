//! Stage 28: colors on articles. Keys 1–5 and `b` (never in a text
//! field), the dots on the tile, the rail's dots for used colors only, the
//! color wall (open while empty), the row in the right-click menu,
//! renaming on the wall. No network: the flood of `start`.

use brisa_core::marks::{Color, Colors, Item};
use gpui_kit::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, VisualTestContext,
};

use super::start::wall_window;
use super::{click, primary};
use crate::view::Brisa;

fn colors_of(brisa: &Entity<Brisa>, cx: &mut VisualTestContext, ix: usize) -> Colors {
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let id = b.articles[ix].id;
        b.item_colors(&Item::Article(id))
    })
}

fn set(colors: &[Color]) -> Colors {
    colors.iter().copied().collect()
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

pub(super) fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} nicht sichtbar"))
        .center();
    cx.simulate_event(MouseDownEvent {
        position: at,
        button: MouseButton::Right,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        button: MouseButton::Right,
        modifiers: Modifiers::default(),
        click_count: 1,
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn tasten_punkte_leiste_und_farb_wand(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = wall_window(dir.path(), cx);
    assert!(
        cx.debug_bounds("nav-color-1").is_none(),
        "keine Farbe benutzt"
    );
    // Karte offen: 1 färbt ihren Artikel rot.
    click(cx, "article-0");
    let first = cx.update(|_, cx| brisa.read(cx).current.as_ref().unwrap().id);
    keys(cx, "1");
    assert_eq!(colors_of(&brisa, cx, 0), set(&[Color::Red]));
    assert!(
        cx.debug_bounds("color-dots").is_some(),
        "Punkt auf dem Bild"
    );
    keys(cx, "escape");
    // Die Karte zu, der Cursor bleibt: 3 färbt gelb dazu.
    keys(cx, "3");
    assert_eq!(colors_of(&brisa, cx, 0), set(&[Color::Red, Color::Yellow]));
    assert!(cx.debug_bounds("nav-color-1").is_some());
    assert!(cx.debug_bounds("nav-color-3").is_some());
    assert!(cx.debug_bounds("nav-color-2").is_none(), "nur benutzte");
    // b: die zuletzt benutzte Farbe (gelb) wieder weg.
    keys(cx, "b");
    assert_eq!(colors_of(&brisa, cx, 0), set(&[Color::Red]));
    assert!(cx.debug_bounds("nav-color-3").is_none());
    // Im Suchfeld sind Ziffern Buchstaben.
    keys(cx, &primary("f"));
    keys(cx, "2");
    let red = cx.update(|_, cx| brisa.read(cx).item_colors(&Item::Article(first)));
    assert_eq!(red, set(&[Color::Red]));
    assert_eq!(cx.update(|_, cx| brisa.read(cx).query.clone()), "2");
    keys(cx, "escape");
    cx.update(|window, cx| {
        brisa.update(cx, |b, cx| {
            b.set_query(String::new(), cx);
            window.focus(&b.focus, cx);
        })
    });
    cx.run_until_parked();

    // Die Farb-Wand: Pillen, Name, die Kachel.
    let before = cx.update(|_, cx| brisa.read(cx).articles.len());
    click(cx, "nav-color-1");
    assert!(cx.debug_bounds("colors").is_some());
    assert!(cx.debug_bounds("color-pill-1").is_some());
    assert!(cx.debug_bounds("color-name").is_some());
    let wall: Vec<i64> = cx.update(|_, cx| brisa.read(cx).articles.iter().map(|a| a.id).collect());
    assert_eq!(wall, [first]);
    // Karte auf der Farb-Wand, 1 nimmt Rot weg: die Wand bleibt offen, leer.
    click(cx, "article-0");
    assert!(cx.debug_bounds("card").is_some());
    keys(cx, "1");
    assert!(cx.update(|_, cx| brisa.read(cx).articles.is_empty()));
    assert!(cx.debug_bounds("color-empty").is_some());
    assert!(
        cx.debug_bounds("nav-color-1").is_some(),
        "offene bleibt in der Leiste"
    );
    // Weg geklickt: die Farbe verschwindet aus der Leiste.
    click(cx, "nav-mine");
    assert!(cx.debug_bounds("colors").is_none());
    assert!(cx.debug_bounds("nav-color-1").is_none());
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.select_filter(brisa_core::db::Filter::All, cx)));
    assert_eq!(cx.update(|_, cx| brisa.read(cx).articles.len()), before);
}

#[gpui_kit::test]
fn rechtsklick_reihe_und_umbenennen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = wall_window(dir.path(), cx);
    right_click(cx, "article-1");
    assert!(cx.debug_bounds("menu-colors").is_some());
    click(cx, "menu-color-5");
    assert_eq!(colors_of(&brisa, cx, 1), set(&[Color::Blue]));
    // Das Menü bleibt offen: noch eine.
    assert!(cx.debug_bounds("menu-colors").is_some());
    click(cx, "menu-color-4");
    assert_eq!(colors_of(&brisa, cx, 1), set(&[Color::Green, Color::Blue]));
    keys(cx, "escape");
    // b ohne Verlauf auf diesem Gerät wäre rot; jetzt grün (zuletzt).
    assert_eq!(
        cx.update(|_, cx| brisa.read(cx).db.as_ref().unwrap().last_color().unwrap()),
        Color::Green
    );
    // Umbenennen auf der Farb-Wand: Klick auf den Namen, Enter.
    click(cx, "nav-color-5");
    click(cx, "color-name");
    assert!(cx.debug_bounds("color-rename").is_some());
    keys(cx, "A u s p r o b i e r e n enter");
    assert!(cx.debug_bounds("color-rename").is_none());
    assert_eq!(
        cx.update(|_, cx| brisa.read(cx).color_names.label(Color::Blue)),
        "Ausprobieren"
    );
    // Leer: wieder „Blau“.
    click(cx, "color-name");
    keys(cx, &primary("a"));
    keys(cx, "backspace enter");
    assert_eq!(
        cx.update(|_, cx| brisa.read(cx).color_names.label(Color::Blue)),
        "Blau"
    );
}
