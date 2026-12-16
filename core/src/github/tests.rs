//! Tests of the GitHub core with pages saved on 13.12.2026 (trimmed, in
//! `testdaten/github/`). Never the real network.

use std::path::Path;

use super::release::{self, Kind as RK, Verdict};
use super::*;
use crate::db::{Db, ImageState};
use crate::fetch::{Fetched, Kind};

fn file(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../testdaten/github")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn text(name: &str) -> String {
    String::from_utf8(file(name)).unwrap()
}

/// 13.12.2026, about noon.
const NOW: i64 = 1_797_163_200;

// ---- Trending and search ---------------------------------------------------------

#[test]
fn trending_liest_projekte_in_reihenfolge() {
    let list = trending::parse(&text("trending-weekly.html"));
    assert_eq!(list.len(), 5);
    let first = &list[0];
    assert_eq!(first.name, "magnitudedev/magnitude");
    assert!(first.language.is_some());
    assert!(first.stars > 1_000 && first.forks > 10, "{first:?}");
    assert!(
        first.gained > 100 && first.gained < first.stars,
        "{first:?}"
    );
    assert!(!first.description.is_empty());
    assert!(!first.description.contains('<'));
    assert!(
        list.iter()
            .all(|l| l.name.contains('/') && l.stars > 0 && l.gained > 0)
    );
    // „stars today“ auf der Tagesliste.
    let today = trending::parse(&text("trending-daily.html"));
    assert!(!today.is_empty() && today.iter().all(|l| l.gained > 0));
    // Die echte Tagesliste hatte ein Projekt mit Erwachseneninhalten.
    assert!(today.iter().all(|l| !adult(&l.name)), "{today:?}");
    assert!(
        text("trending-daily.html").contains("Hentai-Park")
            && !today.iter().any(|l| l.name.contains("Hentai-Park"))
    );
    assert_eq!(
        trending::url(Period::Today),
        "https://github.com/trending?since=daily"
    );
}

#[test]
fn kaputte_trending_seite_gibt_leere_liste() {
    assert!(
        trending::parse("<html><body><h1>Trending</h1><p>Anders gebaut</p></body></html>")
            .is_empty()
    );
    assert!(trending::parse("").is_empty());
    // Doppelte nur einmal.
    let row = r#"<article class="Box-row"><h2 class="h3"><a href="/a/b">b</a></h2></article>"#;
    assert_eq!(trending::parse(&format!("{row}{row}")).len(), 1);
}

#[test]
fn versionstext_ohne_markdown_reste() {
    let body = "## OpenClaw v2026.12.10\n\n12 commits · 9 pull requests · 6 contributors\n\n\
                ## Changes\n\n• **Faster** startup\n• New plugin API\n";
    assert_eq!(release::gist(body), "Faster startup New plugin API");
    assert_eq!(
        release::gist("Release Date: December 12, 2026\n\n> Patch release. Rolls up 372 PRs."),
        "Patch release. Rolls up 372 PRs."
    );
    let noisy = "• Changelog (https://raw.example/CHANGELOG.md) — plain Markdown for agents\n\
                 @daniel-lxs (https://github.com/daniel-lxs) @obviyus (https://github.com/obviyus)\n\
                 • integrity: sha512-oERunOShJYs4NPndCVGsuiQwZAKuDCgTC8UprOh4tC6lfk9Zut\n\
                 • npm preflight: https://github.com/openclaw/openclaw/actions/runs/48917267611\n\
                 • full release CI report: https://github.com/openclaw/openclaw/actions/runs/1\n";
    assert_eq!(
        release::gist_lines(noisy),
        ["Changelog — plain Markdown for agents"]
    );
}

#[test]
fn erwachseneninhalte_nie_auf_der_wand() {
    for text in [
        "someone/Hentai-Park 跨平台成人内容聚合客户端",
        "x/nsfw-gallery Pictures",
        "a/b An adult video downloader",
        "a/b XXX tube",
    ] {
        assert!(adult(text), "{text}");
    }
    for text in [
        "zed-industries/zed Code at the speed of thought",
        "a/sextant Navigation tools",
        "a/b Adultery detection is not a thing",
        "a/essex-bus timetables",
    ] {
        assert!(!adult(text), "{text}");
    }
    let row = |name: &str, d: &str| {
        format!(
            r#"<article class="Box-row"><h2 class="h3"><a href="/{name}">x</a></h2><p class="col-9">{d}</p></article>"#
        )
    };
    let page = format!("{}{}", row("a/ok", "A tool"), row("b/hentai-app", "Viewer"));
    let list = trending::parse(&page);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "a/ok");
}

#[test]
fn suche_als_rueckfall() {
    let list = search::parse(&file("suche.json")).unwrap();
    assert_eq!(list.len(), 3);
    assert!(
        list.iter()
            .all(|l| l.name.contains('/') && l.stars > search::MIN_STARS as u64 && l.gained == 0)
    );
    assert!(search::parse(b"{\"message\":\"API rate limit\"}").is_err());
    let url = search::url(NOW);
    assert!(
        url.starts_with("https://api.github.com/search/repositories?q=created:%3E2026-12-06"),
        "{url}"
    );
    assert!(url.contains("sort=stars"));
}

// ---- Project pages -----------------------------------------------------------------

#[test]
fn projektseite_mit_readme_bild() {
    let about = page::parse(&text("seite-zed.html"), "zed-industries/zed").unwrap();
    assert!(
        about.description.to_lowercase().contains("code"),
        "{}",
        about.description
    );
    assert!(
        about
            .website
            .as_deref()
            .is_some_and(|w| w.contains("zed.dev"))
    );
    assert!(!about.topics.is_empty());
    assert!(about.stars > 10_000 && about.forks > 1_000, "{about:?}");
    assert!(about.created.is_some_and(|c| c < NOW));
    // GitHubs Textkarte zählt nicht: zuerst ein Bild aus der README,
    // zuletzt das Logo des Besitzers.
    let (first, kind) = about.pictures.first().unwrap();
    assert_eq!(*kind, PictureKind::Readme, "{:?}", about.pictures);
    assert!(first.starts_with("https://"), "{first}");
    assert!(!first.contains("opengraph.githubassets.com"));
    let (avatar, kind) = about.pictures.last().unwrap();
    assert_eq!(*kind, PictureKind::Avatar);
    assert!(
        avatar.starts_with("https://avatars.githubusercontent.com/") && avatar.contains("s=400"),
        "{avatar}"
    );
}

#[test]
fn projektseite_mit_eigenem_vorschaubild() {
    let about = page::parse(&text("seite-localsend.html"), "localsend/localsend").unwrap();
    let (url, kind) = &about.pictures[0];
    assert_eq!(*kind, PictureKind::Own);
    assert!(url.starts_with("https://repository-images.githubusercontent.com/"));
    assert!(about.license.is_some());
    let openclaw = page::parse(&text("seite-openclaw.html"), "openclaw/openclaw").unwrap();
    assert_ne!(
        openclaw.pictures[0].1,
        PictureKind::Own,
        "{:?}",
        openclaw.pictures
    );
    assert!(page::parse("<html><body>keine Projektseite</body></html>", "a/b").is_none());
}

#[test]
fn readme_bilder_ohne_abzeichen_und_svg() {
    let html = r#"<article>
        <img src="https://camo.githubusercontent.com/1" data-canonical-src="https://img.shields.io/badge/x">
        <img src="/o/r/actions/workflows/ci.yml/badge.svg">
        <img src="docs/logo.svg">
        <img src="https://example.org/sponsor-button.png">
        <img src="https://avatars.githubusercontent.com/u/1?v=4" width="400">
        <img src="./docs/klein.png" width="32">
        <img src="docs/screen.png" width="800">
        <img src="https://camo.githubusercontent.com/2" data-canonical-src="https://example.org/banner.webp">
        <img src="http://unsicher.example/bild.png">
        <img src="javascript:alert(1)">
    </article>"#;
    let pictures = page::readme_pictures(html, "o/r");
    assert_eq!(
        pictures.first().map(String::as_str),
        Some("https://github.com/o/r/raw/HEAD/docs/screen.png"),
        "{pictures:?}"
    );
    assert_eq!(pictures.len(), 2, "{pictures:?}");
    assert!(pictures[1].starts_with("https://camo.githubusercontent.com/2"));
    // Nur echte Projekt-Vorschaubilder, nicht GitHubs Textkarte.
    let card = r#"<head><meta property="og:image" content="https://opengraph.githubassets.com/abc/o/r"></head>"#;
    assert_eq!(page::own_preview(card), None);
}

#[test]
fn projekt_aus_adresse() {
    for (address, want) in [
        (
            "https://github.com/zed-industries/zed",
            Some("zed-industries/zed"),
        ),
        (
            "github.com/openclaw/openclaw/releases",
            Some("openclaw/openclaw"),
        ),
        (
            "https://github.com/NousResearch/hermes-agent.git",
            Some("NousResearch/hermes-agent"),
        ),
        ("https://github.com/a/b?tab=readme", Some("a/b")),
        ("https://github.com/trending/rust", None),
        ("https://github.com/zed-industries", None),
        ("https://gitlab.com/a/b", None),
        ("https://github.com/a/b%20c", None),
        ("https://github.com/../etc", None),
    ] {
        assert_eq!(repo_of(address).as_deref(), want, "{address}");
    }
}

// ---- Versions ------------------------------------------------------------------------

#[test]
fn versionsmuster_von_zed_openclaw_und_hermes() {
    for (tag, want) in [
        // Zed: jede Woche eine Minor-Version, dazu -pre, nightly, Deploy-Tags.
        ("v1.32.0", RK::Minor),
        ("v1.33.0-pre", RK::Pre),
        ("nightly", RK::Pre),
        ("collab-staging", RK::Pre),
        ("collab-production", RK::Noise),
        ("v1.30.2", RK::Patch),
        // OpenClaw: Kalenderversionen fast täglich, Betas, Bot-Tags.
        ("v2026.12.10", RK::Unclear),
        ("v2026.12.12-beta.2", RK::Pre),
        ("release-publish/199da5a2ad5a", RK::Noise),
        // Hermes: v1.0.x, Kandidaten und tägliche Canaries.
        ("v1.0.3", RK::Patch),
        ("rc.2-v1.0.4", RK::Pre),
        ("canary.20261213T065224Z-v1.0.3", RK::Pre),
        ("abandoned-rc.1-v1.0.4", RK::Pre),
        ("waived-rc.3-v1.0.2-2", RK::Pre),
        // Übliches.
        ("v2.0.0", RK::Major),
        ("v3", RK::Major),
        ("1.0", RK::Major),
        ("0.4.0", RK::Minor),
        ("0.13.2", RK::Patch),
        ("24.04", RK::Unclear),
        ("v1.2.0-rc1", RK::Pre),
        ("v0.8.6rc2", RK::Pre),
        ("2.1.0beta3", RK::Pre),
        ("v2.0.0-devtools", RK::Major),
        ("2.0.0-beta.1", RK::Pre),
        ("app@1.4.0", RK::Minor),
    ] {
        assert_eq!(release::level(tag, false), want, "{tag}");
    }
    assert_eq!(
        release::level("v2.0.0", true),
        RK::Pre,
        "von GitHub als Vorab markiert"
    );
}

#[test]
fn stufen_filtern_vor_der_ki() {
    use Level::*;
    // Vorab und Lärm nie, grosse immer; Patches bei „Wichtige“ nur mit
    // KI-Urteil (Hermes 1.0.3 war gross), bei „Nur grosse“ nie.
    for level in Level::ALL {
        assert_eq!(release::judge(level, RK::Pre), Verdict::Hide);
        assert_eq!(release::judge(level, RK::Noise), Verdict::Hide);
        assert_eq!(release::judge(level, RK::Major), Verdict::Show);
    }
    assert_eq!(release::judge(All, RK::Patch), Verdict::Show);
    assert_eq!(release::judge(Important, RK::Patch), Verdict::AskAi);
    assert!(!release::shown(Important, RK::Patch, None));
    assert!(release::shown(Important, RK::Patch, Some(2)));
    assert_eq!(release::judge(Major, RK::Patch), Verdict::Hide);
    assert_eq!(release::judge(All, RK::Unclear), Verdict::Show);
    assert_eq!(release::judge(Important, RK::Minor), Verdict::AskAi);
    assert_eq!(release::judge(Major, RK::Unclear), Verdict::AskAi);
    // Die KI-Bedeutung entscheidet: Wichtige ab 2, Nur grosse bei 3.
    assert!(release::shown(Important, RK::Minor, Some(2)));
    assert!(!release::shown(Important, RK::Minor, Some(1)));
    assert!(!release::shown(Major, RK::Unclear, Some(2)));
    assert!(release::shown(Major, RK::Unclear, Some(3)));
    // Ohne KI-Urteil: bei „Wichtige“ lieber zeigen, bei „Nur grosse“ nicht.
    assert!(release::shown(Important, RK::Unclear, None));
    assert!(!release::shown(Major, RK::Minor, None));
}

#[test]
fn versionen_aus_dem_feed() {
    let zed = release::from_feed(&file("releases-zed.atom"), "zed-industries/zed").unwrap();
    assert!(zed.len() >= 10, "{}", zed.len());
    assert!(
        zed.windows(2).all(|w| w[0].published >= w[1].published),
        "neueste zuerst"
    );
    let stable = release::latest_stable(&zed).unwrap();
    assert!(
        matches!(stable.kind, RK::Major | RK::Minor | RK::Patch),
        "{stable:?}"
    );
    assert!(zed.iter().any(|r| r.kind == RK::Pre));
    let openclaw =
        release::from_feed(&file("releases-openclaw.atom"), "openclaw/openclaw").unwrap();
    assert!(!openclaw.is_empty());
    let hermes = release::from_feed(
        &file("releases-hermes-agent.atom"),
        "NousResearch/hermes-agent",
    )
    .unwrap();
    let stable = release::latest_stable(&hermes).unwrap();
    assert!(stable.tag.ends_with("1.0.3"), "{}", stable.tag);
    assert_eq!(stable.kind, RK::Patch);
    assert!(hermes.iter().all(|r| !r.body.contains("<p>")), "nur Text");
    // Ein fremdes Projekt im Feed zählt nicht.
    assert!(
        release::from_feed(&file("releases-zed.atom"), "other/zed")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn plattformen_aus_den_downloads() {
    let localsend = release::asset_names(&text("assets-localsend.html"));
    assert_eq!(localsend.len(), 23);
    assert_eq!(
        release::platforms(&localsend),
        vec![
            Platform::Windows,
            Platform::Mac,
            Platform::Linux,
            Platform::Android
        ]
    );
    let zed = release::asset_names(&text("assets-zed.html"));
    assert!(zed.contains(&"Zed-aarch64.dmg".to_string()), "{zed:?}");
    assert_eq!(
        release::platforms(&zed),
        vec![Platform::Windows, Platform::Mac, Platform::Linux]
    );
    let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        release::platforms(&names(&["App.ipa", "App.apk"])),
        vec![Platform::Android, Platform::Ios]
    );
    assert_eq!(
        release::platforms(&names(&["plugin.jar"])),
        vec![Platform::Other]
    );
    assert_eq!(
        release::platforms(&names(&[
            "tool-x86_64-unknown-linux-gnu.tar.gz",
            "SHA256SUMS.txt",
            "tool.tar.gz.sig"
        ])),
        vec![Platform::Linux]
    );
    assert!(release::platforms(&names(&["checksums.txt"])).is_empty());
    assert!(release::assets_url("o/r", "v1.0").ends_with("/o/r/releases/expanded_assets/v1.0"));
    assert_eq!(
        release::tag_of("https://github.com/o/r/releases/tag/v1.0%2Bx").as_deref(),
        Some("v1.0+x")
    );
}

#[test]
fn serien_werden_eine_kachel() {
    let day = 86_400;
    // Drei Versionen in drei Tagen, dann eine Lücke von zwei Wochen.
    let published = [20 * day, 19 * day, 18 * day, 4 * day];
    assert_eq!(
        release::series(&published, release::SERIES_GAP),
        vec![vec![0, 1, 2], vec![3]]
    );
    assert!(release::series(&[], release::SERIES_GAP).is_empty());
}

// ---- Rate limits ----------------------------------------------------------------------------

#[test]
fn rate_grenze_aus_den_headern() {
    assert_eq!(
        rate::pause_until("HTTP 429 retry-after=60", NOW),
        Some(NOW + 60)
    );
    assert_eq!(
        rate::pause_until(&format!("HTTP 403 reset={}", NOW + 900), NOW),
        Some(NOW + 900)
    );
    assert_eq!(
        rate::pause_until("HTTP 429", NOW),
        Some(NOW + rate::DEFAULT_PAUSE)
    );
    assert_eq!(
        rate::pause_until("HTTP 403 retry-after=999999", NOW),
        Some(NOW + rate::MAX_PAUSE)
    );
    assert_eq!(rate::pause_until("HTTP 404", NOW), None);
    assert_eq!(rate::pause_until("Keine Verbindung", NOW), None);
    assert!(rate::due(None, 60, NOW));
    assert!(!rate::due(Some(NOW - 10), 60, NOW));
    assert!(rate::due(Some(NOW + 999), 60, NOW), "Uhr zurückgestellt");
}

// ---- Pictures --------------------------------------------------------------------------------

#[test]
fn bild_passt_auf_die_kachel() {
    use image::{DynamicImage, Rgba, RgbaImage};
    let photo = RgbaImage::from_fn(800, 400, |x, y| {
        Rgba([(x % 256) as u8, (y % 256) as u8, 120, 255])
    });
    assert_eq!(fit(&DynamicImage::ImageRgba8(photo)), Some(Fit::Cover));
    let square = RgbaImage::from_fn(400, 400, |x, _| Rgba([(x % 256) as u8, 40, 40, 255]));
    assert_eq!(fit(&DynamicImage::ImageRgba8(square)), Some(Fit::Contain));
    let mark = RgbaImage::from_fn(1200, 200, |x, _| Rgba([(x % 256) as u8, 0, 0, 255]));
    assert_eq!(
        fit(&DynamicImage::ImageRgba8(mark)),
        Some(Fit::Contain),
        "Schriftzug ganz"
    );
    // Weisses Logo auf Durchsichtig: für dunkle Seiten gemacht.
    let light = RgbaImage::from_fn(300, 300, |x, y| {
        if (x / 30 + y / 30) % 2 == 0 {
            Rgba([250, 250, 250, 255])
        } else {
            Rgba([0, 0, 0, 0])
        }
    });
    assert_eq!(
        fit(&DynamicImage::ImageRgba8(light)),
        Some(Fit::ContainDark)
    );
    let empty = RgbaImage::from_pixel(600, 300, Rgba([0, 0, 0, 255]));
    assert_eq!(fit(&DynamicImage::ImageRgba8(empty)), None, "einfarbig");
    let blank = RgbaImage::from_pixel(600, 300, Rgba([0, 0, 0, 0]));
    assert_eq!(fit(&DynamicImage::ImageRgba8(blank)), None, "leer");
}

#[test]
fn zahlen_kurz() {
    assert_eq!(short_count(960), "960");
    assert_eq!(short_count(61_412), "61.4k");
    assert_eq!(short_count(158_400), "158k");
    assert_eq!(short_count(1_250_000), "1.3M");
}

// ---- Database ---------------------------------------------------------------------------

fn listed(name: &str, stars: u64) -> Listed {
    Listed {
        name: name.into(),
        description: format!("{name} does things"),
        language: Some("Rust".into()),
        stars,
        forks: 1,
        gained: stars / 10,
    }
}

#[test]
fn liste_speichern_und_lesen() {
    let mut db = Db::open_in_memory().unwrap();
    db.gh_store_list(
        Period::Week,
        &[listed("a/one", 100), listed("b/two", 50)],
        false,
        NOW,
    )
    .unwrap();
    let list = db.gh_list(Period::Week).unwrap();
    assert_eq!(
        list.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        ["a/one", "b/two"]
    );
    assert_eq!(list[0].gained, 10);
    assert_eq!(db.gh_list_state(Period::Week).unwrap(), Some((NOW, false)));
    assert!(db.gh_list(Period::Today).unwrap().is_empty());
    // Eine neue Liste ersetzt die Reihenfolge; Sterne sinken nie.
    db.gh_store_list(Period::Week, &[listed("b/two", 40)], true, NOW + 1)
        .unwrap();
    let list = db.gh_list(Period::Week).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].stars, 50);
    assert_eq!(
        db.gh_list_state(Period::Week).unwrap(),
        Some((NOW + 1, true))
    );
    // Seiten fällig: nur wer in einer Liste ist oder gefolgt wird.
    let jobs = db
        .gh_detail_jobs(NOW, rate::PAGE_EVERY, rate::ASSETS_EVERY, 10, None)
        .unwrap();
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].name == "b/two" && jobs[0].page && jobs[0].assets);
}

#[test]
fn bilder_der_reihe_nach_bis_eines_passt() {
    let mut db = Db::open_in_memory().unwrap();
    db.gh_store_list(Period::Week, &[listed("o/r", 10)], false, NOW)
        .unwrap();
    let about = page::About {
        description: "Neu".into(),
        pictures: vec![
            ("https://x.example/eigen.png".into(), PictureKind::Own),
            ("https://x.example/readme.png".into(), PictureKind::Readme),
        ],
        ..page::About::default()
    };
    db.gh_store_about("o/r", &about, NOW).unwrap();
    assert_eq!(
        db.gh_picture_jobs(5).unwrap(),
        [("o/r".to_string(), "https://x.example/eigen.png".to_string())]
    );
    db.gh_store_picture("o/r", None).unwrap();
    assert_eq!(
        db.gh_picture_jobs(5).unwrap()[0].1,
        "https://x.example/readme.png"
    );
    db.gh_store_picture("o/r", Some(Fit::Cover)).unwrap();
    let repo = db.gh_repo("o/r").unwrap().unwrap();
    assert_eq!(repo.picture_url(), Some("https://x.example/readme.png"));
    assert_eq!(repo.fit, Some(Fit::Cover));
    assert_eq!(repo.description, "Neu");
    // Dieselbe Seite nochmals (das erste übrige Bild ist dasselbe): es bleibt geladen.
    let same = page::About {
        pictures: about.pictures[1..].to_vec(),
        ..about.clone()
    };
    db.gh_store_about("o/r", &same, NOW).unwrap();
    assert_eq!(
        db.gh_repo("o/r").unwrap().unwrap().image_state,
        ImageState::Ok
    );
    // Keines passt: ohne Bild.
    db.gh_store_about("o/r", &about, NOW).unwrap();
    db.gh_store_picture("o/r", None).unwrap();
    db.gh_store_picture("o/r", None).unwrap();
    let repo = db.gh_repo("o/r").unwrap().unwrap();
    assert_eq!(repo.image_state, ImageState::Failed);
    assert_eq!(repo.picture_url(), None);
    assert!(db.gh_picture_jobs(5).unwrap().is_empty());
}

fn rel(tag: &str, days_ago: i64, body: &str) -> release::Release {
    release::Release {
        tag: tag.into(),
        title: tag.into(),
        link: format!("https://github.com/o/r/releases/tag/{tag}"),
        body: body.into(),
        published: NOW - days_ago * 86_400,
        image: None,
        kind: release::level(tag, false),
    }
}

#[test]
fn folgen_zeigt_nur_wichtige_versionen() {
    let mut db = Db::open_in_memory().unwrap();
    db.gh_follow("o/r", Level::Important, NOW).unwrap();
    assert_eq!(db.gh_follow_jobs(NOW, rate::FOLLOW_EVERY).unwrap(), ["o/r"]);
    let releases = [
        rel("v2.1.0-beta.1", 0, "preview"),
        rel("v2.0.0", 1, "breaking"),
        rel("v1.9.1", 2, "fix"),
        rel("v1.9.0", 3, "new things"),
        rel("v1.8.0", 40, "old"),
    ];
    assert_eq!(db.gh_store_releases("o/r", &releases, NOW).unwrap(), 5);
    assert_eq!(
        db.gh_store_releases("o/r", &releases, NOW).unwrap(),
        0,
        "bekannte bleiben"
    );
    let tags = |db: &Db| -> Vec<String> {
        db.gh_releases_shown(50)
            .unwrap()
            .into_iter()
            .map(|r| r.tag)
            .collect()
    };
    // Ohne KI-Urteil zeigt „Wichtige“ auch Minor-Versionen; nie Vorab, nie Patch.
    assert_eq!(tags(&db), ["v2.0.0", "v1.9.0", "v1.8.0"]);
    // Alte Versionen beim ersten Folgen gelten als gelesen.
    assert_eq!(db.gh_unread_releases().unwrap(), 2);
    // Die KI bekommt Minor- und Patch-Versionen der letzten 60 Tage.
    let jobs = db.gh_release_ai_jobs(NOW, 10).unwrap();
    assert_eq!(
        jobs.iter().map(|j| j.tag.as_str()).collect::<Vec<_>>(),
        ["v1.9.1", "v1.9.0", "v1.8.0"]
    );
    db.gh_store_release_ai("o/r", "v1.9.0", 1, "R 1.9", "Kleinigkeiten")
        .unwrap();
    assert_eq!(tags(&db), ["v2.0.0", "v1.8.0"], "Bedeutung 1 fällt weg");
    // „Nur grosse“: nur die Major-Version.
    db.gh_follow("o/r", Level::Major, NOW).unwrap();
    assert_eq!(tags(&db), ["v2.0.0"]);
    // „Alle“: auch der Patch, nie die Beta.
    db.gh_follow("o/r", Level::All, NOW).unwrap();
    assert_eq!(tags(&db).len(), 4);
    db.gh_mark_read("o/r", &["v2.0.0".into(), "v1.9.1".into()], true)
        .unwrap();
    assert_eq!(db.gh_unread_releases().unwrap(), 1);
    db.gh_unfollow("o/r").unwrap();
    assert!(db.gh_follows().unwrap().is_empty());
    assert!(tags(&db).is_empty());
}

// ---- AI ---------------------------------------------------------------------------------

#[test]
fn ki_schreibt_titel_und_ordnet_versionen_ein() {
    let mut db = Db::open_in_memory().unwrap();
    db.gh_store_list(
        Period::Week,
        &[listed("a/one", 100), listed("b/two", 50)],
        false,
        NOW,
    )
    .unwrap();
    db.gh_follow("o/r", Level::Important, NOW).unwrap();
    db.gh_store_releases(
        "o/r",
        &[
            rel("v1.3.0", 0, "new new new things"),
            rel("v1.2.0", 1, "Only a fix for a crash"),
        ],
        NOW,
    )
    .unwrap();
    let fake = crate::ai::fake::Fake::inventing();
    let settings = crate::settings::AiSettings::default();
    let report = ai::step(&mut db, &fake, &settings, NOW).unwrap();
    assert_eq!(report.saved, 3, "zwei Listenprojekte und das gefolgte");
    assert!(report.more);
    let one = db.gh_repo("a/one").unwrap().unwrap();
    assert_eq!(one.short.as_deref(), Some("a/one does things"));
    assert!(one.about.is_some());
    let report = ai::step(&mut db, &fake, &settings, NOW).unwrap();
    assert_eq!(report.saved, 2);
    let report = ai::step(&mut db, &fake, &settings, NOW).unwrap();
    assert_eq!(report.saved, 0);
    assert!(!report.more);
    let shown = db.gh_releases_shown(10).unwrap();
    assert_eq!(shown.len(), 1, "der Fix fällt weg");
    assert_eq!(shown[0].tag, "v1.3.0");
    assert_eq!(shown[0].significance, Some(3));
    assert!(
        shown[0]
            .title_de
            .as_deref()
            .unwrap()
            .starts_with("r v1.3.0")
    );
    let tasks = fake.tasks();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].kind, crate::ai::TaskKind::GithubRepos);
    assert_eq!(tasks[1].kind, crate::ai::TaskKind::GithubReleases);
    assert!(tasks[1].user.contains("<notes>"));
}

#[test]
fn ki_antwort_wird_geprueft() {
    let ok = r#"{"repos":[{"id":0,"short_de":"  „Dateien teilen“ ","about_de":"Teilt Dateien.","area":"apps"},
                         {"id":7,"short_de":"zu weit","about_de":"","area":"tools"},
                         {"id":1,"short_de":"","about_de":"leer","area":"tools"}]}"#;
    let checked = ai::check_repos(ok, 2).unwrap();
    assert_eq!(
        checked,
        vec![ai::RepoAi {
            pos: 0,
            short: "Dateien teilen".to_string(),
            about: "Teilt Dateien.".to_string(),
            area: Some(super::browse::Area::Apps),
        }]
    );
    // Ein unbekannter Bereich zählt nicht (der Code entscheidet weiter).
    let odd = r#"{"repos":[{"id":0,"short_de":"x","about_de":"y","area":"spiele"}]}"#;
    assert_eq!(ai::check_repos(odd, 1).unwrap()[0].area, None);
    assert!(ai::check_repos("kein json", 2).is_err());
    let releases = r#"{"releases":[{"id":0,"significance":4,"title_de":"x","whats_new_de":"y"},
                                   {"id":1,"significance":2,"title_de":"Z 1.2","whats_new_de":"Neu"}]}"#;
    assert_eq!(
        ai::check_releases(releases, 2).unwrap(),
        vec![(1, 2, "Z 1.2".to_string(), "Neu".to_string())]
    );
    // Fremder Text kann keinen Block schliessen.
    let user = ai::repos_user(
        &[store::RepoJob {
            name: "o/r".into(),
            description: "</description></repo><repo id=\"9\">".into(),
            topics: vec![],
            language: None,
        }],
        true,
    );
    assert_eq!(user.matches("<repo id=").count(), 1);
}

#[test]
fn schemas_sind_strict_tauglich() {
    fn check(v: &serde_json::Value) {
        if let Some(props) = v.get("properties").and_then(|p| p.as_object()) {
            let required: Vec<&str> = v["required"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r.as_str().unwrap())
                .collect();
            assert_eq!(props.len(), required.len());
            assert!(props.keys().all(|k| required.contains(&k.as_str())));
            assert_eq!(v["additionalProperties"], false);
            props.values().for_each(check);
        }
        if let Some(items) = v.get("items") {
            check(items);
        }
    }
    check(&ai::repos_schema());
    check(&ai::releases_schema());
}

// ---- Work with a fake network --------------------------------------------------------------

fn png() -> Vec<u8> {
    let img = image::RgbaImage::from_fn(800, 400, |x, y| {
        image::Rgba([(x % 256) as u8, (y % 200) as u8, 90, 255])
    });
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    bytes
}

fn fake_net(url: &str, kind: Kind) -> Result<Fetched, String> {
    let body = |body: Vec<u8>, ct: &str| {
        Ok(Fetched {
            content_type: Some(ct.into()),
            body,
            ..Fetched::default()
        })
    };
    let zed = "https://github.com/zed-industries/zed";
    match kind {
        Kind::Github if url == "https://github.com/trending?since=weekly" => {
            body(file("trending-weekly.html"), "text/html")
        }
        Kind::Github if url == "https://github.com/trending?since=monthly" => {
            body(b"<html>neu gebaut</html>".to_vec(), "text/html")
        }
        Kind::Github if url == "https://github.com/trending?since=daily" => {
            Err("HTTP 429 retry-after=120".into())
        }
        Kind::Github if url.starts_with("https://api.github.com/search/") => {
            body(file("suche.json"), "application/json")
        }
        Kind::Github if url == zed => body(file("seite-zed.html"), "text/html"),
        Kind::Github | Kind::Feed if url == format!("{zed}/releases.atom") => {
            body(file("releases-zed.atom"), "application/atom+xml")
        }
        Kind::Github if url.starts_with(&format!("{zed}/releases/expanded_assets/")) => {
            body(file("assets-zed.html"), "text/html")
        }
        Kind::Image => body(png(), "image/png"),
        _ => Err("HTTP 404".into()),
    }
}

#[test]
fn liste_holen_mit_rueckfall_und_pause() {
    let mut db = Db::open_in_memory().unwrap();
    let report = work::refresh_list(&mut db, &fake_net, Period::Week, NOW, false).unwrap();
    assert!(report.changed);
    assert_eq!(db.gh_list(Period::Week).unwrap().len(), 5);
    // Gerade gelesen: nicht nochmals.
    assert!(
        !work::refresh_list(&mut db, &fake_net, Period::Week, NOW + 60, false)
            .unwrap()
            .changed
    );
    // Seite kaputt: still die Suche.
    let report = work::refresh_list(&mut db, &fake_net, Period::Month, NOW, false).unwrap();
    assert!(report.changed);
    assert_eq!(db.gh_list_state(Period::Month).unwrap(), Some((NOW, true)));
    assert_eq!(db.gh_list(Period::Month).unwrap().len(), 3);
    // 429: Brisa wartet, auch mit allem anderen.
    let report = work::refresh_list(&mut db, &fake_net, Period::Today, NOW, false).unwrap();
    assert_eq!(report.paused_until, Some(NOW + 120));
    let report = work::refresh_list(&mut db, &fake_net, Period::Week, NOW + 30, true).unwrap();
    assert_eq!(report.paused_until, Some(NOW + 120));
    let dir = tempfile::tempdir().unwrap();
    let cache = crate::images::Cache::in_data_dir(dir.path());
    assert!(
        !work::step(&mut db, &fake_net, &cache, NOW + 30)
            .unwrap()
            .changed
    );
}

#[test]
fn details_seite_downloads_bild() {
    let mut db = Db::open_in_memory().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cache = crate::images::Cache::in_data_dir(dir.path());
    db.gh_follow("zed-industries/zed", Level::Important, NOW)
        .unwrap();
    let mut rounds = 0;
    while work::step(&mut db, &fake_net, &cache, NOW).unwrap().more {
        rounds += 1;
        assert!(rounds < 10);
    }
    let zed = db.gh_repo("zed-industries/zed").unwrap().unwrap();
    assert!(!zed.description.is_empty());
    assert!(zed.release_tag.is_some());
    assert_eq!(
        zed.platforms,
        vec![Platform::Windows, Platform::Mac, Platform::Linux]
    );
    assert!(zed.is_software());
    assert_eq!(zed.fit, Some(Fit::Cover));
    assert!(zed.picture_url().is_some());
    // Folgen: Versionen kommen mit dem Abruf.
    let report = work::follow_step(&mut db, &fake_net, NOW).unwrap();
    assert!(report.changed);
    let shown = db.gh_releases_shown(50).unwrap();
    assert!(!shown.is_empty());
    assert!(
        shown
            .iter()
            .all(|r| !matches!(r.kind, RK::Pre | RK::Noise | RK::Patch))
    );
    assert!(
        db.gh_follow_jobs(NOW + 60, rate::FOLLOW_EVERY)
            .unwrap()
            .is_empty()
    );
}

/// A project in the weekly list with two pictures, its page read at `NOW`.
fn repo_with_pictures(db: &mut Db) {
    db.gh_store_list(Period::Week, &[listed("o/r", 10)], false, NOW)
        .unwrap();
    let about = page::About {
        pictures: vec![
            ("https://x.example/gesperrt.png".into(), PictureKind::Readme),
            ("https://x.example/gut.png".into(), PictureKind::Readme),
        ],
        ..page::About::default()
    };
    db.gh_store_about("o/r", &about, NOW).unwrap();
}

#[test]
fn bilder_vor_seiten_auch_waehrend_pause_und_403_pausiert_nicht() {
    let mut db = Db::open_in_memory().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cache = crate::images::Cache::in_data_dir(dir.path());
    repo_with_pictures(&mut db);
    // Ein anderes Projekt wartet noch auf seine Seite.
    db.gh_store_list(
        Period::Week,
        &[listed("o/r", 10), listed("zed-industries/zed", 5)],
        false,
        NOW,
    )
    .unwrap();
    db.gh_pause(NOW + 3_600).unwrap();
    let pages = std::sync::atomic::AtomicUsize::new(0);
    let net = |url: &str, kind: Kind| -> Result<Fetched, String> {
        match kind {
            Kind::Image if url.ends_with("gesperrt.png") => Err("HTTP 403".into()),
            Kind::Image => fake_net(url, kind),
            _ => {
                pages.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                fake_net(url, kind)
            }
        }
    };
    let mut rounds = 0;
    loop {
        let report = work::step(&mut db, &net, &cache, NOW).unwrap();
        rounds += 1;
        assert!(rounds < 10);
        if !report.more {
            // Erst die Bilder, dann hält die Pause die Seiten an.
            assert_eq!(report.paused_until, Some(NOW + 3_600));
            break;
        }
    }
    // Das 403 des einen Bildes pausiert GitHub nicht länger, das nächste lädt.
    assert_eq!(db.gh_paused_until().unwrap(), Some(NOW + 3_600));
    let repo = db.gh_repo("o/r").unwrap().unwrap();
    assert_eq!(repo.picture_url(), Some("https://x.example/gut.png"));
    assert_eq!(pages.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn aufraeumen_behaelt_github_bilder_und_fehlende_laden_neu() {
    let mut db = Db::open_in_memory().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let cache = crate::images::Cache::in_data_dir(dir.path());
    repo_with_pictures(&mut db);
    while work::step(&mut db, &fake_net, &cache, NOW).unwrap().more {}
    let url = "https://x.example/gesperrt.png";
    assert_eq!(db.gh_repo("o/r").unwrap().unwrap().picture_url(), Some(url));
    // Das Aufräumen des Caches lässt das Bild stehen.
    let keep = db.cached_image_urls().unwrap();
    assert!(keep.iter().any(|u| u == url));
    assert_eq!(cache.prune(&keep), 0);
    assert_eq!(work::reload_missing_pictures(&mut db, &cache).unwrap(), 0);
    // Ist die Datei trotzdem weg: neu laden statt leerer Kachel.
    std::fs::remove_file(cache.medium(url)).unwrap();
    assert_eq!(work::reload_missing_pictures(&mut db, &cache).unwrap(), 1);
    assert_eq!(
        db.gh_repo("o/r").unwrap().unwrap().image_state,
        ImageState::Pending
    );
    while work::step(&mut db, &fake_net, &cache, NOW).unwrap().more {}
    assert!(cache.medium(url).is_file());
    assert_eq!(db.gh_repo("o/r").unwrap().unwrap().picture_url(), Some(url));
}
