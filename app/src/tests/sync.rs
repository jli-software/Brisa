//! The sync folder in the window: two „devices“ (own data folders, own
//! windows) and a shared temporary folder. Never a real cloud folder.

use std::path::Path;
use std::time::Duration;

use gpui_kit::{Entity, TestAppContext, VisualTestContext};

use super::{click, primary, refresh, window, write_settings};
use crate::view::Brisa;

/// Lets the background work of a sync finish (the change timer included).
fn settle(cx: &mut VisualTestContext) {
    for _ in 0..50 {
        cx.executor().advance_clock(Duration::from_secs(4));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn sync_now(brisa: &Entity<Brisa>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.sync_now(cx)));
    settle(cx);
}

fn choose(brisa: &Entity<Brisa>, folder: &Path, cx: &mut VisualTestContext) {
    cx.update(|_, cx| brisa.update(cx, |b, cx| b.sync_folder_chosen(folder, cx)));
    settle(cx);
}

fn read_status(brisa: &Entity<Brisa>, cx: &mut VisualTestContext, title: &str) -> bool {
    cx.update(|_, cx| {
        brisa
            .read(cx)
            .articles
            .iter()
            .find(|r| r.title == title)
            .expect("Artikel da")
            .read
    })
}

#[gpui_kit::test]
fn zweites_geraet_uebernimmt_und_bleibt_im_gleichen_stand(
    cx_a: &mut TestAppContext,
    cx_b: &mut TestAppContext,
) {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let cloud = tempfile::tempdir().unwrap();
    write_settings(a.path(), "");
    write_settings(b.path(), "");

    // Gerät A richtet ein: der Ordner ist leer, keine Frage.
    let (brisa_a, cx_a) = window(a.path(), cx_a);
    refresh(&brisa_a, cx_a);
    choose(&brisa_a, cloud.path(), cx_a);
    let root = cloud.path().join("Brisa");
    assert!(root.join("einstellungen.toml").exists());
    assert!(root.join("quellen.toml").exists());
    cx_a.update(|_, cx| {
        let b = brisa_a.read(cx);
        assert!(b.sync.asking.is_none());
        assert!(b.sync.problems.is_empty(), "{:?}", b.sync.problems);
        assert!(b.sync.last.is_some());
    });
    // A liest einen Artikel: er kommt in seine Gerätedatei.
    click(cx_a, "article-2");
    settle(cx_a);
    let read_files = std::fs::read_dir(root.join("gelesen")).unwrap().count();
    assert_eq!(read_files, 1);
    let title = cx_a.update(|_, cx| brisa_a.read(cx).current.as_ref().unwrap().title.clone());

    // Gerät B wählt denselben Ordner: dort liegt schon etwas, also die Frage.
    let (brisa_b, cx_b) = window(b.path(), cx_b);
    refresh(&brisa_b, cx_b);
    assert!(!read_status(&brisa_b, cx_b, &title));
    choose(&brisa_b, cloud.path(), cx_b);
    cx_b.simulate_keystrokes(&primary(","));
    cx_b.run_until_parked();
    assert!(
        cx_b.debug_bounds("settings-sync-ask").is_some(),
        "Frage fehlt"
    );
    // Die Frage steht unten: der Dialog scrollt selbst dorthin.
    cx_b.run_until_parked();
    click(cx_b, "settings-sync-adopt");
    settle(cx_b);
    assert!(
        cx_b.debug_bounds("settings").is_some(),
        "Dialog bleibt offen"
    );
    assert!(
        cx_b.debug_bounds("settings-sync-folder").is_some(),
        "Ordner fehlt"
    );
    assert!(cx_b.debug_bounds("settings-sync-line").is_some());
    assert!(read_status(&brisa_b, cx_b, &title), "Gelesen kam an");

    // A ändert eine Einstellung: B hat sie nach dem nächsten Abgleich.
    cx_a.update(|_, cx| {
        brisa_a.update(cx, |b, cx| {
            let mut settings = b.settings.clone();
            settings.feeds.interval_min = 45;
            b.apply_settings(settings, None, cx).unwrap();
        })
    });
    settle(cx_a);
    sync_now(&brisa_b, cx_b);
    cx_b.update(|_, cx| {
        let b = brisa_b.read(cx);
        assert_eq!(b.settings.feeds.interval_min, 45);
        assert!(b.sync.problems.is_empty(), "{:?}", b.sync.problems);
        // Der eigene Ordner und Gerätename bleiben.
        assert!(b.settings.sync.folder.ends_with("Brisa"));
    });
    let a_device = cx_a.update(|_, cx| brisa_a.read(cx).settings.sync.device.clone());
    let b_device = cx_b.update(|_, cx| brisa_b.read(cx).settings.sync.device.clone());
    assert_ne!(a_device, b_device);

    // B löscht eine Quelle: weg auch auf A.
    let (gone, count) = cx_b.update(|_, cx| {
        brisa_b.update(cx, |b, cx| {
            let source = b.sources[0].clone();
            b.db.as_ref().unwrap().delete_source(source.id).unwrap();
            b.sources_changed(cx);
            (source.url, b.sources.len())
        })
    });
    settle(cx_b);
    sync_now(&brisa_a, cx_a);
    cx_a.update(|_, cx| {
        let b = brisa_a.read(cx);
        assert_eq!(b.sources.len(), count);
        assert!(!b.sources.iter().any(|s| s.url == gone));
    });

    // Nichts Geheimes im Ordner.
    for entry in walk(&root) {
        let text = std::fs::read_to_string(&entry).unwrap_or_default();
        assert!(!text.contains("sk-ant"), "{}", entry.display());
        assert!(
            !text.contains(&a.path().display().to_string()),
            "{}",
            entry.display()
        );
    }

    // Ausschalten: die Dateien bleiben liegen.
    cx_b.update(|_, cx| brisa_b.update(cx, |b, cx| b.disable_sync(cx)));
    assert!(root.join("quellen.toml").exists());
    cx_b.update(|_, cx| assert!(brisa_b.read(cx).sync_root().is_none()));
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

#[gpui_kit::test]
fn fehlender_ordner_meldet_sich_nur_dort(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let gone = dir.path().join("nicht-verbunden").join("Brisa");
    write_settings(
        dir.path(),
        // A literal TOML string: Windows paths have backslashes.
        &format!(
            "\n[sync]\nfolder = '{}'\ndevice = \"test-1234\"\n",
            gone.display()
        ),
    );
    let (brisa, cx) = window(dir.path(), cx);
    settle(cx);
    cx.update(|_, cx| {
        let b = brisa.read(cx);
        assert!(!b.sync.problems.is_empty());
        // Die Statuszeile bleibt kurz.
        assert!(!b.status.contains("Sync"));
    });
    assert!(cx.debug_bounds("sync-status").is_some());
    assert!(!gone.exists(), "Brisa legt einen fehlenden Ordner nicht an");
    click(cx, "sync-status");
    assert!(cx.debug_bounds("settings-sync-problem").is_some());
    assert!(cx.debug_bounds("settings-sync-off").is_some());
}

#[gpui_kit::test]
fn ohne_sync_ordner_wie_bisher(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (brisa, cx) = window(dir.path(), cx);
    refresh(&brisa, cx);
    click(cx, "article-1");
    settle(cx);
    assert!(!dir.path().join("sync").exists());
    assert!(cx.debug_bounds("sync-status").is_none());
    cx.simulate_keystrokes(&primary(","));
    cx.run_until_parked();
    click(cx, "settings-tab-sync");
    assert!(cx.debug_bounds("settings-sync-choose").is_some());
    assert!(cx.debug_bounds("settings-sync-off").is_none());
}
