//! Versions of a project: what kind of version a tag is, which ones a
//! follower sees, series of many versions in a row, and the platforms its
//! downloads are for.
//!
//! A release feed (`releases.atom`) is noisy (live checks 12./13.12.2026):
//! Zed has `nightly`, `v1.33.0-pre`, `collab-staging` and
//! `collab-production` between its weekly `v1.32.0`; OpenClaw publishes a
//! calendar version almost daily (`v2026.12.10`) plus `-beta.N` and
//! `release-publish/<hash>`; Hermes has `rc.2-v1.0.4`,
//! `canary.<time>-v1.0.3`, `abandoned-rc.1-v1.0.4`. The code sorts all of
//! that out before anything goes to the AI: previews and tags without a
//! version never show, patches only at [`Level::All`].

use std::sync::OnceLock;

use regex::Regex;

use super::{Level, Platform};

/// What a version is, from its tag alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A preview: beta, rc, canary, nightly, pre, …
    Pre,
    /// No version number: a deployment or bot tag (`collab-production`).
    Noise,
    /// `2.0.0`, `v3`, `v1.0`.
    Major,
    /// `1.32.0`, `0.4.0`, `1.4`.
    Minor,
    /// `1.0.3`, `0.13.2`, `1.1.07`.
    Patch,
    /// Calendar versions (`2026.12.10`, `24.04`): the number says nothing
    /// about how much changed.
    Unclear,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::Pre => "pre",
            Kind::Noise => "noise",
            Kind::Major => "major",
            Kind::Minor => "minor",
            Kind::Patch => "patch",
            Kind::Unclear => "unclear",
        }
    }

    pub fn from_key(key: &str) -> Option<Kind> {
        [
            Kind::Pre,
            Kind::Noise,
            Kind::Major,
            Kind::Minor,
            Kind::Patch,
            Kind::Unclear,
        ]
        .into_iter()
        .find(|k| k.key() == key)
    }
}

/// Words that make a tag a preview: runs of letters, so digits around
/// them do not hide them (`rc1`, `beta.2`, `0.8.6rc2`).
const PRE: &[&str] = &[
    "pre",
    "preview",
    "rc",
    "beta",
    "alpha",
    "canary",
    "nightly",
    "dev",
    "snapshot",
    "insider",
    "insiders",
    "experimental",
    "test",
    "testing",
    "staging",
    "abandoned",
    "waived",
    "draft",
    "unstable",
];

/// The version numbers in a tag (`v1.32.0` → `[1, 32, 0]`), `None` if it
/// has none with at least two parts (or one after a `v`: `v3`).
pub fn numbers(tag: &str) -> Option<Vec<u64>> {
    static VERSION: OnceLock<Regex> = OnceLock::new();
    static SINGLE: OnceLock<Regex> = OnceLock::new();
    let version = VERSION.get_or_init(|| Regex::new(r"\d+(?:\.\d+)+").expect("valid pattern"));
    let single = SINGLE.get_or_init(|| {
        Regex::new(r"(?i)(?:^|[^a-z0-9])v(\d+)(?:$|[^0-9.])").expect("valid pattern")
    });
    if let Some(m) = version.find(tag) {
        let parts: Option<Vec<u64>> = m.as_str().split('.').map(|p| p.parse().ok()).collect();
        return parts.filter(|p| p.len() <= 5);
    }
    single
        .captures(tag)
        .and_then(|c| c[1].parse().ok())
        .map(|n| vec![n])
}

/// Is `tag` a preview? `prerelease`: GitHub marks it as one.
fn is_pre(tag: &str) -> bool {
    tag.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|word| PRE.contains(&word))
}

/// What kind of version `tag` is. `prerelease`: GitHub marks it as one
/// (the API knows, the feed does not).
pub fn level(tag: &str, prerelease: bool) -> Kind {
    if prerelease || is_pre(tag) {
        return Kind::Pre;
    }
    let Some(parts) = numbers(tag) else {
        return Kind::Noise;
    };
    // Calendar versions: a year in front (`2026.12.10`), or a two-digit
    // year and a month (`24.04`, `25.1.0`).
    let first = parts[0];
    let calendar = first >= 1000
        || ((20..=40).contains(&first) && parts.len() >= 2 && (1..=12).contains(&parts[1]));
    if calendar {
        return Kind::Unclear;
    }
    let rest_zero = |from: usize| parts.iter().skip(from).all(|p| *p == 0);
    match parts.as_slice() {
        [major] if *major > 0 => Kind::Major,
        [_] => Kind::Patch,
        [major, _, ..] if *major > 0 && rest_zero(1) => Kind::Major,
        [_, minor, ..] if *minor > 0 && rest_zero(2) => Kind::Minor,
        [0, 0, ..] if rest_zero(2) => Kind::Minor,
        _ => Kind::Patch,
    }
}

/// What the code decides about a version before the AI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Show,
    Hide,
    /// The AI's significance decides ([`shown`]).
    AskAi,
}

/// The code's part: previews and tags without a version never, majors
/// always; the rest goes to the AI unless the user sees everything –
/// patches only at [`Level::Important`] (some projects put a month of
/// work into a patch: Hermes 1.0.3 rolled up 372 changes).
pub fn judge(level: Level, kind: Kind) -> Verdict {
    match (level, kind) {
        (_, Kind::Pre | Kind::Noise) => Verdict::Hide,
        (Level::All, _) => Verdict::Show,
        (_, Kind::Major) => Verdict::Show,
        (Level::Major, Kind::Patch) => Verdict::Hide,
        (_, Kind::Patch | Kind::Minor | Kind::Unclear) => Verdict::AskAi,
    }
}

/// Does the follower see this version? `significance`: the AI's 1–3,
/// `None` while it has none (no AI, not asked yet, failed): then a minor
/// version shows at [`Level::Important`] and a calendar version too –
/// rather one too many than a big one missed –, a patch not; at
/// [`Level::Major`] none of them.
pub fn shown(level: Level, kind: Kind, significance: Option<u8>) -> bool {
    match judge(level, kind) {
        Verdict::Show => true,
        Verdict::Hide => false,
        Verdict::AskAi => match (level, significance) {
            (Level::Major, Some(s)) => s >= 3,
            (Level::Major, None) => false,
            (_, Some(s)) => s >= 2,
            (_, None) => kind != Kind::Patch,
        },
    }
}

/// The release text as one plain line for a tile ([`gist_lines`]).
pub fn gist(body: &str) -> String {
    let mut out = String::new();
    for line in gist_lines(body) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&line);
        if out.chars().count() > 600 {
            break;
        }
    }
    out
}

/// The readable lines of a release text: headings, count lines
/// („12 commits · 9 pull requests“), dates, addresses, checksums and list
/// marks left out; a line with little left after that goes too.
pub fn gist_lines(body: &str) -> Vec<String> {
    static LINK: OnceLock<Regex> = OnceLock::new();
    static ODD: OnceLock<Regex> = OnceLock::new();
    let link = LINK.get_or_init(|| {
        Regex::new(r"\(?https?://[^\s)]*\)?|@[A-Za-z0-9-]+").expect("valid pattern")
    });
    // Checksums, commit ids, long tokens.
    let odd = ODD.get_or_init(|| Regex::new(r"\S{32,}").expect("valid pattern"));
    let text = crate::html::to_text(body);
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let lower = line.to_lowercase();
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with("---")
            || (lower.contains("commits") && line.contains('·'))
            || lower.starts_with("release date")
            || lower.starts_with("full changelog")
            || lower.starts_with("what's changed")
            || lower.starts_with("thanks")
        {
            continue;
        }
        let line = line
            .trim_start_matches(['>', '•', '-', '*', ' '])
            .replace("**", "")
            .replace("`", "");
        let words = line.split_whitespace().count();
        let line = link.replace_all(&line, "");
        let line = odd.replace_all(&line, "");
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        let kept = line.split_whitespace().count();
        // Mostly addresses or ids: nothing to read.
        // An address taken away left a label without its thing:
        // „full release CI report:“.
        if kept == 0 || (kept < words && (kept < 3 || kept * 2 < words || line.ends_with(':'))) {
            continue;
        }
        out.push(line);
        if out.len() >= 40 {
            break;
        }
    }
    out
}

/// A version as Brisa keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    /// The release's name (often the tag, sometimes a title).
    pub title: String,
    /// `https://github.com/<repo>/releases/tag/<tag>`.
    pub link: String,
    /// The release notes as text.
    pub body: String,
    pub published: i64,
    /// The first picture in the release notes.
    pub image: Option<String>,
    pub kind: Kind,
}

/// The tag of a release link (`…/releases/tag/v1.32.0` → `v1.32.0`;
/// tags may hold `/`).
pub fn tag_of(link: &str) -> Option<String> {
    let (_, tag) = link.split_once("/releases/tag/")?;
    let tag = tag.split(['?', '#']).next().unwrap_or(tag);
    let tag = url::form_urlencoded::parse(format!("t={tag}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| tag.to_string());
    Some(tag.trim().to_string()).filter(|t| !t.is_empty() && t.len() <= 200)
}

/// The versions in a release feed, newest first. Entries without a
/// release link of `name` are left out.
pub fn from_feed(bytes: &[u8], name: &str) -> Result<Vec<Release>, String> {
    let url = format!("https://github.com/{name}/releases.atom");
    let parsed = crate::feed::parse(bytes, &url)?;
    let prefix = format!(
        "https://github.com/{}/releases/tag/",
        name.to_ascii_lowercase()
    );
    let mut out: Vec<Release> = parsed
        .items
        .into_iter()
        .filter_map(|item| {
            let link = item.link?;
            if !link.to_ascii_lowercase().starts_with(&prefix) {
                return None;
            }
            let tag = tag_of(&link)?;
            let kind = level(&tag, false);
            Some(Release {
                title: item.title,
                link,
                body: item.content,
                published: item.published.unwrap_or(0),
                image: item.image.filter(|u| u.starts_with("https://")),
                kind,
                tag,
            })
        })
        .collect();
    out.sort_by_key(|r| std::cmp::Reverse(r.published));
    Ok(out)
}

/// The newest finished version (no preview, no noise), if any.
pub fn latest_stable(releases: &[Release]) -> Option<&Release> {
    releases
        .iter()
        .filter(|r| !matches!(r.kind, Kind::Pre | Kind::Noise))
        .max_by_key(|r| r.published)
}

/// Where the download list of a release lives (GitHub loads it into the
/// release page from there).
pub fn assets_url(name: &str, tag: &str) -> String {
    let tag: String = url::form_urlencoded::byte_serialize(tag.as_bytes()).collect();
    format!("https://github.com/{name}/releases/expanded_assets/{tag}")
}

/// The file names in a download list (`/releases/download/<tag>/<file>`).
pub fn asset_names(html: &str) -> Vec<String> {
    static DOWNLOAD: OnceLock<Regex> = OnceLock::new();
    let download = DOWNLOAD.get_or_init(|| {
        Regex::new(r#"href="/[^"/]+/[^"/]+/releases/download/[^"]*/([^"/]+)""#)
            .expect("valid pattern")
    });
    let mut out: Vec<String> = Vec::new();
    for c in download.captures_iter(html) {
        let name = crate::html::to_line(&c[1]);
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
        if out.len() >= 300 {
            break;
        }
    }
    out
}

/// The platforms downloads are for, from their names (`.exe` → Windows,
/// `.dmg` → Mac, `.AppImage` → Linux, `.apk` → Android, `.ipa` → iOS, or
/// the system in the name). Checksums, signatures and update metadata do
/// not count; downloads for none of them make [`Platform::Other`].
pub fn platforms(names: &[String]) -> Vec<Platform> {
    const SIDECARS: &[&str] = &[
        ".sha256",
        ".sha512",
        ".sha1",
        ".md5",
        ".sig",
        ".asc",
        ".minisig",
        ".pem",
        ".sbom",
        ".spdx",
        ".intoto.jsonl",
        ".txt",
        ".json",
        ".yml",
        ".yaml",
        ".zsync",
        ".blockmap",
        ".sum",
        ".checksums",
        ".cert",
        ".crt",
        ".bundle",
    ];
    let mut out: Vec<Platform> = Vec::new();
    let mut other = false;
    for name in names {
        let lower = name.to_ascii_lowercase();
        if SIDECARS.iter().any(|s| lower.ends_with(s))
            || lower.contains("checksum")
            || lower == "sha256sums"
        {
            continue;
        }
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let has = |w: &[&str]| words.iter().any(|x| w.contains(x));
        let ends = |e: &[&str]| e.iter().any(|x| lower.ends_with(x));
        let mut found = Vec::new();
        if ends(&[
            ".exe",
            ".msi",
            ".msix",
            ".msixbundle",
            ".appx",
            ".appxbundle",
        ]) || has(&[
            "windows", "win", "win32", "win64", "winget", "mingw", "msvc",
        ]) {
            found.push(Platform::Windows);
        }
        if ends(&[".dmg", ".pkg"]) || has(&["darwin", "macos", "mac", "osx", "apple", "universal2"])
        {
            found.push(Platform::Mac);
        }
        if ends(&[
            ".appimage",
            ".deb",
            ".rpm",
            ".flatpak",
            ".flatpakref",
            ".snap",
            ".pkg.tar.zst",
        ]) || has(&["linux", "musl", "gnu", "ubuntu", "debian", "fedora", "arch"])
        {
            found.push(Platform::Linux);
        }
        if ends(&[".apk", ".aab"]) || has(&["android"]) {
            found.push(Platform::Android);
        }
        if ends(&[".ipa"]) || has(&["ios", "iphone", "ipad"]) {
            found.push(Platform::Ios);
        }
        if found.is_empty() {
            other = true;
        }
        for p in found {
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    if other && out.is_empty() {
        out.push(Platform::Other);
    }
    out.sort();
    out
}

/// Several versions of one project shortly after each other become one
/// tile: groups of indices into `published` (newest first), each version
/// at most `gap` seconds before the newer one next to it.
pub fn series(published: &[i64], gap: i64) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, at) in published.iter().enumerate() {
        match groups.last_mut() {
            Some(group) if published[*group.last().expect("never empty")] - at <= gap => {
                group.push(i)
            }
            _ => groups.push(vec![i]),
        }
    }
    groups
}

/// Versions within this many seconds of each other are one series.
pub const SERIES_GAP: i64 = 7 * 86_400;
