//! Two „devices“, each with its own data folder, and one shared temporary
//! sync folder. No network, never a real cloud folder.

use std::path::{Path, PathBuf};

use super::*;
use crate::db::NewArticle;

struct Device {
    dir: tempfile::TempDir,
    db: Db,
    settings: Settings,
    logs: Logs,
    events: Vec<ReadEvent>,
    /// When settings and sources last changed here.
    times: (i64, i64),
}

impl Device {
    fn new(name: &str, categories: &[(&str, &[(&str, &str)])]) -> Device {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Db::open(&dir.path().join("brisa.db")).unwrap();
        for (cat, sources) in categories {
            let id = db.add_category(cat).unwrap();
            for (title, url) in *sources {
                db.add_source(id, title, &format!("https://{url}/feed"))
                    .unwrap();
            }
        }
        let _ = &mut db;
        let mut settings = Settings::default();
        settings.sync.device = format!("{name}-0000");
        Device {
            dir,
            db,
            settings,
            logs: Logs::default(),
            events: Vec::new(),
            times: (0, 0),
        }
    }

    fn data(&self) -> &Path {
        self.dir.path()
    }

    fn sync(&mut self, root: &Path, mode: Mode) -> Report {
        self.sync_at(root, mode, crate::now())
    }

    fn sync_at(&mut self, root: &Path, mode: Mode, now: i64) -> Report {
        self.settings.sync.folder = root.display().to_string();
        let settings_path = settings::settings_file(self.dir.path());
        let events = std::mem::take(&mut self.events);
        let initial = mode != Mode::Normal || !state_dir(self.dir.path()).exists();
        run(
            root,
            self.dir.path(),
            &settings_path,
            &mut self.db,
            &mut self.settings,
            &mut self.logs,
            &events,
            self.times,
            mode,
            initial,
            now,
        )
    }

    fn names(&self) -> Vec<(String, Vec<String>)> {
        SourceList::from_db(&self.db, &SourceList::default())
            .unwrap()
            .categories
            .into_iter()
            .map(|c| (c.name, c.sources.into_iter().map(|s| s.title).collect()))
            .collect()
    }

    fn source_id(&self, title: &str) -> i64 {
        self.db
            .sources()
            .unwrap()
            .into_iter()
            .find(|s| s.title == title)
            .unwrap()
            .id
    }

    fn changed_sources(&mut self) {
        self.times.1 = crate::now() + 1;
    }

    fn article(&mut self, source: &str, guid: &str) -> i64 {
        let id = self.source_id(source);
        self.db
            .insert_articles(
                id,
                &[NewArticle {
                    guid: guid.into(),
                    link: None,
                    title: format!("Artikel {guid}"),
                    content: "Text".into(),
                    published: Some(crate::now() - 3_600),
                    image: None,
                    revised: false,
                }],
                crate::now(),
            )
            .unwrap();
        self.db
            .conn()
            .query_row(
                "SELECT id FROM articles WHERE guid = ?1 AND source_id = ?2",
                rusqlite::params![guid, id],
                |r| r.get(0),
            )
            .unwrap()
    }

    fn read(&mut self, id: i64, read: bool, at: i64) {
        self.db.set_read(id, read).unwrap();
        self.events.push(ReadEvent {
            article_id: id,
            read,
            at,
        });
    }

    fn is_read(&self, id: i64) -> bool {
        self.db.article(id).unwrap().unwrap().read
    }
}

fn s(x: &str) -> String {
    x.to_string()
}

fn folder() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = folder_for(dir.path());
    std::fs::create_dir_all(&root).unwrap();
    (dir, root)
}

fn all_text(root: &Path) -> String {
    let mut out = String::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                stack.push(e.path());
            } else {
                out.push_str(&std::fs::read_to_string(e.path()).unwrap_or_default());
            }
        }
    }
    out
}

const A_SOURCES: &[(&str, &[(&str, &str)])] = &[
    (
        "Security",
        &[("Eins", "eins.example"), ("Zwei", "zwei.example")],
    ),
    ("KI", &[("Drei", "drei.example")]),
];

#[test]
fn erstes_geraet_schreibt_weiteres_uebernimmt() {
    let (_tmp, root) = folder();
    assert!(root.ends_with("Brisa"));
    let mut a = Device::new("mac", A_SOURCES);
    a.settings.ai.products = vec![s("Exchange")];
    a.settings.ai.set_fold("Security", true);
    assert!(!has_data(&root));
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(has_data(&root));
    let text = std::fs::read_to_string(root.join(SETTINGS_FILE)).unwrap();
    assert!(text.contains("format = 1"), "{text}");
    assert!(text.contains("Exchange"), "{text}");
    assert!(
        !text.contains("[sync]"),
        "Gerätesache bleibt draussen: {text}"
    );
    assert!(!text.contains("mac-0000"), "{text}");
    let sources = std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap();
    assert!(sources.contains("https://eins.example/feed"), "{sources}");

    // Weiteres Gerät mit eigener Quelle: „Übernehmen“.
    let mut b = Device::new("laptop", &[("Eigenes", &[("Vier", "vier.example")])]);
    let r = b.sync(&root, Mode::Adopt);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(b.names(), a.names());
    assert_eq!(b.settings.ai.products, ["Exchange"]);
    assert!(b.settings.ai.fold("Security"));
    assert_eq!(b.settings.sync.device, "laptop-0000", "bleibt eigenes");
    // Und es bleibt so: nichts mehr zu tun.
    let r = b.sync(&root, Mode::Normal);
    assert!(r.notes.is_empty() && !r.sources.changed && !r.settings_changed);
}

#[test]
fn zusammenfuehren_vereint_und_ordner_gewinnt_bei_gleichem() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.settings.ai.budget_chf = 3.0;
    a.sync(&root, Mode::Normal);
    let mut b = Device::new("laptop", &[("Eigenes", &[("Vier", "vier.example")])]);
    b.settings.ai.budget_chf = 8.0;
    b.settings.ai.keywords = vec![s("Log4j")];
    b.times = (crate::now() + 100, crate::now() + 100);
    let r = b.sync(&root, Mode::Merge);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(b.settings.ai.budget_chf, 3.0, "Ordner gilt");
    assert_eq!(b.settings.ai.keywords, ["Log4j"], "Eigenes bleibt");
    let cats: Vec<String> = b.names().into_iter().map(|(c, _)| c).collect();
    assert_eq!(cats, ["Security", "KI", "Eigenes"]);
    // Gerät A bekommt das Zusammengeführte.
    a.sync(&root, Mode::Normal);
    assert_eq!(a.names(), b.names());
    assert_eq!(a.settings.ai.keywords, ["Log4j"]);
}

#[test]
fn hinzufuegen_umbenennen_loeschen_kommt_an() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.settings.ai.set_fold("KI", true);
    a.sync(&root, Mode::Normal);
    let mut b = Device::new("laptop", &[]);
    b.sync(&root, Mode::Adopt);

    // A: Quelle neu, umbenennen, löschen, Kategorie umbenennen, Intervall.
    let sec = a.db.category_by_name("Security").unwrap().unwrap();
    a.db.add_source(sec, "Fünf", "https://fuenf.example/feed")
        .unwrap();
    a.db.rename_source(a.source_id("Eins"), "Eins neu").unwrap();
    a.db.delete_source(a.source_id("Zwei")).unwrap();
    a.db.set_source_interval(a.source_id("Drei"), Some(60))
        .unwrap();
    let ki = a.db.category_by_name("KI").unwrap().unwrap();
    a.db.rename_category(ki, "AI").unwrap();
    a.settings.ai.rename_category("KI", "AI");
    a.changed_sources();
    a.times.0 = crate::now() + 1;
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);

    // B: ohne Neustart beim nächsten Abgleich.
    let drei = b.source_id("Drei");
    let r = b.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(r.sources.changed && r.settings_changed);
    assert_eq!(
        b.names(),
        [
            (s("Security"), vec![s("Eins neu"), s("Fünf")]),
            (s("AI"), vec![s("Drei")]),
        ]
    );
    assert_eq!(b.source_id("Drei"), drei, "dieselbe Quelle");
    let src = b.db.sources().unwrap();
    assert_eq!(
        src.iter().find(|s| s.title == "Drei").unwrap().interval_min,
        Some(60)
    );
    assert!(b.settings.ai.fold("AI"), "Einstellung zieht mit");
    assert!(r.sources.added == 1);
}

#[test]
fn beide_gleichzeitig() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.sync(&root, Mode::Normal);
    let mut b = Device::new("laptop", &[]);
    b.sync(&root, Mode::Adopt);
    // Beide ändern, bevor sie den anderen sehen.
    a.db.rename_source(a.source_id("Eins"), "Eins (Mac)")
        .unwrap();
    a.settings.ai.products = vec![s("Intune")];
    a.changed_sources();
    a.times.0 = crate::now() + 1;
    b.db.set_source_interval(b.source_id("Zwei"), Some(30))
        .unwrap();
    b.settings.ai.keywords = vec![s("Citrix")];
    b.changed_sources();
    b.times.0 = crate::now() + 1;
    a.sync(&root, Mode::Normal);
    let r = b.sync(&root, Mode::Normal);
    assert!(r.notes.is_empty(), "kein Widerspruch: {:?}", r.notes);
    a.sync(&root, Mode::Normal);
    for d in [&a, &b] {
        assert_eq!(d.names()[0].1, [s("Eins (Mac)"), s("Zwei")]);
        let zwei =
            d.db.sources()
                .unwrap()
                .into_iter()
                .find(|s| s.title == "Zwei");
        assert_eq!(zwei.unwrap().interval_min, Some(30));
        assert_eq!(d.settings.ai.products, ["Intune"]);
        assert_eq!(d.settings.ai.keywords, ["Citrix"]);
    }
    // Dasselbe verschieden: die neuere Änderung, mit Hinweis.
    a.db.rename_source(a.source_id("Drei"), "Drei A").unwrap();
    a.times.1 = crate::now() - 50;
    b.db.rename_source(b.source_id("Drei"), "Drei B").unwrap();
    b.times.1 = crate::now() + 50;
    a.sync(&root, Mode::Normal);
    let r = b.sync(&root, Mode::Normal);
    assert_eq!(r.notes.len(), 1, "{:?}", r.notes);
    assert!(r.notes[0].contains("von diesem Gerät"), "{:?}", r.notes);
    a.sync(&root, Mode::Normal);
    assert_eq!(a.names()[1].1, [s("Drei B")]);
}

#[test]
fn konfliktkopie_wird_eingearbeitet_und_aufbewahrt() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.sync(&root, Mode::Normal);
    // Die Kopie eines anderen Geräts mit einer zusätzlichen Quelle.
    let text = std::fs::read_to_string(root.join(SOURCES_FILE))
        .unwrap()
        .replace(
            "[[category]]\nname = \"KI\"",
            "[[category]]\nname = \"KI\"\n\n[[category.source]]\ntitle = \"Sechs\"\n\
         url = \"https://sechs.example/feed\"",
        );
    assert!(text.contains("Sechs"), "{text}");
    let copy = root.join("quellen_conflict_20261211_143012_aB3dE5fG7h.toml");
    std::fs::write(&copy, text).unwrap();
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(
        a.names()[1].1,
        [s("Sechs"), s("Drei")],
        "Reihenfolge der Kopie"
    );
    assert!(!copy.exists());
    let kept: Vec<_> = std::fs::read_dir(files::conflicts_dir(&root))
        .unwrap()
        .collect();
    assert_eq!(kept.len(), 1, "aufbewahrt, nicht gelöscht");
    let file = std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap();
    assert!(file.contains("sechs.example"), "{file}");
}

#[test]
fn kaputte_zu_grosse_und_neuere_dateien_bleiben_liegen() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.sync(&root, Mode::Normal);
    let before = a.names();
    for (text, want) in [
        ("[[category]\nname = ", "fehlerhaft"),
        ("format = 2\n", "neueren Brisa-Version"),
        (&"# x\n".repeat(300_000)[..], "zu gross"),
    ] {
        std::fs::write(root.join(SOURCES_FILE), text).unwrap();
        a.db.add_category("Neu").ok();
        a.changed_sources();
        let r = a.sync(&root, Mode::Normal);
        assert!(
            r.problems
                .iter()
                .any(|p| p.contains(want) && p.contains("dein Stand bleibt")),
            "{want}: {:?}",
            r.problems
        );
        assert_eq!(
            std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap(),
            text,
            "nicht überschrieben"
        );
    }
    assert_eq!(a.names()[..2], before[..]);
    // Kaputte Einstellungen: dasselbe.
    std::fs::write(root.join(SETTINGS_FILE), "[ai]\nbudget_chf = \"viel\"\n").unwrap();
    let r = a.sync(&root, Mode::Normal);
    assert!(
        r.problems.iter().any(|p| p.contains(SETTINGS_FILE)),
        "{:?}",
        r.problems
    );
    // Fremde Daten: nur http/https.
    std::fs::write(
        root.join(SOURCES_FILE),
        "format = 1\n[[category]]\nname = \"Security\"\n[[category.source]]\n\
         title = \"Böse\"\nurl = \"file:///etc/passwd\"\n",
    )
    .unwrap();
    let r = a.sync(&root, Mode::Normal);
    assert!(
        r.problems.iter().any(|p| p.contains("http")),
        "{:?}",
        r.problems
    );
    assert!(
        a.db.sources()
            .unwrap()
            .iter()
            .all(|s| s.url.starts_with("https://"))
    );
}

#[test]
fn unbekannte_felder_einer_neueren_version_bleiben() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.sync(&root, Mode::Normal);
    let settings = std::fs::read_to_string(root.join(SETTINGS_FILE)).unwrap();
    std::fs::write(
        root.join(SETTINGS_FILE),
        format!("{settings}\n[zukunft]\nfarbe = \"lila\"\n"),
    )
    .unwrap();
    let sources = std::fs::read_to_string(root.join(SOURCES_FILE))
        .unwrap()
        .replace("name = \"KI\"", "name = \"KI\"\nprio = \"hoch\"");
    std::fs::write(root.join(SOURCES_FILE), sources).unwrap();
    a.sync(&root, Mode::Normal);
    // Lokale Änderungen danach behalten die fremden Felder.
    a.settings.ai.products = vec![s("Proxmox")];
    a.times.0 = crate::now() + 1;
    a.db.rename_source(a.source_id("Drei"), "Drei neu").unwrap();
    a.changed_sources();
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let settings = std::fs::read_to_string(root.join(SETTINGS_FILE)).unwrap();
    assert!(settings.contains("farbe = \"lila\""), "{settings}");
    assert!(settings.contains("Proxmox"), "{settings}");
    let sources = std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap();
    assert!(sources.contains("prio = \"hoch\""), "{sources}");
    assert!(sources.contains("Drei neu"), "{sources}");
}

#[test]
fn prio_kommt_auf_dem_anderen_geraet_an() {
    use crate::sources::Priority;
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.sync(&root, Mode::Normal);
    let mut b = Device::new("laptop", &[]);
    b.sync(&root, Mode::Adopt);
    let prio = |d: &Device, title: &str| {
        d.db.sources()
            .unwrap()
            .into_iter()
            .find(|s| s.title == title)
            .unwrap()
            .priority
    };
    assert_eq!(prio(&b, "Eins"), Priority::Normal, "fehlt = normal");
    // Normal steht nicht in der Datei.
    let text = std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap();
    assert!(!text.contains("priority"), "{text}");
    a.db.set_priority(a.source_id("Eins"), Priority::High)
        .unwrap();
    a.db.set_priority(a.source_id("Zwei"), Priority::Low)
        .unwrap();
    a.changed_sources();
    a.times.1 = crate::now() + 1;
    a.sync(&root, Mode::Normal);
    let text = std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap();
    assert!(text.contains("priority = \"high\""), "{text}");
    let r = b.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(r.sources.changed);
    assert_eq!(prio(&b, "Eins"), Priority::High);
    assert_eq!(prio(&b, "Zwei"), Priority::Low);
    // Zurück auf normal: verschwindet aus der Datei, kommt so an.
    b.db.set_priority(b.source_id("Eins"), Priority::Normal)
        .unwrap();
    b.changed_sources();
    b.times.1 = crate::now() + 2;
    b.sync(&root, Mode::Normal);
    a.sync(&root, Mode::Normal);
    assert_eq!(prio(&a, "Eins"), Priority::Normal);
    assert_eq!(prio(&a, "Zwei"), Priority::Low);
}

#[test]
fn kein_schluessel_im_ordner() {
    use crate::secret::{KeyStore as _, MemoryKeyStore};
    let keys = MemoryKeyStore::with("sk-ant-geheim-0000000000000000");
    assert!(
        keys.get(crate::settings::AiProvider::Claude)
            .unwrap()
            .is_some()
    );
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.settings.ai.products = vec![s("Exchange")];
    a.sync(&root, Mode::Normal);
    let all = all_text(&root);
    assert!(!all.contains("sk-ant"), "{all}");
    assert!(!all.contains("[sync]"), "{all}");
}

#[test]
fn mischung_reist_mit() {
    use crate::mix::Amount;
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.settings.mix.tiles = 22;
    a.settings.mix.two_per_source = false;
    a.settings.mix.set_amount("KI", Amount::Much);
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let mut b = Device::new("laptop", &[]);
    let r = b.sync(&root, Mode::Adopt);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(b.settings.mix.tiles, 22);
    assert!(!b.settings.mix.two_per_source);
    assert_eq!(b.settings.mix.amount("KI"), Amount::Much);
    // Zurück auf „mittel“ kommt auch an.
    b.settings.mix.set_amount("KI", Amount::Medium);
    b.sync(&root, Mode::Normal);
    a.sync(&root, Mode::Normal);
    assert_eq!(a.settings.mix.amount("KI"), Amount::Medium);
}

#[test]
fn sprache_bleibt_auf_dem_geraet() {
    use crate::i18n::Lang;
    use crate::settings::LanguageChoice;
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.settings
        .view
        .set_language(LanguageChoice::Fixed(Lang::En));
    a.settings
        .view
        .set_start_view(crate::settings::StartView::Focus);
    a.settings.view.sidebar = true;
    a.settings.ai.products = vec![s("Exchange")];
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let all = all_text(&root);
    assert!(!all.contains("language = "), "{all}");
    assert!(
        !all.contains("start = ") && !all.contains("sidebar"),
        "{all}"
    );
    let mut b = Device::new("laptop", &[]);
    b.settings
        .view
        .set_language(LanguageChoice::Fixed(Lang::De));
    let r = b.sync(&root, Mode::Adopt);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(b.settings.ai.products, ["Exchange"]);
    assert_eq!(
        b.settings.view.language(),
        LanguageChoice::Fixed(Lang::De),
        "bleibt"
    );
    // Und zurück: a behält Englisch.
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(a.settings.view.language(), LanguageChoice::Fixed(Lang::En));
    assert_eq!(
        b.settings.view.start_view(),
        crate::settings::StartView::Wall,
        "Ansicht bleibt auf dem Gerät"
    );
    assert!(!b.settings.view.sidebar);
}

#[test]
fn waechter_reisen_mit_benachrichtigungen_nicht() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.settings.ticker.watch = vec![s("Exchange"), s("Claude Code")];
    a.settings.ticker.interval_min = 1;
    a.settings.notify.enabled = true;
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let all = all_text(&root);
    assert!(all.contains("Claude Code"), "{all}");
    assert!(
        !all.contains("interval_min = 1") && !all.contains("[notify]"),
        "{all}"
    );
    let mut b = Device::new("uconsole", &[]);
    let r = b.sync(&root, Mode::Adopt);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(b.settings.ticker.watch, ["Exchange", "Claude Code"]);
    assert_eq!(b.settings.ticker.minutes(), 2);
    assert!(!b.settings.notify.enabled, "jedes Gerät entscheidet selbst");
}

#[test]
fn ki_anbieter_bleibt_auf_dem_geraet() {
    use crate::settings::AiProvider;
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.settings.ai.set_provider(AiProvider::Codex);
    a.settings.ai.set_codex_model("gpt-6.2-sol");
    a.settings.ai.products = vec![s("Exchange")];
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let all = all_text(&root);
    assert!(!all.contains("provider"), "{all}");
    assert!(!all.contains("codex_model"), "{all}");
    // Ein Gerät ohne Codex bleibt bei Claude, bekommt aber das Profil.
    let mut b = Device::new("uconsole", &[]);
    let r = b.sync(&root, Mode::Adopt);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(b.settings.ai.products, ["Exchange"]);
    assert_eq!(b.settings.ai.provider(), AiProvider::Claude);
    // Von Hand in den Ordner geschrieben: gilt trotzdem nicht.
    let file = root.join(SETTINGS_FILE);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("[ai]", "[ai]\nprovider = \"codex\"")).unwrap();
    let r = b.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(b.settings.ai.provider(), AiProvider::Claude);
    // Und a behält Codex.
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(a.settings.ai.provider(), AiProvider::Codex);
    assert_eq!(a.settings.ai.codex_model(), "gpt-6.2-sol");
}

#[test]
fn gelesen_kommt_auf_dem_anderen_geraet_an() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    let x = a.article("Eins", "x");
    let y = a.article("Eins", "y");
    a.sync(&root, Mode::Normal);
    let mut b = Device::new("laptop", &[]);
    b.sync(&root, Mode::Adopt);
    let bx = b.article("Eins", "x");
    let by = b.article("Eins", "y");
    let now = crate::now();
    a.read(x, true, now);
    a.sync(&root, Mode::Normal);
    b.sync(&root, Mode::Normal);
    assert!(b.is_read(bx));
    assert!(!b.is_read(by));
    // B setzt später auf ungelesen: kommt bei A an.
    b.read(bx, false, now + 10);
    b.sync(&root, Mode::Normal);
    a.sync(&root, Mode::Normal);
    assert!(!a.is_read(x));
    assert!(!a.is_read(y));
    let files: Vec<String> = std::fs::read_dir(root.join(logs::READ_DIR))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(files.iter().all(|f| f.ends_with(".txt")), "{files:?}");
    assert_eq!(files.len(), 2, "eine Datei pro Gerät und Monat: {files:?}");
}

#[test]
fn beim_einrichten_kommt_bisher_gelesenes_mit() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    let x = a.article("Eins", "x");
    a.db.set_read(x, true).unwrap();
    a.sync(&root, Mode::Normal);
    let mut b = Device::new("laptop", &[]);
    b.sync(&root, Mode::Adopt);
    let bx = b.article("Eins", "x");
    b.sync(&root, Mode::Normal);
    assert!(b.is_read(bx));
}

#[test]
fn ki_ergebnisse_kosten_auf_dem_zweiten_geraet_nichts() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    let x = a.article("Eins", "x");
    let now = crate::now();
    a.db.conn()
        .execute(
            "UPDATE articles SET title_de = 'Titel', rating = 'critical', reason_de = 'Grund',
                    short_de = 'Kurz und klar',
                    ai_style = 'security', overview_state = 'done', overview_at = ?2,
                    assessment_de = 'Für dich', reading_de = 'Lesefassung',
                    summary_state = 'done', summary_at = ?2
             WHERE id = ?1",
            rusqlite::params![x, now - 10],
        )
        .unwrap();
    let r = a.sync(&root, Mode::Normal);
    assert_eq!(r.logs.ai_exported, 1);
    let mut b = Device::new("laptop", &[]);
    b.sync(&root, Mode::Adopt);
    let bx = b.article("Eins", "x");
    let r = b.sync(&root, Mode::Normal);
    assert_eq!(r.logs.ai_imported, 1);
    assert_eq!(r.logs.ai_exported, 0, "nicht zurückgeschrieben");
    let article = b.db.article(bx).unwrap().unwrap();
    assert_eq!(article.title_de.as_deref(), Some("Titel"));
    assert_eq!(article.reading_de.as_deref(), Some("Lesefassung"));
    let rows = b.db.articles(crate::db::Filter::All, 10).unwrap();
    assert_eq!(
        rows[0].short.as_deref(),
        Some("Kurz und klar"),
        "Kurztitel reist mit"
    );
    assert_eq!(article.overview, crate::ai::JobState::Done);
    assert_eq!(b.db.month_usage("2026-12").unwrap().requests, 0);
    // Wieder bei A: nichts doppelt.
    let r = a.sync(&root, Mode::Normal);
    assert_eq!((r.logs.ai_exported, r.logs.ai_imported), (0, 0));
    // In einer anderen Art: B nimmt es nicht.
    let mut c = Device::new("pi", &[]);
    c.sync(&root, Mode::Adopt);
    c.settings
        .ai
        .set_category("Security", crate::settings::Style::News, "");
    let cx = c.article("Eins", "x");
    let r = c.sync(&root, Mode::Normal);
    assert_eq!(r.logs.ai_imported, 0);
    assert_eq!(
        c.db.article(cx).unwrap().unwrap().overview,
        crate::ai::JobState::Pending
    );
}

/// Stage 20: the AI's category (by name) and the significance travel;
/// the second device takes them in the style of that category.
#[test]
fn ki_kategorie_und_bedeutung_reisen_mit() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    let x = a.article("Eins", "x");
    let now = crate::now();
    a.db.conn()
        .execute(
            "UPDATE articles SET title_de = 'Start11 Download', reason_de = 'Ein Werkzeug.',
                    importance = 'normal', marks = '', ai_style = 'news',
                    ai_category_id = (SELECT id FROM categories WHERE name = 'KI'),
                    significance = 1, overview_state = 'done', overview_at = ?2
             WHERE id = ?1",
            rusqlite::params![x, now - 10],
        )
        .unwrap();
    assert_eq!(a.sync(&root, Mode::Normal).logs.ai_exported, 1);
    let line = std::fs::read_dir(root.join(logs::AI_DIR))
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect::<String>();
    assert!(line.contains("\"category\":\"KI\""), "{line}");
    assert!(line.contains("\"significance\":1"), "{line}");
    let mut b = Device::new("laptop", &[]);
    b.sync(&root, Mode::Adopt);
    let bx = b.article("Eins", "x");
    assert_eq!(b.sync(&root, Mode::Normal).logs.ai_imported, 1);
    let rows = b.db.articles(crate::db::Filter::All, 10).unwrap();
    let row = rows.iter().find(|r| r.id == bx).unwrap();
    assert_eq!(row.category, "KI", "nicht mehr Security");
    assert_eq!(row.significance, Some(1));
    assert_eq!(row.source_title, "Eins");
}

#[test]
fn alte_monatsdateien_gehen() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    std::fs::create_dir_all(root.join(logs::READ_DIR)).unwrap();
    let old = root.join(logs::READ_DIR).join("alt-1234-2020-01.txt");
    std::fs::write(&old, "").unwrap();
    a.sync(&root, Mode::Normal);
    assert!(!old.exists());
}

#[test]
fn geraetename_und_ordner() {
    assert_eq!(clean_device("  Mac-mini von Jonas! "), "mac-mini-von-jonas");
    assert_eq!(clean_device("äöü"), "");
    #[cfg(feature = "desktop")]
    {
        let name = new_device();
        assert!(name.len() > 5 && name == clean_device(&name), "{name}");
    }
    // Named from outside (Android): the network part goes, nothing usable
    // becomes „geraet“, and two of the same name differ.
    let phone = new_device_named("Pixel 9 Pro.lan");
    assert!(phone.starts_with("pixel-9-pro-"), "{phone}");
    assert_eq!(phone.len(), "pixel-9-pro-".len() + 4);
    assert!(new_device_named("").starts_with("geraet-"));
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(folder_for(dir.path()), dir.path().join("Brisa"));
    let brisa = dir.path().join("brisa");
    std::fs::create_dir_all(&brisa).unwrap();
    assert_eq!(folder_for(&brisa), brisa, "schon der Brisa-Ordner");
    std::fs::write(dir.path().join(SOURCES_FILE), "").unwrap();
    assert_eq!(folder_for(dir.path()), dir.path(), "hat schon Daten");
}

#[test]
fn ordner_fehlt_klare_meldung() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("weg").join("Brisa");
    let mut a = Device::new("mac", A_SOURCES);
    let r = a.sync(&root, Mode::Normal);
    assert!(
        r.problems.iter().any(|p| p.contains("nicht da")),
        "{:?}",
        r.problems
    );
    assert!(!root.exists(), "nicht angelegt");
    let _ = a.data();
}

#[test]
fn weiterfragen_reist_mit() {
    let (_tmp, root) = folder();
    let mut a = Device::new("mac", A_SOURCES);
    a.settings.ask.target = s("Eigene KI");
    a.settings.ask.send_text = true;
    a.settings.ask.questions = vec![s("Was heisst das für mich?")];
    a.settings.ask.targets = vec![crate::ask::CustomTarget {
        name: s("Eigene KI"),
        url: s("https://ki.example/?q={prompt}"),
    }];
    let r = a.sync(&root, Mode::Normal);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let mut b = Device::new("laptop", &[]);
    let r = b.sync(&root, Mode::Adopt);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(b.settings.ask, a.settings.ask);
}

#[path = "folder_tests.rs"]
mod far;
