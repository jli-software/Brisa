//! The rooms, articles, colors and the search. The same steps as the
//! desktop's `load` (app, `view.rs`), all of them functions of the core.

use std::collections::HashMap;

use brisa_core::ai::{self, Keep};
use brisa_core::db::{ArticleRow, Filter, LIST_LIMIT};
use brisa_core::marks::{self, Color, Item};
use brisa_core::mix::{self, Pick, Space};
use brisa_core::t;

use crate::convert::{self, CategoryColors, Tiles};
use crate::{Brisa, BrisaError, Colored, Reader, Result, Tile, count, db_error};

/// Where the user looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Room {
    /// „Start“: the mix of the last two days, the big tile first.
    Start,
    /// „Leicht“: news without anything red, newest first.
    Light,
    /// „Dringend“: what concerns the user.
    Urgent,
    /// One category, all of it, newest first.
    Category { id: i64 },
}

impl Room {
    fn space(self) -> Space {
        match self {
            Room::Start => Space::Top,
            Room::Light => Space::Light,
            Room::Urgent => Space::Urgent,
            Room::Category { id } => Space::Category(id),
        }
    }
}

/// A room as it stands now.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Wall {
    pub tiles: Vec<Tile>,
    /// Came in since and waits: „N neue – zeigen“ ([`Brisa::show_new`]).
    pub fresh: u32,
    /// Unread in „Dringend“, for the number on its button.
    pub urgent: u32,
    /// All articles in the database.
    pub articles: u32,
}

#[uniffi::export]
impl Brisa {
    /// The wall of a room. It holds still: what is read keeps its place,
    /// what came in later waits.
    pub fn wall(&self, room: Room) -> Result<Wall> {
        let mut state = self.state();
        let state = &mut *state;
        let now = brisa_core::now();
        let settings = &state.settings.ai;
        let mut all = state
            .db
            .search(Filter::All, "", LIST_LIMIT)
            .map_err(db_error)?;
        ai::arrange(&mut all, Keep::All, settings, now);
        state.hold.follow_mix(now, &state.settings.mix);
        state.hold.settle(&all);
        let fresh = mix::fresh(&all, &state.hold, room.space(), now, settings);
        let urgent = mix::urgent(&all, now).unread;
        let sources = state.db.sources().map_err(db_error)?;
        let categories = state.db.categories().map_err(db_error)?;
        let make = Tiles::new(&self.images, &state.settings, &sources, &categories);
        let picked = |picks: &[Pick]| -> Vec<Tile> {
            picks
                .iter()
                .map(|p| Tile {
                    reported_by: reported_by(&all, p),
                    ..make.tile(&all[p.row])
                })
                .collect()
        };
        let tiles = match room {
            Room::Start => picked(&mix::top_frozen(&all, &mut state.hold).picks),
            Room::Light => mix::light(&all, now, settings, &state.hold)
                .into_iter()
                .map(|ix| make.tile(&all[ix]))
                .collect(),
            Room::Urgent => picked(&mix::urgent_held(&all, now, &state.hold).cards),
            Room::Category { id } => {
                let mut rows = state
                    .db
                    .search(Filter::Category(id), "", LIST_LIMIT)
                    .map_err(db_error)?;
                ai::arrange(&mut rows, Keep::All, settings, now);
                ai::fold(&mut rows, settings, &[]);
                mix::timeline(&rows, &state.hold)
                    .into_iter()
                    .map(|ix| make.tile(&rows[ix]))
                    .collect()
            }
        };
        state.empty = tiles.is_empty();
        Ok(Wall {
            tiles,
            fresh: count(fresh),
            urgent: count(urgent),
            articles: count(state.db.count_since(i64::MIN).map_err(db_error)?),
        })
    }

    /// „N neue – zeigen“: the walls mix anew with what came in.
    pub fn show_new(&self) {
        let mut state = self.state();
        let state = &mut *state;
        state
            .hold
            .renew(brisa_core::now(), &state.settings.mix, true);
    }

    /// An article to read; `None` if it is gone. Marks nothing.
    pub fn article(&self, id: i64) -> Result<Option<Reader>> {
        let state = self.state();
        let Some(article) = state.db.article(id).map_err(db_error)? else {
            return Ok(None);
        };
        let colors = state.db.colors_of(&Item::Article(id)).map_err(db_error)?;
        let categories = CategoryColors::new(&state.db.categories().map_err(db_error)?);
        Ok(Some(convert::reader(
            article,
            colors,
            &self.images,
            &categories,
        )))
    }

    /// Read or unread. A read one keeps its place until the wall mixes anew.
    pub fn set_read(&self, id: i64, read: bool) -> Result<()> {
        let mut state = self.state();
        state.db.set_read(id, read).map_err(db_error)?;
        if read {
            state.hold.note_read(id);
        }
        state.sync.note_read(id, read)?;
        Ok(())
    }

    /// Articles with every word of `query` (or its start), newest first.
    pub fn search(&self, query: String) -> Result<Vec<Tile>> {
        if query.trim().is_empty() {
            return Ok(Vec::new());
        }
        let state = self.state();
        let mut rows = state
            .db
            .search(Filter::All, &query, LIST_LIMIT)
            .map_err(db_error)?;
        ai::arrange(&mut rows, Keep::All, &state.settings.ai, brisa_core::now());
        self.tiles(&state, &rows)
    }

    /// The tiles of these articles, in this order; those gone are left out.
    /// For a card that was open when the system ended the app: the wall
    /// has mixed anew since and may no longer have them.
    pub fn tiles_of(&self, ids: Vec<i64>) -> Result<Vec<Tile>> {
        let state = self.state();
        let mut rows = state
            .db
            .search(Filter::All, "", LIST_LIMIT)
            .map_err(db_error)?;
        ai::arrange(&mut rows, Keep::All, &state.settings.ai, brisa_core::now());
        let place: HashMap<i64, usize> = ids.into_iter().zip(0..).collect();
        rows.retain(|r| place.contains_key(&r.id));
        rows.sort_by_key(|r| place[&r.id]);
        self.tiles(&state, &rows)
    }

    /// Puts a color (1–5) on an article or takes it away.
    pub fn set_color(&self, id: i64, color: u32, on: bool) -> Result<()> {
        let color = color_of(color)?;
        self.state()
            .db
            .set_color(&Item::Article(id), color, on, brisa_core::now())
            .map_err(db_error)
    }

    /// The five colors with their names and how many articles have them.
    pub fn colors(&self) -> Result<Vec<Colored>> {
        let state = self.state();
        let names = state.db.color_names().map_err(db_error)?;
        Color::ALL
            .into_iter()
            .map(|color| {
                Ok(Colored {
                    color: color.number().into(),
                    name: names.label(color),
                    // Not `color_counts`: that has GitHub projects, too.
                    articles: count(colored(&state.db, color)?.len()),
                })
            })
            .collect()
    }

    /// The articles with a color, colored last first.
    pub fn color_wall(&self, color: u32) -> Result<Vec<Tile>> {
        let color = color_of(color)?;
        let state = self.state();
        let rows = colored(&state.db, color)?;
        self.tiles(&state, &rows)
    }
}

impl Brisa {
    fn tiles(&self, state: &crate::State, rows: &[ArticleRow]) -> Result<Vec<Tile>> {
        let sources = state.db.sources().map_err(db_error)?;
        let categories = state.db.categories().map_err(db_error)?;
        let make = Tiles::new(&self.images, &state.settings, &sources, &categories);
        Ok(rows.iter().map(|row| make.tile(row)).collect())
    }
}

fn color_of(number: u32) -> Result<Color> {
    Color::from_number(number.into()).ok_or_else(|| BrisaError::Failed(t!("error.no_color").into()))
}

/// The articles with `color` (GitHub projects have no place here).
fn colored(db: &brisa_core::db::Db, color: Color) -> Result<Vec<ArticleRow>> {
    Ok(db
        .colored(color)
        .map_err(db_error)?
        .into_iter()
        .filter_map(|c| match c {
            marks::Colored::Article(row) => Some(*row),
            marks::Colored::Repo(_) => None,
        })
        .collect())
}

/// The sources of a message (its own first), if several report it.
fn reported_by(rows: &[ArticleRow], pick: &Pick) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    if pick.sources(rows) > 1 {
        for ix in std::iter::once(pick.row).chain(pick.also.iter().copied()) {
            let name = &rows[ix].source_title;
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
    }
    names
}
