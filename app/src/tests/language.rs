//! „Sprache“: German and English side by side, switched without a restart,
//! kept per device. Only this test thread switches (`pin_thread`).

use brisa_core::i18n::{self, Lang};
use brisa_core::settings::{LanguageChoice, Style};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{
    Ai, Fake, ai_fetch, click, primary, refresh, wait_ai, window, window_ai, write_settings,
};
use crate::view::Brisa;

fn status(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> String {
    cx.run_until_parked();
    cx.update(|_, cx| brisa.read(cx).status.to_string())
}

fn switch(brisa: &Entity<Brisa>, cx: &mut VisualTestContext, choice: LanguageChoice) {
    cx.update(|window, cx| brisa.update(cx, |b, cx| b.set_language(choice, window, cx)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn sprache_wechselt_ohne_neustart_und_bleibt_auf_dem_geraet(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    refresh(&brisa, cx);
    assert!(status(&brisa, cx).starts_with("Aktualisiert"));
    assert!(crate::view::search_placeholder().starts_with("Suchen"));

    // Einstellungen › Allgemein › Sprache: English, sofort.
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-language-en");
    assert_eq!(i18n::lang(), Lang::En);
    assert!(cx.debug_bounds("settings").is_some(), "Dialog bleibt offen");
    assert_eq!(crate::prefs::Page::General.label(), "General");
    assert_eq!(status(&brisa, cx), "Ready");
    assert!(crate::view::search_placeholder().starts_with("Search"));
    // Pro Gerät in settings.toml, auch ohne „Speichern“.
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("language = \"en\""), "{text}");

    // Statuszeile auf Englisch.
    cx.update(|_, cx| brisa.update(cx, |b, _| b.status = "".into()));
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes(&primary("r"));
    for _ in 0..400 {
        cx.run_until_parked();
        if status(&brisa, cx).starts_with("Refreshed") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        status(&brisa, cx).starts_with("Refreshed"),
        "{}",
        status(&brisa, cx)
    );

    // Befehlspalette: englische Befehle, „Switch language“ schaltet zurück.
    cx.simulate_keystrokes(&primary("k"));
    cx.run_until_parked();
    assert!(cx.debug_bounds("palette").is_some());
    let all = crate::palette::items(None, None);
    assert_eq!(all[0].label.as_ref(), "Refresh");
    let hits = crate::palette::matching(&all, "switch language");
    assert_eq!(
        all[hits[0]].label.as_ref(),
        "Switch language (Deutsch, English)"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.dispatch_action(Box::new(crate::ToggleLanguage), cx));
    cx.run_until_parked();
    assert_eq!(i18n::lang(), Lang::De);
    assert_eq!(status(&brisa, cx), "Bereit");
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("language = \"de\""), "{text}");

    // „Wie das System“: kein Eintrag mehr.
    switch(&brisa, cx, LanguageChoice::System);
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(!text.contains("language ="), "{text}");
}

#[gpui_kit::test]
fn einstellungen_auf_englisch(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    switch(&brisa, cx, LanguageChoice::Fixed(Lang::En));
    let line = cx.update(|_, cx| brisa.read(cx).update_line());
    assert!(
        line.ends_with("Updates: turned off (BRISA_NO_UPDATE)"),
        "{line}"
    );
    let month = cx.update(|_, cx| brisa.read(cx).month_line());
    assert!(month.ends_with("so far this month"), "{month}");
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    for page in [
        "radar",
        "ki",
        "kategorien",
        "weiterfragen",
        "sync",
        "allgemein",
    ] {
        click(cx, super::selector(format!("settings-tab-{page}")));
    }
    assert!(cx.debug_bounds("settings-language-system").is_some());
    // Englisch eingestellt: Knopf „English“ aktiv, ein Klick zurück.
    click(cx, "settings-language-de");
    assert_eq!(i18n::lang(), Lang::De);
    let month = cx.update(|_, cx| brisa.read(cx).month_line());
    assert!(month.starts_with("Bisher"), "{month}");
}

#[gpui_kit::test]
fn rueckfrage_auf_englisch(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "\n[ai.categories.KI]\nstyle = \"security\"\n");
    let ai = Ai::with_key(Fake::inventing());
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    switch(&brisa, cx, LanguageChoice::Fixed(Lang::En));
    cx.update(|_, cx| {
        brisa.update(cx, |b, cx| {
            let mut s = b.settings.ai.clone();
            s.set_category("KI", Style::News, &s.focus("KI"));
            let mut settings = b.settings.clone();
            settings.ai = s;
            b.apply_settings(settings, None, cx).unwrap();
        })
    });
    wait_ai(&brisa, cx);
    cx.update(|_, cx| {
        let (names, detail) = brisa.read(cx).restyle_question().unwrap();
        assert_eq!(names, "“KI” is now News");
        assert!(
            detail.starts_with("Prepare 2 articles of the last 7 days"),
            "{detail}"
        );
        assert!(detail.contains("CHF"), "{detail}");
    });
}

#[gpui_kit::test]
fn weiterfragen_auf_englisch(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    refresh(&brisa, cx);
    click(cx, "article-2");
    switch(&brisa, cx, LanguageChoice::Fixed(Lang::En));
    let opened = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = opened.clone();
    cx.update(|_, cx| {
        brisa.update(cx, |b, _| {
            b.open = std::sync::Arc::new(move |url: &str| {
                log.lock().unwrap().push(url.to_string());
                Ok(())
            })
        })
    });
    cx.simulate_keystrokes("a");
    let line = status(&brisa, cx);
    assert!(line.starts_with("Claude opened"), "{line}");
    let url = opened.lock().unwrap().last().cloned().unwrap();
    let question: String = url::Url::parse(&url)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == "q" || k == "prompt")
        .map(|(_, v)| v.into_owned())
        .unwrap();
    assert!(question.starts_with("Explain this to me."), "{question}");
}
