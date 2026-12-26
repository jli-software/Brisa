//! Sources: list, add by address, remove, import from OPML.

use brisa_core::{discover, links, opml, sources, t};

use crate::convert::{CategoryColors, source_icon};
use crate::{Brisa, Result, count, db_error};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub unread: u32,
    /// Which of the eight category colors, from 0.
    pub color: u8,
    pub symbol: Symbol,
}

/// The picture language of categories; the app has an icon for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Symbol {
    Ai,
    Security,
    Microsoft,
    Tech,
    Code,
    Science,
    News,
    Other,
}

impl From<sources::Symbol> for Symbol {
    fn from(symbol: sources::Symbol) -> Self {
        match symbol {
            sources::Symbol::Ai => Symbol::Ai,
            sources::Symbol::Security => Symbol::Security,
            sources::Symbol::Microsoft => Symbol::Microsoft,
            sources::Symbol::Tech => Symbol::Tech,
            sources::Symbol::Code => Symbol::Code,
            sources::Symbol::Science => Symbol::Science,
            sources::Symbol::News => Symbol::News,
            sources::Symbol::Other => Symbol::Other,
        }
    }
}

/// The first web address in a shared text („Titel https://…“).
#[uniffi::export]
pub fn address_in(text: String) -> Option<String> {
    links::in_text(&text, None, 1).pop().map(|l| l.url)
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Source {
    pub id: i64,
    pub category_id: i64,
    pub title: String,
    pub url: String,
    /// Its icon as a file, if it is loaded; else the initials.
    pub icon: Option<String>,
    pub initials: String,
    /// Why the last fetch failed; `None` if it worked.
    pub error: Option<String>,
}

/// What an address leads to.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FoundSite {
    pub name: String,
    /// Working feeds, best first.
    pub feeds: Vec<FoundFeed>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FoundFeed {
    pub url: String,
    pub title: String,
    /// Entries per day, if their dates tell.
    pub per_day: Option<f64>,
    /// Not the site's news: „Videos“, „nur Titel“ …
    pub side: Option<String>,
    /// Already a source.
    pub known: bool,
    /// The one to tick for the user.
    pub suggested: bool,
    /// The category it fits best.
    pub category_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Imported {
    pub added: u32,
    /// Were sources already.
    pub known: u32,
}

#[uniffi::export]
impl Brisa {
    pub fn categories(&self) -> Result<Vec<Category>> {
        let state = self.state();
        let categories = state.db.categories().map_err(db_error)?;
        let colors = CategoryColors::new(&categories);
        Ok(categories
            .into_iter()
            .map(|c| Category {
                id: c.id,
                color: colors.of(c.id),
                symbol: sources::symbol(&c.name, state.settings.ai.style(&c.name)).into(),
                name: c.name,
                unread: u32::try_from(c.unread).unwrap_or(0),
            })
            .collect())
    }

    /// A new category at the end; its id.
    pub fn add_category(&self, name: String) -> Result<i64> {
        let mut state = self.state();
        let id = state.db.add_category(&name)?;
        state.sync.sources_changed();
        Ok(id)
    }

    /// All sources, in the order of their categories.
    pub fn sources(&self) -> Result<Vec<Source>> {
        let list = self.state().db.sources().map_err(db_error)?;
        Ok(list
            .into_iter()
            .map(|s| Source {
                icon: source_icon(&s, &self.images),
                initials: sources::initials(&s.title),
                id: s.id,
                category_id: s.category_id,
                title: s.title,
                url: s.url,
                error: s.last_error,
            })
            .collect())
    }

    /// Looks for feeds behind an address (a feed or any page).
    pub fn check_address(&self, address: String) -> Result<FoundSite> {
        let site = discover::discover(&address, &*self.fetch, brisa_core::now())?;
        let mut state = self.state();
        let sources = state.db.sources().map_err(db_error)?;
        let categories: Vec<(i64, String)> = state
            .db
            .categories()
            .map_err(db_error)?
            .into_iter()
            .map(|c| (c.id, c.name))
            .collect();
        let there: Vec<String> = sources
            .iter()
            .map(|s| discover::same_feed(&s.url))
            .collect();
        let same_site = sources
            .iter()
            .find(|s| discover::same_site(&s.url, &site.address))
            .map(|s| s.category_id);
        let fallback = categories.first().map(|(id, _)| *id);
        let known: Vec<bool> = site
            .feeds
            .iter()
            .map(|f| there.contains(&discover::same_feed(&f.url)))
            .collect();
        let suggested = discover::preselect(&site.feeds, &known);
        let feeds = site
            .feeds
            .iter()
            .zip(&known)
            .enumerate()
            .map(|(ix, (found, known))| FoundFeed {
                url: found.url.clone(),
                title: found.title.clone(),
                per_day: found.per_day,
                side: discover::side(found).map(|s| s.label()),
                known: *known,
                suggested: suggested == Some(ix),
                category_id: discover::suggest_category(found, &categories, same_site, fallback),
            })
            .collect();
        let name = site.name.clone();
        state.found = Some(site);
        Ok(FoundSite { name, feeds })
    }

    /// Adds a feed found by [`Brisa::check_address`] with its entries; the
    /// new source's id.
    pub fn add_source(&self, url: String, title: String, category_id: i64) -> Result<i64> {
        let checked = self
            .state()
            .found
            .as_ref()
            .and_then(|site| site.feeds.iter().find(|f| f.url == url).cloned());
        let found = match checked {
            Some(found) => found,
            // Not checked before (or another address since): look now.
            None => discover::probe(&url, &*self.fetch)?,
        };
        let now = brisa_core::now();
        let mut state = self.state();
        let rules = state.settings.feeds.rules(now);
        let (id, _) = discover::add(&mut state.db, category_id, &title, &found, rules, now)?;
        state.sync.sources_changed();
        Ok(id)
    }

    /// Removes a source with its articles.
    pub fn remove_source(&self, id: i64) -> Result<()> {
        let mut state = self.state();
        state.db.delete_source(id).map_err(db_error)?;
        state.sync.sources_changed();
        Ok(())
    }

    /// Takes over the sources of an OPML file (its text). They are due at
    /// once: refresh afterwards.
    pub fn import_opml(&self, text: String) -> Result<Imported> {
        if text.len() as u64 > opml::MAX_FILE_BYTES {
            return Err(t!("opml.too_big", mb = opml::MAX_FILE_BYTES / 1024 / 1024).into());
        }
        let folders = opml::parse(&text)?;
        let mut state = self.state();
        let (added, known) = state.db.import(&folders)?;
        state.sync.sources_changed();
        Ok(Imported {
            added: count(added),
            known: count(known),
        })
    }
}
