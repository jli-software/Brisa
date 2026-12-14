//! The code's grade of an entry, before any AI: words that mean
//! „something to do“, a date in the future, the kind of version. What
//! stays unclear (`None`) goes to the AI ([`super::ai`]).

use super::{Entry, Format, Grade};
use crate::github::release::{self, Kind};

/// Words that mean the user must do something.
const BREAKING: &[&str] = &[
    "breaking",
    "deprecat",
    "removed",
    "removal",
    "removes ",
    "remove support",
    "sunset",
    "shutdown",
    "shut down",
    "shutting down",
    "retire",
    "discontinu",
    "end of life",
    "end-of-life",
    "will no longer",
    "no longer supported",
    "no longer available",
    "will stop",
    "will be turned off",
    "migrate before",
    "price increase",
];

/// Words of a small change (in the title or the kind).
const MINOR: &[&str] = &[
    "fix",
    "fixes",
    "fixed",
    "bugfix",
    "bug fix",
    "typo",
    "patch",
    "docs",
    "documentation",
];

/// Words of something new.
const NEW: &[&str] = &[
    "feature",
    "now available",
    "generally available",
    "launch",
    "introduc",
    "new ",
    "released",
    "release of",
    "available in",
    "now supports",
    "now support",
    "support for",
    "added",
    "adds ",
    "announcing",
    "beta",
    "preview",
    "upgrade",
];

/// Is `word` in `text` (lower case) at the start of a word?
fn has(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(i, _)| {
        text[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
    })
}

/// The version kind of a title that is (mostly) a version: `v2.1.347`,
/// `Claude Code v2.1.347`, `Codex CLI Release: 0.177.4`.
fn version_kind(title: &str) -> Option<Kind> {
    let words = title.split_whitespace().count();
    let numbers = release::numbers(title)?;
    (words <= 5 && !numbers.is_empty()).then(|| release::level(title, false))
}

/// The code's grade; `None`: unclear (the AI decides). `now`: a date in
/// the text after it is a change still to come.
pub fn by_code(entry: &Entry, format: Format, now: i64) -> Option<Grade> {
    if entry.due.is_some() {
        return Some(Grade::Breaking);
    }
    let title = entry.title.to_lowercase();
    let all = format!(
        "{title}\n{}\n{}",
        entry.tags.to_lowercase(),
        entry.text.to_lowercase()
    );
    if format == Format::Releases {
        match release::level(&entry.title, false) {
            Kind::Major => return Some(Grade::Breaking),
            Kind::Minor => return Some(Grade::New),
            Kind::Patch => return Some(Grade::Minor),
            Kind::Pre | Kind::Noise | Kind::Unclear => {}
        }
    }
    if BREAKING.iter().any(|w| has(&all, w)) {
        return Some(Grade::Breaking);
    }
    // A change that takes effect later („Starting January 12, 2027 …“).
    let tomorrow = now + 86_400;
    if super::parse::dates_in(&entry.text)
        .into_iter()
        .any(|d| super::noon(d) > tomorrow)
    {
        return Some(Grade::Breaking);
    }
    if let Some(kind) = version_kind(&entry.title) {
        match kind {
            Kind::Major => return Some(Grade::Breaking),
            Kind::Minor => return Some(Grade::New),
            Kind::Patch => return Some(Grade::Minor),
            Kind::Pre | Kind::Noise | Kind::Unclear => {}
        }
    }
    let kind = entry.tags.split(" · ").next().unwrap_or("").to_lowercase();
    if kind == "fix" || MINOR.iter().any(|w| has(&title, w)) {
        return Some(Grade::Minor);
    }
    if kind == "feature" || NEW.iter().any(|w| has(&all, w)) {
        return Some(Grade::New);
    }
    None
}
