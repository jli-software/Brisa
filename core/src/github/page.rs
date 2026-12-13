//! A project's page on github.com: what it is (description, topics,
//! licence, website, stars) and its picture.
//!
//! The page carries its data as JSON in
//! `<script type="application/json" data-target="react-app.embeddedData">`,
//! the README already rendered to HTML in it (`richText`). The picture,
//! best first:
//!
//! 1. The project's own social preview: `og:image` pointing elsewhere than
//!    GitHub's generated text card (`opengraph.githubassets.com`).
//! 2. The first real picture of the README: no badges (shields.io, CI),
//!    no sponsor or donation buttons, no SVG (Brisa never decodes SVG),
//!    nothing drawn smaller than 100 px.
//! 3. The owner's avatar (organisations: mostly the logo).

use serde_json::Value;

use super::{PictureKind, valid_part};

/// What Brisa takes from a project's page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub description: String,
    pub website: Option<String>,
    pub topics: Vec<String>,
    pub stars: u64,
    pub forks: u64,
    /// SPDX name (`MIT`), else the licence's name; `None`: none named.
    pub license: Option<String>,
    pub avatar: Option<String>,
    /// When the project was created (Unix seconds).
    pub created: Option<i64>,
    pub archived: bool,
    /// Its picture, best first (see the module), with where it came from.
    pub pictures: Vec<(String, PictureKind)>,
}

/// Reads a project page. `name` (`owner/repo`) resolves the README's
/// relative pictures. `None` if the page has none of its data (not a
/// project page, or GitHub changed it).
pub fn parse(page: &str, name: &str) -> Option<About> {
    let data = embedded(page)?;
    let about_data =
        find_key(&data, "sidebarAboutData").or_else(|| find_key(&data, "sidebarAbout"))?;
    let text = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .map(crate::html::to_line)
            .filter(|s| !s.is_empty())
    };
    let mut about = About {
        description: text(about_data, "description").unwrap_or_default(),
        website: text(about_data, "website").and_then(|w| crate::links::safe_link(&w)),
        topics: about_data
            .get("topics")
            .and_then(Value::as_array)
            .map(|ts| {
                ts.iter()
                    .filter_map(|t| t.get("name").and_then(Value::as_str))
                    .filter(|t| {
                        t.len() <= 50 && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    })
                    .take(12)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
        stars: about_data
            .get("stargazerCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        forks: about_data
            .get("forksCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        ..About::default()
    };
    if let Some(repo) = about_data.get("repo") {
        about.license = repo.get("license").and_then(|l| {
            l.get("spdxId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && *s != "NOASSERTION")
                .or_else(|| l.get("name").and_then(Value::as_str))
                .map(crate::html::to_line)
                .filter(|s| !s.is_empty() && s.len() <= 60)
        });
        about.avatar = repo
            .get("ownerAvatarUrl")
            .and_then(Value::as_str)
            .and_then(avatar_url);
        about.archived = repo
            .get("isArchived")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }
    if let Some(layout) = find_key(&data, "codeViewLayoutRoute").and_then(|v| v.get("repo")) {
        about.created = layout
            .get("createdAt")
            .and_then(Value::as_str)
            .and_then(|d| chrono::DateTime::parse_from_rfc3339(d).ok())
            .map(|d| d.timestamp());
    }
    if let Some(own) = own_preview(page) {
        about.pictures.push((own, PictureKind::Own));
    }
    if let Some(readme) = readme_html(&data) {
        for url in readme_pictures(&readme, name).into_iter().take(3) {
            about.pictures.push((url, PictureKind::Readme));
        }
    }
    if let Some(avatar) = about.avatar.clone() {
        about.pictures.push((avatar, PictureKind::Avatar));
    }
    Some(about)
}

/// The JSON of `react-app.embeddedData`.
fn embedded(page: &str) -> Option<Value> {
    const MARK: &str = r#"data-target="react-app.embeddedData">"#;
    let start = page.find(MARK)? + MARK.len();
    let end = page[start..].find("</script>")? + start;
    serde_json::from_str(&page[start..end]).ok()
}

/// The first value under `key`, anywhere in `value` (depth first).
fn find_key<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map
            .get(key)
            .filter(|v| v.is_object())
            .or_else(|| map.values().find_map(|v| find_key(v, key))),
        Value::Array(items) => items.iter().find_map(|v| find_key(v, key)),
        _ => None,
    }
}

/// The rendered README: the overview file of type `readme`.
fn readme_html(data: &Value) -> Option<String> {
    fn walk(value: &Value) -> Option<String> {
        match value {
            Value::Object(map) => {
                let is_readme = map
                    .get("preferredFileType")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t == "readme");
                if is_readme && let Some(html) = map.get("richText").and_then(Value::as_str) {
                    return Some(html.to_string());
                }
                map.values().find_map(walk)
            }
            Value::Array(items) => items.iter().find_map(walk),
            _ => None,
        }
    }
    walk(data)
}

/// `og:image` if the project uploaded its own (not GitHub's text card).
pub fn own_preview(page: &str) -> Option<String> {
    let url = crate::html::preview_image(page)?;
    let url = crate::links::safe_link(&url)?;
    let host = url::Url::parse(&url).ok()?.host_str()?.to_ascii_lowercase();
    (host != "opengraph.githubassets.com" && !host.ends_with(".githubassets.com")).then_some(url)
}

/// The owner's avatar in a size for a tile (400 px instead of 60).
fn avatar_url(url: &str) -> Option<String> {
    let mut parsed = url::Url::parse(url).ok()?;
    if parsed.scheme() != "https" || parsed.host_str() != Some("avatars.githubusercontent.com") {
        return None;
    }
    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| k != "s")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    parsed
        .query_pairs_mut()
        .clear()
        .extend_pairs(pairs)
        .append_pair("s", "400");
    Some(parsed.to_string())
}

/// Real pictures of a rendered README, in order, as absolute https URLs.
pub fn readme_pictures(html: &str, name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for img in crate::html::elements(html, &["img"]) {
        if img.closing {
            continue;
        }
        let Some(src) = img.attr("src") else {
            continue;
        };
        // GitHub proxies outside pictures through camo; the original
        // address says what it is.
        let original = img
            .attr("data-canonical-src")
            .unwrap_or_else(|| src.clone());
        let size = |a: &str| {
            img.attr(a)
                .and_then(|v| v.trim_end_matches("px").trim().parse::<u32>().ok())
        };
        if size("width").is_some_and(|w| w < 100) || size("height").is_some_and(|h| h < 60) {
            continue;
        }
        if is_decoration(&original) || is_decoration(&src) {
            continue;
        }
        let Some(url) = absolute(&src, name) else {
            continue;
        };
        if !out.contains(&url) {
            out.push(url);
        }
    }
    out
}

/// Badges, buttons, counters, avatars and SVG: never a project's picture.
fn is_decoration(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or("");
    const WORDS: &[&str] = &[
        "shields.io",
        "badge",
        "/actions/",
        "codecov",
        "coveralls",
        "sponsor",
        "donate",
        "paypal",
        "ko-fi",
        "buymeacoffee",
        "opencollective",
        "liberapay",
        "patreon",
        "alipay",
        "wechat",
        "discord",
        "star-history",
        "starchart",
        "contrib.rocks",
        "contributors-img",
        "trendshift",
        "producthunt",
        "deepwiki",
        "vercel.com/button",
        "repobeats",
        "visitor",
        "hits.",
        "readme-typing",
        "github-readme-stats",
        "gravatar",
        "emoji",
        "/sponsors/",
        "qrcode",
    ];
    WORDS.iter().any(|w| lower.contains(w))
        || path.ends_with(".svg")
        || path.ends_with(".svgz")
        || lower.starts_with("data:")
        || lower.contains("avatars.githubusercontent.com")
}

/// The address of a README picture: absolute https, relative ones
/// against the project (`/o/r/raw/main/x.png` → `https://github.com/…`).
fn absolute(src: &str, name: &str) -> Option<String> {
    let src = src.trim();
    let url = if src.starts_with("https://") {
        src.to_string()
    } else if src.starts_with("//") {
        format!("https:{src}")
    } else if src.starts_with('/') {
        format!("https://github.com{src}")
    } else if src.starts_with("http://") || src.contains(':') {
        return None;
    } else {
        let (owner, repo) = name.split_once('/')?;
        if !valid_part(owner) || !valid_part(repo) {
            return None;
        }
        format!(
            "https://github.com/{owner}/{repo}/raw/HEAD/{}",
            src.trim_start_matches("./")
        )
    };
    crate::links::safe_link(&url).filter(|u| u.starts_with("https://"))
}
