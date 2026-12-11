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

fn main() {
    let fetcher = brisa_core::fetch::Fetcher::new().expect("HTTP-Client");
    let args: Vec<String> = std::env::args().skip(1).collect();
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
