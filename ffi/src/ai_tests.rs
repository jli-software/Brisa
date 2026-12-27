//! The AI on the phone: keys only in the vault, the settings, and its
//! rounds with a made-up provider.

use std::collections::HashMap;
use std::sync::Mutex;

use brisa_core::ai::fake::Fake;
use brisa_core::i18n::{Lang, pin_thread};

use super::*;

const KEY: &str = "sk-ant-test-0000000000000000";
const FEED_KEY: &str = "sk-0123456789abcdef0123456789abcdef";

#[derive(Default)]
struct Vault(Mutex<HashMap<String, String>>);

impl KeyVault for Vault {
    fn load(&self, name: String) -> std::result::Result<Option<String>, VaultError> {
        Ok(self.0.lock().unwrap().get(&name).cloned())
    }
    fn save(&self, name: String, key: String) -> std::result::Result<(), VaultError> {
        self.0.lock().unwrap().insert(name, key);
        Ok(())
    }
    fn remove(&self, name: String) -> std::result::Result<(), VaultError> {
        self.0.lock().unwrap().remove(&name);
        Ok(())
    }
}

/// Every feed has two articles, only teasers; the pages have the text.
fn answer(url: &str, kind: Kind) -> std::result::Result<Fetched, String> {
    let body = match kind {
        Kind::Article => {
            let line = "<p>Meldung mit Text: Das neue Modell rechnet schneller, \
                        und das ist der ganze Artikel dazu, Satz für Satz erklärt.</p>";
            format!(
                "<html><body><article>{}</article></body></html>",
                line.repeat(12)
            )
        }
        Kind::Feed => {
            let own = brisa_core::images::hash(url);
            let date = chrono::DateTime::from_timestamp(brisa_core::now() - 3600, 0)
                .unwrap()
                .to_rfc2822();
            let items: String = (0..2)
                .map(|i| {
                    format!(
                        "<item><title>Meldung {i} neues Modell {own}</title><guid>{url}#{i}</guid>\
                         <link>https://a.example/{own}/{i}</link><pubDate>{date}</pubDate>\
                         <description>Meldung zum Modell, nur ein Anriss.</description>\
                         <enclosure url=\"https://bilder.example/{own}/{i}.jpg\" type=\"image/jpeg\" length=\"1\"/></item>"
                    )
                })
                .collect();
            format!("<rss version=\"2.0\"><channel><title>Feed</title>{items}</channel></rss>")
        }
        _ => return Err("HTTP 404".into()),
    };
    Ok(Fetched {
        body: body.into_bytes(),
        ..Default::default()
    })
}

fn open(dir: &tempfile::TempDir) -> (Arc<Brisa>, Arc<Vault>, Arc<Fake>) {
    pin_thread(Lang::De);
    let fake = Arc::new(Fake::inventing());
    let theirs = fake.clone();
    let brisa = Brisa::open_with_ai(
        dir.path().to_str().unwrap(),
        "de-CH",
        Box::new(answer),
        Box::new(move |_| Ok(theirs.clone())),
    )
    .unwrap();
    let vault = Arc::new(Vault::default());
    brisa.attach_keys(vault.clone());
    (brisa, vault, fake)
}

fn chosen(choices: &[Choice]) -> &str {
    &choices.iter().find(|c| c.chosen).unwrap().key
}

#[test]
fn schluessel_nur_im_tresor() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, vault, _) = open(&dir);
    let info = brisa.ai_info().unwrap();
    assert_eq!((chosen(&info.providers), info.has_key), ("claude", false));
    assert_eq!(info.providers.len(), 2, "ohne ChatGPT-Abo");
    assert!(brisa.save_key("kurz".into()).is_err());
    brisa.save_key(format!(" {KEY}\n")).unwrap();
    assert!(brisa.ai_info().unwrap().has_key);

    // Every provider has its own.
    brisa.choose_provider("deepseek".into()).unwrap();
    let info = brisa.ai_info().unwrap();
    assert_eq!((chosen(&info.providers), info.has_key), ("deepseek", false));
    assert!(info.key_page.contains("deepseek"));
    brisa.save_key(FEED_KEY.into()).unwrap();
    assert_eq!(vault.0.lock().unwrap().len(), 2);
    assert_eq!(brisa.test_key().unwrap(), "Verbindung OK");
    brisa.remove_key().unwrap();
    assert_eq!(vault.0.lock().unwrap().values().collect::<Vec<_>>(), [KEY]);
    assert!(brisa.test_key().is_err());

    // In no file of Brisa's folder.
    for entry in std::fs::read_dir(dir.path()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            let bytes = std::fs::read(&path).unwrap();
            for key in [KEY, FEED_KEY] {
                assert!(
                    !bytes.windows(key.len()).any(|w| w == key.as_bytes()),
                    "{path:?}"
                );
            }
        }
    }
}

#[test]
fn aufbereitung_wird_behalten() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, ..) = open(&dir);
    brisa.choose_tone("casual".into()).unwrap();
    brisa.choose_depth("long".into()).unwrap();
    brisa.set_wish("  Zahlen   zuerst ".into()).unwrap();
    brisa
        .set_profile("Intune, Exchange".into(), "Contoso".into())
        .unwrap();
    brisa.set_budget("2.50".into()).unwrap();
    assert!(brisa.set_budget("viel".into()).is_err());
    let info = open(&dir).0.ai_info().unwrap();
    assert_eq!(chosen(&info.tones), "casual");
    assert_eq!(chosen(&info.depths), "long");
    assert_eq!(info.wish, "Zahlen zuerst");
    assert_eq!(info.products, "Intune, Exchange");
    assert_eq!(
        (info.companies, info.budget),
        ("Contoso".into(), "2.50".into())
    );
}

#[test]
fn runden_ohne_und_mit_schluessel() {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, _, fake) = open(&dir);
    let fetched = brisa.refresh(false).unwrap();
    assert_eq!(fetched.new_articles, 26, "{fetched:?}");
    let off = brisa.think(None).unwrap();
    assert_eq!(
        off,
        AiRound {
            changed: false,
            more: false,
            problem: None
        }
    );
    assert!(fake.tasks().is_empty());
    let id = brisa.wall(Room::Start).unwrap().tiles[0].id;
    assert!(!brisa.wall(Room::Start).unwrap().tiles[0].prepared);

    // Without a key: at least the whole article.
    assert!(brisa.load_page(id).unwrap());
    assert!(!brisa.load_page(id).unwrap(), "nur einmal");
    let text = format!("{:?}", brisa.article(id).unwrap().unwrap().blocks);
    assert!(text.contains("Satz für Satz"), "{text}");

    brisa.save_key(KEY.into()).unwrap();
    assert!(brisa.unprepared(id).unwrap());
    let first = brisa.think(Some(id)).unwrap();
    assert!(first.changed && first.more, "{first:?}");
    assert!(!brisa.unprepared(id).unwrap(), "die geöffnete zuerst");
    let mut rounds = 0;
    while brisa.think(None).unwrap().more {
        rounds += 1;
        assert!(rounds < 60, "hört auf");
    }
    let wall = brisa.wall(Room::Start).unwrap();
    assert!(wall.tiles.iter().all(|t| t.prepared));
    let reader = brisa.article(id).unwrap().unwrap();
    assert!(reader.summary.is_some() && reader.technical.is_some());
    assert_eq!(brisa.ai_info().unwrap().open, 0);

    // The budget holds: no more requests, and the user hears why.
    brisa.set_budget("0".into()).unwrap();
    let asked = fake.tasks().len();
    let round = brisa.think(None).unwrap();
    assert!(round.problem.is_some() && !round.more);
    assert_eq!(fake.tasks().len(), asked);
}
