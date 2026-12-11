//! „Weiterfragen“ in the window: button, key, menu, palette, settings.
//! Opening only writes down (no app, no browser).

use std::sync::{Arc, Mutex};

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{click, primary, refresh, selector, window};
use crate::view::Brisa;

/// Opens nothing, writes the addresses down; `fails` names schemes that
/// have no app (`claude`), `"*"`: none at all.
fn recorder(
    brisa: &Entity<Brisa>,
    cx: &mut VisualTestContext,
    fails: &'static [&'static str],
) -> Arc<Mutex<Vec<String>>> {
    let opened = Arc::new(Mutex::new(Vec::new()));
    let log = opened.clone();
    let open: brisa_core::ask::OpenFn = Arc::new(move |url: &str| {
        log.lock().unwrap().push(url.to_string());
        let scheme = url.split(':').next().unwrap_or_default();
        if fails.contains(&"*") || fails.contains(&scheme) {
            Err(format!("Keine App für {scheme}://"))
        } else {
            Ok(())
        }
    });
    cx.update(|_, cx| brisa.update(cx, |b, _| b.open = open));
    opened
}

/// The decoded question of an address (`q` or `prompt`).
fn question(url: &str) -> String {
    url::Url::parse(url)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "q" || k == "prompt")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

fn last(opened: &Arc<Mutex<Vec<String>>>) -> String {
    opened.lock().unwrap().last().cloned().unwrap_or_default()
}

fn status(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    cx.update(|_, cx| brisa.read(cx).status.to_string())
}

/// An article open: „Exchange: Lücke wird aktiv ausgenutzt“.
fn with_article<'a>(
    dir: &std::path::Path,
    cx: &'a mut TestAppContext,
) -> (Entity<Brisa>, &'a mut VisualTestContext) {
    let (brisa, cx) = window(dir, cx);
    refresh(&brisa, cx);
    click(cx, "article-2");
    (brisa, cx)
}

#[gpui_kit::test]
fn knopf_taste_und_menue(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = with_article(dir.path(), cx);
    let opened = recorder(&brisa, cx, &[]);
    let (title, link) = cx.update(|_, cx| {
        let a = brisa.read(cx).current.clone().unwrap();
        (a.title, a.link.unwrap())
    });

    // Klick: Standardziel Claude (App), erste Vorlage, Titel und Link.
    click(cx, "ask-ai");
    let url = last(&opened);
    assert!(url.starts_with("claude://claude.ai/new?q="), "{url}");
    assert_eq!(
        question(&url),
        format!("Erklär mir das.\n\n{title}\n{link}")
    );
    assert!(status(&brisa, cx).starts_with("Claude geöffnet"));
    assert!(
        !question(&url).contains("Artikeltext"),
        "Text nur auf Wunsch"
    );

    // Taste a: dasselbe.
    cx.simulate_keystrokes("a");
    assert_eq!(opened.lock().unwrap().len(), 2);

    // Pfeil: Ziel ChatGPT, zweite Frage.
    click(cx, "ask-more");
    assert!(cx.debug_bounds("ask-menu").is_some(), "Menü offen");
    for ix in 0..3 {
        assert!(
            cx.debug_bounds(selector(format!("ask-question-{ix}")))
                .is_some()
        );
    }
    click(cx, "ask-target-1");
    click(cx, "ask-question-1");
    let url = last(&opened);
    assert!(url.starts_with("codex://threads/new?prompt="), "{url}");
    assert!(question(&url).starts_with("Betrifft mich das, und was muss ich tun?"));
    assert!(cx.debug_bounds("ask-menu").is_none(), "Menü zu");

    // Eigene Frage im Menü, Enter fragt (wieder beim Standardziel).
    click(cx, "ask-more");
    click(cx, "ask-own");
    cx.simulate_input("Wer ist betroffen?");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let url = last(&opened);
    assert!(url.starts_with("claude://"), "{url}");
    assert!(question(&url).starts_with("Wer ist betroffen?\n\n"));
}

#[gpui_kit::test]
fn ohne_app_ins_web_sonst_zwischenablage(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = with_article(dir.path(), cx);

    // Keine Claude-App: die Web-Seite.
    let opened = recorder(&brisa, cx, &["claude"]);
    cx.simulate_keystrokes("a");
    let urls = opened.lock().unwrap().clone();
    assert_eq!(urls.len(), 2, "{urls:?}");
    assert!(urls[1].starts_with("https://claude.ai/new?q="));
    let s = status(&brisa, cx);
    assert!(s.contains("im Browser geöffnet"), "{s}");

    // Gar nichts geht: die Frage in der Zwischenablage.
    let _ = recorder(&brisa, cx, &["*"]);
    cx.simulate_keystrokes("a");
    let s = status(&brisa, cx);
    assert!(s.contains("Zwischenablage"), "{s}");
    let copied = cx.read_from_clipboard().and_then(|c| c.text()).unwrap();
    assert!(copied.starts_with("Erklär mir das.\n\n"), "{copied}");
}

#[gpui_kit::test]
fn weiterfragen_ueber_die_palette(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = with_article(dir.path(), cx);
    let opened = recorder(&brisa, cx, &[]);
    cx.simulate_keystrokes(&primary("k"));
    cx.run_until_parked();
    cx.simulate_input("chatgpt technisch");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let url = last(&opened);
    assert!(url.starts_with("codex://threads/new?prompt="), "{url}");
    assert!(question(&url).starts_with("Erklär mir das technisch genau."));
}

#[gpui_kit::test]
fn einstellungen_weiterfragen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = with_article(dir.path(), cx);
    let opened = recorder(&brisa, cx, &[]);
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-weiterfragen");
    assert!(cx.debug_bounds("settings-ask").is_some());
    assert!(cx.debug_bounds("settings-ask-privacy").is_some());
    assert!(
        cx.debug_bounds("settings-ask-row-0").is_none(),
        "keine eigenen Ziele"
    );

    // Ein Ziel mit verbotenem Schema: Fehler, nichts gespeichert.
    click(cx, "settings-ask-add");
    click(cx, "settings-ask-name-0");
    cx.simulate_input("Meine KI");
    click(cx, "settings-ask-url-0");
    cx.simulate_input("file:///etc/passwd?{frage}");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("settings-error").is_some(),
        "Fehler sichtbar"
    );
    assert!(
        !dir.path().join("settings.toml").exists() || {
            let t = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
            !t.contains("[ask")
        }
    );

    // Richtig: https, als Standardziel, mit Text.
    click(cx, "settings-ask-url-0");
    cx.simulate_keystrokes(&primary("a"));
    cx.simulate_input("https://ki.example/ask?q={frage}");
    click(cx, "settings-ask-target-2");
    // Der Schalter sitzt links in seiner Zeile.
    let b = cx.debug_bounds("settings-ask-send-text").unwrap();
    cx.simulate_click(
        gpui_kit::point(b.origin.x + gpui_kit::px(12.), b.center().y),
        gpui_kit::Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("settings").is_none(),
        "gespeichert, Dialog zu"
    );
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("[ask]"), "{text}");
    assert!(text.contains("target = \"Meine KI\""), "{text}");
    assert!(text.contains("send_text = true"), "{text}");
    assert!(text.contains("https://ki.example/ask?q={frage}"), "{text}");
    assert!(
        !text.contains("questions"),
        "Vorgaben bleiben draussen: {text}"
    );

    let focused = cx.update(|window, cx| brisa.read(cx).focus.contains_focused(window, cx));
    assert!(focused, "Tasten gehen nach dem Speichern wieder");
    click(cx, "ask-ai");
    let url = last(&opened);
    assert!(url.starts_with("https://ki.example/ask?q="), "{url}");
    let q = question(&url);
    assert!(q.contains("\n\nArtikeltext"), "{q}");

    // Ziel wieder löschen: zurück auf Claude.
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-weiterfragen");
    click(cx, "settings-ask-remove-0");
    assert!(cx.debug_bounds("settings-ask-row-0").is_none());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let ask = &brisa.read(cx).settings.ask;
        assert!(ask.targets.is_empty());
        assert_eq!(ask.default_target().name, "Claude");
        assert!(ask.send_text, "Text mitgeben bleibt");
    });
}
