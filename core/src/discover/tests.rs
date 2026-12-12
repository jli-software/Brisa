use std::sync::Mutex;

use super::*;
use crate::fetch::Fetched;

fn testdaten(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../testdaten")
            .join(name),
    )
    .unwrap()
}

/// A small RSS feed named `title`, one entry per date (Unix seconds).
fn rss(title: &str, dates: &[i64]) -> Vec<u8> {
    let items: String = dates
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let date = chrono::DateTime::from_timestamp(*d, 0).unwrap().to_rfc2822();
            format!(
                "<item><title>{title} {i}</title><guid>{title}-{i}</guid><pubDate>{date}</pubDate></item>"
            )
        })
        .collect();
    format!(r#"<?xml version="1.0"?><rss version="2.0"><channel><title>{title}</title>{items}</channel></rss>"#)
        .into_bytes()
}

const NOW: i64 = 1_765_540_800; // 2025-12-12T12:00:00Z
const DAY: i64 = 86_400;

/// A URL's answer: body and the address after redirects (`None` = 404).
type Route = fn(&str) -> Option<(Vec<u8>, Option<&'static str>)>;

/// A fake network: `route` answers a URL (`None` = 404); every request is
/// written down.
struct Net {
    asked: Mutex<Vec<(String, Kind)>>,
    route: Route,
}

impl Net {
    fn new(route: Route) -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
            route,
        }
    }

    fn fetch(&self, url: &str, kind: Kind) -> Result<Fetched, String> {
        self.asked.lock().unwrap().push((url.to_string(), kind));
        assert_ne!(kind, Kind::Feed, "nie bedingt");
        if kind == Kind::Candidate && links::is_local(url) {
            panic!("lokale Adresse abgefragt: {url}");
        }
        match (self.route)(url) {
            Some((body, final_url)) => Ok(Fetched {
                body,
                final_url: final_url.map(str::to_string),
                ..Default::default()
            }),
            None => Err("HTTP 404".into()),
        }
    }

    fn discover(&self, input: &str) -> Result<Site, String> {
        discover(input, &|u: &str, k| self.fetch(u, k), NOW)
    }

    fn asked(&self) -> Vec<String> {
        self.asked
            .lock()
            .unwrap()
            .iter()
            .map(|(u, _)| u.clone())
            .collect()
    }
}

fn titles(site: &Site) -> Vec<&str> {
    site.feeds.iter().map(|f| f.title.as_str()).collect()
}

#[test]
fn adresse_ergaenzen() {
    assert_eq!(
        normalize(" news.example ").unwrap(),
        "https://news.example/"
    );
    assert_eq!(
        normalize("http://a.example/feed").unwrap(),
        "http://a.example/feed"
    );
    assert!(normalize("").is_err());
    assert!(normalize("ftp://a.example/").is_err());
    assert!(normalize("javascript:alert(1)").is_err());
}

#[test]
fn feed_direkt_nur_dieser() {
    let net =
        Net::new(|u| (u == "https://direkt.example/atom").then(|| (testdaten("atom.xml"), None)));
    let site = net.discover("https://direkt.example/atom").unwrap();
    assert_eq!(site.feeds.len(), 1);
    assert_eq!(site.feeds[0].origin, Origin::Typed);
    assert!(!site.feeds[0].from_page());
    assert_eq!(net.asked().len(), 1, "nichts weiter gesucht");
}

#[test]
fn angekuendigte_feeds_der_seite() {
    let net = Net::new(|u| match u {
        "https://news.example/blog/" => Some((testdaten("seite-mit-feeds.html"), None)),
        "https://news.example/feed/" => Some((testdaten("rss2.xml"), None)),
        "https://news.example/blog/atom.xml" => Some((testdaten("atom.xml"), None)),
        _ => None,
    });
    let site = net.discover("news.example/blog/").unwrap();
    assert_eq!(site.feeds.len(), 2, "{:?}", titles(&site));
    assert!(site.feeds.iter().all(|f| f.origin == Origin::Page));
    assert_eq!(site.feeds[0].url, "https://news.example/feed/");
    // Titel des Feeds als Vorschlag.
    assert_eq!(Some(site.feeds[0].title.clone()), site.feeds[0].feed.title);
    assert_eq!(site.name, "news.example");
    // Der alte Weg über `probe` liefert den ersten.
    let first = probe("news.example/blog/", &|u: &str, k| net.fetch(u, k)).unwrap();
    assert_eq!(first.url, "https://news.example/feed/");
}

#[test]
fn ohne_ankuendigung_ueber_uebliche_pfade() {
    let net = Net::new(|u| match u {
        "https://quiet.example/" => Some((testdaten("entdecken/ohne-ankuendigung.html"), None)),
        // Derselbe Feed unter zwei Adressen.
        "https://quiet.example/feed" | "https://quiet.example/rss" => {
            Some((rss("Quiet Blog", &[NOW - DAY, NOW - 2 * DAY]), None))
        }
        _ => None,
    });
    let site = net.discover("quiet.example").unwrap();
    assert_eq!(titles(&site), ["Quiet Blog"]);
    assert_eq!(site.feeds[0].origin, Origin::Guess);
    assert_eq!(site.name, "Quiet Blog", "og:site_name");
    let asked = net.asked();
    for path in USUAL_PATHS {
        assert!(
            asked.contains(&format!("https://quiet.example{path}")),
            "{path}"
        );
    }
}

#[test]
fn feed_uebersicht_mit_vielen_feeds() {
    let net = Net::new(|u| match u {
        "https://zeitung.example/" => Some((testdaten("entdecken/zeitung-start.html"), None)),
        "https://zeitung.example/rss" => Some((testdaten("entdecken/uebersicht.html"), None)),
        "https://zeitung.example/schweiz.rss" => Some((rss("Schweiz", &[NOW]), None)),
        "https://zeitung.example/international.rss" => Some((rss("International", &[NOW]), None)),
        "https://zeitung.example/technik.rss" => Some((rss("Technik", &[NOW]), None)),
        "https://cdn.zeitung.example/sport.rss" => Some((rss("Sport", &[NOW]), None)),
        "https://andere.example/fremd.rss" => panic!("fremde Seite abgefragt"),
        _ => None,
    });
    let site = net.discover("https://zeitung.example/").unwrap();
    let mut got = titles(&site);
    got.sort_unstable();
    assert_eq!(got, ["International", "Schweiz", "Sport", "Technik"]);
    assert!(site.feeds.iter().all(|f| f.origin == Origin::Link));
    let asked = net.asked();
    assert!(
        !asked.iter().any(|u| u.contains("192.168")
            || u.contains("feedback")
            || u.starts_with("javascript")),
        "{asked:?}"
    );
}

#[test]
fn video_kanal_und_profil() {
    let net = Net::new(|u| match u {
        "https://www.youtube.com/@kanal" => Some((testdaten("entdecken/video-kanal.html"), None)),
        "https://www.youtube.com/feeds/videos.xml?channel_id=UCabcdefghijklmnopqrstuv" => {
            Some((rss("Kanal", &[NOW - DAY]), None))
        }
        "https://social.example/@anna" => Some((testdaten("entdecken/profil.html"), None)),
        "https://social.example/@anna.rss" => Some((rss("Anna", &[NOW]), None)),
        _ => None,
    });
    // Der Link steht erst im Body, nach </head>.
    let video = net.discover("https://www.youtube.com/@kanal").unwrap();
    assert_eq!(titles(&video), ["Kanal"]);
    let profil = net.discover("https://social.example/@anna").unwrap();
    assert_eq!(titles(&profil), ["Anna"]);
    assert_eq!(
        net.asked()
            .iter()
            .filter(|u| u.ends_with("@anna.rss"))
            .count(),
        1,
        "Seite und Dienst nennen dieselbe Adresse: einmal geholt"
    );
}

#[test]
fn dienste_aus_der_adresse() {
    let urls =
        |a: &str| -> Vec<String> { service_candidates(a).into_iter().map(|c| c.url).collect() };
    assert_eq!(
        urls("https://github.com/rust-lang/rust/releases"),
        [
            "https://github.com/rust-lang/rust/releases.atom",
            "https://github.com/rust-lang/rust/tags.atom"
        ]
    );
    assert_eq!(
        urls("https://www.youtube.com/channel/UCabcdefghijklmnopqrstuv"),
        ["https://www.youtube.com/feeds/videos.xml?channel_id=UCabcdefghijklmnopqrstuv"]
    );
    assert_eq!(
        urls("https://www.reddit.com/r/rust/"),
        ["https://www.reddit.com/r/rust/.rss"]
    );
    assert_eq!(
        urls("https://bsky.app/profile/a.example"),
        ["https://bsky.app/profile/a.example/rss"]
    );
    assert_eq!(
        urls("https://medium.com/@autor"),
        ["https://medium.com/feed/@autor"]
    );
    assert_eq!(
        urls("https://brief.substack.com/p/x"),
        ["https://brief.substack.com/feed"]
    );
    assert_eq!(
        urls("https://mastodon.example/@anna"),
        ["https://mastodon.example/@anna.rss"]
    );
    assert!(
        urls("https://www.youtube.com/@kanal").is_empty(),
        "braucht die Seite"
    );
    assert!(urls("https://news.example/").is_empty());
}

#[test]
fn artikel_vor_podcast_nie_lokal() {
    let net = Net::new(|u| match u {
        "https://blog.example/" => Some((testdaten("entdecken/mit-podcast.html"), None)),
        "https://blog.example/feed/podcast" => Some((testdaten("entdecken/podcast.xml"), None)),
        "https://blog.example/comments/feed" => Some((rss("Kommentare zu Blog", &[NOW]), None)),
        "https://blog.example/feed/" => Some((rss("Blog", &[NOW]), None)),
        _ => None,
    });
    let site = net.discover("blog.example").unwrap();
    assert_eq!(site.feeds[0].title, "Blog");
    assert_eq!(site.feeds.len(), 3);
    assert!(!net.asked().iter().any(|u| u.contains("127.0.0.1")));
}

#[test]
fn leerer_feed_zuletzt() {
    let net = Net::new(|u| {
        match u {
        "https://tv.example/" => Some((
            br#"<html><head><link rel="alternate" type="application/atom+xml" href="/leer.xml"><link rel="alternate" type="application/rss+xml" href="/voll.xml"></head></html>"#.to_vec(),
            None,
        )),
        "https://tv.example/leer.xml" => Some((testdaten("entdecken/leer.xml"), None)),
        "https://tv.example/voll.xml" => Some((rss("Voll", &[NOW]), None)),
        _ => None,
    }
    });
    let site = net.discover("tv.example").unwrap();
    assert_eq!(titles(&site), ["Voll", "ATOM"]);
}

#[test]
fn verzeichnis_hinter_cookie_wand() {
    let net = Net::new(|u| match u {
        "https://www.golem.de/" => Some((
            testdaten("entdecken/cookie-wand.html"),
            Some("https://www.golem.de/sonstiges/zustimmung/auswahl.html"),
        )),
        "https://rss.golem.de/rss.php?feed=RSS2.0" => {
            Some((rss("Golem.de", &[NOW, NOW - 3600]), None))
        }
        "https://rss.golem.de/rss.php?tp=sec&feed=RSS2.0" => {
            Some((rss("Golem.de - Security", &[NOW]), None))
        }
        _ => None,
    });
    let site = net.discover("https://www.golem.de/").unwrap();
    assert_eq!(site.name, "Golem.de");
    assert_eq!(titles(&site), ["Golem.de", "Golem.de - Security"]);
    assert!(site.feeds.iter().all(|f| f.origin == Origin::Directory));
    assert!(site.login.is_empty());
}

#[test]
fn verzeichnis_mit_anmeldung() {
    let net = Net::new(|u| {
        (u == "https://azure.status.microsoft/en-us/status/feed/")
            .then(|| (rss("Azure Status", &[]), None))
    });
    let site = net.discover("microsoft.com").unwrap();
    assert_eq!(site.name, "Microsoft");
    assert_eq!(titles(&site), ["Azure Status"]);
    assert_eq!(site.login.len(), 2);
}

#[test]
fn nichts_gefunden_oder_nicht_erreichbar() {
    let net = Net::new(|u| {
        (u == "https://leer.example/").then(|| (testdaten("entdecken/zeitung-start.html"), None))
    });
    let none = net.discover("https://leer.example/").unwrap_err();
    assert_eq!(none, "Kein Feed gefunden");

    let net = Net::new(|_| None);
    assert_eq!(
        net.discover("https://weg.example/").unwrap_err(),
        "HTTP 404"
    );
    assert_eq!(
        net.asked().len(),
        1 + USUAL_PATHS.len(),
        "Server antwortet mit Fehler: übliche Pfade versucht"
    );

    // Startseite verweigert, Feed geht.
    let net = Net::new(|u| (u == "https://stur.example/feed").then(|| (rss("Stur", &[NOW]), None)));
    assert_eq!(titles(&net.discover("stur.example").unwrap()), ["Stur"]);

    // Keine Verbindung: nichts geraten.
    let offline = |u: &str, k: Kind| -> Result<Fetched, String> {
        assert_eq!(k, Kind::Check, "{u}");
        Err("Keine Verbindung".into())
    };
    assert_eq!(
        discover("weg.example", &offline, NOW).unwrap_err(),
        "Keine Verbindung"
    );

    let net = Net::new(|u| (u == "https://pdf.example/").then(|| (b"%PDF-1.4".to_vec(), None)));
    let broken = net.discover("https://pdf.example/").unwrap_err();
    assert!(broken.contains("Kein gültiger Feed"), "{broken}");
}

#[test]
fn lokal_nur_wenn_selbst_eingegeben() {
    let net = Net::new(|u| (u == "http://nas.local/feed").then(|| (rss("NAS", &[NOW]), None)));
    let site = net.discover("http://nas.local/feed").unwrap();
    assert_eq!(titles(&site), ["NAS"]);
    assert_eq!(net.asked.lock().unwrap()[0].1, Kind::Check);
}

#[test]
fn hoechstens_so_viele_kandidaten() {
    let net = Net::new(|u| {
        if u == "https://viele.example/" {
            let links: String = (0..200)
                .map(|i| {
                    format!(r#"<link rel="alternate" type="application/rss+xml" href="/f{i}.xml">"#)
                })
                .collect();
            Some((
                format!("<html><head>{links}</head></html>").into_bytes(),
                None,
            ))
        } else {
            None
        }
    });
    let _ = net.discover("viele.example");
    assert!(
        net.asked().len() <= MAX_CANDIDATES + 1,
        "{}",
        net.asked().len()
    );
}

#[test]
fn eintraege_pro_tag() {
    let item = |d: Option<i64>| NewArticle {
        guid: String::new(),
        link: None,
        title: String::new(),
        content: String::new(),
        published: d,
        image: None,
        revised: false,
    };
    // 14 in den letzten 7 Tagen → 2 pro Tag.
    let week: Vec<_> = (0..14).map(|i| item(Some(NOW - i * DAY / 2))).collect();
    let rate = per_day(&week, NOW).unwrap();
    assert!((rate - 2.0).abs() < 0.2, "{rate}");
    // Viele an einem Tag: höchstens so viele pro Tag.
    let burst: Vec<_> = (0..40).map(|i| item(Some(NOW - i * 60))).collect();
    assert!((per_day(&burst, NOW).unwrap() - 40.0).abs() < 0.01);
    // Ruhiger Feed: letzter Eintrag vor 20 Tagen.
    let quiet = [item(Some(NOW - 20 * DAY)), item(Some(NOW - 21 * DAY))];
    assert!(per_day(&quiet, NOW).unwrap() < 0.2);
    assert_eq!(per_day(&[item(None)], NOW), None);
    assert_eq!(per_day(&[], NOW), None);
}

#[test]
fn kategorie_vorschlagen() {
    let cats: Vec<(i64, String)> = vec![
        (1, "Security".into()),
        (2, "KI".into()),
        (3, "Microsoft".into()),
        (4, "Technik & IT".into()),
    ];
    let make = |url: &str, title: &str, items: &[&str]| Found {
        url: url.into(),
        title: title.into(),
        origin: Origin::Page,
        per_day: None,
        feed: Parsed {
            title: Some(title.into()),
            language: None,
            items: items
                .iter()
                .map(|t| NewArticle {
                    guid: t.to_string(),
                    link: None,
                    title: t.to_string(),
                    content: String::new(),
                    published: None,
                    image: None,
                    revised: false,
                })
                .collect(),
        },
    };
    let golem_sec = make(
        "https://rss.golem.de/rss.php?tp=sec&feed=RSS2.0",
        "Golem.de - Security",
        &[],
    );
    assert_eq!(suggest_category(&golem_sec, &cats, None, Some(4)), Some(1));
    let decoder = make("https://the-decoder.de/feed/", "THE DECODER", &[]);
    assert_eq!(suggest_category(&decoder, &cats, None, None), Some(2));
    let azure = make(
        "https://azure.status.microsoft/en-us/status/feed/",
        "Azure Status",
        &[],
    );
    assert_eq!(suggest_category(&azure, &cats, None, None), Some(3));
    let verge = make("https://www.theverge.com/rss/index.xml", "The Verge", &[]);
    assert_eq!(
        suggest_category(&verge, &cats, None, None),
        Some(4),
        "„Technik & IT“ passt"
    );
    // Nur die Einträge sprechen für Security.
    let blog = make(
        "https://blog.example/feed",
        "Ein Blog",
        &[
            "Ransomware trifft Spital",
            "Kritische Sicherheitslücke in Router",
            "Phishing-Welle",
        ],
    );
    assert_eq!(suggest_category(&blog, &cats, None, Some(4)), Some(1));
    // Nichts passt: der Ersatz.
    let koch = make("https://koch.example/feed", "Kochrezepte", &["Risotto"]);
    assert_eq!(suggest_category(&koch, &cats, None, Some(4)), Some(4));
    // Passende Gruppe, aber keine solche Kategorie: der Ersatz.
    assert_eq!(
        suggest_category(&decoder, &cats[..1], None, Some(1)),
        Some(1)
    );
}

#[test]
fn xml_bombe_und_fremde_entitaeten() {
    let start = std::time::Instant::now();
    let parsed = crate::feed::parse(
        &testdaten("entdecken/bombe.xml"),
        "https://bombe.example/feed",
    );
    assert!(
        start.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    // feed-rs löst nur die Standard-Entitäten auf: kein Aufblähen, keine
    // Datei, kein Netz. Ob der Feed als kaputt gilt oder die Entitäten als
    // Text bleiben – beides ist sicher.
    if let Ok(parsed) = parsed {
        let all: String = parsed
            .items
            .iter()
            .map(|i| format!("{} {} {:?}", i.title, i.content, i.link))
            .chain(parsed.title.clone())
            .collect();
        assert!(all.len() < 10_000, "aufgebläht: {}", all.len());
        assert!(!all.contains("root:"), "Datei gelesen");
        assert!(
            parsed.items.iter().all(|i| i.link.is_none()),
            "javascript:/file: verworfen"
        );
    }
}

/// Like [`rss`], with a text of `text` in every entry.
fn rss_text(title: &str, dates: &[i64], text: &str) -> Vec<u8> {
    let items: String = dates
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let date = chrono::DateTime::from_timestamp(*d, 0).unwrap().to_rfc2822();
            format!(
                "<item><title>{title} {i}</title><guid>{title}-{i}</guid><pubDate>{date}</pubDate><description><![CDATA[{text}]]></description></item>"
            )
        })
        .collect();
    format!(r#"<?xml version="1.0"?><rss version="2.0"><channel><title>{title}</title>{items}</channel></rss>"#)
        .into_bytes()
}

#[test]
fn nebenfeeds_der_seite_erkannt() {
    // Like winfuture.de: one news feed and many side feeds.
    const PAGE: &str = r#"<html><head>
        <link rel="alternate" type="application/rss+xml" title="WinFuture Neueste Videos" href="https://static.wf.example/feeds/WinFuture-Neueste-Videos-rss2.0.xml">
        <link rel="alternate" type="application/rss+xml" title="WinFuture Neueste Screenshots" href="https://static.wf.example/feeds/WinFuture-Neueste-Screenshots-rss2.0.xml">
        <link rel="alternate" type="application/rss+xml" title="WinFuture Top News" href="https://static.wf.example/feeds/WinFuture-Top-News-rss2.0.xml">
        <link rel="alternate" type="application/rss+xml" title="WinFuture Downloads Top 20" href="https://static.wf.example/feeds/WinFuture-Downloads-Top-20-rss2.0.xml">
        <link rel="alternate" type="application/rss+xml" title="WinFuture Kurzmeldungen" href="https://static.wf.example/feeds/WinFuture-Kurz-rss2.0.xml">
        <link rel="alternate" type="application/rss+xml" title="WinFuture News" href="https://static.wf.example/feeds/WinFuture-News-rss2.0.xml">
        </head></html>"#;
    const TEXT: &str = "Apple will das grosse Update voraussichtlich am 14. Dezember veröffentlichen, mit neuen Funktionen.";
    const GALLERY: &str = "(<a href=\"https://wf.example/screenshots/x-1.html\">Weiter lesen</a>)";
    let net = Net::new(|u| {
        let feed =
            |t: &str, body: &str| Some((rss_text(t, &[NOW, NOW - 3600, NOW - 7200], body), None));
        let (text, gallery) = (TEXT, GALLERY);
        match u {
            "https://wf.example/" => Some((PAGE.as_bytes().to_vec(), None)),
            "https://static.wf.example/feeds/WinFuture-News-rss2.0.xml" => {
                feed("WinFuture News", text)
            }
            "https://static.wf.example/feeds/WinFuture-Neueste-Videos-rss2.0.xml" => {
                feed("WinFuture Neueste Videos", text)
            }
            "https://static.wf.example/feeds/WinFuture-Neueste-Screenshots-rss2.0.xml" => {
                feed("WinFuture Neueste Screenshots", gallery)
            }
            "https://static.wf.example/feeds/WinFuture-Top-News-rss2.0.xml" => {
                feed("WinFuture Top News", text)
            }
            "https://static.wf.example/feeds/WinFuture-Downloads-Top-20-rss2.0.xml" => {
                feed("WinFuture Downloads Top 20", text)
            }
            // Entries without a word of text: only titles.
            "https://static.wf.example/feeds/WinFuture-Kurz-rss2.0.xml" => {
                feed("WinFuture Kurzmeldungen", gallery)
            }
            _ => None,
        }
    });
    let site = net.discover("https://wf.example/").unwrap();
    assert_eq!(titles(&site)[0], "WinFuture News");
    let kind = |t: &str| side(site.feeds.iter().find(|f| f.title == t).unwrap());
    assert_eq!(kind("WinFuture News"), None);
    assert_eq!(kind("WinFuture Neueste Videos"), Some(Side::Videos));
    assert_eq!(kind("WinFuture Neueste Screenshots"), Some(Side::Pictures));
    assert_eq!(kind("WinFuture Top News"), Some(Side::Selection));
    assert_eq!(kind("WinFuture Downloads Top 20"), Some(Side::Downloads));
    assert_eq!(kind("WinFuture Kurzmeldungen"), Some(Side::TitleOnly));
}

#[test]
fn gleiche_seite_gleiche_kategorie() {
    assert!(same_site(
        "https://static.winfuture.de/feeds/a.xml",
        "https://winfuture.de/"
    ));
    assert!(same_site(
        "https://www.heise.de/rss/heise.rdf",
        "https://heise.de"
    ));
    assert!(!same_site("https://golem.de/", "https://heise.de/"));
    let cats: Vec<(i64, String)> = vec![(1, "Security".into()), (4, "Technik".into())];
    let found = Found {
        url: "https://static.wf.example/feeds/WinFuture-Neueste-Videos-rss2.0.xml".into(),
        title: "WinFuture Neueste Videos".into(),
        origin: Origin::Page,
        per_day: None,
        feed: Parsed {
            title: None,
            language: None,
            items: Vec::new(),
        },
    };
    // A source of the site sits in Technik: the new feed goes there too.
    assert_eq!(suggest_category(&found, &cats, Some(4), Some(1)), Some(4));
    assert_eq!(suggest_category(&found, &cats, None, Some(1)), Some(1));
}
