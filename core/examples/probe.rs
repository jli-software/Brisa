//! Fetches and parses URLs with Brisa's own fetcher and parser.
//!
//! `cargo run -p brisa-core --example probe` checks all start sources;
//! `… --example probe -- <url> …` checks the given URLs.
//! `… --example probe -- --into <brisa.db>` fills a (test) database with
//! the start sources, refreshes it once and loads the images into
//! `bilder/` next to it, like the app does (`--no-images`: without).
//! `… --example probe -- --find <adresse> …` looks for all feeds of a
//! site like „Quelle hinzufügen“ does (`BRISA_TRACE=1`: every request).
//! `… --into <brisa.db> --opml <datei>` also imports the feeds of an OPML
//! file before the refresh (like „OPML importieren“).
//! `… --example probe -- --github trending` reads the trending lists
//! (today, week, month); `--github repo <owner/name> …` a project's page,
//! newest version and downloads; `--github follow <owner/name> …` its
//! versions and which a follower sees; `--github fill <brisa.db>
//! [--browse] [--save <owner/name>] [owner/name …]` fills a (test)
//! database like the area does – lists, details, pictures, follows the
//! projects named, with `--browse` the searches of „Stöbern“ (stage 25),
//! `--save` colors one red (no AI). `--github browse [topic …]` measures the
//! searches of „Stöbern“: projects per area, examples, time.

fn main() {
    let fetcher = brisa_core::fetch::Fetcher::new().expect("HTTP-Client");
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--github") {
        github(&fetcher, &args[1..]);
        return;
    }
    if args.first().map(String::as_str) == Some("--find") {
        // `BRISA_TRACE=1`: every request and its answer.
        let trace = std::env::var_os("BRISA_TRACE").is_some();
        let fetch = |u: &str, k| {
            let result = fetcher.fetch(u, k);
            if trace {
                match &result {
                    Ok(f) => eprintln!("  {k:?} {u} → {} Bytes {:?}", f.body.len(), f.final_url),
                    Err(e) => eprintln!("  {k:?} {u} → {e}"),
                }
            }
            result
        };
        for input in &args[1..] {
            let start = std::time::Instant::now();
            let result = brisa_core::discover::discover(input, &fetch, brisa_core::now());
            let ms = start.elapsed().as_millis();
            match result {
                Ok(site) => {
                    println!(
                        "OK    | {input} | „{}“, {} Feeds, {ms} ms{}",
                        site.name,
                        site.feeds.len(),
                        if site.login.is_empty() {
                            String::new()
                        } else {
                            format!(", mit Anmeldung: {}", site.login.join(", "))
                        }
                    );
                    for f in &site.feeds {
                        println!(
                            "        {:?} {} | „{}“, {} Einträge, {}/Tag, Gruppe {:?}",
                            f.origin,
                            f.url,
                            f.title,
                            f.feed.items.len(),
                            f.per_day.map(|r| format!("{r:.1}")).unwrap_or("?".into()),
                            brisa_core::discover::group(f),
                        );
                    }
                }
                Err(e) => println!("FEHLER| {input} | {e} ({ms} ms)"),
            }
        }
        return;
    }
    if args.first().map(String::as_str) == Some("--into") {
        let path = std::path::PathBuf::from(args.get(1).expect("--into <brisa.db>"));
        let mut db = brisa_core::db::Db::open(&path).expect("Datenbank");
        db.seed(brisa_core::sources::START).expect("Startquellen");
        if let Some(at) = args.iter().position(|a| a == "--opml") {
            let file = args.get(at + 1).expect("--opml <datei>");
            let text = std::fs::read_to_string(file).expect("OPML lesbar");
            let folders = brisa_core::opml::parse(&text).expect("OPML");
            let (new, known) = db.import(&folders).expect("OPML importieren");
            println!("OPML: {new} neu, {known} schon da");
        }
        let fetch = |u: &str, k| fetcher.fetch(u, k);
        let summary = brisa_core::refresh::refresh(
            &mut db,
            &fetch,
            brisa_core::now(),
            &brisa_core::refresh::Plan::ALL,
        )
        .expect("Aktualisieren");
        println!("{summary:?}");
        if args.iter().any(|a| a == "--no-images") {
            return;
        }
        let dir = path.parent().unwrap_or(std::path::Path::new("."));
        let cache = brisa_core::images::Cache::in_data_dir(dir);
        let started = std::time::Instant::now();
        loop {
            let step = brisa_core::images::step(
                &db,
                &cache,
                &fetch,
                brisa_core::images::Batch::default(),
                brisa_core::now(),
            )
            .expect("Bilder");
            println!("{step:?}");
            if !step.worked() || step.offline {
                break;
            }
        }
        println!("Bilder in {} s", started.elapsed().as_secs());
        return;
    }
    let urls: Vec<(String, String)> = if args.is_empty() {
        brisa_core::sources::START
            .iter()
            .flat_map(|c| {
                c.sources
                    .iter()
                    .map(|(t, u)| (format!("{} / {t}", c.name), u.to_string()))
            })
            .collect()
    } else {
        args.into_iter().map(|u| (String::new(), u)).collect()
    };
    let mut failed = 0;
    for (name, url) in urls {
        let started = std::time::Instant::now();
        let result = fetcher
            .get(&url)
            .and_then(|b| brisa_core::feed::parse(&b, &url).map(|f| (b.len(), f)));
        let ms = started.elapsed().as_millis();
        match result {
            Ok((bytes, feed)) => {
                let newest = feed.items.iter().filter_map(|i| i.published).max();
                println!(
                    "OK   {name} | {url} | {} Einträge, {} KB, {ms} ms, neuester {}",
                    feed.items.len(),
                    bytes / 1024,
                    newest.map(brisa_core::time::date_time).unwrap_or_default()
                );
            }
            Err(e) => {
                failed += 1;
                println!("FAIL {name} | {url} | {e} ({ms} ms)");
            }
        }
    }
    if failed > 0 {
        std::process::exit(1);
    }
}

/// `--github trending | repo <name>… | follow <name>… | fill <db> [name…]`.
fn github(fetcher: &brisa_core::fetch::Fetcher, args: &[String]) {
    use brisa_core::fetch::Kind;
    use brisa_core::github::{self, Level, Period, page, release, trending};
    let fetch = |u: &str, k| fetcher.fetch(u, k);
    let now = brisa_core::now();
    match args.first().map(String::as_str) {
        Some("trending") => {
            for period in Period::ALL {
                let start = std::time::Instant::now();
                match fetch(&trending::url(period), Kind::Github) {
                    Ok(f) => {
                        let list = trending::parse(&String::from_utf8_lossy(&f.body));
                        println!(
                            "{:?}: {} Projekte, {} ms",
                            period,
                            list.len(),
                            start.elapsed().as_millis()
                        );
                        for l in list.iter().take(8) {
                            println!(
                                "  {:<40} ★{:>7} +{:<6} {:<12} {}",
                                l.name,
                                github::short_count(l.stars),
                                github::short_count(l.gained),
                                l.language.as_deref().unwrap_or("-"),
                                l.description.chars().take(60).collect::<String>()
                            );
                        }
                    }
                    Err(e) => println!("{period:?}: FEHLER {e}"),
                }
            }
        }
        Some("repo") => {
            for name in &args[1..] {
                match fetch(&github::repo_url(name), Kind::Github) {
                    Ok(f) => match page::parse(&String::from_utf8_lossy(&f.body), name) {
                        Some(about) => {
                            println!(
                                "{name}: ★{} {:?} {:?}",
                                about.stars, about.license, about.website
                            );
                            println!("  {}", about.description);
                            for (url, kind) in &about.pictures {
                                println!("  Bild {kind:?}: {url}");
                            }
                        }
                        None => println!("{name}: Seite nicht lesbar"),
                    },
                    Err(e) => println!("{name}: FEHLER {e}"),
                }
                let feed = fetch(
                    &format!("https://github.com/{name}/releases.atom"),
                    Kind::Github,
                )
                .and_then(|f| release::from_feed(&f.body, name));
                match feed {
                    Ok(releases) => match release::latest_stable(&releases) {
                        Some(latest) => {
                            let names =
                                fetch(&release::assets_url(name, &latest.tag), Kind::Github)
                                    .map(|f| {
                                        release::asset_names(&String::from_utf8_lossy(&f.body))
                                    })
                                    .unwrap_or_default();
                            println!(
                                "  Version {} ({:?}), {} Downloads, {:?}",
                                latest.tag,
                                latest.kind,
                                names.len(),
                                release::platforms(&names)
                            );
                        }
                        None => println!("  keine fertige Version"),
                    },
                    Err(e) => println!("  Versionen: FEHLER {e}"),
                }
            }
        }
        Some("follow") => {
            for name in &args[1..] {
                let feed = fetch(
                    &format!("https://github.com/{name}/releases.atom"),
                    Kind::Github,
                )
                .and_then(|f| release::from_feed(&f.body, name));
                match feed {
                    Ok(releases) => {
                        println!("{name}: {} Versionen", releases.len());
                        for r in &releases {
                            let verdicts: Vec<String> = Level::ALL
                                .iter()
                                .map(|l| format!("{}={:?}", l.key(), release::judge(*l, r.kind)))
                                .collect();
                            println!(
                                "  {:<40} {:<8} {} {}",
                                r.tag,
                                r.kind.key(),
                                brisa_core::time::clock(r.published),
                                verdicts.join(" ")
                            );
                        }
                    }
                    Err(e) => println!("{name}: FEHLER {e}"),
                }
            }
        }
        Some("fill") => {
            let path = std::path::PathBuf::from(args.get(1).expect("fill <brisa.db>"));
            let mut db = brisa_core::db::Db::open(&path).expect("Datenbank");
            // `--browse`: also the searches of „Stöbern“ (paced, ~2 min),
            // `--save <owner/name>`: also colored red.
            let mut browse = false;
            let mut save = false;
            for name in &args[2..] {
                match name.as_str() {
                    "--browse" => browse = true,
                    "--save" => save = true,
                    _ if save => {
                        db.set_color(
                            &brisa_core::marks::Item::Repo(name.into()),
                            brisa_core::marks::Color::Red,
                            true,
                            now,
                        )
                        .expect("markieren");
                        save = false;
                    }
                    _ => db.gh_follow(name, Level::Important, now).expect("folgen"),
                }
            }
            if browse {
                let start = std::time::Instant::now();
                loop {
                    let r = github::work::browse_step(
                        &mut db,
                        &fetch,
                        brisa_core::now(),
                        None,
                        github::browse::SEARCH_GAP,
                    )
                    .expect("Stöbern");
                    if r.changed {
                        println!(
                            "Stöbern: {} Projekte",
                            db.gh_browse_list().expect("Liste").len()
                        );
                    }
                    if !r.more || r.search_paused_until.is_some() || r.offline {
                        println!("Stöbern fertig in {} s: {r:?}", start.elapsed().as_secs());
                        break;
                    }
                    if let Some(at) = r.wait_until {
                        let wait = (at - brisa_core::now()).max(0) as u64;
                        std::thread::sleep(std::time::Duration::from_secs(wait));
                    }
                }
            }
            for period in Period::ALL {
                let report =
                    github::work::refresh_list(&mut db, &fetch, period, now, true).expect("Liste");
                println!("Liste {period:?}: {report:?}");
            }
            let dir = path.parent().unwrap_or(std::path::Path::new("."));
            let cache = brisa_core::images::Cache::in_data_dir(dir);
            for round in 0..400 {
                let report = github::work::step(&mut db, &fetch, &cache, brisa_core::now())
                    .expect("Details");
                println!("Runde {round}: {report:?}");
                if !report.more || report.paused_until.is_some() || report.offline {
                    break;
                }
            }
            let report = github::work::follow_step(&mut db, &fetch, now).expect("Folgen");
            println!("Folgen: {report:?}");
        }
        Some("browse") => browse(&fetch, now, &args[1..]),
        _ => eprintln!(
            "--github trending | browse [thema…] | repo <owner/name>… | follow <owner/name>… | fill <brisa.db> [--browse] [--save <owner/name>] [owner/name…]"
        ),
    }
}

/// `--github browse [topic…]`: the searches of „Stöbern“ (all of
/// [`brisa_core::github::browse::QUERIES`], or the topics named), paced
/// like the app (one every `SEARCH_GAP` seconds); then per area how many
/// different projects, examples, and how long it took.
fn browse(
    fetch: &dyn Fn(&str, brisa_core::fetch::Kind) -> Result<brisa_core::fetch::Fetched, String>,
    now: i64,
    topics: &[String],
) {
    use brisa_core::fetch::Kind;
    use brisa_core::github::browse::{self, Area};
    use std::collections::{BTreeMap, HashMap, HashSet};
    let queries: Vec<(Option<Area>, String)> = if topics.is_empty() {
        browse::QUERIES
            .iter()
            .map(|(a, t)| (Some(*a), t.to_string()))
            .collect()
    } else {
        topics.iter().map(|t| (None, t.clone())).collect()
    };
    let start = std::time::Instant::now();
    type Entry = (Area, u64, String, String);
    let mut seen: HashMap<String, Entry> = HashMap::new();
    let mut unclear: HashSet<String> = HashSet::new();
    for (i, (area, topic)) in queries.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_secs(browse::SEARCH_GAP as u64));
        }
        let asked = std::time::Instant::now();
        match fetch(&browse::url(topic, now), Kind::Github).and_then(|f| browse::parse(&f.body)) {
            Ok(found) => {
                let mut new = 0;
                for f in &found {
                    let code = browse::area_of(&f.topics, &f.listed.description, &f.listed.name);
                    if code.is_none() {
                        unclear.insert(f.listed.name.clone());
                    }
                    let Some(a) = code.or(*area) else { continue };
                    if seen
                        .insert(
                            f.listed.name.clone(),
                            (
                                a,
                                f.listed.stars,
                                f.listed.description.chars().take(70).collect(),
                                f.topics.join(","),
                            ),
                        )
                        .is_none()
                    {
                        new += 1;
                    }
                }
                println!(
                    "{:<20} {:>3} Treffer, {:>3} neu, {} ms",
                    topic,
                    found.len(),
                    new,
                    asked.elapsed().as_millis()
                );
            }
            Err(e) => println!("{topic:<20} FEHLER {e}"),
        }
    }
    let mut by_area: BTreeMap<Area, Vec<(&String, &Entry)>> = BTreeMap::new();
    for (name, entry) in &seen {
        by_area.entry(entry.0).or_default().push((name, entry));
    }
    println!(
        "\n{} verschiedene Projekte in {} s, {} ohne Bereich aus dem Code (Hinweis der Suche genommen)",
        seen.len(),
        start.elapsed().as_secs(),
        unclear.len()
    );
    for (area, mut list) in by_area {
        list.sort_by_key(|a| std::cmp::Reverse(a.1.1));
        println!("\n{} – {} Projekte", area.label(), list.len());
        for (name, (_, stars, description, topics)) in list.iter().take(6) {
            println!(
                "  {:<40} ★{:>6}  {}  [{}]",
                name,
                brisa_core::github::short_count(*stars),
                description,
                topics.chars().take(60).collect::<String>()
            );
        }
    }
}
