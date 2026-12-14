//! Screenshot without a screen (`--features screenshot`).
//!
//! `BRISA_SCREENSHOT=bild.png brisa` renders the window straight into a
//! texture, saves it and quits – no window steals the focus. Without
//! `BRISA_DATA_DIR` Brisa uses the real database (read only: no refresh).
//! `BRISA_SHOT_OPEN=<n>` opens article n of the list first
//! (`BRISA_SHOT_OPEN_TITLE=<part>`: the first with it in the title),
//! `BRISA_SHOT_FILTER=mine` shows „Betrifft mich“ (`wichtig`: ⭐ Wichtig,
//! `mark-new_model`: a mark), `BRISA_SHOT_ORIGINAL=1`
//! the original instead of the reading version, `BRISA_SHOT_SCROLL=<px>`
//! scrolls the reader down, `BRISA_SHOT_SETTINGS=1`
//! opens the settings (`allgemein`, `radar`, `ki`, `kategorien`, `weiterfragen`, `sync`: that page;
//! `BRISA_SHOT_STYLE=<category>` switches its style there, unsaved;
//! `BRISA_SHOT_UPDATE=<version>`: that update counts as installed,
//! `BRISA_SHOT_SETTINGS_END=1`: the page scrolled to its end),
//! `BRISA_SHOT_SEARCH=<words>` searches, `BRISA_SHOT_ASK=1` opens the
//! menu of „Weiterfragen“ (`=<target>`: with that target chosen), `BRISA_SHOT_DIALOG=palette`
//! opens the command palette (`verwalten`: „Quellen verwalten“, `quelle`:
//! „Quelle hinzufügen“, with `BRISA_SHOT_ADD=<address>` checked – this
//! fetches the address), `BRISA_SHOT_SELECT=x1,y1,x2,y2` drags a text
//! selection between two window points. `BRISA_SHOT_SYNC=<folder>` chooses
//! that folder as sync folder (one with Brisa's data: the question;
//! `=1`: none, as set up), with `BRISA_SHOT_SETTINGS=allgemein` the
//! settings show the section. Never a real cloud folder: Brisa writes
//! into it. `BRISA_APPEARANCE=hell|dunkel`
//! chooses the theme. `BRISA_SHOT_VIEW=wand|liste|fokus` shows that view
//! (saved in the data folder like a click), `BRISA_SHOT_SIDEBAR=1` the full
//! sidebar instead of the rail, `BRISA_SHOT_BUNDLE=<source>` opens the
//! first bundle of that source, `BRISA_SHOT_READER=0` closes the reader
//! beside the wall again, `BRISA_SHOT_MENU=x,y` right-clicks that window
//! point (the priority of a source). `BRISA_SHOT_SPACE=wichtigste|leicht|
//! dringend|<category>` chooses a button of the row on top (stage 18),
//! `BRISA_SHOT_MIX=1` opens „Mischung“, `BRISA_SHOT_NEW=<n>` holds the
//! newest n articles back behind the pill (stage 21; `start` = `wichtigste`). On the wall `BRISA_SHOT_OPEN`
//! opens the card (stage 19), `BRISA_SHOT_STEP=<n>` pages on in it,
//! `BRISA_SHOT_CLOSE=1` closes it again. `BRISA_SHOT_GITHUB=entdecken|
//! folgen|karte|version` opens the GitHub area (stage 24; `karte`: the
//! card of the first project, `version`: of the first version) – without
//! asking GitHub: fill a test database with `probe -- --github fill`
//! first (`BRISA_SHOT_GITHUB_PERIOD=heute|woche|monat`). Stage 25:
//! `stoebern|stoebern-karte` (`BRISA_SHOT_GITHUB_AREA=<area key>`
//! chooses a pill; fill with `probe -- --github fill <db> --browse`).
//! Stage 26: `BRISA_SHOT_STATUS=lage|dienst|ticker|hinzufuegen` opens
//! the Status area, filled with invented services first (real presets
//! only all green, the incidents at made-up services).
//! Stage 28: `BRISA_SHOT_COLORS=1` fills invented articles and projects
//! with colors (`=1`–`5`: opens that color's wall, `=umbenennen`: the red
//! wall renaming its color); with `BRISA_SHOT_MENU=x,y` on a tile the
//! menu's row of colors. Stage 27:
//! `BRISA_SHOT_DEV=aenderungen|liste|karte|fristen|hersteller` opens the
//! Entwickler area, filled with invented makers first.
//! Before the picture Brisa waits for the AI (with
//! `BRISA_FAKE_AI` the invented answers, see `main.rs`).

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::*;

use crate::Brisa;

pub fn after_open(
    opened: Task<anyhow::Result<(AnyWindowHandle, Entity<Brisa>)>>,
    target: PathBuf,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let result = async {
            let (window, brisa) = opened.await?;
            wait_for_ai(&brisa, cx).await;
            if let Ok(what) = std::env::var("BRISA_SHOT_COLORS") {
                cx.update_window(window, |_, window, cx| {
                    brisa.update(cx, |this, cx| {
                        if let Some(db) = &mut this.db
                            && let Err(e) = fill_colors(db, brisa_core::now())
                        {
                            eprintln!("Farben-Demo: {e}");
                        }
                        this.reload();
                        this.reload_colors();
                        let wall = match what.as_str() {
                            "umbenennen" => Some(1),
                            n => n.parse().ok(),
                        };
                        if let Some(color) = wall.and_then(brisa_core::marks::Color::from_number) {
                            this.open_colors(color, cx);
                            if what == "umbenennen" {
                                this.shot_rename(color, window, cx);
                            }
                        }
                        cx.notify();
                    })
                })?;
            }
            let filter = match std::env::var("BRISA_SHOT_FILTER").as_deref() {
                Ok("mine") => Some(brisa_core::db::Filter::Mine),
                Ok("wichtig") => Some(brisa_core::db::Filter::Important),
                Ok(other) => other
                    .strip_prefix("mark-")
                    .and_then(brisa_core::ai::Mark::from_key)
                    .map(brisa_core::db::Filter::Mark),
                Err(_) => None,
            };
            if let Some(filter) = filter {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| this.select_filter(filter, cx))
                })?;
            }
            if let Ok(space) = std::env::var("BRISA_SHOT_SPACE") {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| {
                        use brisa_core::mix::Space;
                        let space = match space.as_str() {
                            "wichtigste" | "start" => Some(Space::Top),
                            "leicht" => Some(Space::Light),
                            "dringend" => Some(Space::Urgent),
                            name => this
                                .categories
                                .iter()
                                .find(|c| c.name == name)
                                .map(|c| Space::Category(c.id)),
                        };
                        if let Some(space) = space {
                            this.select_space(space, cx)
                        }
                    })
                })?;
            }
            if let Some(n) = std::env::var("BRISA_SHOT_NEW")
                .ok()
                .and_then(|n| n.parse::<usize>().ok())
            {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| {
                        let mut ids: Vec<i64> = this
                            .db
                            .as_ref()
                            .and_then(|db| db.search(brisa_core::db::Filter::All, "", 5_000).ok())
                            .unwrap_or_default()
                            .iter()
                            .map(|r| r.id)
                            .collect();
                        ids.sort_unstable_by(|a, b| b.cmp(a));
                        if let Some(&upto) = ids.get(n) {
                            this.hold.hold_back(upto);
                            this.reload();
                            cx.notify();
                        }
                    })
                })?;
            }
            if std::env::var_os("BRISA_SHOT_MIX").is_some() {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| this.toggle_mix(cx))
                })?;
            }
            let view = match std::env::var("BRISA_SHOT_VIEW").as_deref() {
                Ok("wand") => Some(brisa_core::settings::StartView::Wall),
                Ok("liste") => Some(brisa_core::settings::StartView::List),
                Ok("fokus") => Some(brisa_core::settings::StartView::Focus),
                _ => None,
            };
            if let Some(view) = view {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| this.set_view(view, cx))
                })?;
            }
            if std::env::var_os("BRISA_SHOT_SIDEBAR").is_some() {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| {
                        if !this.settings.view.sidebar {
                            this.toggle_sidebar(cx)
                        }
                    })
                })?;
            }
            if let Ok(source) = std::env::var("BRISA_SHOT_BUNDLE") {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| {
                        let key = this.entries.iter().find_map(|e| match e {
                            brisa_core::start::Entry::Bundle(b) if b.source.contains(&source) => {
                                Some(b.key())
                            }
                            _ => None,
                        });
                        if let Some(key) = key {
                            this.toggle_bundle(key, cx);
                            this.scroll_cursor_to_top();
                        }
                    })
                })?;
            }
            if let Ok(what) = std::env::var("BRISA_SHOT_GITHUB") {
                cx.update_window(window, |_, window, cx| {
                    brisa.update(cx, |this, cx| {
                        use brisa_core::github::Period;
                        let period = match std::env::var("BRISA_SHOT_GITHUB_PERIOD").as_deref() {
                            Ok("heute") => Some(Period::Today),
                            Ok("woche") => Some(Period::Week),
                            Ok("monat") => Some(Period::Month),
                            _ => None,
                        };
                        this.open_github(window, cx);
                        if let Some(period) = period {
                            this.github_set_period(period, cx);
                        }
                        use crate::github::{CardOf, Tab};
                        match what.as_str() {
                            "folgen" | "version" => this.github_set_tab(Tab::Follow, cx),
                            "stoebern" | "stoebern-karte" => this.github_set_tab(Tab::Browse, cx),
                            _ => {}
                        }
                        if let Some(area) = std::env::var("BRISA_SHOT_GITHUB_AREA")
                            .ok()
                            .as_deref()
                            .and_then(brisa_core::github::browse::Area::from_key)
                        {
                            this.github_set_area(Some(area), cx);
                        }
                        let card = this.github.as_ref().and_then(|g| match what.as_str() {
                            "karte" => g.repos.first().map(|r| CardOf::Repo(r.name.clone())),
                            "stoebern-karte" => {
                                g.browse.first().map(|r| CardOf::Repo(r.name.clone()))
                            }
                            "version" => g.series.first().map(|s| CardOf::Releases(s.clone())),
                            _ => None,
                        });
                        if let Some(card) = card {
                            this.github_open_card(card, cx);
                        }
                    })
                })?;
            }
            if let Ok(what) = std::env::var("BRISA_SHOT_STATUS") {
                cx.update_window(window, |_, window, cx| {
                    brisa.update(cx, |this, cx| {
                        if let Some(db) = &mut this.db
                            && let Err(e) = fill_status(db, brisa_core::now())
                        {
                            eprintln!("Status-Demo: {e}");
                        }
                        this.open_health(window, cx);
                        use crate::status::Tab;
                        match what.as_str() {
                            "ticker" => this.health_set_tab(Tab::Ticker, cx),
                            "hinzufuegen" => this.health_set_tab(Tab::Add, cx),
                            _ => this.health_set_tab(Tab::Overview, cx),
                        }
                        if what == "dienst" {
                            let id = this
                                .health
                                .as_ref()
                                .and_then(|h| {
                                    h.services.iter().find(|s| s.name == "Wolkenspeicher")
                                })
                                .map(|s| s.id);
                            if let Some(id) = id {
                                this.health_choose(id, cx);
                            }
                        }
                    })
                })?;
            }
            if let Ok(what) = std::env::var("BRISA_SHOT_DEV") {
                cx.update_window(window, |_, window, cx| {
                    brisa.update(cx, |this, cx| {
                        if let Some(db) = &mut this.db
                            && let Err(e) = fill_dev(db, brisa_core::now())
                        {
                            eprintln!("Entwickler-Demo: {e}");
                        }
                        this.open_dev(window, cx);
                        use crate::dev::Tab;
                        match what.as_str() {
                            "fristen" => this.dev_set_tab(Tab::Deadlines, cx),
                            "hersteller" => this.dev_set_tab(Tab::Vendors, cx),
                            _ => this.dev_set_tab(Tab::Changes, cx),
                        }
                        let first = this.dev.as_ref().and_then(|d| {
                            let v = d.vendors.first()?;
                            let item = d.items.iter().find(|i| i.vendor_id == v.id)?;
                            Some((v.id, item.id))
                        });
                        match (what.as_str(), first) {
                            ("liste", Some((vendor, _))) => this.dev_show_vendor(Some(vendor), cx),
                            ("karte", Some((_, item))) => this.dev_open_card(item, cx),
                            _ => {}
                        }
                    })
                })?;
            }
            // `BRISA_SHOT_OPEN=<n>`, or the first article whose title holds
            // `BRISA_SHOT_OPEN_TITLE`.
            let by_title = std::env::var("BRISA_SHOT_OPEN_TITLE")
                .ok()
                .and_then(|part| {
                    cx.update(|cx| {
                        brisa
                            .read(cx)
                            .articles
                            .iter()
                            .position(|a| a.title.contains(&part))
                    })
                });
            if let Some(ix) = by_title.or_else(|| {
                std::env::var("BRISA_SHOT_OPEN")
                    .ok()
                    .and_then(|v| v.parse().ok())
            }) {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| this.open_index(ix, cx))
                })?;
                wait_for_ai(&brisa, cx).await;
            }
            // Stage 19: `BRISA_SHOT_STEP=<n>` pages n times (→) in the card
            // (past the last one: „Du bist durch“), `BRISA_SHOT_CLOSE=1`
            // goes back to the wall (the read tile marked).
            if let Some(n) = std::env::var("BRISA_SHOT_STEP")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
            {
                for _ in 0..n {
                    cx.update_window(window, |_, _, cx| {
                        brisa.update(cx, |this, cx| this.step(1, cx))
                    })?;
                }
                wait_for_ai(&brisa, cx).await;
            }
            if std::env::var_os("BRISA_SHOT_CLOSE").is_some() {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| this.close_card(cx))
                })?;
            }
            if std::env::var("BRISA_SHOT_READER").as_deref() == Ok("0") {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| {
                        this.reader_open = false;
                        cx.notify();
                    })
                })?;
            }
            if std::env::var_os("BRISA_SHOT_ORIGINAL").is_some() {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| this.toggle_original(cx))
                })?;
            }
            if let Some(y) = std::env::var("BRISA_SHOT_SCROLL")
                .ok()
                .and_then(|v| v.parse::<f32>().ok())
            {
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| this.scroll_reader(y, cx))
                })?;
            }
            if let Ok(words) = std::env::var("BRISA_SHOT_SEARCH") {
                cx.update_window(window, |_, window, cx| {
                    brisa.update(cx, |this, cx| {
                        this.search
                            .update(cx, |s, cx| s.set_value(words.clone(), window, cx));
                        this.set_query(words, cx);
                    })
                })?;
            }
            if let Ok(target) = std::env::var("BRISA_SHOT_ASK") {
                cx.update_window(window, |_, window, cx| {
                    brisa.update(cx, |this, cx| {
                        this.set_ask_menu(true, window, cx);
                        if target != "1" {
                            this.ask_menu.target = Some(target.clone());
                        }
                    })
                })?;
            }
            if let Some(folder) = std::env::var_os("BRISA_SHOT_SYNC").filter(|f| f != "1") {
                let folder = PathBuf::from(folder);
                cx.update_window(window, |_, _, cx| {
                    brisa.update(cx, |this, cx| this.sync_folder_chosen(&folder, cx))
                })?;
            }
            wait_for_sync(&brisa, cx).await;
            if let Ok(version) = std::env::var("BRISA_SHOT_UPDATE") {
                brisa.update(cx, |this, _| this.update.installed = Some(version));
            }
            if std::env::var_os("BRISA_SHOT_SETTINGS").is_some() {
                cx.update_window(window, |_, window, cx| {
                    brisa.update(cx, |this, cx| this.open_settings(window, cx))
                })?;
            }
            match std::env::var("BRISA_SHOT_DIALOG").as_deref() {
                Ok("palette") => cx.update_window(window, |_, window, cx| {
                    brisa.update(cx, |this, cx| this.open_palette(window, cx))
                })?,
                Ok("verwalten") => cx.update_window(window, |_, window, cx| {
                    brisa.update(cx, |this, cx| this.open_manage(false, window, cx))
                })?,
                Ok("quelle") => {
                    let address = std::env::var("BRISA_SHOT_ADD").ok();
                    cx.update_window(window, |_, window, cx| {
                        brisa.update(cx, |this, cx| {
                            this.open_add_source_with(address.as_deref(), window, cx)
                        })
                    })?;
                    // The check fetches in the background.
                    if std::env::var_os("BRISA_SHOT_ADD").is_some() {
                        cx.background_executor().timer(Duration::from_secs(6)).await;
                    }
                }
                _ => {}
            }
            if let Some([x1, y1, x2, y2]) = std::env::var("BRISA_SHOT_SELECT")
                .ok()
                .and_then(|v| select_points(&v))
            {
                cx.update_window(window, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    drag(window, point(px(x1), px(y1)), point(px(x2), px(y2)), cx);
                })?;
            }
            if let Some([x, y]) = std::env::var("BRISA_SHOT_MENU").ok().and_then(|v| {
                let n: Vec<f32> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
                <[f32; 2]>::try_from(n).ok()
            }) {
                cx.update_window(window, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    let position = point(px(x), px(y));
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            position,
                            button: MouseButton::Right,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            position,
                            button: MouseButton::Right,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                        }),
                        cx,
                    );
                })?;
            }
            for _ in 0..6 {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                cx.update_window(window, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })?;
            }
            let image = cx.update_window(window, |_, window, _| window.render_to_image())??;
            image.save(&target)?;
            eprintln!(
                "screenshot {}x{} → {}",
                image.width(),
                image.height(),
                target.display()
            );
            anyhow::Ok(())
        }
        .await;
        if let Err(e) = result {
            eprintln!("screenshot fehlgeschlagen: {e:#}");
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// `x1,y1,x2,y2` as four numbers.
fn select_points(value: &str) -> Option<[f32; 4]> {
    let numbers: Vec<f32> = value
        .split(',')
        .map(|n| n.trim().parse().ok())
        .collect::<Option<_>>()?;
    numbers.try_into().ok()
}

/// A left-button drag from `from` to `to`, as the mouse would do it.
fn drag(window: &mut Window, from: Point<Pixels>, to: Point<Pixels>, cx: &mut App) {
    let modifiers = Modifiers::default();
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            position: from,
            button: MouseButton::Left,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: to,
            pressed_button: Some(MouseButton::Left),
            modifiers,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position: to,
            button: MouseButton::Left,
            modifiers,
            click_count: 1,
        }),
        cx,
    );
}

/// Waits until the AI is idle (at most two minutes).
/// Until a sync (at the start or just set up) is done.
async fn wait_for_sync(brisa: &Entity<Brisa>, cx: &mut AsyncApp) {
    for _ in 0..300 {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        if !cx.update(|cx| brisa.read(cx).sync.running) {
            return;
        }
    }
    eprintln!("Sync nach 30 s noch nicht fertig");
}

async fn wait_for_ai(brisa: &Entity<Brisa>, cx: &mut AsyncApp) {
    for _ in 0..1200 {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
        let running = cx.update(|cx| brisa.read(cx).ai.running);
        if !running {
            return;
        }
    }
    eprintln!("KI nach zwei Minuten noch nicht fertig");
}

/// Invented services for the Status pictures (once per database).
fn fill_status(db: &mut brisa_core::db::Db, now: i64) -> Result<(), String> {
    use brisa_core::notify::{News, Prio, Source};
    use brisa_core::status::events::{Change, Event};
    use brisa_core::status::{Component, Incident, Level, Platform, Snapshot};
    if !db.status_services().map_err(|e| e.to_string())?.is_empty() {
        return Ok(());
    }
    let comp = |id: &str, name: &str, group: Option<&str>, level: Level| Component {
        id: id.into(),
        name: name.into(),
        group: group.map(str::to_string),
        level,
    };
    let services: Vec<(&str, &str, Platform, Snapshot)> = vec![
        (
            "https://status.claude.com",
            "Claude",
            Platform::Statuspage,
            Snapshot {
                components: vec![
                    comp("1", "claude.ai", None, Level::Ok),
                    comp("2", "Claude API", None, Level::Ok),
                    comp("3", "Claude Code", None, Level::Ok),
                ],
                has_light: true,
                ..Default::default()
            },
        ),
        (
            "https://status.wolkenspeicher.example",
            "Wolkenspeicher",
            Platform::Statuspage,
            Snapshot {
                components: vec![
                    comp("1", "Hochladen", Some("Dateien"), Level::Major),
                    comp("2", "Abgleich", Some("Dateien"), Level::Minor),
                    comp("3", "Freigaben", Some("Dateien"), Level::Ok),
                    comp("4", "Web", None, Level::Ok),
                    comp("5", "Mobile Apps", None, Level::Ok),
                ],
                incidents: vec![Incident {
                    id: "w1".into(),
                    title: "Hochladen schlägt fehl".into(),
                    level: Level::Major,
                    update: "Wir haben die Ursache gefunden und spielen eine Korrektur aus. \
                             Bereits gespeicherte Dateien sind nicht betroffen."
                        .into(),
                    updated_at: now - 7 * 60,
                    started_at: now - 48 * 60,
                    url: Some("https://status.wolkenspeicher.example/incidents/w1".into()),
                    components: vec!["Hochladen".into(), "Abgleich".into()],
                    ..Default::default()
                }],
                has_light: true,
                ..Default::default()
            },
        ),
        (
            "https://status.mailrelais.example",
            "Mailrelais",
            Platform::IncidentIo,
            Snapshot {
                components: vec![
                    comp("1", "Zustellung", None, Level::Minor),
                    comp("2", "Webmail", None, Level::Ok),
                ],
                incidents: vec![Incident {
                    id: "m1".into(),
                    title: "Verzögerte Zustellung an externe Empfänger".into(),
                    level: Level::Minor,
                    update: "Mails kommen mit bis zu 20 Minuten Verspätung an.".into(),
                    updated_at: now - 22 * 60,
                    started_at: now - 95 * 60,
                    url: Some("https://status.mailrelais.example/incidents/m1".into()),
                    components: vec!["Zustellung".into()],
                    ..Default::default()
                }],
                has_light: true,
                ..Default::default()
            },
        ),
        (
            "https://status.paketregister.example",
            "Paketregister",
            Platform::Instatus,
            Snapshot {
                components: vec![
                    comp("1", "Registry", None, Level::Maintenance),
                    comp("2", "Suche", None, Level::Ok),
                ],
                incidents: vec![Incident {
                    id: "p1".into(),
                    title: "Geplante Wartung der Datenbank".into(),
                    level: Level::Maintenance,
                    maintenance: true,
                    update: "Die Wartung läuft wie geplant.".into(),
                    updated_at: now - 15 * 60,
                    started_at: now - 40 * 60,
                    components: vec!["Registry".into()],
                    ..Default::default()
                }],
                has_light: true,
                ..Default::default()
            },
        ),
        (
            "https://www.githubstatus.com",
            "GitHub",
            Platform::Statuspage,
            green(&["Git", "Actions", "Codespaces", "Pages"]),
        ),
        (
            "https://status.npmjs.org",
            "npm",
            Platform::Statuspage,
            green(&["Registry", "Website"]),
        ),
        (
            "https://status.crates.io",
            "crates.io",
            Platform::Statuspage,
            green(&["Downloads", "Publishing"]),
        ),
        (
            "https://status.tailscale.com",
            "Tailscale",
            Platform::IncidentIo,
            green(&["Coordination", "DERP"]),
        ),
    ];
    for (ix, (url, name, platform, snapshot)) in services.iter().enumerate() {
        let id = db
            .add_status_service(url, *platform, name, now - 86_400)
            .map_err(|e| e.to_string())?;
        let events: Vec<Event> = snapshot
            .incidents
            .iter()
            .map(|i| Event {
                change: Change::Opened,
                level: i.level,
                maintenance: i.maintenance,
                id: i.id.clone(),
                title: i.title.clone(),
                components: i.components.clone(),
                url: i.url.clone(),
                muted: false,
            })
            .collect();
        db.store_status(id, snapshot, &events, now - 60 * (ix as i64 + 2), now + 300)
            .map_err(|e| e.to_string())?;
        if *name == "GitHub" {
            db.set_status_muted(id, &["Codespaces".to_string()])
                .map_err(|e| e.to_string())?;
            let done = Event {
                change: Change::Resolved,
                level: Level::Minor,
                maintenance: false,
                id: "g0".into(),
                title: "Langsame Actions-Läufe".into(),
                components: vec!["Actions".into()],
                url: None,
                muted: false,
            };
            db.store_status(id, snapshot, &[done], now - 3 * 3_600, now + 300)
                .map_err(|e| e.to_string())?;
        }
    }
    /// Minutes ago, kind, prio, from, title, detail, level.
    type DemoLine<'a> = (i64, Source, Prio, &'a str, &'a str, &'a str, Option<Level>);
    let lines: [DemoLine; 7] = [
        (
            4,
            Source::Status,
            Prio::High,
            "Wolkenspeicher · Ausfall",
            "Hochladen schlägt fehl",
            "Hochladen, Abgleich",
            Some(Level::Major),
        ),
        (
            11,
            Source::Ticker,
            Prio::Low,
            "CISA KEV",
            "Neue ausgenutzte Lücke in einem VPN-Gateway",
            "",
            None,
        ),
        (
            19,
            Source::Watch,
            Prio::Mid,
            "Exchange",
            "Sicherheitsupdate für Exchange Server",
            "heise Security",
            None,
        ),
        (
            27,
            Source::Status,
            Prio::Mid,
            "Mailrelais · Gestört",
            "Verzögerte Zustellung an externe Empfänger",
            "Zustellung",
            Some(Level::Minor),
        ),
        (
            41,
            Source::Status,
            Prio::Low,
            "Paketregister · Wartung",
            "Geplante Wartung der Datenbank",
            "Registry",
            Some(Level::Maintenance),
        ),
        (
            63,
            Source::Ticker,
            Prio::Low,
            "Rust Blog",
            "Neue Rust-Version erschienen",
            "",
            None,
        ),
        (
            180,
            Source::Status,
            Prio::Low,
            "GitHub · Behoben",
            "Langsame Actions-Läufe",
            "Actions",
            Some(Level::Ok),
        ),
    ];
    for (mins, source, prio, from, title, detail, level) in lines.iter().rev() {
        let news = News {
            source: *source,
            prio: *prio,
            from: from.to_string(),
            title: title.to_string(),
            detail: detail.to_string(),
            target: String::new(),
        };
        db.add_ticker_with(&news, now - mins * 60, *level, None, None, None)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn green(names: &[&str]) -> brisa_core::status::Snapshot {
    brisa_core::status::Snapshot {
        components: names
            .iter()
            .enumerate()
            .map(|(ix, n)| brisa_core::status::Component {
                id: ix.to_string(),
                name: n.to_string(),
                group: None,
                level: brisa_core::status::Level::Ok,
            })
            .collect(),
        has_light: true,
        ..Default::default()
    }
}

/// Invented articles and projects with colors (stage 28): three sources
/// of a made-up category, two projects, blue renamed.
fn fill_colors(db: &mut brisa_core::db::Db, now: i64) -> Result<(), String> {
    use brisa_core::db::NewArticle;
    use brisa_core::github::{Listed, Period};
    use brisa_core::marks::{Color, Item};
    let category = match db
        .categories()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|c| c.name == "Werkstatt")
    {
        Some(c) => c.id,
        None => db.add_category("Werkstatt")?,
    };
    let sources = [
        ("Nordwind Journal", "https://nordwind.example/feed"),
        ("Fjordblick", "https://fjordblick.example/rss"),
        ("Laborbuch", "https://laborbuch.example/atom"),
    ];
    let titles: [(&str, &str); 9] = [
        (
            "Leuchtturm-Server: Update schliesst Lücke im Anmeldedienst",
            "Die Version 4.2 behebt einen Fehler, über den sich Angreifer ohne Passwort anmelden konnten.",
        ),
        (
            "Neue Sprachmodelle laufen jetzt auch auf kleinen Rechnern",
            "Eine Bastlergruppe zeigt, wie ein Modell auf einem Mini-PC mit 8 GB Speicher antwortet.",
        ),
        (
            "Warum gute Werkzeuge leise sind",
            "Ein Essay über Oberflächen, die nicht um Aufmerksamkeit buhlen.",
        ),
        (
            "Paketverwaltung Kranich 3.0 mit schnellerem Abgleich",
            "Der Abgleich der Abhängigkeiten dauert nun Sekunden statt Minuten.",
        ),
        (
            "Phishing-Welle mit gefälschten Paketmeldungen",
            "Die Mails ahmen Zustelldienste nach und führen auf täuschend echte Seiten.",
        ),
        (
            "Rust in der Werkstatt: ein Jahr später",
            "Was sich bewährt hat, was nicht – ein Erfahrungsbericht.",
        ),
        (
            "Firmware für Funk-Thermostate bekommt Notfall-Patch",
            "Der Hersteller rät, das Update sofort einzuspielen.",
        ),
        (
            "Kleine Netze, grosse Wirkung: Mesh im Garten",
            "Drei Knoten reichen, um Haus und Werkstatt zu verbinden.",
        ),
        (
            "Offene Karten: Wanderwege jetzt mit Höhenprofil",
            "Die Gemeinschaft hat 12'000 Wege nachgezeichnet.",
        ),
    ];
    let mut ids = Vec::new();
    for (k, (title, url)) in sources.iter().enumerate() {
        let source = match db
            .sources()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|s| s.url == *url)
        {
            Some(s) => s.id,
            None => db.add_source(category, title, url)?,
        };
        let items: Vec<NewArticle> = titles
            .iter()
            .enumerate()
            .filter(|(i, _)| i % 3 == k)
            .map(|(i, (t, text))| NewArticle {
                guid: format!("farben-demo-{i}"),
                link: Some(format!("{}/{i}", url.trim_end_matches("/feed"))),
                title: (*t).into(),
                content: (*text).into(),
                published: Some(now - 3_600 * (i as i64 + 1)),
                image: None,
                revised: false,
            })
            .collect();
        db.insert_articles(source, &items, now)
            .map_err(|e| e.to_string())?;
    }
    for row in db
        .articles(brisa_core::db::Filter::All, 500)
        .map_err(|e| e.to_string())?
    {
        if let Some(i) = titles.iter().position(|(t, _)| *t == row.original_title) {
            ids.push((i, row.id));
        }
    }
    ids.sort();
    let listed = [
        Listed {
            name: "nordlicht/fjord".into(),
            description: "Ein kleiner, schneller Editor für Notizen im Terminal".into(),
            language: Some("Rust".into()),
            stars: 4_210,
            forks: 120,
            gained: 310,
        },
        Listed {
            name: "werkbank/kranich".into(),
            description: "Paketverwaltung mit Abgleich in Sekunden".into(),
            language: Some("Go".into()),
            stars: 12_800,
            forks: 640,
            gained: 95,
        },
    ];
    db.gh_store_list(Period::Week, &listed, false, now)
        .map_err(|e| e.to_string())?;
    let article = |n: usize| {
        ids.iter()
            .find(|(i, _)| *i == n)
            .map(|(_, id)| Item::Article(*id))
    };
    let marks: [(Option<Item>, Color, i64); 9] = [
        (article(0), Color::Red, 60),
        (article(0), Color::Blue, 50),
        (article(4), Color::Red, 40),
        (article(6), Color::Red, 30),
        (article(1), Color::Green, 20),
        (article(3), Color::Yellow, 10),
        (Some(Item::Repo("nordlicht/fjord".into())), Color::Red, 55),
        (
            Some(Item::Repo("werkbank/kranich".into())),
            Color::Green,
            45,
        ),
        (article(7), Color::Orange, 5),
    ];
    for (item, color, ago) in marks {
        if let Some(item) = item {
            db.set_color(&item, color, true, now - ago * 60)
                .map_err(|e| e.to_string())?;
        }
    }
    db.set_color_name(Color::Blue, "Ausprobieren", now)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// One invented entry: hours ago (or days until its deadline), page key,
/// grade, title, text, tags, replacement.
type DemoEntry<'a> = (
    i64,
    &'a str,
    Option<brisa_core::dev::Grade>,
    &'a str,
    &'a str,
    &'a str,
    &'a str,
);

/// Invented makers for the Entwickler pictures (once per database): no
/// real company, nothing they did not do.
fn fill_dev(db: &mut brisa_core::db::Db, now: i64) -> Result<(), String> {
    use brisa_core::dev::{Entry, Format, Grade, key_of};
    let err = |e: brisa_core::db::DbError| e.to_string();
    if !db.dev_vendors().map_err(err)?.is_empty() {
        return Ok(());
    }
    let (b, n, m) = (Some(Grade::Breaking), Some(Grade::New), Some(Grade::Minor));
    /// Maker, its pages (key, name, kind), its entries; a deadline has a
    /// negative first number: in that many days.
    type Maker<'a> = (
        &'a str,
        &'a [(&'a str, &'a str, Format)],
        Vec<DemoEntry<'a>>,
    );
    let makers: Vec<Maker> = vec![
        (
            "Nordlicht",
            &[
                ("api", "API-Changelog", Format::Changelog),
                ("dep", "Abschaltungen", Format::Deprecations),
            ],
            vec![
                (
                    2,
                    "api",
                    b,
                    "The legacy completions endpoint is removed on January 20",
                    "Requests to /v1/legacy-completions return 410 from January 20, 2027. Move to the responses endpoint; the migration guide lists the changed fields.",
                    "Update · API: legacy-completions",
                    "",
                ),
                (
                    26,
                    "api",
                    n,
                    "Streaming tool calls are now available in the responses endpoint",
                    "Tool calls stream as they are generated, so clients can start work before the answer is complete.",
                    "Feature · API: responses",
                    "",
                ),
                (
                    50,
                    "api",
                    m,
                    "Fixed rounding of token counts in usage reports",
                    "Usage reports rounded cached tokens down; they are exact now.",
                    "Fix",
                    "",
                ),
                (
                    120,
                    "api",
                    n,
                    "Batch jobs can now run for up to 48 hours",
                    "The limit was 24 hours.",
                    "Feature · Batch",
                    "",
                ),
                (
                    -5,
                    "dep",
                    None,
                    "nordlicht-2-mini",
                    "",
                    "deprecation",
                    "nordlicht-3-mini",
                ),
                (
                    -23,
                    "dep",
                    None,
                    "/v1/embeddings-classic",
                    "",
                    "deprecation",
                    "/v1/embeddings",
                ),
            ],
        ),
        (
            "Kieselstein",
            &[
                ("notes", "Release Notes", Format::Feed),
                ("sdk", "SDK Python", Format::Releases),
                ("dep", "Abschaltungen", Format::Deprecations),
            ],
            vec![
                (
                    6,
                    "sdk",
                    b,
                    "v4.0.0",
                    "Drops Python 3.9. The client is now async by default; the old sync client stays as kieselstein.SyncClient.",
                    "",
                    "",
                ),
                (
                    30,
                    "notes",
                    n,
                    "Prompt caching for long system prompts",
                    "Prompts over 4,000 tokens are cached for five minutes. Cached reads cost a tenth.",
                    "",
                    "",
                ),
                (
                    75,
                    "sdk",
                    m,
                    "v3.9.2",
                    "Retries on connection resets.",
                    "",
                    "",
                ),
                (
                    -64,
                    "dep",
                    None,
                    "kiesel-vision-1",
                    "",
                    "deprecation",
                    "kiesel-vision-2",
                ),
            ],
        ),
        (
            "Wolkenwerk",
            &[("changelog", "Changelog", Format::Changelog)],
            vec![
                (
                    3,
                    "changelog",
                    n,
                    "Webhooks can now be signed with Ed25519",
                    "Choose the signature per endpoint; HMAC stays the default.",
                    "Feature",
                    "",
                ),
                (
                    28,
                    "changelog",
                    m,
                    "The dashboard shows usage per project",
                    "",
                    "Update",
                    "",
                ),
                (
                    98,
                    "changelog",
                    n,
                    "The artifacts API is generally available",
                    "No more preview header needed.",
                    "Feature",
                    "",
                ),
            ],
        ),
        (
            "Fjord",
            &[("blog", "Changelog", Format::Feed)],
            vec![
                (
                    20,
                    "blog",
                    b,
                    "Personal access tokens without expiry stop working on March 1",
                    "Tokens created without an expiry date are revoked on March 1, 2027. Create new tokens with an expiry before then.",
                    "",
                    "",
                ),
                (
                    44,
                    "blog",
                    n,
                    "The package firewall now supports Python packages",
                    "",
                    "",
                    "",
                ),
                (
                    150,
                    "blog",
                    m,
                    "The status page has a new address",
                    "",
                    "",
                    "",
                ),
            ],
        ),
        (
            "Ostwind",
            &[
                ("cli", "Ostwind CLI", Format::Releases),
                ("dep", "Abschaltungen", Format::Deprecations),
            ],
            vec![
                (
                    8,
                    "cli",
                    m,
                    "v2.1.347",
                    "Fixes the progress bar on narrow terminals.",
                    "",
                    "",
                ),
                (
                    52,
                    "cli",
                    n,
                    "v2.2.0",
                    "New command: ostwind diff. Shows what a deploy would change.",
                    "",
                    "",
                ),
                (
                    -12,
                    "dep",
                    None,
                    "Ostwind CLI 1.x",
                    "",
                    "deprecation",
                    "Ostwind CLI 2",
                ),
            ],
        ),
        (
            "Murmel",
            &[("blog", "Blog", Format::Feed)],
            vec![
                (
                    70,
                    "blog",
                    n,
                    "Murmel 1.100 is out",
                    "Faster builds and a smaller standard library.",
                    "",
                    "",
                ),
                (
                    210,
                    "blog",
                    None,
                    "Rückblick auf die Umfrage 2026",
                    "",
                    "",
                    "",
                ),
            ],
        ),
    ];
    for (name, pages, entries) in &makers {
        let base = format!("https://{}.example", name.to_lowercase());
        let first = &pages[0];
        let id = db
            .dev_follow_site(&format!("{base}/{}", first.0), name, first.2, now)
            .map_err(err)?;
        for (key, page, format) in &pages[1..] {
            db.dev_add_page(id, key, page, &format!("{base}/{key}"), *format)
                .map_err(err)?;
        }
        let channels = db.dev_channels().map_err(err)?;
        for (ix, (key, page, _)) in pages.iter().enumerate() {
            let key = if ix == 0 {
                brisa_core::dev::presets::CUSTOM_CHANNEL
            } else {
                key
            };
            let Some(channel) = channels.iter().find(|c| c.vendor_id == id && c.key == key) else {
                continue;
            };
            let page_key = pages[ix].0;
            let list: Vec<(Entry, Option<Grade>)> = entries
                .iter()
                .filter(|e| e.1 == page_key)
                .map(|(hours, _, grade, title, text, tags, repl)| {
                    let (at, due) = if *hours < 0 {
                        (
                            None,
                            Some(brisa_core::dev::noon(brisa_core::dev::day_of(
                                now - hours * 86_400,
                            ))),
                        )
                    } else {
                        (Some(now - hours * 3_600), None)
                    };
                    let entry = Entry {
                        key: key_of(&[title]),
                        at,
                        title: title.to_string(),
                        text: text.to_string(),
                        tags: tags.to_string(),
                        url: Some(format!("{base}/{page_key}#{}", key_of(&[title]))),
                        due,
                        replacement: repl.to_string(),
                        derived_title: false,
                    };
                    let grade = if due.is_some() {
                        Some(Grade::Breaking)
                    } else {
                        *grade
                    };
                    (entry, grade)
                })
                .collect();
            let _ = page;
            db.dev_store(channel, &list, now, now + 3_600)
                .map_err(err)?;
        }
    }
    Ok(())
}
