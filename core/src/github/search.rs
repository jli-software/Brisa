//! The fallback when github.com/trending cannot be read: projects created
//! in the last seven days with the most stars, from GitHub's search API.
//! Without a key it allows 10 searches a minute – Brisa asks at most every
//! six hours ([`super::rate::SEARCH_EVERY`]).

use serde::Deserialize;

use super::Listed;

/// Fewest stars a new project needs to show up.
pub const MIN_STARS: u32 = 50;

/// Results asked for.
pub const PER_PAGE: u32 = 30;

/// The search for projects created after `now` minus seven days.
pub fn url(now: i64) -> String {
    let since = chrono::DateTime::from_timestamp(now - 7 * 86_400, 0)
        .unwrap_or_default()
        .format("%Y-%m-%d");
    format!(
        "https://api.github.com/search/repositories?q=created:%3E{since}+stars:%3E{MIN_STARS}\
         &sort=stars&order=desc&per_page={PER_PAGE}"
    )
}

#[derive(Deserialize)]
struct Answer {
    items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    full_name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    stargazers_count: u64,
    #[serde(default)]
    forks_count: u64,
    #[serde(default)]
    archived: bool,
    #[serde(default)]
    fork: bool,
}

/// The projects of a search answer, in its order; forks and archived ones
/// left out.
pub fn parse(json: &[u8]) -> Result<Vec<Listed>, String> {
    let answer: Answer =
        serde_json::from_slice(json).map_err(|e| crate::t!("github.bad_answer", error = e))?;
    Ok(answer
        .items
        .into_iter()
        .filter(|i| {
            !i.archived
                && !i.fork
                && super::repo_of(&super::repo_url(&i.full_name)).is_some()
                && !super::adult(&format!(
                    "{} {}",
                    i.full_name,
                    i.description.as_deref().unwrap_or("")
                ))
        })
        .map(|i| Listed {
            name: i.full_name,
            description: crate::html::to_line(i.description.as_deref().unwrap_or("")),
            language: i.language.filter(|l| !l.is_empty()),
            stars: i.stargazers_count,
            forks: i.forks_count,
            gained: 0,
        })
        .collect())
}
