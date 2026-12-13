//! github.com/trending: the projects that gained the most stars today,
//! this week or this month. There is no API for it, so Brisa reads the
//! page: one `<article class="Box-row">` per project. When GitHub changes
//! the page and nothing can be read, [`parse`] returns an empty list and
//! the caller falls back to [`super::search`].

use std::sync::OnceLock;

use regex::Regex;

use super::{Listed, Period};

/// The page of `period`.
pub fn url(period: Period) -> String {
    format!("https://github.com/trending?since={}", period.key())
}

/// The projects on a trending page, in its order (at most 50).
pub fn parse(page: &str) -> Vec<Listed> {
    static NAME: OnceLock<Regex> = OnceLock::new();
    static DESCRIPTION: OnceLock<Regex> = OnceLock::new();
    static LANGUAGE: OnceLock<Regex> = OnceLock::new();
    static COUNT: OnceLock<Regex> = OnceLock::new();
    static GAINED: OnceLock<Regex> = OnceLock::new();
    let name = NAME.get_or_init(|| {
        Regex::new(r#"(?s)<h[12][^>]*>.*?<a\b[^>]*?\shref="/([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+)""#)
            .expect("valid pattern")
    });
    let description = DESCRIPTION.get_or_init(|| {
        Regex::new(r#"(?s)<p\b[^>]*class="[^"]*col-9[^"]*"[^>]*>(.*?)</p>"#).expect("valid pattern")
    });
    let language = LANGUAGE.get_or_init(|| {
        Regex::new(r#"itemprop="programmingLanguage"[^>]*>([^<]+)<"#).expect("valid pattern")
    });
    let count = COUNT.get_or_init(|| {
        Regex::new(
            r#"(?s)href="/[^"]+/(stargazers|forks)"[^>]*>(?:\s*<svg.*?</svg>)?\s*([\d,]+)\s*</a>"#,
        )
        .expect("valid pattern")
    });
    let gained = GAINED.get_or_init(|| {
        Regex::new(r"([\d,]+)\s+stars?\s+(?:today|this\s+week|this\s+month)")
            .expect("valid pattern")
    });
    let mut out: Vec<Listed> = Vec::new();
    for block in page.split("<article").skip(1) {
        let block = block.split("</article>").next().unwrap_or(block);
        if !block.contains("Box-row") {
            continue;
        }
        let Some(full) = name.captures(block).and_then(|c| c.get(1)) else {
            continue;
        };
        let full = full.as_str().to_string();
        if out.iter().any(|l| l.name.eq_ignore_ascii_case(&full)) {
            continue;
        }
        let mut listed = Listed {
            name: full,
            ..Listed::default()
        };
        if let Some(d) = description.captures(block).and_then(|c| c.get(1)) {
            listed.description = crate::html::to_line(d.as_str());
        }
        if let Some(l) = language.captures(block).and_then(|c| c.get(1)) {
            let l = crate::html::to_line(l.as_str());
            listed.language = Some(l).filter(|l| !l.is_empty());
        }
        for c in count.captures_iter(block) {
            let n = number(&c[2]);
            match &c[1] {
                "stargazers" => listed.stars = n,
                _ => listed.forks = n,
            }
        }
        if let Some(g) = gained.captures(block) {
            listed.gained = number(&g[1]);
        }
        if super::adult(&format!("{} {}", listed.name, listed.description)) {
            continue;
        }
        out.push(listed);
        if out.len() >= 50 {
            break;
        }
    }
    out
}

/// `18,602` → 18602.
pub(crate) fn number(text: &str) -> u64 {
    text.chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}
