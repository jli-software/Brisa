use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use brisa_core::i18n::{Lang, pin_thread};

use super::*;

const IMAGE: &[u8] = include_bytes!("../../testdaten/bild.jpg");
const OPML: &str = include_str!("../../testdaten/quellen.opml");

/// A made-up network: every feed has `per_feed` articles of the last hours
/// with a picture; `online` off: no connection.
struct Net {
    online: AtomicBool,
    per_feed: AtomicU32,
}

fn feed(url: &str, n: u32) -> String {
    let host = url.split('/').nth(2).unwrap_or("x");
    // Two feeds of one site: their own articles, not the same ones twice;
    // pictures from elsewhere (Feedburner counts as a tracker).
    let own = brisa_core::images::hash(url);
    let now = brisa_core::now();
    let items: String = (0..n)
        .map(|i| {
            // Later ones are newer.
            let date = chrono::DateTime::from_timestamp(now - 7200 + i64::from(i) * 60, 0)
                .unwrap()
                .to_rfc2822();
            format!(
                "<item><title>Meldung {i} von {host}</title><guid>{url}#{i}</guid>
                 <link>https://{host}/{own}/{i}</link><pubDate>{date}</pubDate>
                 <description>Text der Meldung {i}.</description>
                 <enclosure url=\"https://bilder.example/{own}/{i}.jpg\" type=\"image/jpeg\" length=\"1\"/></item>"
            )
        })
        .collect();
    format!("<rss version=\"2.0\"><channel><title>Feed {host}</title>{items}</channel></rss>")
}

fn answer(net: &Net, url: &str, kind: Kind) -> std::result::Result<Fetched, String> {
    if !net.online.load(Ordering::Relaxed) {
        return Err(t!("fetch.no_connection").into());
    }
    let body = match kind {
        Kind::Image | Kind::Icon => IMAGE.to_vec(),
        Kind::Page => return Err("HTTP 404".into()),
        _ if url.contains("kaputt") => return Err("HTTP 404".into()),
        _ => feed(url, net.per_feed.load(Ordering::Relaxed)).into_bytes(),
    };
    Ok(Fetched {
        body,
        ..Default::default()
    })
}

fn open(dir: &tempfile::TempDir) -> (Arc<Brisa>, Arc<Net>) {
    pin_thread(Lang::De);
    let net = Arc::new(Net {
        online: AtomicBool::new(true),
        per_feed: AtomicU32::new(3),
    });
    let theirs = net.clone();
    let brisa = Brisa::open_with(
        dir.path().to_str().unwrap(),
        "de-CH",
        Box::new(move |url, kind| answer(&theirs, url, kind)),
    )
    .unwrap();
    (brisa, net)
}

fn ids(wall: &Wall) -> Vec<i64> {
    wall.tiles.iter().map(|t| t.id).collect()
}

#[test]
fn abrufen_wand_steht_still_und_zeigen() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, net) = open(&dir);
    assert!(brisa.wall(Room::Start).unwrap().tiles.is_empty());

    // The first one is not asked for: the empty wall fills all the same.
    let first = brisa.refresh(true).unwrap();
    assert_eq!(first.sources, 13);
    assert_eq!((first.failed, first.offline), (0, false));
    assert_eq!(first.new_articles, 39);
    assert!(first.message.starts_with("Aktualisiert "), "{first:?}");
    let wall = brisa.wall(Room::Start).unwrap();
    assert_eq!(wall.tiles.len(), 39);
    assert_eq!((wall.fresh, wall.articles), (0, 39));
    assert_eq!(brisa.refresh(true).unwrap().sources, 0, "nichts fällig");

    // Read on the wall: stays where it is.
    let before = ids(&wall);
    brisa.set_read(before[0], true).unwrap();
    let wall = brisa.wall(Room::Start).unwrap();
    assert_eq!(ids(&wall), before);
    assert!(wall.tiles[0].read);

    // Something new, not asked for: it waits for the pill, everywhere.
    let first_category = brisa.categories().unwrap()[0].id;
    let room = Room::Category { id: first_category };
    let category = ids(&brisa.wall(room).unwrap());
    net.per_feed.store(4, Ordering::Relaxed);
    brisa.state().db.set_source_interval(1, Some(1)).unwrap();
    make_due(&brisa);
    assert_eq!(brisa.refresh(true).unwrap().new_articles, 13);
    let wall = brisa.wall(Room::Start).unwrap();
    assert_eq!(ids(&wall), before);
    assert_eq!((wall.fresh, wall.articles), (13, 52));
    assert_eq!(ids(&brisa.wall(room).unwrap()), category);
    brisa.show_new();
    let wall = brisa.wall(Room::Start).unwrap();
    assert_eq!((wall.tiles.len(), wall.fresh), (52, 0));

    // Asked for: at once.
    net.per_feed.store(5, Ordering::Relaxed);
    brisa.refresh(false).unwrap();
    assert_eq!(brisa.wall(Room::Start).unwrap().fresh, 0);
}

/// Every source was fetched long ago.
fn make_due(brisa: &Brisa) {
    let state = brisa.state();
    for source in state.db.sources().unwrap() {
        state.db.touch_fetch(source.id, 0).unwrap();
    }
}

/// The same choice as the desktop's: the core's own functions on the same
/// data give the same tiles in the same order.
#[test]
fn gleiche_auswahl_wie_am_desktop() {
    use brisa_core::ai::{self, Keep};
    use brisa_core::db::{Filter, LIST_LIMIT};
    let dir = tempfile::tempdir().unwrap();
    let (brisa, net) = open(&dir);
    net.per_feed.store(12, Ordering::Relaxed);
    brisa.refresh(false).unwrap();
    let wall = brisa.wall(Room::Start).unwrap();
    let db = Db::open(&dir.path().join("brisa.db")).unwrap();
    let settings = Settings::default();
    let now = brisa_core::now();
    let mut rows = db.search(Filter::All, "", LIST_LIMIT).unwrap();
    ai::arrange(&mut rows, Keep::All, &settings.ai, now);
    let top = brisa_core::mix::top(&rows, now, &settings.mix);
    let desktop: Vec<i64> = top.picks.iter().map(|p| rows[p.row].id).collect();
    assert_eq!(desktop.len(), 60, "mehr da als Kacheln");
    assert_eq!(ids(&wall), desktop);
}

#[test]
fn ohne_netz_klare_meldung_und_alles_bleibt() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, net) = open(&dir);
    brisa.refresh(false).unwrap();
    net.online.store(false, Ordering::Relaxed);
    let result = brisa.refresh(false).unwrap();
    assert!(result.offline);
    assert_eq!(result.failed, 13);
    assert_eq!(result.message, "Keine Verbindung");
    assert_eq!(brisa.wall(Room::Start).unwrap().tiles.len(), 39);
    let round = brisa.load_images().unwrap();
    assert!(!round.more, "ohne Netz nicht weiterversuchen");
    // Back again: at once, although every source was just tried …
    net.online.store(true, Ordering::Relaxed);
    let back = brisa.refresh(true).unwrap();
    assert_eq!((back.sources, back.offline), (13, false));
    assert_eq!(brisa.refresh(true).unwrap().sources, 0, "dann wieder Pause");
    // … and the pictures come, too.
    assert!(brisa.load_images().unwrap().changed);
}

#[test]
fn einzelne_quelle_fehlt_ist_nicht_ohne_netz() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, _) = open(&dir);
    let category = brisa.categories().unwrap()[0].id;
    let state = brisa.state();
    state
        .db
        .add_source(category, "Kaputt", "https://kaputt.example/feed")
        .unwrap();
    drop(state);
    let result = brisa.refresh(false).unwrap();
    assert_eq!((result.failed, result.offline), (1, false));
    assert!(
        result.message.ends_with("1 Quelle mit Fehler"),
        "{result:?}"
    );
    let sources = brisa.sources().unwrap();
    let broken = sources.iter().find(|s| s.title == "Kaputt").unwrap();
    assert_eq!(broken.error.as_deref(), Some("HTTP 404"));
}

#[test]
fn bilder_kommen_als_dateien() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, _) = open(&dir);
    brisa.refresh(false).unwrap();
    assert!(
        brisa
            .wall(Room::Start)
            .unwrap()
            .tiles
            .iter()
            .all(|t| t.image.is_none())
    );
    let mut rounds = 0;
    while brisa.load_images().unwrap().more {
        rounds += 1;
        assert!(rounds < 10, "hört auf");
    }
    let wall = brisa.wall(Room::Start).unwrap();
    for tile in &wall.tiles {
        let path = std::path::Path::new(tile.image.as_deref().unwrap());
        assert!(path.starts_with(dir.path()) && path.is_file(), "{path:?}");
    }
    let article = brisa.article(wall.tiles[0].id).unwrap().unwrap();
    assert!(std::path::Path::new(&article.image.unwrap()).is_file());
}

#[test]
fn artikel_farben_und_suche() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, _) = open(&dir);
    brisa.refresh(false).unwrap();
    let id = brisa.wall(Room::Start).unwrap().tiles[0].id;
    let article = brisa.article(id).unwrap().unwrap();
    assert!(
        matches!(&article.blocks[..], [Block::Paragraph { text }] if text.starts_with("Text der Meldung")),
        "{article:?}"
    );
    assert_eq!((article.minutes, article.summary), (1, None));
    assert!(article.link.unwrap().starts_with("https://"));
    assert!(!article.read, "lesen markiert erst die App");
    assert_eq!(brisa.article(9999).unwrap(), None);

    brisa.set_color(id, 1, true).unwrap();
    brisa.set_color(id, 5, true).unwrap();
    brisa.set_color(id, 5, false).unwrap();
    assert_eq!(brisa.article(id).unwrap().unwrap().colors, [1]);
    let colors = brisa.colors().unwrap();
    assert_eq!(colors.len(), 5);
    assert_eq!((colors[0].name.as_str(), colors[0].articles), ("Rot", 1));
    assert_eq!(colors[4].articles, 0);
    let red = brisa.color_wall(1).unwrap();
    assert_eq!((red.len(), red[0].id), (1, id));
    assert_eq!(
        brisa.set_color(id, 6, true).unwrap_err().to_string(),
        "Diese Farbe gibt es nicht"
    );

    assert_eq!(brisa.search("Meldung 2".into()).unwrap().len(), 13);
    let other = brisa.search("Meldung 2".into()).unwrap()[3].id;
    let card = brisa.tiles_of(vec![other, 9999, id]).unwrap();
    let card: Vec<i64> = card.iter().map(|t| t.id).collect();
    assert_eq!(
        card,
        [other, id],
        "Reihenfolge der Karte, Verschwundene weg"
    );
    assert!(brisa.search("  ".into()).unwrap().is_empty());
}

#[test]
fn quellen_pruefen_hinzufuegen_entfernen() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, _) = open(&dir);
    let site = brisa.check_address("neu.example/feed".into()).unwrap();
    let [found] = site.feeds.as_slice() else {
        panic!("{site:?}")
    };
    assert_eq!(found.url, "https://neu.example/feed");
    assert_eq!(found.title, "Feed neu.example");
    assert!(found.suggested && !found.known);
    let category = brisa.add_category("Test".into()).unwrap();
    let id = brisa
        .add_source(found.url.clone(), found.title.clone(), category)
        .unwrap();
    assert_eq!(brisa.sources().unwrap().len(), 14);
    let wall = brisa.wall(Room::Category { id: category }).unwrap();
    assert_eq!(wall.tiles.len(), 3, "gleich mit Artikeln");

    let again = brisa.check_address("www.neu.example/feed/".into()).unwrap();
    assert!(again.feeds[0].known && !again.feeds[0].suggested);
    assert!(
        brisa
            .add_source(found.url.clone(), "Neu".into(), category)
            .is_err(),
        "schon da"
    );
    brisa.remove_source(id).unwrap();
    assert_eq!(brisa.sources().unwrap().len(), 13);
    assert_eq!(
        brisa.check_address(" ".into()).unwrap_err().to_string(),
        t!("discover.no_address")
    );
}

#[test]
fn opml_import() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, _) = open(&dir);
    let first = brisa.import_opml(OPML.into()).unwrap();
    assert!(first.added > 0, "{first:?}");
    let second = brisa.import_opml(OPML.into()).unwrap();
    assert_eq!((second.added, second.known), (0, first.added + first.known));
    assert_eq!(
        brisa
            .import_opml("kein OPML".into())
            .unwrap_err()
            .to_string(),
        t!("opml.not_opml")
    );
}

#[test]
fn ohne_datenordner_klarer_fehler_und_nichts_verloren() {
    pin_thread(Lang::De);
    let fail = |dir: &str| {
        Brisa::open_with(dir, "de", Box::new(|_, _| Err("nie".into())))
            .err()
            .unwrap()
            .to_string()
    };
    assert_eq!(fail(""), "Kein Ordner für die Daten angegeben");
    assert_eq!(fail("brisa"), "Kein Ordner für die Daten angegeben");

    // Opened again: everything still there.
    let dir = tempfile::tempdir().unwrap();
    open(&dir).0.refresh(false).unwrap();
    let (brisa, _) = open(&dir);
    assert_eq!(brisa.wall(Room::Start).unwrap().articles, 39);
}

#[test]
fn sprache_von_aussen() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, _) = open(&dir);
    assert_eq!(brisa.colors().unwrap()[0].name, "Rot");
    brisa.set_language("en-US".into());
    assert_eq!(brisa.colors().unwrap()[0].name, "Red");
    brisa.set_language("fr".into());
    assert_eq!(brisa.colors().unwrap()[0].name, "Red");
}

#[test]
fn leicht_ohne_sicherheit_und_farben_der_kategorien() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, _) = open(&dir);
    brisa.refresh(false).unwrap();
    let categories = brisa.categories().unwrap();
    let position: Vec<u8> = categories.iter().map(|c| c.color).collect();
    assert_eq!(position, (0..categories.len() as u8).collect::<Vec<_>>());
    let ki = categories.iter().find(|c| c.name == "KI").unwrap();
    assert_eq!(ki.symbol, Symbol::Ai);

    let light = brisa.wall(Room::Light).unwrap().tiles;
    assert!(!light.is_empty());
    assert!(light.iter().all(|t| t.category != "Security"), "{light:?}");
    let tile = light.iter().find(|t| t.category == "KI").unwrap();
    assert_eq!(tile.category_color, ki.color);
    assert_eq!(tile.sign, None, "ohne KI keine Einstufung");
}

#[test]
fn einstellungen_bleiben() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, _) = open(&dir);
    let system = Prefs {
        look: Look::System,
        language: Language::System,
    };
    assert_eq!(brisa.prefs(), system);
    brisa.set_look(Look::Dark).unwrap();
    brisa
        .choose_language(Language::English, "de-CH".into())
        .unwrap();
    assert_eq!(brisa.colors().unwrap()[0].name, "Red");
    // The phone's language changes: the chosen one stays.
    brisa.set_language("de-CH".into());
    assert_eq!(brisa.colors().unwrap()[0].name, "Red");
    drop(brisa);

    let (brisa, _) = open(&dir);
    assert_eq!(
        brisa.prefs(),
        Prefs {
            look: Look::Dark,
            language: Language::English
        }
    );
    brisa
        .choose_language(Language::System, "de-CH".into())
        .unwrap();
    assert_eq!(brisa.colors().unwrap()[0].name, "Rot");
}

#[test]
fn adresse_aus_geteiltem_text() {
    assert_eq!(
        address_in("Golem: https://www.golem.de/".into()).as_deref(),
        Some("https://www.golem.de/")
    );
    assert_eq!(address_in("nur Text".into()), None);
    assert_eq!(address_in("javascript:alert(1)".into()), None);
}

#[path = "sync_tests.rs"]
mod sync;
