//! Articles as the app shows them: texts, colors and picture files ready.

use std::collections::HashMap;

use brisa_core::db::{Article, ArticleRow, ImageState};
use brisa_core::images::Cache;
use brisa_core::marks::Colors;
use brisa_core::{links, mix, settings::Settings, sources, time};

/// An article on a wall or in a list.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Tile {
    pub id: i64,
    /// Cut for a tile (at most about eight words).
    pub title: String,
    pub full_title: String,
    /// One sentence by the AI, else the start of the text.
    pub teaser: String,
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
    pub colors: Vec<u8>,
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
    /// „10.12.2026, 14:32“.
    pub date: String,
    pub text: String,
    /// The article's address, only http or https.
    pub link: Option<String>,
    pub read: bool,
    pub colors: Vec<u8>,
    pub image: Option<String>,
}

/// One of the five colors.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Colored {
    /// 1 (red) to 5 (blue).
    pub color: u8,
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
    pub now: i64,
}

impl<'a> Tiles<'a> {
    pub fn new(
        images: &'a Cache,
        settings: &'a Settings,
        sources: &[brisa_core::db::Source],
    ) -> Self {
        let icons = sources
            .iter()
            .filter_map(|s| match (s.icon_state, &s.icon_url) {
                (ImageState::Ok, Some(url)) => Some((s.id, file(images.icon(url)))),
                _ => None,
            })
            .collect();
        Self {
            images,
            settings,
            icons,
            now: brisa_core::now(),
        }
    }

    pub fn tile(&self, row: &ArticleRow) -> Tile {
        Tile {
            id: row.id,
            title: row.short_title(),
            full_title: row.title.clone(),
            teaser: row.gist.clone().unwrap_or_else(|| row.teaser.clone()),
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

pub(crate) fn reader(article: Article, colors: Colors, images: &Cache) -> Reader {
    Reader {
        id: article.id,
        title: article.title_de.unwrap_or(article.title),
        source: article.source_title,
        category: article.category_name,
        date: time::date_time(article.published),
        text: article.content,
        link: article.link.as_deref().and_then(links::safe_link),
        read: article.read,
        colors: numbers(colors),
        image: match (article.image_state, &article.image_url) {
            (ImageState::Ok, Some(url)) => Some(file(images.large(url))),
            _ => None,
        },
    }
}

pub(crate) fn numbers(colors: Colors) -> Vec<u8> {
    colors.iter().map(|c| c.number()).collect()
}

fn file(path: std::path::PathBuf) -> String {
    path.to_string_lossy().into_owned()
}
