//! A phone and a desktop on one folder. The phone sees it through a
//! [`Store`] that behaves like the kDrive app: what is written arrives
//! later, without a network every folder looks empty.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::super::folder::{Entry, Folder, Store};
use super::*;
use crate::marks::{Color, Item};

struct Cloud {
    dir: PathBuf,
    /// Written, not there yet.
    uploads: Mutex<Vec<(String, Vec<u8>)>>,
    offline: AtomicBool,
    /// The user took the permission away.
    denied: AtomicBool,
    /// Only the first bytes come down.
    cut: AtomicUsize,
    reads: AtomicUsize,
    writes: AtomicUsize,
}

impl Cloud {
    fn arrive(&self) {
        for (file, bytes) in self.uploads.lock().unwrap().drain(..) {
            let path = self.dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
    }

    fn count(&self) -> (usize, usize) {
        (
            self.reads.swap(0, Ordering::Relaxed),
            self.writes.swap(0, Ordering::Relaxed),
        )
    }
}

impl Store for Cloud {
    fn list(&self, dir: &str) -> Result<Option<Vec<Entry>>, String> {
        if self.denied.load(Ordering::Relaxed) {
            return Err("Kein Zugriff".into());
        }
        if self.offline.load(Ordering::Relaxed) {
            return Ok(Some(Vec::new()));
        }
        let Ok(entries) = std::fs::read_dir(self.dir.join(dir)) else {
            return Ok(None);
        };
        Ok(Some(
            entries
                .flatten()
                .map(|e| {
                    let meta = e.metadata().unwrap();
                    Entry {
                        name: e.file_name().to_string_lossy().into(),
                        dir: meta.is_dir(),
                        len: meta.len(),
                        modified: files::modified(&e.path()).unwrap(),
                    }
                })
                .collect(),
        ))
    }

    fn read(&self, file: &str) -> Result<Vec<u8>, String> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let mut bytes = std::fs::read(self.dir.join(file)).map_err(|e| e.to_string())?;
        bytes.truncate(self.cut.load(Ordering::Relaxed));
        Ok(bytes)
    }

    fn write(&self, file: &str, bytes: &[u8]) -> Result<(), String> {
        if self.offline.load(Ordering::Relaxed) {
            return Err("offline".into());
        }
        self.writes.fetch_add(1, Ordering::Relaxed);
        let mut uploads = self.uploads.lock().unwrap();
        uploads.push((file.into(), bytes.to_vec()));
        Ok(())
    }

    fn shift(&self, file: &str, dir: &str, name: &str) -> Result<(), String> {
        std::fs::create_dir_all(self.dir.join(dir)).unwrap();
        std::fs::rename(self.dir.join(file), self.dir.join(dir).join(name))
            .map_err(|e| e.to_string())
    }

    fn remove(&self, file: &str) -> Result<(), String> {
        std::fs::remove_file(self.dir.join(file)).map_err(|e| e.to_string())
    }
}

struct Phone {
    device: Device,
    cloud: Arc<Cloud>,
    folder: Folder,
}

const ID: &str = "content://com.example.documents/tree/1%2F2#Brisa";

impl Phone {
    fn new(root: &Path, categories: &[(&str, &[(&str, &str)])]) -> Phone {
        let device = Device::new("pixel", categories);
        let cloud = Arc::new(Cloud {
            dir: root.to_path_buf(),
            uploads: Mutex::default(),
            offline: AtomicBool::new(false),
            denied: AtomicBool::new(false),
            cut: AtomicUsize::new(usize::MAX),
            reads: AtomicUsize::new(0),
            writes: AtomicUsize::new(0),
        });
        let folder = Folder::far(ID, cloud.clone(), &state_dir(device.data()));
        Phone {
            device,
            cloud,
            folder,
        }
    }

    /// The app was ended and starts again.
    fn restart(&mut self) {
        self.folder = Folder::far(ID, self.cloud.clone(), &state_dir(self.device.data()));
        self.device.logs = Logs::default();
    }

    fn sync(&mut self, mode: Mode) -> Report {
        let d = &mut self.device;
        let events = std::mem::take(&mut d.events);
        run(
            &self.folder,
            d.dir.path(),
            &settings::settings_file(d.dir.path()),
            &mut d.db,
            &mut d.settings,
            &mut d.logs,
            &events,
            d.times,
            mode,
            mode != Mode::Normal,
            crate::now(),
        )
    }

    fn calm(&mut self) {
        let r = self.sync(Mode::Normal);
        assert!(r.problems.is_empty(), "{:?}", r.problems);
    }
}

const START: &[(&str, &[(&str, &str)])] = &[("Security", &[("Eins", "eins.example")])];

/// A desktop with data in the folder, and a phone that took it over.
fn both() -> (tempfile::TempDir, PathBuf, Device, Phone) {
    let (tmp, root) = folder();
    let mut desk = Device::new("desk", START);
    desk.sync(&root, Mode::Normal);
    let mut phone = Phone::new(&root, &[("Start", &[("Weg", "weg.example")])]);
    let r = phone.sync(Mode::Adopt);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    phone.cloud.arrive();
    assert_eq!(phone.device.names(), desk.names());
    (tmp, root, desk, phone)
}

fn add(device: &mut Device, title: &str) {
    let category = device.db.categories().unwrap()[0].id;
    let url = format!("https://{}.example/feed", title.to_lowercase());
    device.db.add_source(category, title, &url).unwrap();
    device.changed_sources();
}

fn has(device: &Device, title: &str) -> bool {
    device
        .db
        .sources()
        .unwrap()
        .iter()
        .any(|s| s.title == title)
}

#[test]
fn quelle_gelesen_und_farbe_in_beide_richtungen() {
    let (_tmp, root, mut desk, mut phone) = both();
    let (on_desk, on_phone) = (
        desk.article("Eins", "g1"),
        phone.device.article("Eins", "g1"),
    );
    let (desk_2, phone_2) = (
        desk.article("Eins", "g2"),
        phone.device.article("Eins", "g2"),
    );
    phone.device.read(on_phone, true, crate::now());
    let color = |d: &mut Device, id, color| {
        d.db.set_color(&Item::Article(id), color, true, crate::now())
            .unwrap();
    };
    color(&mut phone.device, on_phone, Color::Red);
    add(&mut phone.device, "Handy");
    phone.calm();
    phone.cloud.arrive();
    let r = desk.sync(&root, Mode::Normal);
    assert!(
        r.problems.is_empty() && r.notes.is_empty(),
        "{:?}",
        r.problems
    );
    assert!(desk.is_read(on_desk) && has(&desk, "Handy"));
    let red = desk.db.colors_of(&Item::Article(on_desk)).unwrap();
    assert!(red.contains(Color::Red));

    desk.read(desk_2, true, crate::now());
    color(&mut desk, desk_2, Color::Blue);
    add(&mut desk, "Tisch");
    desk.sync(&root, Mode::Normal);
    phone.calm();
    assert!(phone.device.is_read(phone_2) && has(&phone.device, "Tisch"));
    let blue = phone.device.db.colors_of(&Item::Article(phone_2)).unwrap();
    assert!(blue.contains(Color::Blue));
}

/// The own file goes up whole every time: nothing written before is lost.
#[test]
fn eigene_dateien_wachsen_auch_nach_einem_neustart() {
    let (_tmp, root, mut desk, mut phone) = both();
    for guid in ["a", "b", "c"] {
        let there = desk.article("Eins", guid);
        let here = phone.device.article("Eins", guid);
        phone.device.read(here, true, crate::now());
        phone.calm();
        phone.cloud.arrive();
        desk.sync(&root, Mode::Normal);
        assert!(desk.is_read(there), "{guid}");
        phone.restart();
    }
    let own = logs::own_file(&root, logs::READ_DIR, "pixel-0000", crate::now());
    assert_eq!(std::fs::read_to_string(own).unwrap().lines().count(), 3);
}

/// Until the new text is there the folder gives the old one: that is no
/// change of another device.
#[test]
fn was_unterwegs_ist_wird_nicht_zurueckgedreht() {
    let (_tmp, root, mut desk, mut phone) = both();
    phone.cloud.count();
    add(&mut phone.device, "Neu");
    for _ in 0..3 {
        phone.calm();
        assert!(has(&phone.device, "Neu"));
    }
    assert_eq!(phone.cloud.count().1, 1, "nur einmal geschickt");
    phone.restart();
    phone.calm();
    assert_eq!(phone.cloud.count().1, 0, "auch nach einem Neustart nicht");
    // Meanwhile the desktop changed something else.
    add(&mut desk, "Tisch");
    desk.sync(&root, Mode::Normal);
    phone.calm();
    assert!(has(&phone.device, "Neu") && has(&phone.device, "Tisch"));
    // The phone's text arrives late, over the desktop's.
    phone.cloud.arrive();
    phone.calm();
    assert!(has(&phone.device, "Neu") && has(&phone.device, "Tisch"));
    phone.cloud.arrive();
    desk.sync(&root, Mode::Normal);
    phone.calm();
    phone.cloud.arrive();
    desk.sync(&root, Mode::Normal);
    assert_eq!(desk.names(), phone.device.names());
    assert!(has(&desk, "Neu") && has(&desk, "Tisch"));
}

/// Added and removed again while the first text is on its way.
#[test]
fn wieder_entfernt_bleibt_entfernt() {
    let (_tmp, root, mut desk, mut phone) = both();
    add(&mut phone.device, "Kurz");
    phone.calm();
    let id = phone.device.source_id("Kurz");
    phone.device.db.delete_source(id).unwrap();
    phone.device.changed_sources();
    phone.calm();
    phone.cloud.arrive();
    phone.calm();
    assert!(!has(&phone.device, "Kurz"));
    phone.cloud.arrive();
    desk.sync(&root, Mode::Normal);
    assert!(!has(&desk, "Kurz"));
}

#[test]
fn ohne_netz_und_ohne_erlaubnis_bleibt_alles_stehen() {
    let (_tmp, root, _desk, mut phone) = both();
    phone.calm();
    let before = all_text(&root);
    let names = phone.device.names();
    phone.cloud.offline.store(true, Ordering::Relaxed);
    let id = phone.device.article("Eins", "g1");
    phone.device.read(id, true, crate::now());
    let r = phone.sync(Mode::Normal);
    assert_eq!(r.problems.len(), 1, "{:?}", r.problems);
    assert!(r.problems[0].contains("antwortet nicht"));
    phone.restart();
    assert_eq!(phone.sync(Mode::Normal).problems.len(), 1);
    phone.cloud.offline.store(false, Ordering::Relaxed);
    phone.cloud.denied.store(true, Ordering::Relaxed);
    assert_eq!(phone.sync(Mode::Normal).problems, ["Kein Zugriff"]);
    assert_eq!(phone.device.names(), names);
    phone.cloud.arrive();
    assert_eq!(all_text(&root), before);
    phone.cloud.denied.store(false, Ordering::Relaxed);
    phone.calm();
}

#[test]
fn halb_geladen_zaehlt_nicht() {
    let (_tmp, root, mut desk, mut phone) = both();
    add(&mut desk, "Tisch");
    desk.sync(&root, Mode::Normal);
    phone.cloud.cut.store(150, Ordering::Relaxed);
    let r = phone.sync(Mode::Normal);
    assert!(r.problems[0].contains("noch nicht ganz"), "{r:?}");
    assert!(has(&phone.device, "Eins"));
    phone.cloud.cut.store(usize::MAX, Ordering::Relaxed);
    phone.calm();
    assert!(has(&phone.device, "Tisch"));
}

/// Just made by another phone, its text still on the way.
#[test]
fn leere_datei_loescht_nichts() {
    let (_tmp, root, mut desk, mut phone) = both();
    let names = desk.names();
    std::fs::write(root.join(SOURCES_FILE), "").unwrap();
    phone.sync(Mode::Normal);
    assert_eq!(phone.device.names(), names);
    desk.sync(&root, Mode::Normal);
    assert_eq!(desk.names(), names);
    assert!(
        !std::fs::read_to_string(root.join(SOURCES_FILE))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn konfliktkopie_auf_dem_handy() {
    let (_tmp, root, _desk, mut phone) = both();
    let text = std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap();
    let copy = root.join("quellen_conflict_20261211_143012_aB3dE5fG7h.toml");
    std::fs::write(&copy, text.replace("Eins", "Umbenannt")).unwrap();
    phone.calm();
    assert!(has(&phone.device, "Umbenannt") && !copy.exists());
    phone.cloud.arrive();
    phone.calm();
    assert!(has(&phone.device, "Umbenannt"));
}

/// What did not change is not loaded again, also after a restart.
#[test]
fn ohne_aenderung_keine_uebertragung() {
    let (_tmp, root, _desk, mut phone) = both();
    phone.calm();
    phone.cloud.arrive();
    // Written a while ago: just written, a file is loaded once more.
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    for dir in [root.clone(), root.join("gelesen"), root.join("ki")] {
        for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if file.path().is_file() {
                let file = std::fs::File::options().write(true).open(file.path());
                file.unwrap().set_modified(past).unwrap();
            }
        }
    }
    phone.calm();
    phone.cloud.count();
    phone.calm();
    phone.restart();
    phone.calm();
    assert_eq!(phone.cloud.count(), (0, 0));
}

/// The lists the phone does not show stay, whatever the phone writes.
#[test]
fn listen_die_das_handy_nicht_zeigt_bleiben() {
    let (_tmp, root) = folder();
    let mut desk = Device::new("desk", START);
    desk.sync(&root, Mode::Normal);
    let text = std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap();
    let more = "\n[[github]]\nrepo = \"zed-industries/zed\"\n\n\
                [[status]]\nname = \"Dienst\"\nurl = \"https://status.example.com\"\nplatform = \"statuspage\"\n\n\
                [[dev]]\nvendor = \"openai\"\n\n[[spaeter]]\nname = \"unbekannt\"\n";
    std::fs::write(root.join(SOURCES_FILE), text + more).unwrap();
    desk.sync(&root, Mode::Normal);
    let list = |text: &str| {
        let table: toml::Table = toml::from_str(text).unwrap();
        ["github", "status", "dev", "spaeter"].map(|k| table.get(k).cloned())
    };
    let before = list(&std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap());
    assert!(before.iter().all(Option::is_some), "{before:?}");
    let mut phone = Phone::new(&root, &[]);
    let r = phone.sync(Mode::Adopt);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    add(&mut phone.device, "Handy");
    for _ in 0..3 {
        phone.calm();
        phone.cloud.arrive();
    }
    let text = std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap();
    assert!(text.contains("Handy"));
    assert_eq!(list(&text), before);
}
