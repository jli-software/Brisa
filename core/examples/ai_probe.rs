//! A real run of the AI against a copy of a database – by hand, never in
//! tests (it costs money and needs the network).
//!
//! ```text
//! $env:ANTHROPIC_API_KEY = "sk-ant-…"
//! cargo run -p brisa-core --example ai_probe -- <brisa.db> [--ping] [--steps N]
//!
//! # DeepSeek mit dem Schlüssel aus DEEPSEEK_API_KEY:
//! cargo run -p brisa-core --example ai_probe -- <brisa.db> --deepseek [--ping]
//!
//! # ChatGPT-Abo über die Anmeldung von Codex (`codex login`), ohne Schlüssel:
//! cargo run -p brisa-core --example ai_probe -- <brisa.db> --codex [--model gpt-6-luna] [--ping]
//! ```
//!
//! With `--codex` the sign-in of the Codex CLI is used (`$CODEX_HOME`, else
//! `~/.codex/auth.json`); Brisa renews it there if it runs out, as Codex
//! does. Tokens are never printed.
//!
//! Without `--ping` it rates the articles of the last 7 days in `brisa.db`
//! (use a copy, or a test database from `probe -- --into`), prints every
//! step and at the end a few results and the cost. The settings
//! (`settings.toml`) come from the folder of the database. The key is read
//! from the environment only and never printed.

use brisa_core::settings::AiProvider;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first().filter(|a| !a.starts_with("--")) else {
        eprintln!(
            "Aufruf: ai_probe <brisa.db> [--deepseek | --codex [--model M]] [--ping] [--steps N]"
        );
        std::process::exit(2);
    };
    let path = std::path::PathBuf::from(path);
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let provider: Box<dyn brisa_core::ai::Provider> = if args.iter().any(|a| a == "--codex") {
        let Some(home) = brisa_core::ai::codex::auth::home() else {
            eprintln!("Kein Codex-Ordner gefunden");
            std::process::exit(2);
        };
        if let Err(problem) = brisa_core::ai::codex::auth::login_state(&home) {
            eprintln!("Codex: {}", problem.describe());
            std::process::exit(2);
        }
        let model = value("--model").unwrap_or(brisa_core::settings::DEFAULT_CODEX_MODEL.into());
        println!("Anbieter: ChatGPT-Abo (Codex), Modell {model}");
        Box::new(brisa_core::ai::codex::Codex::new(home, &model).expect("HTTP-Client"))
    } else {
        let deepseek = args.iter().any(|a| a == "--deepseek");
        let (kind, name) = if deepseek {
            (AiProvider::DeepSeek, "DEEPSEEK_API_KEY")
        } else {
            (AiProvider::Claude, "ANTHROPIC_API_KEY")
        };
        let key = std::env::var(name).unwrap_or_default();
        if let Err(e) = brisa_core::secret::check_key(kind, &key) {
            eprintln!("{name}: {e}");
            std::process::exit(2);
        }
        if deepseek {
            Box::new(brisa_core::ai::deepseek::DeepSeek::new(&key).expect("HTTP-Client"))
        } else {
            Box::new(brisa_core::ai::claude::Claude::new(&key).expect("HTTP-Client"))
        }
    };
    let steps: usize = value("--steps").and_then(|n| n.parse().ok()).unwrap_or(30);
    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    let settings = brisa_core::settings::load(&brisa_core::settings::settings_file(dir))
        .unwrap_or_else(|e| {
            eprintln!("{e} – nehme die Vorgaben");
            Default::default()
        });
    let mut settings = settings;
    settings.ai.set_provider(provider.kind());
    let db = brisa_core::db::Db::open(&path).expect("Datenbank");
    let now = brisa_core::now();
    let started = std::time::Instant::now();
    if args.iter().any(|a| a == "--ping") {
        match brisa_core::ai::work::ping(&db, &*provider, now) {
            Ok(()) => println!("Verbindung OK ({} ms)", started.elapsed().as_millis()),
            Err(e) => {
                println!("Fehler: {}", e.describe());
                std::process::exit(1);
            }
        }
        return;
    }
    let before = brisa_core::ai::work::status(&db, &settings.ai, now).expect("Status");
    println!(
        "Offen: {} · Monat bisher {}",
        before.open,
        brisa_core::ai::francs(before.month_cost_chf)
    );
    for n in 1..=steps {
        let t = std::time::Instant::now();
        let r = brisa_core::ai::work::step(&db, &*provider, &settings.ai, None, brisa_core::now())
            .expect("Schritt");
        println!(
            "Schritt {n}: {} Anfragen, {} gespeichert, {} abgelehnt, {} ms{}",
            r.requests,
            r.saved,
            r.refused,
            t.elapsed().as_millis(),
            r.stop
                .as_ref()
                .map(|s| format!(" – Stopp: {}", s.describe()))
                .unwrap_or_default()
        );
        if !r.more || r.stop.is_some() {
            break;
        }
    }
    let month = db
        .month_usage(&brisa_core::ai::usage_month(provider.kind(), now))
        .expect("Verbrauch");
    println!(
        "\nMonat: {} Anfragen, {} Tokens rein ({} aus dem Cache), {} raus, {}",
        month.requests,
        month.usage.input_tokens + month.usage.cache_read_tokens + month.usage.cache_write_tokens,
        month.usage.cache_read_tokens,
        month.usage.output_tokens,
        brisa_core::ai::francs(month.cost_chf)
    );
    println!("Dauer: {} s\n", started.elapsed().as_secs());
    let mut rows = db
        .articles(brisa_core::db::Filter::All, 3000)
        .expect("Liste");
    brisa_core::ai::arrange(&mut rows, brisa_core::ai::Keep::All, &settings.ai, now);
    for row in rows.iter().take(15) {
        let dot = match row.rating {
            Some(brisa_core::ai::Rating::Critical) => "🔴",
            Some(brisa_core::ai::Rating::Relevant) => "🟡",
            Some(brisa_core::ai::Rating::Info) => "⚪",
            None if row.important => "⭐",
            None => "  ",
        };
        println!("{dot} {}  [{}]", row.title, row.source_title);
        if let Ok(Some(a)) = db.article(row.id) {
            if let Some(reason) = a.reason_de {
                println!("     {reason}");
            }
            if !a.marks.is_empty() {
                let marks: Vec<&str> = a.marks.iter().map(|m| m.label()).collect();
                println!("     [{}]", marks.join(", "));
            }
            if let Some(assessment) = a.assessment_de {
                let label = match a.rating {
                    Some(r) if r.concerns_me() => "Für dich",
                    _ => "Kurz gesagt",
                };
                println!("     {label}: {assessment}");
            }
            if let Some(technical) = a.technical_de {
                println!("     Technisch erklärt: {technical}");
            }
            for term in a.glossary {
                println!("     · {}: {}", term.term, term.text);
            }
            if let Some(reading) = a.reading_de {
                let start: String = reading.chars().take(160).collect();
                println!(
                    "     Lesefassung ({} Zeichen): {}",
                    reading.chars().count(),
                    start.replace('\n', " ⏎ ")
                );
            }
        }
    }
}
