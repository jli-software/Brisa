//! A phone through the library and a desktop with the core alone, on one
//! temporary folder.

use std::sync::atomic::{AtomicBool, Ordering};

use brisa_core::sync::{Logs, Mode, Report, SETTINGS_FILE, SOURCES_FILE};

use super::*;
use crate::sync::{Chosen, StoreEntry, StoreError, SyncStore};

/// A folder that writes at once; `online` off: it looks empty and takes
/// nothing, as kDrive's does.
struct Disk {
    dir: PathBuf,
    online: AtomicBool,
    denied: AtomicBool,
    /// Lists nothing at all, as an app that fails inside.
    mute: AtomicBool,
}

type Answer<T> = std::result::Result<T, StoreError>;

impl Disk {
    fn on(dir: &std::path::Path) -> Arc<Disk> {
        Arc::new(Disk {
            dir: dir.to_path_buf(),
            online: AtomicBool::new(true),
            denied: AtomicBool::new(false),
            mute: AtomicBool::new(false),
        })
    }

    fn reach(&self) -> Answer<()> {
        if self.denied.load(Ordering::Relaxed) {
            return Err(StoreError::Denied);
        }
        self.online
            .load(Ordering::Relaxed)
            .then_some(())
            .ok_or(StoreError::NoAnswer)
    }
}

fn io<T>(result: std::io::Result<T>) -> Answer<T> {
    result.map_err(|_| StoreError::NoAnswer)
}

impl SyncStore for Disk {
    fn list(&self, dir: String) -> Answer<Option<Vec<StoreEntry>>> {
        match self.reach() {
            Err(StoreError::NoAnswer) => return Ok(Some(Vec::new())),
            other => other?,
        }
        if self.mute.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let Ok(entries) = std::fs::read_dir(self.dir.join(dir)) else {
            return Ok(None);
        };
        Ok(Some(
            entries
                .flatten()
                .map(|e| StoreEntry {
                    name: e.file_name().to_string_lossy().into(),
                    dir: e.path().is_dir(),
                    len: e.metadata().unwrap().len(),
                    modified: brisa_core::sync::files::modified(&e.path()).unwrap(),
                })
                .collect(),
        ))
    }

    fn read(&self, file: String) -> Answer<Vec<u8>> {
        self.reach()?;
        io(std::fs::read(self.dir.join(file)))
    }

    fn write(&self, file: String, bytes: Vec<u8>) -> Answer<()> {
        self.reach()?;
        let path = self.dir.join(file);
        io(std::fs::create_dir_all(path.parent().unwrap()))?;
        io(std::fs::write(path, bytes))
    }

    fn make_dir(&self, dir: String) -> Answer<()> {
        self.reach()?;
        io(std::fs::create_dir_all(self.dir.join(dir)))
    }

    fn shift(&self, file: String, dir: String, name: String) -> Answer<()> {
        self.make_dir(dir.clone())?;
        io(std::fs::rename(
            self.dir.join(file),
            self.dir.join(dir).join(name),
        ))
    }

    fn remove(&self, file: String) -> Answer<()> {
        self.reach()?;
        io(std::fs::remove_file(self.dir.join(file)))
    }
}

struct Desktop {
    dir: tempfile::TempDir,
    db: Db,
    settings: Settings,
    logs: Logs,
}

impl Desktop {
    fn new() -> Desktop {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("brisa.db")).unwrap();
        let id = db.add_category("Labor").unwrap();
        db.add_source(id, "Eins", "https://eins.example/feed")
            .unwrap();
        let mut settings = Settings::default();
        settings.sync.device = "desk-0000".into();
        Desktop {
            dir,
            db,
            settings,
            logs: Logs::default(),
        }
    }

    fn sync(&mut self, root: &std::path::Path) -> Report {
        brisa_core::sync::run(
            root,
            self.dir.path(),
            &settings::settings_file(self.dir.path()),
            &mut self.db,
            &mut self.settings,
            &mut self.logs,
            &[],
            (0, brisa_core::now()),
            Mode::Normal,
            false,
            brisa_core::now(),
        )
    }

    fn titles(&self) -> Vec<String> {
        let sources = self.db.sources().unwrap();
        sources.into_iter().map(|s| s.title).collect()
    }
}

fn titles(brisa: &Brisa) -> Vec<String> {
    let sources = brisa.sources().unwrap();
    sources.into_iter().map(|s| s.title).collect()
}

fn choose(brisa: &Brisa, disk: &Arc<Disk>) -> Result<Chosen> {
    brisa.sync_choose(
        disk.clone(),
        "content://x/tree/1".into(),
        "Apps".into(),
        "Pixel 9 Pro XL".into(),
    )
}

fn calm(brisa: &Brisa) -> crate::sync::Synced {
    let synced = brisa.sync_now().unwrap();
    assert_eq!(brisa.sync_info().problem, None);
    synced
}

#[test]
fn neuer_ordner_und_geraetename() {
    let (data, cloud) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (brisa, _) = open(&data);
    let disk = Disk::on(cloud.path());
    assert!(!brisa.sync_info().on);
    assert_eq!(brisa.sync_now().unwrap(), Default::default());
    assert_eq!(choose(&brisa, &disk).unwrap(), Chosen::On);
    calm(&brisa);
    let root = cloud.path().join("Brisa");
    assert!(root.join(SETTINGS_FILE).is_file() && root.join(SOURCES_FILE).is_file());
    let info = brisa.sync_info();
    assert_eq!(
        (info.on, info.place.as_str(), info.device.as_str()),
        (true, "Apps", "pixel-9-pro-xl")
    );
    assert!(info.last.starts_with("Zuletzt abgeglichen"), "{info:?}");
    assert_eq!(brisa.sync_address().unwrap(), "content://x/tree/1");
    brisa.sync_rename("Mein Händy".into()).unwrap();
    assert_eq!(brisa.sync_info().device, "mein-h-ndy");
    calm(&brisa);
    brisa.sync_off().unwrap();
    assert!(!brisa.sync_info().on && root.join(SOURCES_FILE).is_file());
    assert_eq!(brisa.sync_address(), None);
}

#[test]
fn uebernehmen_und_in_beide_richtungen() {
    let (data, cloud) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root = cloud.path().join("Brisa");
    std::fs::create_dir_all(&root).unwrap();
    let mut desk = Desktop::new();
    desk.sync(&root);
    let (brisa, _) = open(&data);
    let disk = Disk::on(cloud.path());
    let before = titles(&brisa);
    assert_eq!(choose(&brisa, &disk).unwrap(), Chosen::Ask);
    assert!(brisa.sync_info().asking && !brisa.sync_info().on);
    brisa.sync_off().unwrap();
    assert_eq!(titles(&brisa), before, "nicht jetzt: nichts geschehen");
    choose(&brisa, &disk).unwrap();
    brisa.sync_answer(true).unwrap();
    let synced = calm(&brisa);
    assert!(synced.changed && synced.new_sources);
    assert_eq!(titles(&brisa), ["Eins"]);
    brisa.refresh(true).unwrap();

    // The phone's: a source, read, a color. Also after the app was ended.
    let tile = brisa.wall(Room::Start).unwrap().tiles[0].clone();
    brisa.set_read(tile.id, true).unwrap();
    brisa.set_color(tile.id, 2, true).unwrap();
    let category = brisa.categories().unwrap()[0].id;
    brisa
        .add_source("https://zwei.example/feed".into(), "Zwei".into(), category)
        .unwrap();
    drop(brisa);
    let (brisa, _) = open(&data);
    brisa.sync_attach(disk.clone());
    calm(&brisa);
    desk.sync(&root);
    assert_eq!(desk.titles(), ["Eins", "Zwei"]);
    let read = std::fs::read_dir(root.join("gelesen")).unwrap();
    let texts: Vec<String> = read
        .flatten()
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect();
    assert_eq!(texts.iter().flat_map(|t| t.lines()).count(), 1);
    let colors = std::fs::read_dir(root.join("farben")).unwrap().count();
    assert_eq!(colors, 1);

    // The desktop removes one: gone here, too.
    let id = desk.db.sources().unwrap()[0].id;
    desk.db.delete_source(id).unwrap();
    desk.sync(&root);
    assert!(calm(&brisa).changed);
    assert_eq!(titles(&brisa), ["Zwei"]);
    assert_eq!(calm(&brisa), Default::default(), "Ruhe");
}

/// An app that fails inside lists nothing at all: that is no answer, never
/// „the folder is gone“, and nothing is deleted on either side.
#[test]
fn keine_auflistung_heisst_nicht_weg() {
    let (data, cloud) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root = cloud.path().join("Brisa");
    std::fs::create_dir_all(&root).unwrap();
    let mut desk = Desktop::new();
    desk.sync(&root);
    let (brisa, _) = open(&data);
    let disk = Disk::on(&root);
    let mute = |on| disk.mute.store(on, Ordering::Relaxed);

    mute(true);
    let choice = choose(&brisa, &disk);
    assert_eq!(
        choice.unwrap_err().to_string(),
        StoreError::NoAnswer.to_string()
    );
    mute(false);
    let choice = choose(&brisa, &disk);
    assert_eq!(choice.unwrap(), Chosen::Ask);
    brisa.sync_answer(true).unwrap();

    // Right after the answer, and later once more.
    for _ in 0..2 {
        let before = std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap();
        let had = titles(&brisa);
        mute(true);
        brisa.sync_now().unwrap();
        assert_eq!(
            brisa.sync_info().problem,
            Some(StoreError::NoAnswer.to_string())
        );
        assert_eq!(titles(&brisa), had);
        assert_eq!(
            std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap(),
            before
        );
        mute(false);
        calm(&brisa);
        assert_eq!(titles(&brisa), ["Eins"]);
    }
}

/// Without a network the folder looks empty: it is not taken for a new one.
#[test]
fn ohne_netz_gewaehlt_und_erlaubnis_weg() {
    let (data, cloud) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root = cloud.path().join("Brisa");
    std::fs::create_dir_all(&root).unwrap();
    let mut desk = Desktop::new();
    desk.sync(&root);
    let (brisa, _) = open(&data);
    let disk = Disk::on(cloud.path());
    disk.online.store(false, Ordering::Relaxed);
    let error = choose(&brisa, &disk).unwrap_err().to_string();
    assert!(error.contains("antwortet nicht"), "{error}");
    assert!(!brisa.sync_info().on);

    disk.online.store(true, Ordering::Relaxed);
    choose(&brisa, &disk).unwrap();
    brisa.sync_answer(false).unwrap();
    calm(&brisa);
    let all = titles(&brisa);
    assert!(all.len() == 14 && all.contains(&"Eins".to_string()));
    let last = brisa.sync_info().last;
    for (denied, text) in [(false, "antwortet nicht"), (true, "neu wählen")] {
        disk.online.store(false, Ordering::Relaxed);
        disk.denied.store(denied, Ordering::Relaxed);
        brisa.sync_now().unwrap();
        let info = brisa.sync_info();
        assert!(info.problem.unwrap().contains(text));
        assert_eq!((info.last.as_str(), titles(&brisa).len()), (&*last, 14));
    }
}

/// Set up while the folder looked new; then the others' data shows up.
#[test]
fn fremde_daten_tauchen_spaeter_auf() {
    let (data, cloud) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let root = cloud.path().join("Brisa");
    let (brisa, _) = open(&data);
    let disk = Disk::on(cloud.path());
    assert_eq!(choose(&brisa, &disk).unwrap(), Chosen::On);
    let mut desk = Desktop::new();
    desk.sync(&root);
    let text = std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap();
    brisa.sync_now().unwrap();
    assert!(brisa.sync_info().asking);
    assert_eq!(titles(&brisa).len(), 13);
    assert_eq!(
        std::fs::read_to_string(root.join(SOURCES_FILE)).unwrap(),
        text
    );
    brisa.sync_answer(true).unwrap();
    calm(&brisa);
    assert_eq!(titles(&brisa), ["Eins"]);
    // „Übernehmen“ counts once.
    let category = brisa.categories().unwrap()[0].id;
    brisa
        .add_source("https://zwei.example/feed".into(), "Zwei".into(), category)
        .unwrap();
    calm(&brisa);
    assert_eq!(titles(&brisa), ["Eins", "Zwei"]);
}
