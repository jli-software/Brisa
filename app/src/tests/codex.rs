//! The ChatGPT subscription (Codex) as provider: chosen on the page „KI“,
//! per device, without budget; signed in or not. The fakes stand in for
//! both providers (no network).

use std::path::Path;

use brisa_core::ai::{self, AiProvider};
use brisa_core::db::Db;
use brisa_core::i18n::{self, Lang};
use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{Ai, Fake, ai_fetch, click, primary, refresh, wait_ai, window_ai, write_settings};
use crate::view::Brisa;

/// `auth.json` as `codex login` leaves it (the fake never reads the tokens).
fn sign_in(home: &Path) {
    std::fs::write(
        home.join("auth.json"),
        r#"{"auth_mode":"chatgpt","tokens":{"access_token":"a.b.c","refresh_token":"r","account_id":"k"}}"#,
    )
    .unwrap();
}

fn status(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) -> (String, bool) {
    cx.run_until_parked();
    cx.update(|_, cx| {
        let (text, alarm) = brisa.read(cx).ai_status_text();
        (text.to_string(), alarm)
    })
}

fn requests(dir: &Path, provider: AiProvider) -> u64 {
    Db::open(&dir.join("brisa.db"))
        .unwrap()
        .month_usage(&ai::usage_month(provider, brisa_core::now()))
        .unwrap()
        .requests
}

#[gpui_kit::test]
fn anbieter_wechseln_in_der_seite_ki(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    sign_in(home.path());
    std::fs::write(
        home.path().join("models_cache.json"),
        r#"{"models":[
            {"slug":"gpt-6-luna","display_name":"GPT-6 Luna","visibility":"list","priority":8},
            {"slug":"gpt-6.2-sol","display_name":"GPT-6.2 Sol","visibility":"list","priority":1}
        ]}"#,
    )
    .unwrap();
    write_settings(dir.path(), "");
    let ai = Ai::with_key(Fake::inventing()).with_codex(home.path());
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    assert!(!ai.fake.tasks().is_empty(), "Claude stuft ein");
    assert!(ai.codex.tasks().is_empty());

    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-ki");
    // Claude: Schlüssel und Budget, nichts von Codex.
    assert!(cx.debug_bounds("settings-key-status").is_some());
    assert!(cx.debug_bounds("settings-codex-status").is_none());
    click(cx, "settings-provider-codex");
    // Codex: Anmeldung, Modelle aus dem Cache, kein Schlüssel, kein Budget.
    assert!(cx.debug_bounds("settings-codex-status").is_some());
    assert!(cx.debug_bounds("settings-key-status").is_none());
    assert!(cx.debug_bounds("settings-codex-usage").is_some());
    assert!(cx.debug_bounds("settings-model-gpt-6-luna").is_some());
    click(cx, "settings-model-gpt-6.2-sol");
    // „Verbindung testen“ geht über das Abo.
    click(cx, "settings-test");
    for _ in 0..200 {
        cx.run_until_parked();
        if ai
            .codex
            .tasks()
            .iter()
            .any(|t| t.kind == ai::TaskKind::Ping)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        ai.codex
            .tasks()
            .iter()
            .any(|t| t.kind == ai::TaskKind::Ping)
    );
    click(cx, "settings-save");
    wait_ai(&brisa, cx);

    // Pro Gerät in settings.toml.
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("provider = \"codex\""), "{text}");
    assert!(text.contains("codex_model = \"gpt-6.2-sol\""), "{text}");
    assert!(!text.contains("a.b.c"), "nie ein Token in der Datei");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.settings.ai.provider(), AiProvider::Codex);
        assert!(b.ai.has_key);
    });
    let (text, alarm) = status(&brisa, cx);
    assert!(text.contains("ChatGPT-Abo"), "{text}");
    assert!(!alarm);
    // Verbrauch getrennt: der Test zählt beim Abo, ohne Franken.
    assert!(requests(dir.path(), AiProvider::Codex) >= 1);

    // Zurück zu Claude: Schlüssel noch da, Codex-Felder weg.
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-ki");
    assert!(cx.debug_bounds("settings-codex-status").is_some());
    click(cx, "settings-provider-claude");
    assert!(cx.debug_bounds("settings-key-status").is_some());
    click(cx, "settings-save");
    wait_ai(&brisa, cx);
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(!text.contains("provider"), "Claude ist die Vorgabe: {text}");
    // Das gewählte Modell bleibt für später.
    assert!(text.contains("codex_model"), "{text}");
}

#[gpui_kit::test]
fn mit_abo_arbeitet_codex_ohne_budget(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    sign_in(home.path());
    // Ein Budget von 0 Franken hält das Abo nicht auf.
    write_settings(dir.path(), "provider = \"codex\"\nbudget_chf = 0.0\n");
    let ai = Ai::with_key(Fake::inventing()).with_codex(home.path());
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    assert!(ai.fake.tasks().is_empty(), "Claude bleibt still");
    assert!(!ai.codex.tasks().is_empty());
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.ai.open, 0, "{:?}", b.ai);
        assert_eq!(b.ai.month_cost, 0.0);
        assert!(b.ai.month_requests > 0);
    });
    let (text, alarm) = status(&brisa, cx);
    assert_eq!(text, "KI: alles eingestuft · ChatGPT-Abo");
    assert!(!alarm);
    assert!(requests(dir.path(), AiProvider::Codex) > 0);
    assert_eq!(requests(dir.path(), AiProvider::Claude), 0);
}

#[gpui_kit::test]
fn ohne_anmeldung_klare_meldung_auch_englisch(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "provider = \"codex\"\n");
    let ai = Ai::with_key(Fake::inventing()).with_codex(home.path());
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    assert!(ai.fake.tasks().is_empty());
    assert!(ai.codex.tasks().is_empty());
    let (text, alarm) = status(&brisa, cx);
    assert_eq!(text, "KI aus: Codex-Anmeldung prüfen – Einstellungen");
    assert!(alarm);
    // Das Sicherheitsnetz läuft trotzdem.
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.articles[0].rating, Some(brisa_core::ai::Rating::Relevant));
    });
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-ki");
    assert!(cx.debug_bounds("settings-codex-status").is_some());

    // Englisch: die gleiche Meldung.
    i18n::pin_thread(Lang::En);
    let (text, alarm) = status(&brisa, cx);
    assert_eq!(text, "AI off: check the Codex sign-in – Settings");
    assert_eq!(
        brisa_core::ai::codex::LoginProblem::Missing.describe(),
        "not signed in – run `codex login` in a terminal"
    );
    assert!(alarm);
    assert_eq!(AiProvider::Codex.label(), "ChatGPT subscription (Codex)");
    i18n::pin_thread(Lang::De);

    // Angemeldet und gespeichert: Codex legt los.
    sign_in(home.path());
    click(cx, "settings-save");
    wait_ai(&brisa, cx);
    assert!(!ai.codex.tasks().is_empty());
    let (text, alarm) = status(&brisa, cx);
    assert!(text.contains("ChatGPT-Abo"), "{text}");
    assert!(!alarm);
}

#[gpui_kit::test]
fn abgelehnte_anmeldung_haelt_an(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    sign_in(home.path());
    write_settings(dir.path(), "provider = \"codex\"\n");
    let ai = Ai::with_key(Fake::inventing()).with_codex(home.path());
    // Die Erneuerung wird abgelehnt: neu anmelden, nicht weiter fragen.
    ai.codex
        .fail_with(ai::AiError::CodexLogin(ai::codex::LoginProblem::Expired));
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    let asked = ai.codex.tasks().len();
    // Ein Schritt: höchstens die zwei Pakete, die gleichzeitig laufen.
    assert!(
        (1..=brisa_core::ai::work::PARALLEL).contains(&asked),
        "{asked}"
    );
    let (text, alarm) = status(&brisa, cx);
    assert_eq!(text, "KI aus: Codex-Anmeldung prüfen – Einstellungen");
    assert!(alarm);
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(!b.ai.has_key);
        assert_eq!(b.ai.codex_login, Some(ai::codex::LoginProblem::Expired));
    });
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-ki");
    assert!(cx.debug_bounds("settings-codex-status").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    assert_eq!(
        ai.codex.tasks().len(),
        asked,
        "bleibt aus bis zum Speichern"
    );
}
