//! Articles as the app shows them: texts, colors and picture files ready.

use std::collections::HashMap;

use crate::sources::Symbol;
use brisa_core::db::{Article, ArticleRow, ImageState};
use brisa_core::images::Cache;
use brisa_core::marks::Colors;
use brisa_core::{ai, ask, html, links, mix, settings::Settings, sources, time};

/// Category colors of the app; the ninth category starts over.
const CATEGORY_COLORS: usize = 8;
/// Links listed below the text, as on the desktop.
const MAX_LINKS: usize = 5;

/// What a tile says about its article: „betrifft dich“, „wichtig“ …
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Sign {
    pub label: String,
    pub kind: SignKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SignKind {
    /// Red: concerns the user, or is exploited.
    Danger,
    /// Yellow: relevant.
    Warning,
    /// Big news: a star.
    Star,
}

impl From<mix::Sign> for Sign {
    fn from(sign: mix::Sign) -> Self {
        Sign {
            label: sign.label().into(),
            kind: match sign {
                mix::Sign::ConcernsYou | mix::Sign::Exploited => SignKind::Danger,
                mix::Sign::Relevant => SignKind::Warning,
                mix::Sign::Important => SignKind::Star,
            },
        }
    }
}

/// An article on a wall or in a list.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Tile {
    pub id: i64,
    /// The AI's short title, else the whole one: a tile has the lines for
    /// it, and cut after a few words it says little.
    pub title: String,
    pub full_title: String,
    /// One sentence by the AI, else the start of the text.
    pub teaser: String,
    /// The sentence is the AI's: worth its place on a small tile, too.
    pub prepared: bool,
    pub category: String,
    /// Which of the eight category colors, from 0.
    pub category_color: u8,
    pub symbol: Symbol,
    pub sign: Option<Sign>,
    pub source: String,
    /// The source's icon as a file, if it is loaded.
    pub source_icon: Option<String>,
    /// Up to two letters for a source without icon.
    pub initials: String,
    /// Every source of the same message, if several report it.
    pub reported_by: Vec<String>,
    /// „5 Min.“, „3 Std.“.
    pub age: String,
    /// Unix seconds.
    pub published: i64,
    pub read: bool,
    /// The user's colors, 1 (red) to 5 (blue).
    pub colors: Vec<u32>,
    /// The picture as a file, if it is loaded.
    pub image: Option<String>,
    /// A fresh vulnerability that matters: the thin red frame.
    pub alarm: bool,
}

/// An article to read.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Reader {
    pub id: i64,
    pub title: String,
    pub source: String,
    pub category: String,
    pub category_color: u8,
    /// „10.12.2026, 14:32“.
    pub date: String,
    /// Reading time.
    pub minutes: u32,
    /// The AI's short version, if there is one.
    pub summary: Option<String>,
    /// News: what is behind it, technically.
    pub technical: Option<String>,
    /// Words of the text, explained.
    pub terms: Vec<Term>,
    /// The text; empty if the feed brings none.
    pub blocks: Vec<Block>,
    /// The links the text names.
    pub links: Vec<Link>,
    /// The article's address, only http or https.
    pub link: Option<String>,
    pub read: bool,
    pub colors: Vec<u32>,
    pub image: Option<String>,
}

/// A word and what it means.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Term {
    pub term: String,
    pub text: String,
}

/// A piece of an article's text.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Block {
    Heading { text: String },
    Paragraph { text: String },
    Bullets { items: Vec<String> },
    Quote { text: String },
}

impl From<html::Block> for Block {
    fn from(block: html::Block) -> Self {
        match block {
            html::Block::Heading(text) => Block::Heading {
                text: without_addresses(&text),
            },
            html::Block::Paragraph(lines) => Block::Paragraph {
                text: joined(lines),
            },
            html::Block::List(items) => Block::Bullets {
                items: items.iter().map(|i| without_addresses(i)).collect(),
            },
            html::Block::Quote(lines) => Block::Quote {
                text: joined(lines),
            },
        }
    }
}

fn joined(lines: Vec<String>) -> String {
    let lines: Vec<String> = lines.iter().map(|l| without_addresses(l)).collect();
    lines.join("\n")
}

/// The text without the addresses the core writes behind linked words
/// („Lücke (https://…)“): on a phone they push the text apart, and the
/// links are listed below it. One cut off at the end (a teaser) goes too.
fn without_addresses(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for range in html::link_ranges(text) {
        out.push_str(text[from..range.start].trim_end());
        from = range.end;
    }
    let rest = &text[from..];
    match rest.rfind("(http") {
        Some(cut) if !rest[cut..].contains(')') => {
            out.push_str(rest[..cut].trim_end());
            out.push_str(" …");
        }
        _ => out.push_str(rest),
    }
    out
}

/// A link of the text; the address may go to the browser as it is.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Link {
    pub label: String,
    pub host: String,
    pub url: String,
}

/// One of the five colors.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Colored {
    /// 1 (red) to 5 (blue).
    pub color: u32,
    /// The user's name for it, else „Rot“ …
    pub name: String,
    pub articles: u32,
}

/// Turns rows into tiles: what they need beyond the row.
pub(crate) struct Tiles<'a> {
    pub images: &'a Cache,
    pub settings: &'a Settings,
    /// Source id → its icon.
    icons: HashMap<i64, String>,
    colors: CategoryColors,
    pub now: i64,
}

impl<'a> Tiles<'a> {
    pub fn new(
        images: &'a Cache,
        settings: &'a Settings,
        sources: &[brisa_core::db::Source],
        categories: &[brisa_core::db::Category],
    ) -> Self {
        let icons = sources
            .iter()
            .filter_map(|s| Some((s.id, source_icon(s, images)?)))
            .collect();
        Self {
            images,
            settings,
            icons,
            colors: CategoryColors::new(categories),
            now: brisa_core::now(),
        }
    }

    pub fn tile(&self, row: &ArticleRow) -> Tile {
        Tile {
            id: row.id,
            title: match &row.short {
                Some(short) if !short.trim().is_empty() => short.clone(),
                _ => row.title.clone(),
            },
            full_title: row.title.clone(),
            teaser: row
                .gist
                .clone()
                .unwrap_or_else(|| without_addresses(&row.teaser)),
            prepared: row.gist.is_some(),
            category: row.category.clone(),
            category_color: self.colors.of(row.category_id),
            symbol: sources::symbol(&row.category, self.settings.ai.style(&row.category)).into(),
            sign: mix::sign(row).map(Sign::from),
            source: row.source_title.clone(),
            source_icon: self.icons.get(&row.source_id).cloned(),
            initials: sources::initials(&row.source_title),
            reported_by: Vec::new(),
            age: time::age_label(row.published, self.now),
            published: row.published,
            read: row.read,
            colors: numbers(row.colors),
            image: match (row.image_state, &row.image_url) {
                (ImageState::Ok, Some(url)) => Some(file(self.images.medium(url))),
                _ => None,
            },
            alarm: mix::alarm(row, &self.settings.ai, self.now),
        }
    }
}

/// Category id → its color, by position (the first five as on the desktop).
pub(crate) struct CategoryColors(HashMap<i64, u8>);

impl CategoryColors {
    pub fn new(categories: &[brisa_core::db::Category]) -> Self {
        Self(
            categories
                .iter()
                .zip((0..CATEGORY_COLORS as u8).cycle())
                .map(|(c, color)| (c.id, color))
                .collect(),
        )
    }

    pub fn of(&self, category_id: i64) -> u8 {
        self.0.get(&category_id).copied().unwrap_or(0)
    }
}

/// The source's icon as a file, if it is loaded.
pub(crate) fn source_icon(source: &brisa_core::db::Source, images: &Cache) -> Option<String> {
    match (source.icon_state, &source.icon_url) {
        (ImageState::Ok, Some(url)) => Some(file(images.logo(url))),
        _ => None,
    }
}

pub(crate) fn reader(
    article: Article,
    colors: Colors,
    images: &Cache,
    categories: &CategoryColors,
) -> Reader {
    let text = article.reading_de.as_ref().unwrap_or(&article.content);
    let links = links::in_text(&article.content, article.link.as_deref(), MAX_LINKS)
        .into_iter()
        .filter_map(|l| {
            Some(Link {
                // „), Apple“: what stood between two links.
                label: l
                    .shown()
                    .trim_start_matches(|c: char| !c.is_alphanumeric())
                    .into(),
                url: ask::checked_url(&l.url)?,
                host: l.host,
            })
        })
        .collect();
    let blocks = html::blocks(text).into_iter().map(Block::from).collect();
    let summary = article
        .assessment_de
        .as_deref()
        .map(ai::check::lede)
        .or(article.gist)
        .filter(|s| !s.trim().is_empty());
    let minutes = crate::count(html::reading_minutes(text));
    Reader {
        id: article.id,
        title: article.title_de.unwrap_or(article.title),
        source: article.source_title,
        category: article.category_name,
        category_color: categories.of(article.category_id),
        date: time::date_time(article.published),
        minutes,
        summary,
        technical: article.technical_de.filter(|t| !t.trim().is_empty()),
        terms: article
            .glossary
            .into_iter()
            .map(|t| Term {
                term: t.term,
                text: t.text,
            })
            .collect(),
        blocks,
        links,
        link: article
            .link
            .as_deref()
            .and_then(links::safe_link)
            .and_then(|l| ask::checked_url(&l)),
        read: article.read,
        colors: numbers(colors),
        image: match (article.image_state, &article.image_url) {
            (ImageState::Ok, Some(url)) => Some(file(images.large(url))),
            _ => None,
        },
    }
}

pub(crate) fn numbers(colors: Colors) -> Vec<u32> {
    colors.iter().map(|c| c.number().into()).collect()
}

fn file(path: std::path::PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::without_addresses;

    #[test]
    fn adressen_raus() {
        for (text, wanted) in [
            (
                "Fürs iPhone. (Lücke (https://a.example/x/), Apple (https://a.example/y/))",
                "Fürs iPhone. (Lücke, Apple)",
            ),
            ("Mehr (https://a.example) dazu", "Mehr dazu"),
            (
                "Fürs iPhone. (Lücke (https://www.a.exa",
                "Fürs iPhone. (Lücke …",
            ),
            (
                "https://a.example bleibt (wirklich)",
                "https://a.example bleibt (wirklich)",
            ),
        ] {
            assert_eq!(without_addresses(text), wanted);
        }
    }
}
