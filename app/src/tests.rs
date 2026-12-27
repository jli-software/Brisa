//! Interface tests without a screen and without network: the fetcher is a
//! fake that serves the files from `testdaten/`.

// No `use super::*`: gpui-kit's glob would bring GPUI's `test` macro along
// and hide Rust's `#[test]`.
use std::path::Path;
use std::sync::Arc;

use brisa_core::ai::fake::Fake;
use brisa_core::ai::{AiProvider, JobState, Mark, Rating, Style, TaskKind};
use brisa_core::db::{Db, Filter, ImageState};
use brisa_core::fetch::{Fetched, Kind};
use brisa_core::images::Cache;
use brisa_core::secret::{KeyStore, MemoryKeyStore};
use brisa_core::topic::Topic;
use gpui_kit::{
    AppContext as _, ClipboardItem, Entity, ExternalPaths, FileDropEvent, Modifiers,
    TestAppContext, VisualTestContext, point, px,
};

use crate::view::{Brisa, FetchFn, Options, ProviderFn};
use crate::{bind_keys, theme};

fn testdaten(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../testdaten")
            .join(name),
    )
    .unwrap()
}

fn ok(body: Vec<u8>, content_type: &str) -> Result<Fetched, String> {
    Ok(Fetched {
        content_type: Some(content_type.into()),
        body,
        not_modified: false,
        final_url: None,
        ..Default::default()
    })
}

/// Serves `rss2.xml` for heise Security, `atom.xml` for Simon Willison,
/// a 404 for everything else (pages, images, icons too).
fn fake_fetch() -> FetchFn {
    Arc::new(move |url: &str, _kind: Kind| {
        if url.contains("heise.de/security") {
            ok(testdaten("rss2.xml"), "application/xml")
        } else if url.contains("simonwillison") {
            ok(testdaten("atom.xml"), "application/xml")
        } else {
            Err("HTTP 404".into())
        }
    })
}

/// Only The Decoder (category KI): `bilder-atom.xml` without dates, so
/// both entries count as new and get their images. The thumbnail of the
/// first one loads (`bild.png`), the image of the second one is missing
/// (404: topic picture); The Decoder's home page names its icon.
fn image_fetch() -> FetchFn {
    Arc::new(move |url: &str, kind: Kind| match (kind, url) {
        (Kind::Feed, u) if u.contains("the-decoder") => {
            let feed = String::from_utf8(testdaten("bilder-atom.xml"))
                .unwrap()
                .replace("<updated>2025-12-11T10:00:00Z</updated>", "")
                .replace("<updated>2025-12-10T10:00:00Z</updated>", "");
            ok(feed.into_bytes(), "application/atom+xml")
        }
        (Kind::Image, "https://atom.example/media/thumb.png") => {
            ok(testdaten("bild.png"), "image/png")
        }
        (Kind::Page, "https://atom.example/") => ok(testdaten("artikel.html"), "text/html"),
        (Kind::Icon, "https://atom.example/apple-touch-icon.png") => {
            ok(testdaten("bild.png"), "image/png")
        }
        _ => Err("HTTP 404".into()),
    })
}

/// heise Security (German) and Simon Willison without dates: every entry
/// counts as new, so it lies within the AI's 7 days.
fn ai_fetch() -> FetchFn {
    ai_fetch_when(Arc::new(std::sync::atomic::AtomicBool::new(true)))
}

/// [`ai_fetch`]; Simon Willison only once `simon` is set (before: 404).
fn ai_fetch_when(simon: Arc<std::sync::atomic::AtomicBool>) -> FetchFn {
    Arc::new(move |url: &str, _kind: Kind| {
        let undated = |name: &str| {
            let text = String::from_utf8(testdaten(name)).unwrap();
            let mut out = String::new();
            for line in text.lines() {
                let l = line.trim_start();
                if !(l.starts_with("<pubDate>")
                    || l.starts_with("<updated>")
                    || l.starts_with("<published>"))
                {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            out.into_bytes()
        };
        if url.contains("heise.de/security") {
            ok(undated("rss2.xml"), "application/xml")
        } else if url.contains("simonwillison") && simon.load(std::sync::atomic::Ordering::SeqCst) {
            ok(undated("atom.xml"), "application/xml")
        } else {
            Err("HTTP 404".into())
        }
    })
}

/// The AI of a test window: where the key lives and the fake behind it.
struct Ai {
    keys: Arc<MemoryKeyStore>,
    fake: Arc<Fake>,
    /// The Codex home with the sign-in (`None`: no Codex on this system).
    codex_home: Option<std::path::PathBuf>,
    /// The fake behind the ChatGPT subscription (counts as Codex).
    codex: Arc<Fake>,
}

impl Ai {
    fn without_key() -> Self {
        Self {
            keys: Arc::new(MemoryKeyStore::default()),
            fake: Arc::new(Fake::inventing()),
            codex_home: None,
            codex: Arc::new(Fake::inventing().as_codex()),
        }
    }

    fn with_key(fake: Fake) -> Self {
        Self {
            keys: Arc::new(MemoryKeyStore::with("sk-ant-test-0000000000000000")),
            fake: Arc::new(fake),
            codex_home: None,
            codex: Arc::new(Fake::inventing().as_codex()),
        }
    }

    /// Codex: `home` as Codex home (with or without `auth.json`).
    fn with_codex(mut self, home: &Path) -> Self {
        self.codex_home = Some(home.to_path_buf());
        self
    }

    fn provider(&self) -> ProviderFn {
        let (fake, codex) = (self.fake.clone(), self.codex.clone());
        Arc::new(move |access: &brisa_core::ai::Access| {
            Ok(match access {
                brisa_core::ai::Access::Key(_) | brisa_core::ai::Access::DeepSeek(_) => {
                    fake.clone() as Arc<dyn brisa_core::ai::Provider>
                }
                brisa_core::ai::Access::Codex { .. } => codex.clone(),
            })
        })
    }
}

/// The test feeds are from December 2025: the interface tests keep them
/// (no deleting after 60 days, nothing read on the first fetch).
/// The tests of 0.1–0.8 see the list with the sidebar (stage 9: the
/// wall and the rail have their own tests in `tests/start.rs`).
const KEEP_TEST_DATA: &str = "[feeds]\nkeep_days = 0\nfirst_read_days = 0\n\n\
                              [view]\nstart = \"list\"\nsidebar = true\n";

/// `settings.toml` with a profile (Exchange) and `extra` lines in `[ai]`.
pub(super) fn write_settings(dir: &Path, extra: &str) {
    std::fs::write(
        dir.join("settings.toml"),
        format!("[ai]\nproducts = [\"Exchange\"]\n{extra}\n{KEEP_TEST_DATA}"),
    )
    .unwrap();
}

fn window<'a>(
    dir: &Path,
    cx: &'a mut TestAppContext,
) -> (Entity<Brisa>, &'a mut VisualTestContext) {
    window_with(dir, fake_fetch(), cx)
}

fn window_with<'a>(
    dir: &Path,
    fetch: FetchFn,
    cx: &'a mut TestAppContext,
) -> (Entity<Brisa>, &'a mut VisualTestContext) {
    window_ai(dir, fetch, &Ai::without_key(), cx)
}

fn window_ai<'a>(
    dir: &Path,
    fetch: FetchFn,
    ai: &Ai,
    cx: &'a mut TestAppContext,
) -> (Entity<Brisa>, &'a mut VisualTestContext) {
    // German unless a test switches (only this thread: tests run side by
    // side).
    brisa_core::i18n::pin_thread(brisa_core::i18n::Lang::De);
    cx.update(|cx| {
        crate::fonts::init(cx);
        gpui_kit::init(cx);
        theme::init(cx);
        bind_keys(cx);
    });
    let db_path = dir.join("brisa.db");
    let settings_path = brisa_core::settings::settings_file(dir);
    if !settings_path.exists() {
        std::fs::write(&settings_path, KEEP_TEST_DATA).unwrap();
    }
    let keys = ai.keys.clone() as Arc<dyn KeyStore>;
    let provider = ai.provider();
    let dir = dir.to_path_buf();
    let mut brisa = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            Brisa::new(
                Options {
                    db_path,
                    images: Cache::in_data_dir(&dir),
                    fetch,
                    auto_refresh: false,
                    title_bar: false,
                    settings_path,
                    keys,
                    provider,
                    codex_home: ai.codex_home.clone(),
                    updates: crate::updates::Updates::Off(crate::updates::Why::Disabled),
                    // Tests never open an app (see `tests/ask.rs`).
                    open: Arc::new(|_: &str| Err("Test: nichts öffnen".into())),
                    notify: crate::status::recorder().0,
                },
                window,
                cx,
            )
        });
        brisa = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let brisa = brisa.unwrap();
    // The tests before stage 18 look at everything („Alle“ in the
    // sidebar); the spaces have their own (`tests/spaces.rs`).
    vcx.update(|_, cx| {
        brisa.update(cx, |b, cx| {
            b.cross = None;
            b.reload();
            cx.notify();
        })
    });
    (brisa, vcx)
}

fn primary(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("cmd-{key}")
    } else {
        format!("ctrl-{key}")
    }
}

/// Ctrl+R and wait for the refresh and the images after it. The test
/// executor usually finishes it within the keystroke already; the fetch
/// threads are real ones.
fn refresh(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| brisa.update(cx, |b, _| b.status = "".into()));
    cx.simulate_keystrokes(&primary("r"));
    for _ in 0..400 {
        cx.run_until_parked();
        let (refreshing, images, status) = cx.update(|_, cx| {
            let b = brisa.read(cx);
            (b.refreshing, b.loading_images, b.status.clone())
        });
        if !refreshing && !images && status.starts_with("Aktualisiert") {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("Abruf endet nicht");
}

/// Waits until the AI is idle.
fn wait_ai(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) {
    for _ in 0..400 {
        cx.run_until_parked();
        if !cx.update(|_, cx| brisa.read(cx).ai.running) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("KI wird nicht fertig");
}

/// `debug_bounds` wants a `&'static str`.
fn selector(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} nicht sichtbar"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn erster_start_fuellt_startquellen_ein(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let names: Vec<_> = b.categories.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Security", "Microsoft", "KI"]);
        assert!(b.sources.len() >= 10, "{}", b.sources.len());
        assert!(b.articles.is_empty());
        assert!(b.current.is_none());
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("nav-all").is_some());
    assert!(cx.debug_bounds("refresh").is_some());
}

#[gpui_kit::test]
fn aktualisieren_holt_artikel_und_merkt_fehler(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    refresh(&brisa, cx);
    let golem = cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.articles.len(), 5, "3 aus RSS, 2 aus Atom");
        assert_eq!(b.unread_total, 5);
        // Neueste oben; ohne Datum zählt die Zeit des Abrufs.
        assert_eq!(b.articles[0].title, "(ohne Titel)");
        assert_eq!(b.articles[1].title, "Neues Modell & alte Fragen");
        let failed = b.sources.iter().filter(|s| s.last_error.is_some()).count();
        assert_eq!(failed, b.sources.len() - 2);
        assert!(b.status.contains("5 neu"), "{}", b.status);
        assert!(b.status.contains("mit Fehler"), "{}", b.status);
        b.sources
            .iter()
            .find(|s| s.title == "golem Security")
            .unwrap()
            .id
    });
    assert!(cx.debug_bounds("article-0").is_some(), "Liste fehlt");
    assert!(
        cx.debug_bounds(selector(format!("nav-source-{golem}")))
            .is_some()
    );
    // Zweites Aktualisieren: keine Duplikate.
    refresh(&brisa, cx);
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.articles.len(), 5);
        assert!(b.status.contains("0 neu"), "{}", b.status);
    });
}

#[gpui_kit::test]
fn lesen_markiert_gelesen_und_m_schaltet_um(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    refresh(&brisa, cx);
    click(cx, "article-2");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let current = b.current.as_ref().expect("Artikel offen");
        assert_eq!(current.title, "Exchange: Lücke wird aktiv ausgenutzt");
        assert!(current.read);
        assert!(b.articles[2].read);
        assert_eq!(b.unread_total, 4);
        assert_eq!(b.selected, Some(2));
    });
    assert!(cx.debug_bounds("reader-title").is_some());
    assert!(
        cx.debug_bounds("ai-box").is_none(),
        "KI-Kasten noch versteckt"
    );
    assert!(cx.debug_bounds("open-browser").is_some());

    cx.simulate_keystrokes("m");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(!b.current.as_ref().unwrap().read);
        assert!(!b.articles[2].read);
        assert_eq!(b.unread_total, 5);
    });
    // Die Datenbank hat es auch.
    let db = Db::open(&dir.path().join("brisa.db")).unwrap();
    assert_eq!(db.unread_total().unwrap(), 5);

    // j/k blättern und öffnen.
    cx.simulate_keystrokes("j");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.selected, Some(3));
        assert!(b.articles[3].read);
    });
    cx.simulate_keystrokes("k k k");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).selected, Some(0)));
    cx.simulate_keystrokes("k");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).selected, Some(0)));
}

#[gpui_kit::test]
fn kategorie_und_quelle_filtern(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    refresh(&brisa, cx);
    let (security, ki, heise) = cx.update(|_, cx| {
        let b = brisa.read(cx);
        let heise = b
            .sources
            .iter()
            .find(|s| s.title == "heise Security")
            .unwrap()
            .id;
        (b.categories[0].id, b.categories[2].id, heise)
    });
    click(cx, selector(format!("nav-category-{ki}")));
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.filter, Filter::Category(ki));
        assert_eq!(b.articles.len(), 2);
        assert!(
            b.articles
                .iter()
                .all(|a| a.source_title == "Simon Willison")
        );
    });
    click(cx, selector(format!("nav-category-{security}")));
    cx.update(|_, cx| assert_eq!(brisa.read(cx).articles.len(), 3));
    click(cx, selector(format!("nav-source-{heise}")));
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.filter, Filter::Source(heise));
        assert_eq!(b.articles.len(), 3);
    });
    click(cx, "nav-all");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).articles.len(), 5));
}

#[gpui_kit::test]
fn bilder_kommen_nach_sonst_themenbild(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window_with(dir.path(), image_fetch(), cx);
    refresh(&brisa, cx);
    let (ki, decoder) = cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.articles.len(), 2);
        // Gleiche Zeit: der zweite Eintrag steht oben.
        assert_eq!(b.articles[0].title, "Bild im Inhalt, relativ zum Artikel");
        assert_eq!(b.articles[0].image_state, ImageState::Failed);
        assert_eq!(b.articles[1].image_state, ImageState::Ok);
        assert!(
            b.articles.iter().all(|a| a.topic == Topic::Ai),
            "Kategorie KI"
        );
        let decoder = b.sources.iter().find(|s| s.title == "The Decoder").unwrap();
        assert_eq!(decoder.icon_state, ImageState::Ok);
        (b.categories[2].id, decoder.id)
    });
    // Liste: Miniatur bzw. Themenbild, Farbpunkt der Kategorie.
    assert!(cx.debug_bounds("thumb-1-bild").is_some(), "Miniatur fehlt");
    assert!(
        cx.debug_bounds("thumb-0-thema").is_some(),
        "Themenbild fehlt"
    );
    assert!(
        cx.debug_bounds(selector(format!("dot-category-{ki}")))
            .is_some()
    );
    assert!(
        cx.debug_bounds(selector(format!("nav-source-{decoder}")))
            .is_some()
    );
    let cached = std::fs::read_dir(dir.path().join("bilder"))
        .unwrap()
        .count();
    assert_eq!(cached, 5, "klein, mittel, gross, Icon in zwei Grössen");

    // Lesebereich mit Bild, Abzeichen und Lesezeit.
    click(cx, "article-1");
    assert!(cx.debug_bounds("hero-bild").is_some());
    assert!(cx.debug_bounds("badge-source").is_some());
    assert!(cx.debug_bounds("badge-category").is_some());
    assert!(cx.debug_bounds("reader-meta").is_some());

    // Ohne Bild: Themenbild; Text in Blöcken.
    click(cx, "article-0");
    assert!(cx.debug_bounds("hero-thema").is_some());
    assert!(cx.debug_bounds("hero-bild").is_none());
    assert!(cx.debug_bounds("block-0-titel").is_some(), "Zwischentitel");
    assert!(cx.debug_bounds("block-1-zitat").is_some(), "Zitat");
    assert!(cx.debug_bounds("block-2-liste").is_some(), "Aufzählung");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let current = b.current.as_ref().unwrap();
        assert_eq!(current.category_name, "KI");
        assert_eq!(
            current.content,
            "## Zwischentitel\n\n> Ein Zitat.\n\n• Punkt"
        );
    });

    // Zweites Aktualisieren: nichts doppelt geladen.
    refresh(&brisa, cx);
    let cached_again = std::fs::read_dir(dir.path().join("bilder"))
        .unwrap()
        .count();
    assert_eq!(cached_again, cached);
}

#[gpui_kit::test]
fn ki_stuft_ein_sortiert_und_filtert(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let ai = Ai::with_key(Fake::inventing().refuse_titles("Nur aktualisiert"));
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    let refused = cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.articles.len(), 5);
        // Brisantes oben, obwohl andere neuer sind.
        assert_eq!(b.articles[0].title, "Exchange: Lücke wird aktiv ausgenutzt");
        assert_eq!(b.articles[0].rating, Some(Rating::Critical));
        assert_eq!(b.counts.mine, 1);
        assert_eq!(b.ai.open, 0, "{:?}", b.ai);
        assert_eq!(b.ai.problem, None);
        let (text, alarm) = b.ai_status_text();
        assert!(text.contains("alles eingestuft"), "{text}");
        assert!(!alarm);
        b.articles
            .iter()
            .position(|a| a.title == "Nur aktualisiert")
            .unwrap()
    });
    assert!(cx.debug_bounds("rating-0-critical").is_some());
    // Alles in Ordnung: keine KI-Zeile, die Statuszeile bleibt kurz.
    assert!(cx.debug_bounds("ai-status").is_none());
    // Ein Überblick-Paket je Art (heise: Sicherheit, Simon Willison:
    // News), dazu die Hälften rund um den abgelehnten Artikel und
    // Lesehilfen für 🔴 und ⭐.
    let tasks = ai.fake.tasks();
    let overview = |style| {
        tasks
            .iter()
            .any(|t| t.kind == TaskKind::Overview && t.style == style && t.ids.len() >= 2)
    };
    assert!(overview(Style::Security), "ein Paket Sicherheit");
    assert!(overview(Style::News), "ein Paket News");
    assert!(
        tasks
            .iter()
            .all(|t| t.kind != TaskKind::Overview || t.ids.len() < 5),
        "nie gemischt"
    );
    assert!(tasks.iter().any(|t| t.kind == TaskKind::Reading));
    // Deutsche Quelle: Titel bleibt (die Pakete laufen gleichzeitig, die
    // Reihenfolge ist offen).
    assert!(tasks.iter().any(|t| t.kind == TaskKind::Overview
        && t.style == Style::Security
        && t.user.contains("same_language=\"yes\"")));

    // 🔴 öffnen (deutsche Quelle): Einschätzung, Begründung, kein Umschalter.
    click(cx, "article-0");
    assert!(cx.debug_bounds("ai-box").is_some());
    assert!(cx.debug_bounds("ai-assessment").is_some());
    // Etappe 19: Vorspann ohne Überschrift, „Betrifft dich“ als eine Zeile.
    assert!(cx.debug_bounds("ai-heading-FÜR DICH").is_none());
    assert!(cx.debug_bounds("reader-extras").is_none(), "nur bei News");
    assert!(cx.debug_bounds("ai-reason").is_some());
    assert!(cx.debug_bounds("ai-placeholder").is_none());
    assert!(
        cx.debug_bounds("reading-toggle").is_none(),
        "deutsch: Original"
    );
    assert!(cx.debug_bounds("reading-pending").is_none());
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let current = b.current.as_ref().unwrap();
        assert_eq!(current.language.as_deref(), Some("de"));
        assert_eq!(current.reading_de, None);
    });

    // Abgelehnt: Hinweis statt Einschätzung, keine neue Anfrage.
    let before = ai.fake.tasks().len();
    click(cx, selector(format!("article-{refused}")));
    wait_ai(&brisa, cx);
    assert!(cx.debug_bounds("ai-placeholder").is_some());
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.current.as_ref().unwrap().overview, JobState::Refused);
    });
    assert_eq!(ai.fake.tasks().len(), before);

    // ⚪ öffnen: Lesehilfe kommt beim Öffnen.
    let info = cx.update(|_, cx| {
        brisa
            .read(cx)
            .articles
            .iter()
            .position(|a| a.title == "Zweiter Artikel")
            .unwrap()
    });
    click(cx, selector(format!("article-{info}")));
    wait_ai(&brisa, cx);
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let current = b.current.as_ref().unwrap();
        assert_eq!(current.summary, JobState::Done);
        assert!(current.assessment_de.is_some());
    });
    assert!(cx.debug_bounds("ai-assessment").is_some());
    // ⚪: kein „Betrifft dich“, keine Überschrift.
    assert!(cx.debug_bounds("ai-heading-KURZ GESAGT").is_none());
    assert!(cx.debug_bounds("ai-box").is_none());
    assert!(cx.debug_bounds("ai-reason").is_none());

    // „Betrifft mich“: nur das 🔴.
    click(cx, "nav-mine");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.filter, Filter::Mine);
        assert_eq!(b.articles.len(), 1);
        assert_eq!(b.articles[0].rating, Some(Rating::Critical));
    });
}

/// The index of the article with `title` in the list.
fn position(brisa: &Entity<Brisa>, cx: &mut VisualTestContext, title: &str) -> usize {
    cx.update(|_, cx| {
        brisa
            .read(cx)
            .articles
            .iter()
            .position(|a| a.title == title)
            .unwrap_or_else(|| panic!("{title} fehlt"))
    })
}

#[gpui_kit::test]
fn lesefassung_und_umschalter(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let ai = Ai::with_key(Fake::inventing());
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    // Englische Quelle, News ⭐: die Lesefassung kommt von selbst.
    let ix = position(&brisa, cx, "Neues Modell & alte Fragen");
    click(cx, selector(format!("article-{ix}")));
    wait_ai(&brisa, cx);
    let reading = cx.update(|_, cx| {
        let b = brisa.read(cx);
        let a = b.current.as_ref().unwrap();
        assert_eq!(a.summary, JobState::Done);
        assert!(!b.show_original);
        a.reading_de.clone().unwrap()
    });
    assert!(reading.starts_with("## Das Wichtigste"), "{reading}");
    assert!(
        ai.fake
            .tasks()
            .iter()
            .any(|t| t.translate && t.kind == brisa_core::ai::TaskKind::Reading)
    );
    // Deutsch zuerst: Einschätzung oben, Zwischentitel der Lesefassung.
    assert!(cx.debug_bounds("ai-assessment").is_some());
    assert!(cx.debug_bounds("reading-toggle").is_some());
    assert!(
        cx.debug_bounds("block-0-titel").is_some(),
        "## Das Wichtigste"
    );
    assert!(cx.debug_bounds("reading-pending").is_none());
    // `t`: Original, nochmals `t`: Deutsch.
    cx.simulate_keystrokes("t");
    cx.update(|_, cx| assert!(brisa.read(cx).show_original));
    assert!(
        cx.debug_bounds("block-0-titel").is_none(),
        "Original ohne Titel"
    );
    click(cx, "reading-toggle");
    cx.update(|_, cx| assert!(!brisa.read(cx).show_original));
    assert!(cx.debug_bounds("block-0-titel").is_some());
    // Umgeschaltet und weiter: der nächste Artikel beginnt wieder deutsch.
    cx.simulate_keystrokes("t");
    cx.simulate_keystrokes("j");
    cx.update(|_, cx| assert!(!brisa.read(cx).show_original));
    // Deutsche Quelle: nichts umzuschalten, `t` tut nichts.
    let ix = position(&brisa, cx, "Exchange: Lücke wird aktiv ausgenutzt");
    click(cx, selector(format!("article-{ix}")));
    cx.simulate_keystrokes("t");
    cx.update(|_, cx| assert!(!brisa.read(cx).show_original));
    assert!(cx.debug_bounds("reading-toggle").is_none());
}

#[gpui_kit::test]
fn waehrend_die_lesefassung_entsteht_steht_das_original_da(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let ai = Ai::with_key(Fake::inventing());
    // Anthropic überlastet: die KI wartet, der Artikel bleibt offen.
    ai.fake.fail_with(brisa_core::ai::AiError::Busy {
        status: 529,
        retry_after: None,
    });
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    let ix = position(&brisa, cx, "Neues Modell & alte Fragen");
    click(cx, selector(format!("article-{ix}")));
    wait_ai(&brisa, cx);
    assert!(cx.debug_bounds("reading-pending").is_some());
    assert!(cx.debug_bounds("ai-placeholder").is_some());
    assert!(cx.debug_bounds("reading-toggle").is_none());
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(b.ai.problem.as_ref().unwrap().is_transient());
        assert_eq!(b.current.as_ref().unwrap().reading_de, None);
    });
}

#[gpui_kit::test]
fn ohne_schluessel_keine_ki_aber_sicherheitsnetz(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let ai = Ai::without_key();
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    assert!(ai.fake.tasks().is_empty());
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.articles[0].title, "Exchange: Lücke wird aktiv ausgenutzt");
        assert_eq!(
            b.articles[0].rating,
            Some(Rating::Relevant),
            "Sicherheitsnetz"
        );
        assert_eq!(b.counts.mine, 1);
        let (text, alarm) = b.ai_status_text();
        assert!(text.contains("kein API-Schlüssel"), "{text}");
        assert!(alarm);
    });
    assert!(cx.debug_bounds("rating-0-relevant").is_some());
    click(cx, "article-0");
    assert!(cx.debug_bounds("ai-box").is_some());
    assert!(cx.debug_bounds("ai-reason").is_some());
    assert!(
        cx.debug_bounds("ai-placeholder").is_none(),
        "ohne KI kein Warten"
    );
    assert!(cx.debug_bounds("reading-pending").is_none());
}

#[gpui_kit::test]
fn ohne_schluesselbund_klare_meldung_statt_absturz(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let ai = Ai {
        keys: Arc::new(MemoryKeyStore::missing()),
        fake: Arc::new(Fake::inventing()),
        codex_home: None,
        codex: Arc::new(Fake::inventing().as_codex()),
    };
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    assert!(ai.fake.tasks().is_empty());
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(!b.ai.has_key);
        assert_eq!(
            b.ai.no_keyring.as_deref(),
            Some(brisa_core::secret::no_keyring())
        );
        let (text, alarm) = b.ai_status_text();
        assert!(text.contains("kein Schlüsselbund"), "{text}");
        assert!(alarm);
        // Das Sicherheitsnetz läuft trotzdem.
        assert_eq!(b.articles[0].rating, Some(Rating::Relevant));
    });
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-ki");
    assert!(cx.debug_bounds("settings-key-status").is_some());
    // Speichern geht ohne Schlüsselbund (nur das Profil).
    cx.update(|_, cx| {
        brisa.update(cx, |b, cx| {
            b.apply_settings(brisa_core::settings::Settings::default(), None, cx)
                .unwrap();
        })
    });
}

#[gpui_kit::test]
fn budget_aufgebraucht_fragt_nicht(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "budget_chf = 0.0\n");
    let ai = Ai::with_key(Fake::inventing());
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    assert!(ai.fake.tasks().is_empty());
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.ai.open, 5);
        let (text, alarm) = b.ai_status_text();
        assert!(text.contains("Monatsbudget aufgebraucht"), "{text}");
        assert!(alarm);
    });
    click(cx, "article-0");
    assert!(cx.debug_bounds("ai-placeholder").is_none());
}

#[gpui_kit::test]
fn einstellungen_oeffnen_und_speichern(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let ai = Ai::without_key();
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings").is_some(), "Dialog fehlt");
    // Seiten: Allgemein zuerst, dann Radar, KI, Kategorien.
    assert!(cx.debug_bounds("settings-theme-system").is_some());
    assert!(cx.debug_bounds("settings-key-status").is_none());
    click(cx, "settings-tab-radar");
    assert!(cx.debug_bounds("settings-privacy").is_some());
    assert!(cx.debug_bounds("settings-keywords").is_some());
    assert!(
        cx.debug_bounds("settings-companies").is_some(),
        "Firmen (Etappe 20)"
    );
    click(cx, "settings-tab-ki");
    assert!(cx.debug_bounds("settings-key-status").is_some());
    // „Neu einstufen“ steht zuunterst: erst hinscrollen.
    let page = cx.debug_bounds("settings").unwrap();
    cx.simulate_event(gpui_kit::ScrollEvent {
        position: page.center(),
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    click(cx, "settings-rerate");
    assert!(cx.debug_bounds("settings-rerate-ask").is_some());

    // Speichern: Schlüssel in den Schlüsselbund, Profil in settings.toml.
    cx.update(|_, cx| {
        brisa.update(cx, |b, cx| {
            let ai = brisa_core::settings::AiSettings {
                products: vec!["Exchange".into(), "Intune".into()],
                companies: vec!["Contoso".into()],
                budget_chf: 2.0,
                ..Default::default()
            };
            let settings = brisa_core::settings::Settings {
                ai,
                ..Default::default()
            };
            b.apply_settings(settings, Some("sk-ant-test-0000000000000000".into()), cx)
                .unwrap();
        })
    });
    wait_ai(&brisa, cx);
    assert_eq!(
        ai.keys.get(AiProvider::Claude).unwrap().as_deref(),
        Some("sk-ant-test-0000000000000000")
    );
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("Intune"), "{text}");
    assert!(text.contains("companies = [\"Contoso\"]"), "{text}");
    assert!(text.contains("budget_chf = 2.0"), "{text}");
    assert!(!text.contains("sk-ant"), "Schlüssel nie in der Datei");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(b.ai.has_key);
        assert_eq!(b.settings.ai.budget_chf, 2.0);
        // Gleich nach dem Speichern läuft die KI.
        assert!(!ai.fake.tasks().is_empty());
    });
}

#[gpui_kit::test]
fn news_mit_markierungen_und_filtern(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    let ai = Ai::with_key(Fake::inventing());
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    let ix = position(&brisa, cx, "Neues Modell & alte Fragen");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let row = &b.articles[ix];
        assert!(row.important);
        assert_eq!(row.marks, [Mark::NewModel]);
        assert_eq!(row.rating, None, "News: keine Einstufung");
        // Einzeln gezeigt, nicht gebündelt.
        assert!(b.entries.iter().any(|e| matches!(
            e,
            brisa_core::start::Entry::Article { row } if *row == ix
        )));
        assert_eq!(b.counts.important, 1);
        assert!(b.has_news());
    });
    // Liste: Stern und Markierung.
    assert!(
        cx.debug_bounds(selector(format!("important-{ix}")))
            .is_some()
    );
    assert!(cx.debug_bounds("mark-new_model").is_some());
    // Links: ⭐ Wichtig und je Markierung ein Filter.
    for mark in Mark::ALL {
        assert!(
            cx.debug_bounds(selector(format!("nav-mark-{}", mark.key())))
                .is_some()
        );
    }
    click(cx, "nav-important");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.filter, Filter::Important);
        assert_eq!(b.articles.len(), 1);
        assert_eq!(b.articles[0].title, "Neues Modell & alte Fragen");
    });
    click(cx, "nav-mark-law");
    cx.update(|_, cx| assert!(brisa.read(cx).articles.is_empty()));
    click(cx, "nav-mark-new_model");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).articles.len(), 1));
    // Leser: ⭐ vorne in der Kopfzeile, keine Zeile mit Markierungen und
    // Begründung mehr (wiederholte nur den Text), Kurz gesagt, Technisch
    // erklärt.
    click(cx, "article-0");
    wait_ai(&brisa, cx);
    assert!(
        cx.debug_bounds("reader-star").is_some(),
        "⭐ in der Kopfzeile"
    );
    assert!(
        cx.debug_bounds("ai-box").is_none(),
        "keine Markierungszeile"
    );
    assert!(cx.debug_bounds("ai-reason").is_none());
    assert!(cx.debug_bounds("ai-heading-KURZ GESAGT").is_none());
    // Technisch erklärt: eingeklappt unter dem Text.
    assert!(cx.debug_bounds("ai-technical").is_none());
    click(cx, "reader-extras");
    assert!(cx.debug_bounds("ai-technical").is_some());
    assert!(cx.debug_bounds("reading-toggle").is_some(), "englisch");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let a = b.current.as_ref().unwrap();
        assert_eq!(a.ai_style, Some(Style::News));
        assert!(!a.reason_de.as_ref().unwrap().contains("dich"));
    });
}

#[gpui_kit::test]
fn ohne_news_keine_newsfilter(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "\n[ai.categories.KI]\nstyle = \"security\"\n");
    let ai = Ai::with_key(Fake::inventing());
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(!b.has_news());
        assert_eq!(b.settings.ai.style("KI"), Style::Security);
        assert!(b.articles.iter().all(|a| !a.important));
    });
    assert!(cx.debug_bounds("nav-important").is_none());
    assert!(cx.debug_bounds("nav-mark-new_model").is_none());
    assert!(ai.fake.tasks().iter().all(|t| t.style == Style::Security));
}

#[gpui_kit::test]
fn wechsel_der_art_fragt_vorher(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    // Wie bis 0.3.4: „KI“ als Sicherheit.
    write_settings(dir.path(), "\n[ai.categories.KI]\nstyle = \"security\"\n");
    let ai = Ai::with_key(Fake::inventing());
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    assert!(cx.debug_bounds("restyle").is_none());
    let apply = |brisa: &Entity<Brisa>, cx: &mut VisualTestContext, style: Style| {
        cx.update(|_, cx| {
            brisa.update(cx, |b, cx| {
                let mut s = b.settings.ai.clone();
                s.set_category("KI", style, &s.focus("KI"));
                let settings = brisa_core::settings::Settings {
                    ai: s,
                    ..Default::default()
                };
                b.apply_settings(settings, None, cx).unwrap();
            })
        });
        wait_ai(brisa, cx);
    };
    // „KI“ wird News: Rückfrage mit Kosten, keine Anfrage ohne Ja.
    let before = ai.fake.tasks().len();
    apply(&brisa, cx, Style::News);
    assert!(cx.debug_bounds("restyle").is_some());
    assert!(cx.debug_bounds("restyle-detail").is_some());
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let (names, detail) = b.restyle_question().unwrap();
        assert_eq!(names, "„KI“ ist jetzt News");
        assert!(
            detail.starts_with("2 Artikel der letzten 7 Tage"),
            "{detail}"
        );
        assert!(detail.contains("Fr."), "{detail}");
    });
    assert_eq!(ai.fake.tasks().len(), before, "nie still neu aufbereiten");
    // „Nicht jetzt“: weg, nichts passiert.
    click(cx, "restyle-later");
    assert!(cx.debug_bounds("restyle").is_none());
    wait_ai(&brisa, cx);
    assert_eq!(ai.fake.tasks().len(), before);
    // Zurück und wieder hin: die Frage kommt wieder; „Neu aufbereiten“.
    apply(&brisa, cx, Style::Security);
    assert!(cx.debug_bounds("restyle").is_none(), "passt wieder");
    apply(&brisa, cx, Style::News);
    assert!(cx.debug_bounds("restyle").is_some());
    click(cx, "restyle-go");
    wait_ai(&brisa, cx);
    assert!(cx.debug_bounds("restyle").is_none());
    let tasks = ai.fake.tasks();
    assert!(
        tasks[before..]
            .iter()
            .any(|t| t.kind == TaskKind::Overview && t.style == Style::News)
    );
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(b.restyles.is_empty());
        let ix = b
            .articles
            .iter()
            .position(|a| a.title == "Neues Modell & alte Fragen")
            .unwrap();
        assert!(b.articles[ix].important);
    });
}

#[gpui_kit::test]
fn einstellungen_kategorien(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let ai = Ai::without_key();
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    let names = cx.update(|_, cx| {
        brisa
            .read(cx)
            .categories
            .iter()
            .map(|c| c.name.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(names, ["Security", "Microsoft", "KI"]);
    click(cx, "settings-tab-kategorien");
    for ix in 0..3 {
        assert!(
            cx.debug_bounds(selector(format!("settings-category-{ix}")))
                .is_some()
        );
    }
    assert!(cx.debug_bounds("settings-style-hint").is_none());
    // „Microsoft“ auf News: Hinweis, dass Brisa vorher fragt.
    click(cx, "settings-style-1-news");
    assert!(cx.debug_bounds("settings-style-hint").is_some());
    click(cx, "settings-style-1-security");
    assert!(cx.debug_bounds("settings-style-hint").is_none());
    click(cx, "settings-style-1-news");
    // Speichern über den Dialog: nur die Abweichung landet in der Datei.
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let s = &brisa.read(cx).settings.ai;
        assert_eq!(s.style("Microsoft"), Style::News);
        assert_eq!(s.style("Security"), Style::Security);
        assert_eq!(s.focus("KI"), brisa_core::settings::AI_FOCUS);
    });
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("[ai.categories.Microsoft]"), "{text}");
    assert!(!text.contains("[ai.categories.KI]"), "Standard: {text}");
}

/// A press with `clicks` clicks at `at`, released at once.
fn press(cx: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>, clicks: usize) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseUpEvent};
    cx.simulate_event(MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: clicks,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count: clicks,
    });
    cx.run_until_parked();
}

fn selected(cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| {
        let _ = window.draw(cx);
        gpui_kit::base::TextSelection::selected_text(window, cx)
    })
}

/// Pictures drawn side by side through one [`LruImages`].
struct Pictures {
    cache: Entity<crate::view::LruImages>,
    paths: Vec<std::path::PathBuf>,
}

impl gpui_kit::Render for Pictures {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled, div, img, px};
        div()
            .flex()
            .image_cache(self.cache.clone())
            .children(self.paths.iter().map(|p| img(p.clone()).size(px(8.))))
    }
}

/// More pictures on screen than the cache keeps (a snapped window full of
/// tiles), a pause, then a new picture first in line: none of the pictures
/// on screen may be dropped and loaded anew – that made them blink.
#[gpui_kit::test]
fn bilder_auf_dem_schirm_bleiben(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<_> = (0..8)
        .map(|i| {
            let p = dir.path().join(format!("bild-{i}.png"));
            std::fs::write(&p, testdaten("bild.png")).unwrap();
            p
        })
        .collect();
    cx.update(gpui_kit::init);
    let (view, cx) = cx.add_window_view(|_, cx| Pictures {
        cache: cx.new(|cx| crate::view::LruImages::new(4, cx)),
        paths: paths[1..7].to_vec(),
    });
    cx.run_until_parked();
    // What the window does between two frames.
    let next_frame = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.simulate_next_frame(cx));
    };
    next_frame(cx);
    let created = |cx: &mut VisualTestContext| view.update(cx, |v, cx| v.cache.read(cx).created);
    assert_eq!(created(cx), 6, "sechs Bilder, alle bleiben");
    let show = |cx: &mut VisualTestContext, keep: Vec<std::path::PathBuf>| {
        view.update(cx, |v, cx| {
            v.paths = keep;
            cx.notify();
        });
        cx.run_until_parked();
        next_frame(cx);
    };
    show(cx, paths[1..7].to_vec());

    // A pause between frames changes nothing (it once did).
    std::thread::sleep(std::time::Duration::from_millis(700));
    show(
        cx,
        std::iter::once(paths[0].clone())
            .chain(paths[1..6].iter().cloned())
            .collect(),
    );
    assert_eq!(created(cx), 7, "nur das neue Bild lädt");

    // Out of view for a frame, the old pictures go again when new ones come.
    show(cx, paths[0..2].to_vec());
    show(cx, paths[0..2].to_vec());
    show(
        cx,
        vec![paths[0].clone(), paths[1].clone(), paths[7].clone()],
    );
    assert_eq!(created(cx), 8);
    let len = view.update(cx, |v, cx| v.cache.read(cx).len());
    assert_eq!(len, 4, "von acht zurück auf die Grösse des Speichers");
}

#[gpui_kit::test]
fn link_kopieren(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    refresh(&brisa, cx);
    click(cx, "article-2");
    let (id, link) = cx.update(|_, cx| {
        let current = brisa.read(cx).current.clone().expect("Artikel offen");
        (current.id, current.link.expect("Link"))
    });
    click(cx, "copy-link");
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some(link.as_str()));
    cx.update(|_, cx| assert_eq!(brisa.read(cx).link_copied, Some(id)));
    // Das Häkchen geht nach einem Moment wieder weg.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    cx.update(|_, cx| assert_eq!(brisa.read(cx).link_copied, None));
}

#[gpui_kit::test]
fn text_markieren_und_kopieren(cx: &mut TestAppContext) {
    use gpui_kit::{MouseButton, point, px};
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    refresh(&brisa, cx);
    click(cx, "article-2");
    let title = cx.debug_bounds("reader-title").expect("Titel");
    let lead = cx.debug_bounds("block-0-absatz").expect("Lead");
    let second = cx.debug_bounds("block-1-absatz").expect("Absatz");

    // Ziehen über den Titel.
    let y = title.top() + px(12.);
    cx.simulate_mouse_down(
        point(title.left() + px(1.), y),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(
        point(title.right() - px(1.), y),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.simulate_mouse_up(
        point(title.right() - px(1.), y),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.run_until_parked();
    assert_eq!(selected(cx), "Exchange: Lücke wird aktiv ausgenutzt");

    // Ctrl+C (macOS Cmd+C): reiner Text in der Zwischenablage.
    cx.simulate_keystrokes(&primary("c"));
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(
        copied.as_deref(),
        Some("Exchange: Lücke wird aktiv ausgenutzt")
    );

    // Mit Markierung ruhen die einzelnen Tasten (j blättert nicht weiter).
    cx.simulate_keystrokes("j");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).selected, Some(2)));

    // Doppelklick = Wort, Dreifachklick = Absatz.
    press(cx, point(title.left() + px(12.), y), 2);
    assert_eq!(selected(cx), "Exchange");
    let lead_y = lead.top() + px(10.);
    press(cx, point(lead.left() + px(30.), lead_y), 3);
    assert_eq!(selected(cx), "Microsoft warnt vor einer kritischen Lücke.");

    // Von einem Block in den nächsten ziehen.
    cx.simulate_mouse_down(
        point(lead.left() + px(1.), lead_y),
        MouseButton::Left,
        Modifiers::default(),
    );
    let end = point(second.right() - px(1.), second.top() + px(10.));
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let both = selected(cx);
    assert!(both.starts_with("Microsoft warnt"), "{both}");
    assert!(both.contains("Details im Advisory"), "{both}");

    // Esc hebt die Markierung auf, dann blättert j wieder.
    cx.simulate_keystrokes("escape");
    assert_eq!(selected(cx), "");
    cx.simulate_keystrokes("j");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).selected, Some(3)));
}

#[gpui_kit::test]
fn update_meldet_sich_und_laesst_sich_ausschalten(cx: &mut TestAppContext) {
    use brisa_core::update::Outcome;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    let runs = Arc::new(AtomicUsize::new(0));
    let counter = runs.clone();
    let run: crate::updates::UpdateFn = Arc::new(move |pre| {
        assert!(!pre, "ohne Schalter keine Vorabversion");
        counter.fetch_add(1, Ordering::SeqCst);
        Ok(Outcome::Installed(semver::Version::new(0, 4, 1)))
    });
    cx.update(|_, cx| {
        brisa.update(cx, |b, _| {
            b.updates = crate::updates::Updates::On {
                run,
                exe: dir.path().join("brisa"),
            };
            b.settings.update.auto = false;
        })
    });
    // Ausgeschaltet: kein Lauf.
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.check_updates(cx)));
    cx.run_until_parked();
    assert_eq!(runs.load(Ordering::SeqCst), 0);
    assert!(cx.debug_bounds("update-note").is_none());
    // Eingeschaltet: installiert, Hinweis mit „Jetzt neu starten“.
    cx.update(|_, cx| {
        brisa.update(cx, |b, cx| {
            b.settings.update.auto = true;
            b.check_updates(cx);
        })
    });
    for _ in 0..200 {
        cx.run_until_parked();
        if cx.update(|_, cx| !brisa.read(cx).update.running) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    assert!(cx.debug_bounds("update-note").is_some());
    assert!(cx.debug_bounds("update-restart").is_some());
    let line = cx.update(|_, cx| brisa.read(cx).update_line());
    assert!(line.contains("Update 0.4.1 installiert"), "{line}");
    // Wartet schon ein Update: kein zweiter Lauf.
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.check_updates(cx)));
    cx.run_until_parked();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[gpui_kit::test]
fn nach_updates_suchen_auch_ohne_automatik(cx: &mut TestAppContext) {
    use brisa_core::update::Outcome;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    let runs = Arc::new(AtomicUsize::new(0));
    let counter = runs.clone();
    // Erster Lauf: nichts Neues, zweiter: 0.9.0 installiert.
    let run: crate::updates::UpdateFn = Arc::new(move |_| {
        Ok(match counter.fetch_add(1, Ordering::SeqCst) {
            0 => Outcome::UpToDate,
            _ => Outcome::Installed(semver::Version::new(0, 9, 0)),
        })
    });
    cx.update(|_, cx| {
        brisa.update(cx, |b, _| {
            b.updates = crate::updates::Updates::On {
                run,
                exe: dir.path().join("brisa"),
            };
            b.settings.update.auto = false;
        })
    });
    let wait = |cx: &mut VisualTestContext| {
        for _ in 0..200 {
            cx.run_until_parked();
            if cx.update(|_, cx| !brisa.read(cx).update.running) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-update-check");
    wait(cx);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    let line = cx.update(|_, cx| brisa.read(cx).update_line());
    assert!(line.ends_with("ist aktuell"), "{line}");
    click(cx, "settings-update-check");
    wait(cx);
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    let line = cx.update(|_, cx| brisa.read(cx).update_line());
    assert!(line.contains("Update 0.9.0 installiert"), "{line}");
    // Wartet ein Update: der Knopf tut nichts mehr.
    click(cx, "settings-update-check");
    wait(cx);
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    assert!(!cx.update(|_, cx| brisa.read(cx).can_check_updates()));
}

/// `fake_fetch` plus a site with feeds in its head (`news.example`).
fn site_fetch() -> FetchFn {
    let base = fake_fetch();
    Arc::new(move |url: &str, kind: Kind| match url {
        "https://news.example/" => ok(testdaten("seite-mit-feeds.html"), "text/html"),
        "https://news.example/feed/" => ok(testdaten("rss2.xml"), "application/rss+xml"),
        _ => base(url, kind),
    })
}

/// Waits until `selector` is drawn (background work, e.g. a check).
fn wait_for(cx: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..400 {
        cx.run_until_parked();
        if cx.debug_bounds(selector).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("{selector} erscheint nicht");
}

#[gpui_kit::test]
fn quelle_hinzufuegen_bearbeiten_loeschen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window_with(dir.path(), site_fetch(), cx);
    let ki = cx.update(|_, cx| {
        brisa
            .read(cx)
            .categories
            .iter()
            .find(|c| c.name == "KI")
            .unwrap()
            .id
    });
    // Ctrl+N: Adresse der Seite, Brisa findet den Feed im Kopf.
    cx.simulate_keystrokes(&primary("n"));
    cx.run_until_parked();
    assert!(cx.debug_bounds("add-source").is_some());
    cx.simulate_input("nichts.example");
    click(cx, "add-source-check");
    wait_for(cx, "add-source-failed");
    cx.simulate_keystrokes(&primary("a"));
    cx.simulate_input("news.example");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "add-source-found");
    // Der beste Feed ist angekreuzt; Kategorie über das Menü.
    click(cx, "add-source-category-0");
    click(cx, selector(format!("add-source-pick-0-{ki}")));
    click(cx, "add-source-ok");
    let id = cx.update(|_, cx| {
        let b = brisa.read(cx);
        let source = b
            .sources
            .iter()
            .find(|s| s.url == "https://news.example/feed/")
            .unwrap();
        assert_eq!(source.title, "Beispiel Security News", "Titel des Feeds");
        assert_eq!(source.category_id, ki);
        assert_eq!(b.filter, Filter::Source(source.id), "zeigt die neue Quelle");
        assert_eq!(b.articles.len(), 3);
        assert!(b.status.contains("hinzugefügt"), "{}", b.status);
        source.id
    });
    assert!(
        !cx.update(|window, cx| {
            use gpui_kit::component::WindowExt as _;
            window.has_active_dialog(cx)
        }),
        "Dialog zu"
    );

    // Verwalten: umbenennen, nach Security, alle 5 min.
    click(cx, "open-manage");
    assert!(cx.debug_bounds("manage").is_some());
    click(cx, selector(format!("manage-edit-{id}")));
    assert!(
        cx.debug_bounds(selector(format!("manage-source-edit-{id}")))
            .is_some()
    );
    cx.simulate_keystrokes(&primary("a"));
    cx.simulate_input("Beispiel");
    click(cx, selector(format!("manage-move-{id}-1")));
    click(cx, selector(format!("manage-interval-{id}-1")));
    click(cx, selector(format!("manage-source-{id}-ok")));
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let source = b.sources.iter().find(|s| s.id == id).unwrap();
        assert_eq!(source.title, "Beispiel");
        assert_eq!(source.category_id, 1);
        assert_eq!(source.interval_min, Some(5));
        // Ohne KI-Ergebnis folgt das Thema der neuen Kategorie.
        assert!(b.articles.iter().all(|a| a.category == "Security"));
    });
    // Löschen fragt zuerst; danach ist alles weg, die Liste zeigt „Alle“.
    click(cx, selector(format!("manage-remove-{id}")));
    assert!(
        cx.debug_bounds(selector(format!("manage-delete-source-{id}-ok")))
            .is_some()
    );
    click(cx, selector(format!("manage-delete-source-{id}-cancel")));
    assert!(cx.update(|_, cx| brisa.read(cx).sources.iter().any(|s| s.id == id)));
    click(cx, selector(format!("manage-remove-{id}")));
    click(cx, selector(format!("manage-delete-source-{id}-ok")));
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(!b.sources.iter().any(|s| s.id == id));
        assert_eq!(b.filter, Filter::All);
        let db = Db::open(&dir.path().join("brisa.db")).unwrap();
        assert!(db.articles(Filter::Source(id), 10).unwrap().is_empty());
    });
}

#[gpui_kit::test]
fn kategorien_anlegen_umbenennen_ordnen_loeschen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(
        dir.path(),
        "[ai.categories.Security]\nfocus = \"Nur Zero-Days\"\n",
    );
    let (brisa, cx) = window(dir.path(), cx);
    let names = |brisa: &Entity<Brisa>, cx: &mut VisualTestContext| -> Vec<String> {
        cx.update(|_, cx| {
            brisa
                .read(cx)
                .categories
                .iter()
                .map(|c| c.name.clone())
                .collect()
        })
    };
    cx.dispatch_action(crate::AddCategory);
    cx.run_until_parked();
    assert!(cx.debug_bounds("manage-new-category").is_some());
    cx.simulate_input("Security");
    cx.simulate_keystrokes("enter");
    assert!(cx.debug_bounds("manage-error").is_some(), "doppelt");
    cx.simulate_keystrokes(&primary("a"));
    cx.simulate_input("Hersteller");
    cx.simulate_keystrokes("enter");
    assert_eq!(
        names(&brisa, cx),
        ["Security", "Microsoft", "KI", "Hersteller"]
    );
    let hersteller = cx.update(|_, cx| brisa.read(cx).categories[3].id);
    click(cx, selector(format!("manage-up-{hersteller}")));
    assert_eq!(
        names(&brisa, cx),
        ["Security", "Microsoft", "Hersteller", "KI"]
    );
    // Umbenennen: Art und Hinweis gehen mit, sie bleibt Security.
    // Rechts steht die gewählte Kategorie.
    click(cx, "manage-category-1");
    click(cx, "manage-rename-1");
    cx.simulate_keystrokes(&primary("a"));
    cx.simulate_input("Lücken");
    cx.simulate_keystrokes("enter");
    assert_eq!(names(&brisa, cx)[0], "Lücken");
    cx.update(|_, cx| {
        let ai = &brisa.read(cx).settings.ai;
        assert_eq!(ai.style("Lücken"), Style::Security);
        assert_eq!(ai.focus("Lücken"), "Nur Zero-Days");
    });
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("[ai.categories.\"Lücken\"]"), "{text}");
    assert!(!text.contains("[ai.categories.Security]"), "{text}");
    // Leere Kategorie löschen.
    click(cx, selector(format!("manage-category-{hersteller}")));
    click(cx, selector(format!("manage-delete-{hersteller}")));
    click(
        cx,
        selector(format!("manage-delete-category-{hersteller}-ok")),
    );
    assert_eq!(names(&brisa, cx), ["Lücken", "Microsoft", "KI"]);
}

#[gpui_kit::test]
fn suchen_filtert_die_liste(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    refresh(&brisa, cx);
    assert_eq!(cx.update(|_, cx| brisa.read(cx).articles.len()), 5);
    cx.simulate_keystrokes(&primary("f"));
    // Einzeltasten sind im Suchfeld Buchstaben (kein Blättern mit j).
    cx.simulate_input("j");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.query, "j");
        assert_eq!(b.selected, None);
    });
    cx.simulate_keystrokes("backspace");
    cx.simulate_input("lucke");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let titles: Vec<&str> = b.articles.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(
            titles,
            ["Exchange: Lücke wird aktiv ausgenutzt"],
            "ohne Umlaut"
        );
    });
    cx.simulate_input("xyz");
    cx.run_until_parked();
    assert!(cx.update(|_, cx| brisa.read(cx).articles.is_empty()));
    // Esc leert die Suche, alles ist wieder da.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.query, "");
        assert_eq!(b.articles.len(), 5);
    });
}

#[gpui_kit::test]
fn theme_hell_dunkel_ueber_die_palette(cx: &mut TestAppContext) {
    use brisa_core::settings::Appearance;
    use gpui_kit::component::{ActiveTheme as _, ThemeMode};
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    cx.update(|window, cx| {
        brisa.update(cx, |b, cx| b.set_appearance(Appearance::Light, window, cx))
    });
    assert_eq!(cx.update(|_, cx| cx.theme().mode), ThemeMode::Light);
    let text = std::fs::read_to_string(dir.path().join("settings.toml")).unwrap();
    assert!(text.contains("theme = \"light\""), "{text}");
    cx.simulate_keystrokes(&primary("k"));
    cx.run_until_parked();
    assert!(cx.debug_bounds("palette").is_some());
    cx.simulate_input("dunkel");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(cx.update(|_, cx| cx.theme().mode), ThemeMode::Dark);
    assert_eq!(
        cx.update(|_, cx| brisa.read(cx).settings.view.appearance()),
        Appearance::Dark
    );
    // Über die Palette in die Einstellungen.
    cx.simulate_keystrokes(&primary("k"));
    cx.simulate_input("einstellungen");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings").is_some());
    assert!(cx.debug_bounds("settings-theme-dark").is_some());
}

#[gpui_kit::test]
fn opml_importieren_und_exportieren(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window_with(dir.path(), Arc::new(|_: &str, _| Err("offline".into())), cx);
    let text = String::from_utf8(testdaten("quellen.opml")).unwrap();
    let total: usize = brisa_core::opml::parse(&text)
        .unwrap()
        .iter()
        .map(|f| f.feeds.len())
        .sum();
    let (new, known) = cx.update(|_, cx| {
        brisa.update(cx, |b, cx| {
            b.finish_import(brisa_core::opml::parse(&text), cx).unwrap()
        })
    });
    assert_eq!(new + known, total);
    assert!(new > 0);
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(b.status.starts_with("OPML: "), "{}", b.status);
        assert!(b.categories.iter().any(|c| c.name == "Hersteller"));
    });
    let again = cx.update(|_, cx| {
        brisa.update(cx, |b, cx| {
            b.finish_import(brisa_core::opml::parse(&text), cx).unwrap()
        })
    });
    assert_eq!(again, (0, total), "nichts doppelt");
    let exported = cx.update(|_, cx| brisa.read(cx).opml_text().unwrap());
    assert!(
        exported.contains("<outline text=\"Hersteller\""),
        "{exported}"
    );
    let back = brisa_core::opml::parse(&exported).unwrap();
    assert!(back.iter().map(|f| f.feeds.len()).sum::<usize>() >= total);
}

#[gpui_kit::test]
fn nur_betroffenes_zeigen_klappt_ein(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "[ai.categories.Security]\nfold = true\n");
    let ai = Ai::with_key(Fake::inventing());
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    let (shown, folded) = cx.update(|_, cx| {
        let b = brisa.read(cx);
        let security = b.folded.iter().find(|f| f.category == "Security").unwrap();
        assert!(!security.open);
        assert!(b.articles.iter().all(
            |a| a.category != "Security" || brisa_core::ai::worth_a_look(a.rating, a.important)
        ));
        // Links zählt Security nur das Betroffene.
        let category = b.categories.iter().find(|c| c.name == "Security").unwrap();
        assert_eq!(
            category.unread - b.counts.folded_in_category(category.id),
            1,
            "nur 🔴"
        );
        (b.articles.len(), security.rows)
    });
    assert!(folded > 0);
    assert!(cx.debug_bounds("folds").is_some());
    click(cx, "fold-toggle-1");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.articles.len(), shown + folded, "aufgeklappt");
        assert!(b.folded[0].open);
    });
}

mod ask;
mod browse;
mod card;
mod codex;
mod colors;
mod dev;
mod github;
mod language;
mod prefs;
mod spaces;
mod start;
mod status;
mod sync;
mod walls;

/// A site announcing two feeds: RSS (heise Security) and Atom (Simon
/// Willison).
fn two_feeds_fetch() -> FetchFn {
    let base = fake_fetch();
    Arc::new(move |url: &str, kind: Kind| match url {
        "https://zwei.example/" => ok(
            br#"<html><head><title>Zwei</title>
<link rel="alternate" type="application/rss+xml" href="/rss.xml">
<link rel="alternate" type="application/atom+xml" href="/atom.xml">
</head><body></body></html>"#
                .to_vec(),
            "text/html",
        ),
        "https://zwei.example/rss.xml" => ok(testdaten("rss2.xml"), "application/rss+xml"),
        "https://zwei.example/atom.xml" => ok(testdaten("atom.xml"), "application/atom+xml"),
        _ => base(url, kind),
    })
}

#[gpui_kit::test]
fn einfuegen_findet_alle_feeds_der_seite(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window_with(dir.path(), two_feeds_fetch(), cx);
    let before = cx.update(|_, cx| brisa.read(cx).sources.len());
    // Cmd/Ctrl+V ausserhalb eines Feldes: die Adresse aus der Zwischenablage.
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("zwei.example".into())));
    cx.simulate_keystrokes(&primary("v"));
    wait_for(cx, "add-source-feed-0");
    assert!(cx.debug_bounds("add-source-feed-1").is_some());
    // Den zweiten dazu ankreuzen, beide hinzufügen.
    click(cx, "add-source-feed-1");
    click(cx, "add-source-ok");
    cx.update(|window, cx| {
        use gpui_kit::component::WindowExt as _;
        assert!(!window.has_active_dialog(cx), "Blatt zu");
        let b = brisa.read(cx);
        assert_eq!(b.sources.len(), before + 2);
        for url in [
            "https://zwei.example/rss.xml",
            "https://zwei.example/atom.xml",
        ] {
            assert!(b.sources.iter().any(|s| s.url == url), "{url}");
        }
        assert!(b.status.contains("2 Quellen hinzugefügt"), "{}", b.status);
    });

    // Nochmals: beide sind schon da, nichts angekreuzt.
    // Nach dem Ausblenden des Blattes: Fokus zurück im Fenster.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    cx.simulate_keystrokes(&primary("v"));
    wait_for(cx, "add-source-feed-1");
    click(cx, "add-source-ok");
    wait_for(cx, "add-source-error");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).sources.len(), before + 2));
}

#[gpui_kit::test]
fn opml_datei_ablegen_importiert(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    let before = cx.update(|_, cx| brisa.read(cx).sources.len());
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdaten/quellen.opml");
    let position = point(px(300.), px(300.));
    cx.simulate_event(FileDropEvent::Entered {
        position,
        paths: ExternalPaths([file].into_iter().collect()),
    });
    cx.simulate_event(FileDropEvent::Submit { position });
    for _ in 0..400 {
        cx.run_until_parked();
        if cx.update(|_, cx| brisa.read(cx).sources.len()) > before {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(b.sources.len() > before, "{}", b.status);
        assert!(b.categories.iter().any(|c| c.name == "Hersteller"));
        assert!(
            b.sources
                .iter()
                .any(|s| s.url == "https://cisco.example/advisories.xml")
        );
    });
}

#[test]
fn adresse_aus_der_zwischenablage() {
    use crate::manage::pasted_address;
    assert_eq!(pasted_address(" golem.de \n").as_deref(), Some("golem.de"));
    assert_eq!(
        pasted_address("https://www.heise.de/").as_deref(),
        Some("https://www.heise.de/")
    );
    assert_eq!(pasted_address("Ein ganzer Satz."), None);
    assert_eq!(pasted_address("wort"), None);
    assert_eq!(pasted_address(""), None);
}

#[gpui_kit::test]
fn verwalten_zeigt_kacheln_und_nimmt_adressen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window_with(dir.path(), two_feeds_fetch(), cx);
    // Abruf: heise Security geht, die anderen Startquellen nicht (404).
    refresh(&brisa, cx);
    let (security, heise, broken) = cx.update(|_, cx| {
        let b = brisa.read(cx);
        let heise = b
            .sources
            .iter()
            .find(|s| s.last_error.is_none() && s.last_success.is_some())
            .unwrap();
        let broken = b
            .sources
            .iter()
            .find(|s| s.last_error.is_some() && s.category_id == heise.category_id)
            .map(|s| s.id);
        (heise.category_id, heise.id, broken)
    });
    click(cx, "open-manage");
    click(cx, selector(format!("manage-category-{security}")));
    assert!(
        cx.debug_bounds(selector(format!("manage-source-{heise}")))
            .is_some()
    );
    assert!(
        cx.debug_bounds(selector(format!("manage-state-{heise}")))
            .is_some()
    );
    if let Some(id) = broken {
        assert!(
            cx.debug_bounds(selector(format!("manage-state-{id}")))
                .is_some()
        );
    }
    // Adresse einfügen: „Quelle hinzufügen“ übernimmt und sucht.
    click(cx, "manage-address");
    cx.simulate_input("zwei.example");
    cx.simulate_keystrokes("enter");
    wait_for(cx, "add-source-feed-1");
    assert!(cx.debug_bounds("manage").is_none(), "Verwalten zu");
}

#[test]
fn zustand_einer_quelle() {
    use brisa_core::db::{ImageState, Source};
    use brisa_core::sources::Priority;
    let now = 1_800_000_000;
    let source = |success: Option<i64>, error: Option<&str>| Source {
        id: 1,
        category_id: 1,
        title: "Q".into(),
        url: "https://q.example/feed".into(),
        unread: 0,
        last_fetch: Some(now),
        last_success: success,
        last_error: error.map(Into::into),
        icon_url: None,
        icon_state: ImageState::None,
        interval_min: None,
        priority: Priority::Normal,
        ticker: false,
    };
    let state = |s: Source| crate::manage::health_text(&s, now);
    assert!(state(source(Some(now - 60), None)).starts_with("Läuft"));
    assert!(state(source(Some(now - 4 * 86_400), None)).starts_with("Seit"));
    assert_eq!(state(source(None, None)), "Noch nie abgerufen");
    assert_eq!(
        state(source(Some(now), Some("HTTP 404"))),
        "Fehler: HTTP 404"
    );
}

/// A site like winfuture.de: one news feed, galleries (only titles),
/// videos and a top list.
fn side_feeds_fetch() -> FetchFn {
    fn feed(title: &str, text: &str) -> Vec<u8> {
        let items: String = (0..4)
            .map(|i| {
                format!(
                    "<item><title>{title} {i}</title><guid>{title}-{i}</guid><link>https://wf.example/{i}</link><description><![CDATA[{text}]]></description></item>"
                )
            })
            .collect();
        format!(r#"<?xml version="1.0"?><rss version="2.0"><channel><title>{title}</title>{items}</channel></rss>"#)
            .into_bytes()
    }
    const TEXT: &str =
        "Apple will das grosse Update am 14. Dezember veröffentlichen, mit neuen Funktionen.";
    const GALLERY: &str = "(<a href=\"https://wf.example/screenshots/1.html\">Weiter lesen</a>)";
    let base = fake_fetch();
    Arc::new(move |url: &str, kind: Kind| {
        match url {
        "https://wf.example/" => ok(
            br#"<html><head><title>WF</title>
<link rel="alternate" type="application/rss+xml" title="WF Neueste Videos" href="/feeds/WF-Neueste-Videos.xml">
<link rel="alternate" type="application/rss+xml" title="WF Neueste Screenshots" href="/feeds/WF-Neueste-Screenshots.xml">
<link rel="alternate" type="application/rss+xml" title="WF Top News" href="/feeds/WF-Top-News.xml">
<link rel="alternate" type="application/rss+xml" title="WF News" href="/feeds/WF-News.xml">
</head><body></body></html>"#
                .to_vec(),
            "text/html",
        ),
        "https://wf.example/feeds/WF-News.xml" => ok(feed("WF News", TEXT), "application/rss+xml"),
        "https://wf.example/feeds/WF-Neueste-Videos.xml" => {
            ok(feed("WF Neueste Videos", TEXT), "application/rss+xml")
        }
        "https://wf.example/feeds/WF-Neueste-Screenshots.xml" => {
            ok(feed("WF Neueste Screenshots", GALLERY), "application/rss+xml")
        }
        "https://wf.example/feeds/WF-Top-News.xml" => {
            ok(feed("WF Top News", TEXT), "application/rss+xml")
        }
        _ => base(url, kind),
    }
    })
}

#[gpui_kit::test]
fn einfuegen_kreuzt_nur_die_news_an(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window_with(dir.path(), side_feeds_fetch(), cx);
    let before = cx.update(|_, cx| brisa.read(cx).sources.len());
    cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("wf.example".into())));
    cx.simulate_keystrokes(&primary("v"));
    wait_for(cx, "add-source-feed-3");
    // Die News zuoberst, ohne Marke; Videos, Bilder, Top-Liste markiert.
    assert!(cx.debug_bounds("add-source-side-0").is_none());
    for ix in 1..=3 {
        assert!(
            cx.debug_bounds(selector(format!("add-source-side-{ix}")))
                .is_some(),
            "{ix}"
        );
    }
    // Nur die News ist angekreuzt.
    click(cx, "add-source-ok");
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert_eq!(b.sources.len(), before + 1, "{}", b.status);
        assert!(
            b.sources
                .iter()
                .any(|s| s.url == "https://wf.example/feeds/WF-News.xml")
        );
    });
    // Nochmals: ein Feed der Seite ist schon da – nichts angekreuzt.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    cx.simulate_keystrokes(&primary("v"));
    wait_for(cx, "add-source-feed-3");
    click(cx, "add-source-ok");
    wait_for(cx, "add-source-error");
    cx.update(|_, cx| assert_eq!(brisa.read(cx).sources.len(), before + 1));
}

#[gpui_kit::test]
fn lesehilfe_nochmal_versuchen(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    write_settings(dir.path(), "");
    // Zweimal unbrauchbar: aufgegeben; der dritte Versuch (Knopf) klappt.
    let ai = Ai::with_key(Fake::inventing().garbage_reading("Neues Modell", 2));
    let (brisa, cx) = window_ai(dir.path(), ai_fetch(), &ai, cx);
    refresh(&brisa, cx);
    wait_ai(&brisa, cx);
    let ix = position(&brisa, cx, "Neues Modell & alte Fragen");
    click(cx, selector(format!("article-{ix}")));
    wait_ai(&brisa, cx);
    assert!(cx.debug_bounds("retry-reading").is_some());
    click(cx, "retry-reading");
    wait_ai(&brisa, cx);
    assert!(cx.debug_bounds("retry-reading").is_none());
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        let a = b.current.as_ref().unwrap();
        assert_eq!(a.summary, JobState::Done);
        assert!(a.assessment_de.is_some());
    });
}
