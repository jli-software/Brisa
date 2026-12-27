//! Tests of Entwickler: cutting real (shortened) changelogs and
//! deprecation pages, the code's grade, deadlines, the first silent look,
//! the AI and the database. No network.

use std::path::Path;

use chrono::NaiveDate;

use super::parse::{self, changelog, date_at_start, deprecations, month_heading};
use super::store::Channel;
use super::*;
use crate::db::Db;
use crate::fetch::{Fetched, Kind};
use crate::notify::{NotifySettings, Prio, Source};

fn testdaten(name: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../testdaten/dev")
            .join(name),
    )
    .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

/// 14.12.2026, 21:00 UTC.
const NOW: i64 = 1_797_282_000;

#[test]
fn jetzt_ist_der_14_dezember() {
    assert_eq!(
        chrono::DateTime::from_timestamp(NOW, 0)
            .unwrap()
            .date_naive(),
        day(2026, 12, 14)
    );
}

#[test]
fn daten_in_allen_schreibweisen() {
    assert_eq!(
        date_at_start("December 11, 2026  ", None).map(|d| d.0),
        Some(day(2026, 12, 11))
    );
    assert_eq!(
        date_at_start("Dec 11", Some(2026)).map(|d| d.0),
        Some(day(2026, 12, 11))
    );
    assert_eq!(date_at_start("Dec 11", None), None, "ohne Jahr kein Datum");
    let text = "2026-11-23: Claude Opus 4.5 model";
    let (d, end) = date_at_start(text, None).unwrap();
    assert_eq!(
        (d, &text[end..]),
        (day(2026, 11, 23), ": Claude Opus 4.5 model")
    );
    assert_eq!(
        date_at_start("11 December 2026", None).map(|d| d.0),
        Some(day(2026, 12, 11))
    );
    assert_eq!(
        date_at_start("Sept. 3, 2026", None).map(|d| d.0),
        Some(day(2026, 9, 3))
    );
    assert_eq!(date_at_start("Feature · Model", Some(2026)), None);
    assert_eq!(date_at_start("Mayhem 3", Some(2026)), None);
    assert_eq!(month_heading("December, 2026"), Some(2026));
    assert_eq!(month_heading("November 2026"), Some(2026));
    assert_eq!(month_heading("December 11, 2026"), None);
    assert_eq!(
        parse::dates_in("Starting January 12, 2027, cache writes cost more; see 2027-02-01."),
        [day(2027, 1, 12), day(2027, 2, 1)]
    );
}

#[test]
fn openai_changelog_nach_tagen() {
    let page = "https://developers.openai.com/api/docs/changelog.md";
    let e = changelog(&testdaten("openai-changelog.md"), page, false);
    let dec11 = e
        .iter()
        .filter(|e| e.at == Some(noon(day(2026, 12, 11))))
        .count();
    assert_eq!(dec11, 5, "fünf Einträge am 11. Dezember");
    let first = &e[0];
    assert!(
        first
            .title
            .starts_with("GPT-6.3 Astra is available in the Responses API"),
        "{}",
        first.title
    );
    assert!(first.derived_title);
    assert!(first.tags.starts_with("Feature · Model: gpt-6.3-astra"));
    assert!(
        !first.text.contains("]("),
        "Links aufgelöst: {}",
        first.text
    );
    assert!(
        first
            .text
            .contains("(https://developers.openai.com/api/docs/models/gpt-6.3-astra)")
    );
    assert_eq!(
        first.url.as_deref(),
        Some("https://developers.openai.com/api/docs/changelog")
    );
    // Der November (nach `## November, 2026`) kommt mit.
    assert!(e.iter().any(|e| e.at == Some(noon(day(2026, 11, 24)))));
    // Die Einleitung über dem ersten Datum ist kein Eintrag.
    assert!(!e.iter().any(|e| e.text.contains("llms.txt")));
    let java = e.iter().find(|e| e.text.contains("Java SDK 5.0")).unwrap();
    assert_eq!(java.tags, "Update");
    assert_eq!(
        grade::by_code(java, Format::Changelog, NOW),
        Some(Grade::Breaking)
    );
}

#[test]
fn gemini_changelog_ein_eintrag_pro_punkt() {
    let page = "https://ai.google.dev/gemini-api/docs/changelog.md.txt";
    let e = changelog(&testdaten("gemini-changelog.md"), page, false);
    let first = &e[0];
    assert_eq!(
        first.title,
        "Upcoming Gemini 4 prompt caching updates and pricing changes (effective January 12, 2027)"
    );
    assert_eq!(first.at, Some(noon(day(2026, 12, 11))));
    assert_eq!(
        first.url.as_deref(),
        Some("https://ai.google.dev/gemini-api/docs/changelog#12-11-2026")
    );
    assert!(
        first.text.starts_with("Starting January 12, 2027"),
        "{}",
        first.text
    );
    assert_eq!(
        grade::by_code(first, Format::Changelog, NOW),
        Some(Grade::Breaking)
    );
    let transcribe = e
        .iter()
        .find(|e| {
            e.title
                .starts_with("Gemini Transcribe 1 (gemini-transcribe-1)")
        })
        .expect("Fett-Titel ohne Code-Zeichen");
    assert_eq!(transcribe.at, Some(noon(day(2026, 12, 10))));
    assert!(!transcribe.derived_title);
    assert!(
        e.iter()
            .filter(|e| e.at == Some(noon(day(2026, 12, 10))))
            .count()
            >= 2
    );
    // Ein zweiter Monat weiter unten.
    assert!(e.iter().any(|e| e.at == Some(noon(day(2026, 11, 19)))));
}

#[test]
fn mistral_nur_html_mit_datumszeilen() {
    let page = "https://docs.mistral.ai/getting-started/changelog/";
    let e = changelog(&testdaten("mistral-changelog.html"), page, true);
    let titles: Vec<&str> = e.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(
        titles[..3],
        [
            "Vibe Slides: generate, refine and deliver PowerPoint decks in Vibe Work",
            "Workflows SDK v4",
            "Vibe Desktop: Work and Code in one app"
        ]
    );
    assert_eq!(e[0].at, Some(noon(day(2026, 12, 3))));
    assert_eq!(e[0].tags, "Vibe Work");
    assert_eq!(e[2].tags, "Vibe Work · Vibe Code");
    assert_eq!(
        e[0].url.as_deref(),
        Some("https://docs.mistral.ai/resources/release-notes/vibe-slides-public-preview")
    );
    assert_eq!(
        e[1].url.as_deref(),
        Some("https://docs.mistral.ai/resources/release-notes/2026-12-03-workflows-sdk-v4")
    );
    assert!(
        e.iter()
            .all(|e| !e.text.contains("Learn more") && !e.text.contains("bellDot"))
    );
}

#[test]
fn deprecations_openai_mit_frist_und_ersatz() {
    let page = "https://developers.openai.com/api/docs/deprecations.md";
    let e = deprecations(
        &testdaten("openai-deprecations.md"),
        page,
        day(2026, 12, 14),
    );
    let titles: Vec<&str> = e.iter().map(|e| e.title.as_str()).collect();
    // Schon abgelaufen (11.12.) und die vergangenen fehlen.
    assert!(
        !titles
            .iter()
            .any(|t| t.contains("gpt-5-mini") || t.contains("gpt-image-1.5")),
        "{titles:?}"
    );
    assert_eq!(titles[0], "Self-serve fine-tuning API and dashboard");
    assert_eq!(e[0].due, Some(noon(day(2026, 12, 15))));
    let tts = e.iter().find(|e| e.title == "tts-1").unwrap();
    assert_eq!(tts.due, Some(noon(day(2027, 1, 6))));
    assert_eq!(tts.replacement, "gpt-realtime-2.1-mini");
    assert_eq!(
        tts.url.as_deref(),
        Some("https://developers.openai.com/api/docs/deprecations")
    );
    assert!(e.iter().any(|e| e.title == "/v1/audio/translations"));
    assert!(e.windows(2).all(|w| w[0].due <= w[1].due), "nach Datum");
    assert_eq!(
        grade::by_code(tts, Format::Deprecations, NOW),
        Some(Grade::Breaking)
    );
}

#[test]
fn deprecations_anthropic_ohne_aktive_und_doppelte() {
    let page = "https://platform.claude.com/docs/en/about-claude/model-deprecations.md";
    let e = deprecations(
        &testdaten("anthropic-deprecations.md"),
        page,
        day(2026, 12, 14),
    );
    let titles: Vec<&str> = e.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(
        titles,
        ["claude-opus-4-5-20251101"],
        "Aktive („Not sooner than“) und Vergangene fehlen"
    );
    assert_eq!(e[0].due, Some(noon(day(2027, 1, 22))));
}

#[test]
fn deprecations_gemini_als_markdoc_tabelle() {
    let page = "https://ai.google.dev/gemini-api/docs/deprecations.md.txt";
    let text = testdaten("gemini-deprecations.md");
    let tables = parse::tables(&text);
    assert!(tables.len() >= 2);
    assert_eq!(tables[0][0][0], "Model");
    // Am 1.1.2026 liegen die Abschaltungen des Fixtures noch vorne.
    let e = deprecations(&text, page, day(2026, 1, 1));
    let pro = e
        .iter()
        .find(|e| e.title == "gemini-3-pro-preview")
        .unwrap();
    assert_eq!(pro.due, Some(noon(day(2026, 3, 9))));
    assert_eq!(pro.replacement, "gemini-3.1-pro-preview");
    assert!(
        !e.iter().any(|e| e.title == "gemini-4-live"),
        "kein Datum angekündigt"
    );
    // Heute sind sie vorbei.
    assert!(
        deprecations(&text, page, day(2026, 12, 14))
            .iter()
            .all(|e| e.due >= Some(noon(day(2026, 12, 14))))
    );
}

#[test]
fn filter_codex_und_vorschauen() {
    let only = vec!["Codex".to_string()];
    assert!(parse::passes("Codex CLI Release: 0.177.4", &only, true));
    assert!(parse::passes("Codex app", &only, true));
    assert!(!parse::passes("ChatGPT for iOS", &only, true));
    assert!(!parse::passes("v1.2.0-alpha.1", &[], true));
    assert!(!parse::passes("v0.21.0-nightly.20261214", &[], true));
    assert!(parse::passes("v1.2.0-alpha.1", &[], false));
    assert!(parse::passes("v2.3.0", &[], true));
}

fn entry(title: &str, text: &str, tags: &str) -> Entry {
    Entry {
        key: key_of(&[title]),
        at: Some(NOW - 3_600),
        title: title.into(),
        text: text.into(),
        tags: tags.into(),
        ..Entry::default()
    }
}

#[test]
fn einstufung_durch_den_code() {
    let g = |e: Entry, f: Format| grade::by_code(&e, f, NOW);
    let feed = Format::Feed;
    assert_eq!(
        g(
            entry(
                "npm to end direct publishing with bypass-2FA tokens",
                "Tokens will no longer work.",
                ""
            ),
            feed
        ),
        Some(Grade::Breaking)
    );
    assert_eq!(
        g(entry("Model deprecated", "", ""), feed),
        Some(Grade::Breaking)
    );
    assert_eq!(
        g(
            entry("Nicht klar", "Ab 2027-03-01 gilt etwas anderes.", ""),
            feed
        ),
        Some(Grade::Breaking)
    );
    assert_eq!(
        g(entry("Rückblick", "Since 2026-01-01 it works.", ""), feed),
        None,
        "vergangenes Datum zählt nicht"
    );
    assert_eq!(
        g(entry("v5.0.0", "", ""), Format::Releases),
        Some(Grade::Breaking)
    );
    assert_eq!(
        g(entry("v1.4.0", "", ""), Format::Releases),
        Some(Grade::New)
    );
    assert_eq!(
        g(entry("v1.4.2", "", ""), Format::Releases),
        Some(Grade::Minor)
    );
    assert_eq!(
        g(entry("Claude Code v2.1.347", "", ""), feed),
        Some(Grade::Minor)
    );
    assert_eq!(
        g(entry("Announcing Rust 1.100.0", "", ""), feed),
        Some(Grade::New)
    );
    assert_eq!(
        g(entry("Something", "Text", "Fix"), Format::Changelog),
        Some(Grade::Minor)
    );
    assert_eq!(
        g(
            entry("Package firewall now supports Python packages", "", ""),
            feed
        ),
        Some(Grade::New)
    );
    assert_eq!(
        g(
            entry("Hello Developer: December 2026", "A letter.", ""),
            feed
        ),
        None,
        "unklar → KI"
    );
    let mut due = entry("tts-1", "", "deprecation");
    due.due = Some(NOW + 40 * 86_400);
    assert_eq!(g(due, Format::Deprecations), Some(Grade::Breaking));
}

#[test]
fn fristen_nah_und_dringend() {
    let at = |days: i64| NOW + days * 86_400;
    assert_eq!(days_left(at(31), NOW), 31);
    assert_eq!(closeness(at(31), NOW), Closeness::Far);
    assert_eq!(closeness(at(30), NOW), Closeness::Near);
    assert_eq!(closeness(at(8), NOW), Closeness::Near);
    assert_eq!(closeness(at(7), NOW), Closeness::Urgent);
    assert_eq!(closeness(at(0), NOW), Closeness::Urgent);
    assert_eq!(closeness(at(-1), NOW), Closeness::Past);
    // Mittag UTC des Tages zählt als der Tag.
    assert_eq!(days_left(noon(day(2026, 12, 15)), NOW), 1);
}

#[test]
fn umgeschriebener_absatz_gleicher_text() {
    assert!(same_text(
        "Use an Admin API key to read and update your organization's profile and settings.",
        "Use an Admin API key to read and change your organization's profile, settings and tiers."
    ));
    assert!(!same_text(
        "GPT-6.3 Astra is available",
        "Persistent reasoning is now in beta"
    ));
}

// ---- Runde mit der Datenbank ------------------------------------------------

type Pages = std::sync::Mutex<std::collections::HashMap<String, String>>;

fn fake_fetch(pages: &Pages) -> impl Fn(&str, Kind) -> Result<Fetched, String> + Sync + '_ {
    move |url, kind| {
        assert_eq!(kind, Kind::Changelog);
        pages
            .lock()
            .unwrap()
            .get(url)
            .map(|b| Fetched {
                body: b.as_bytes().to_vec(),
                content_type: Some("text/markdown".into()),
                ..Default::default()
            })
            .ok_or_else(|| "HTTP 404".to_string())
    }
}

fn pages(list: &[(&str, String)]) -> Pages {
    std::sync::Mutex::new(
        list.iter()
            .map(|(u, b)| (u.to_string(), b.clone()))
            .collect(),
    )
}

const PAGE: &str = "https://example.com/changelog.md";
const DEPR: &str = "https://example.com/deprecations.md";

fn site(db: &Db) -> (i64, Vec<Channel>) {
    let a = db
        .dev_follow_site(PAGE, "Beispiel", Format::Changelog, NOW)
        .unwrap();
    db.dev_follow_site(DEPR, "Beispiel Fristen", Format::Deprecations, NOW)
        .unwrap();
    (a, db.dev_channels().unwrap())
}

fn md(days: &[(&str, &str)]) -> String {
    let mut s = String::from("# Changelog\n\n## December, 2026\n\n");
    for (d, text) in days {
        s.push_str(&format!("### {d}\n\nFeature\n\n{text}\n\n"));
    }
    s
}

fn table(rows: &[(&str, &str)]) -> String {
    let mut s =
        String::from("| Shutdown date | Model | Recommended replacement |\n| --- | --- | --- |\n");
    for (d, m) in rows {
        s.push_str(&format!("| {d} | `{m}` | `new-{m}` |\n"));
    }
    s
}

#[test]
fn erster_abruf_still_dann_meldungen() {
    let mut db = Db::open_in_memory().unwrap();
    site(&db);
    let pages = pages(&[
        (
            PAGE,
            md(&[
                ("Dec 11", "Old thing is now available."),
                ("Dec 10", "Another feature launched."),
            ]),
        ),
        (
            DEPR,
            table(&[("Jan 20, 2027", "nah-genug"), ("Mar 1, 2027", "weit-weg")]),
        ),
    ]);
    let fetch = fake_fetch(&pages);
    let r = work::step(&mut db, &fetch, NOW, false).unwrap();
    assert_eq!((r.looked, r.failed), (2, 0));
    assert!(r.news.is_empty(), "erster Abruf still: {:?}", r.news);
    assert_eq!(db.dev_items(50).unwrap().len(), 2, "aber in der Ansicht");
    assert_eq!(db.dev_deadlines(NOW).unwrap().len(), 2);
    assert!(db.ticker(10).unwrap().is_empty());
    // Nicht fällig: nichts geholt.
    assert_eq!(
        work::step(&mut db, &fetch, NOW + 60, false).unwrap().looked,
        0
    );

    // Neu: ein Breaking-Eintrag, eine neue Frist; ein Absatz umgeschrieben.
    pages.lock().unwrap().insert(
        PAGE.into(),
        md(&[
            ("Dec 14", "The v1 endpoint is removed. Migrate to v2."),
            ("Dec 11", "Old thing is now available for everyone."),
            ("Dec 10", "Another feature launched."),
        ]),
    );
    pages.lock().unwrap().insert(
        DEPR.into(),
        table(&[
            ("Jan 20, 2027", "nah-genug"),
            ("Jan 2, 2027", "neu-und-nah"),
            ("Mar 1, 2027", "weit-weg"),
        ]),
    );
    let r = work::step(&mut db, &fetch, NOW + 2 * 3_600, true).unwrap();
    assert_eq!(
        db.dev_items(50).unwrap().len(),
        3,
        "umgeschrieben = kein neuer Eintrag"
    );
    let got: Vec<(Prio, &str)> = r.news.iter().map(|n| (n.prio, n.title.as_str())).collect();
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0].0, Prio::High);
    assert!(got[0].1.starts_with("The v1 endpoint is removed"));
    assert_eq!(got[1], (Prio::High, "neu-und-nah läuft ab"));
    assert!(r.news.iter().all(|n| n.source == Source::Developer));
    assert_eq!(db.ticker(10).unwrap().len(), 2);
    // Meldung nur mit Hauptschalter, Vorgabe: nur Hoch.
    assert!(crate::notify::notes(&NotifySettings::default(), &r.news).is_empty());
    let on = NotifySettings {
        enabled: true,
        ..Default::default()
    };
    assert_eq!(crate::notify::notes(&on, &r.news).len(), 2);
    assert!(!on.notifies(Source::Developer, Prio::Mid));

    // Eine Woche später: „nah-genug“ (20.1.) rückt in die 30 Tage → einmal.
    let r = work::step(&mut db, &fetch, NOW + 7 * 86_400, true).unwrap();
    let got: Vec<&str> = r.news.iter().map(|n| n.title.as_str()).collect();
    assert_eq!(got, ["nah-genug läuft ab"]);
    assert_eq!(r.news[0].prio, Prio::High);
    let r = work::step(&mut db, &fetch, NOW + 8 * 86_400, true).unwrap();
    assert!(r.news.is_empty(), "nur einmal");
}

#[test]
fn fehler_warten_laenger_und_abgeschaltete_ruhen() {
    let mut db = Db::open_in_memory().unwrap();
    let (vendor, _) = site(&db);
    let pages = pages(&[]);
    let fetch = fake_fetch(&pages);
    let r = work::step(&mut db, &fetch, NOW, false).unwrap();
    assert_eq!(r.failed, 2);
    let c = &db.dev_channels().unwrap()[0];
    assert_eq!(c.last_error.as_deref(), Some("HTTP 404"));
    assert!(c.next_at.unwrap() > NOW + 60);
    assert_eq!(
        work::next_error("HTTP 429 retry-after=600", 0, NOW, 1),
        NOW + 600
    );
    let n = |fails| work::next_error("HTTP 500", fails, NOW, 1) - NOW;
    assert!(n(3) > n(0) && n(20) <= work::MAX_BACKOFF_SECS * 6 / 5);
    // Abgeschaltet: nie fällig.
    db.dev_set_off(vendor, &[presets::CUSTOM_CHANNEL.to_string()])
        .unwrap();
    assert!(
        db.dev_due(NOW + 86_400)
            .unwrap()
            .iter()
            .all(|c| c.vendor_id != vendor)
    );
}

#[test]
fn eintraege_ohne_datum_bekommen_die_zeit_des_ersten_sehens() {
    let feed = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Blog</title>
        <item><title>Post ohne Datum</title><link>https://example.com/a</link><guid>a</guid></item>
        </channel></rss>"#;
    let url = "https://example.com/feed.xml";
    let mut db = Db::open_in_memory().unwrap();
    db.dev_follow_site(url, "Blog", Format::Feed, NOW).unwrap();
    let pages = pages(&[(url, feed.to_string())]);
    work::step(&mut db, &fake_fetch(&pages), NOW, false).unwrap();
    let items = db.dev_items(10).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].at, NOW);
    assert_eq!(items[0].url.as_deref(), Some("https://example.com/a"));
}

#[test]
fn vorlage_folgen_und_kanaele_abwaehlen() {
    let db = Db::open_in_memory().unwrap();
    let openai = presets::vendor("openai").unwrap();
    let id = db.dev_follow(openai, &["forum".to_string()], NOW).unwrap();
    let channels = db.dev_channels().unwrap();
    assert_eq!(channels.len(), openai.channels.len());
    let codex = channels.iter().find(|c| c.key == "codex").unwrap();
    assert_eq!(codex.only, ["Codex"]);
    assert!(codex.skip_pre);
    assert!(channels.iter().find(|c| c.key == "forum").unwrap().off);
    assert_eq!(db.dev_off(id).unwrap(), ["forum"]);
    // Nochmals: gleiche Kanäle, neue Auswahl.
    db.dev_follow(openai, &[], NOW).unwrap();
    assert_eq!(db.dev_channels().unwrap().len(), openai.channels.len());
    assert!(db.dev_off(id).unwrap().is_empty());
    db.dev_unfollow(id).unwrap();
    assert!(db.dev_channels().unwrap().is_empty());
    // Jede Vorlage: gültige Adressen, eindeutige Schlüssel.
    for v in presets::VENDORS {
        let mut keys: Vec<&str> = v.channels.iter().map(|c| c.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), v.channels.len(), "{}", v.key);
        for c in v.channels {
            assert!(crate::links::safe_link(c.url).is_some(), "{}", c.url);
        }
    }
}

#[test]
fn ki_nur_fuer_unklares_mit_kurztitel() {
    let url = "https://example.com/feed.xml";
    let mut db = Db::open_in_memory().unwrap();
    db.dev_follow_site(url, "Blog", Format::Feed, NOW).unwrap();
    let feed = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Blog</title>
        <item><title>Hello Developer: December</title><description>The old v1 API gets removed soon.</description><guid>a</guid><pubDate>Mon, 14 Dec 2026 09:00:00 GMT</pubDate></item>
        <item><title>A letter to you</title><description>We wrote about our year.</description><guid>b</guid><pubDate>Mon, 14 Dec 2026 08:00:00 GMT</pubDate></item>
        <item><title>Package firewall now supports Python</title><guid>c</guid><pubDate>Mon, 14 Dec 2026 07:00:00 GMT</pubDate></item>
        </channel></rss>"#;
    let pages = pages(&[(url, feed.to_string())]);
    work::step(&mut db, &fake_fetch(&pages), NOW, false).unwrap();
    let jobs = db.dev_ai_jobs(10).unwrap();
    // „removed“ entscheidet der Code, die Firewall auch; nur der Brief bleibt.
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].title, "A letter to you");
    let fake = crate::ai::fake::Fake::inventing();
    let settings = crate::settings::AiSettings::default();
    let report = ai::step(&mut db, &fake, &settings, NOW).unwrap();
    assert_eq!((report.requests, report.saved), (1, 1));
    assert_eq!(fake.tasks()[0].kind, crate::ai::TaskKind::DevEntries);
    assert!(fake.tasks()[0].user.contains("<entry id=\"0\">"));
    let letter = db
        .dev_items(10)
        .unwrap()
        .into_iter()
        .find(|i| i.title == "A letter to you")
        .unwrap();
    assert_eq!(letter.grade, Some(Grade::New));
    assert!(letter.by_ai);
    assert_eq!(
        ai::step(&mut db, &fake, &settings, NOW).unwrap().requests,
        0,
        "nicht nochmal"
    );
    // Die Antwort wird geprüft.
    let checked = ai::check(
        r#"{"entries":[{"id":0,"grade":"breaking","title_de":" „Alte API fällt weg“ "},
                       {"id":5,"grade":"new","title_de":"zu weit"},
                       {"id":1,"grade":"wichtig","title_de":"unbekannte Stufe"}]}"#,
        2,
    )
    .unwrap();
    assert_eq!(
        checked,
        [(0, Grade::Breaking, "Alte API fällt weg".to_string())]
    );
}

#[test]
fn migration_von_schema_15() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("brisa.db");
    {
        let db = Db::open(&path).unwrap();
        db.dev_follow(presets::vendor("rust").unwrap(), &[], NOW)
            .unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(crate::db::UNDO_18).unwrap();
        conn.execute_batch(crate::db::UNDO_16).unwrap();
        conn.execute_batch("PRAGMA user_version = 15;").unwrap();
    }
    let db = Db::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), crate::db::SCHEMA_VERSION);
    assert!(db.dev_vendors().unwrap().is_empty());
    db.dev_follow(presets::vendor("rust").unwrap(), &[], NOW)
        .unwrap();
    assert_eq!(db.dev_channels().unwrap().len(), 1);
}
