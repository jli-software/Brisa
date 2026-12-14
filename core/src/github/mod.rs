//! GitHub (stage 24): discover popular projects and follow the ones that
//! matter, seeing only their important versions.
//!
//! Everything here is GUI-free and works on text Brisa fetched before:
//!
//! - [`trending`]: github.com/trending (today, this week, this month). It
//!   has no API; when the page breaks, [`search`] stands in quietly with
//!   the projects created this week.
//! - [`page`]: a project's page – description, topics, licence and its
//!   **picture**: the project's own social preview, else the first real
//!   picture of its README, else the owner's avatar (never GitHub's text
//!   card: a wall of text cards is no fun to scroll through).
//! - [`release`]: version numbers ([`release::level`]), which versions a
//!   follower sees ([`release::judge`]), series of versions
//!   ([`release::series`]) and platforms from download names
//!   ([`release::platforms`]).
//! - [`rate`]: how often Brisa asks, and how long it waits after GitHub
//!   said „too many“.
//!
//! None of it uses GitHub's API quota except the search fallback: pages,
//! release feeds (`releases.atom`, conditional) and download lists are
//! plain pages. GitHub text (descriptions, READMEs, release notes) is
//! untrusted: only ever text, never rendered; links only to github.com.

pub mod ai;
pub mod browse;
pub mod page;
pub mod rate;
pub mod release;
pub mod search;
pub mod store;
pub mod trending;
pub mod work;

#[cfg(test)]
mod browse_tests;
#[cfg(test)]
mod tests;

/// A time span of github.com/trending.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Period {
    Today,
    #[default]
    Week,
    Month,
}

impl Period {
    pub const ALL: [Period; 3] = [Period::Today, Period::Week, Period::Month];

    /// The name in the database and the settings (`since=` of the page).
    pub fn key(self) -> &'static str {
        match self {
            Period::Today => "daily",
            Period::Week => "weekly",
            Period::Month => "monthly",
        }
    }

    pub fn from_key(key: &str) -> Option<Period> {
        Period::ALL.into_iter().find(|p| p.key() == key.trim())
    }

    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Period::Today => crate::t!("github.period.today"),
            Period::Week => crate::t!("github.period.week"),
            Period::Month => crate::t!("github.period.month"),
        }
    }
}

/// Where a program runs, read from the names of its downloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Platform {
    Windows,
    Mac,
    Linux,
    Android,
    Ios,
    /// Downloads, but none of the above (a plugin, a firmware, a jar).
    Other,
}

impl Platform {
    pub const ALL: [Platform; 6] = [
        Platform::Windows,
        Platform::Mac,
        Platform::Linux,
        Platform::Android,
        Platform::Ios,
        Platform::Other,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Platform::Windows => "windows",
            Platform::Mac => "mac",
            Platform::Linux => "linux",
            Platform::Android => "android",
            Platform::Ios => "ios",
            Platform::Other => "other",
        }
    }

    pub fn from_key(key: &str) -> Option<Platform> {
        Platform::ALL.into_iter().find(|p| p.key() == key.trim())
    }

    /// Name for the interface (brand names stay).
    pub fn label(self) -> &'static str {
        match self {
            Platform::Windows => "Windows",
            Platform::Mac => "Mac",
            Platform::Linux => "Linux",
            Platform::Android => "Android",
            Platform::Ios => "iOS",
            Platform::Other => crate::t!("github.platform.other"),
        }
    }

    /// `windows,mac` → the platforms, unknown names left out.
    pub fn parse_list(stored: &str) -> Vec<Platform> {
        let mut out: Vec<Platform> = stored.split(',').filter_map(Platform::from_key).collect();
        out.sort();
        out.dedup();
        out
    }

    pub fn join(platforms: &[Platform]) -> String {
        platforms
            .iter()
            .map(|p| p.key())
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// Which versions of a followed project the user sees.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Level {
    /// Every finished version (no previews).
    All,
    /// Major versions, and minor or unclear ones the AI finds worth
    /// knowing (significance ≥ 2). No patches.
    #[default]
    Important,
    /// Major versions, and others only if the AI rates them 3.
    Major,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::All, Level::Important, Level::Major];

    /// The name in the database and in `quellen.toml`.
    pub fn key(self) -> &'static str {
        match self {
            Level::All => "all",
            Level::Important => "important",
            Level::Major => "major",
        }
    }

    pub fn from_key(key: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|l| l.key() == key.trim())
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::All => crate::t!("github.level.all"),
            Level::Important => crate::t!("github.level.important"),
            Level::Major => crate::t!("github.level.major"),
        }
    }
}

/// A project in a list (trending or search), before its page was read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listed {
    /// `owner/name`.
    pub name: String,
    pub description: String,
    pub language: Option<String>,
    pub stars: u64,
    pub forks: u64,
    /// Stars gained in the period (trending); 0 from the search.
    pub gained: u64,
}

/// Where a project's picture comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PictureKind {
    /// The social preview the project uploaded itself.
    Own,
    /// The first real picture of its README (banner, screenshot, logo).
    Readme,
    /// The owner's avatar: for organisations mostly the logo.
    Avatar,
}

impl PictureKind {
    pub fn key(self) -> &'static str {
        match self {
            PictureKind::Own => "own",
            PictureKind::Readme => "readme",
            PictureKind::Avatar => "avatar",
        }
    }

    pub fn from_key(key: &str) -> Option<PictureKind> {
        [PictureKind::Own, PictureKind::Readme, PictureKind::Avatar]
            .into_iter()
            .find(|k| k.key() == key)
    }
}

/// How a picture sits on its tile ([`fit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fit {
    /// A wide picture (banner, screenshot): fills the tile.
    Cover,
    /// A logo or a long word mark: whole, on a calm plate.
    Contain,
    /// Like `Contain`, but a light logo made for dark backgrounds: on a
    /// dark plate.
    ContainDark,
}

impl Fit {
    pub fn key(self) -> &'static str {
        match self {
            Fit::Cover => "cover",
            Fit::Contain => "contain",
            Fit::ContainDark => "contain_dark",
        }
    }

    pub fn from_key(key: &str) -> Option<Fit> {
        [Fit::Cover, Fit::Contain, Fit::ContainDark]
            .into_iter()
            .find(|f| f.key() == key)
    }
}

/// How a picture should sit on a tile of 2:1, or `None` if it is no
/// picture worth showing (one colour, nearly empty).
///
/// - Wide (between 1.3:1 and 2.7:1) and at least 400 px wide: it fills
///   the tile ([`Fit::Cover`]).
/// - Anything else (square logos, long word marks): whole, on a plate –
///   a word mark cut off at both ends says nothing.
/// - A logo with transparency that is light almost everywhere it is drawn
///   was made for dark pages: on a dark plate.
pub fn fit(image: &image::DynamicImage) -> Option<Fit> {
    let small = image.thumbnail(64, 64).to_rgba8();
    let mut drawn = 0u32;
    let mut transparent = 0u32;
    let mut sum = 0f64;
    let mut sum_sq = 0f64;
    let mut light = 0u32;
    // Solid pixels only for „light“: shrinking blends a white logo's
    // edges with the transparent black around it.
    let mut solid = 0u32;
    for p in small.pixels() {
        let [r, g, b, a] = p.0;
        if a < 32 {
            transparent += 1;
            continue;
        }
        drawn += 1;
        let l = (0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64) / 255.0;
        sum += l;
        sum_sq += l * l;
        if a >= 224 {
            solid += 1;
            if l > 0.8 {
                light += 1;
            }
        }
    }
    let total = small.width() * small.height();
    if total == 0 || drawn * 50 < total {
        return None;
    }
    let mean = sum / drawn as f64;
    let spread = (sum_sq / drawn as f64 - mean * mean).max(0.0).sqrt();
    // One colour all over says nothing; one colour on transparency is a
    // shape (a logo in white).
    let shaped = transparent * 10 > total;
    if spread < 0.02 && !shaped {
        return None;
    }
    let (w, h) = (image.width() as f64, image.height() as f64);
    let ratio = w / h.max(1.0);
    if shaped && solid > 0 && light * 10 >= solid * 7 {
        return Some(Fit::ContainDark);
    }
    if (1.3..=2.7).contains(&ratio) && w >= 400.0 {
        Some(Fit::Cover)
    } else {
        Some(Fit::Contain)
    }
}

/// `owner/name` of a GitHub project address (`https://github.com/o/n`,
/// with or without `.git`, a trailing path or `www.`), or `None`.
pub fn repo_of(address: &str) -> Option<String> {
    let trimmed = address.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = rest.strip_prefix("github.com/")?;
    let mut parts = rest.split(['/', '?', '#']);
    let owner = parts.next()?.trim();
    let name = parts.next()?.trim().trim_end_matches(".git");
    if !valid_part(owner) || !valid_part(name) {
        return None;
    }
    const NOT_OWNERS: &[&str] = &[
        "trending",
        "topics",
        "collections",
        "explore",
        "settings",
        "orgs",
        "marketplace",
        "sponsors",
        "features",
        "login",
        "search",
        "notifications",
        "apps",
        "users",
    ];
    if NOT_OWNERS.contains(&owner.to_ascii_lowercase().as_str()) {
        return None;
    }
    Some(format!("{owner}/{name}"))
}

/// Letters, digits, `-`, `_` and `.` (GitHub's rule for owners and names).
/// `owner/name` if it is one (foreign data: the sync folder), else `None`.
pub fn valid_name(name: &str) -> Option<String> {
    let name = name.trim();
    let (owner, repo) = name.split_once('/')?;
    repo_of(&format!("https://github.com/{owner}/{repo}"))
        .filter(|r| r == name.trim_end_matches(".git"))
}

fn valid_part(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 100
        && part != "."
        && part != ".."
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Adult content by its name, description or topics: never on the wall
/// (its README pictures would come along). GitHub marks nothing, so
/// words decide.
pub fn adult(text: &str) -> bool {
    let lower = text.to_lowercase();
    const PARTS: &[&str] = &[
        "nsfw", "hentai", "porn", "onlyfans", "erotic", "18+", "成人", "色情", "エロ", "里番",
    ];
    const WORDS: &[&str] = &["xxx", "r18", "adult", "sex", "nude", "nudes"];
    PARTS.iter().any(|p| lower.contains(p))
        || lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| WORDS.contains(&w))
}

/// An address Brisa opens as a GitHub link: https on github.com only.
pub fn is_github_link(link: &str) -> bool {
    url::Url::parse(link).is_ok_and(|u| {
        u.scheme() == "https" && u.host_str() == Some("github.com") && u.port().is_none()
    })
}

/// The project's page.
pub fn repo_url(name: &str) -> String {
    format!("https://github.com/{name}")
}

/// `61400` → „61.4k“, `158000` → „158k“, `960` → „960“.
pub fn short_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=99_999 => {
            let tenths = (n + 50) / 100;
            if tenths.is_multiple_of(10) {
                format!("{}k", tenths / 10)
            } else {
                format!("{}.{}k", tenths / 10, tenths % 10)
            }
        }
        100_000..=999_999 => format!("{}k", (n + 500) / 1_000),
        _ => {
            let tenths = (n + 50_000) / 100_000;
            if tenths.is_multiple_of(10) {
                format!("{}M", tenths / 10)
            } else {
                format!("{}.{}M", tenths / 10, tenths % 10)
            }
        }
    }
}
