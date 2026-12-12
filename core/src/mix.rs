//! The spaces of stage 18: „Das Wichtigste“ (a mix across all categories),
//! „Dringend“ (only what concerns the user) and „Leicht“ (short lines, no
//! red).
//!
//! Pure functions over the list rows after `ai::arrange` (ratings with the
//! safety net): Brisa mixes from what the AI gave every article anyway
//! (⭐, 🔴/🟡, marks, „betrifft dich“), the priority of the source and the
//! age – at once, free, live at the slider. No AI per request (plan,
//! „Gespräch 11.12.2026 spät“, decision 3). GUI-free for Android.
//!
//! The same message from several sources (the same CVE number) is shown
//! once with „3 Quellen“ – only shown so, nothing is deleted: in the
//! categories, the list and the search every article stays on its own
//! (decision of 11.12.2026, product decision 9).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::ai::{Mark, Rating};
use crate::db::{ArticleRow, ImageState};
use crate::settings::{AiSettings, Style};
use crate::sources::Priority;
use crate::topic::Topic;

/// A button of the row on top (stage 18): where the user looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Space {
    /// „Das Wichtigste“ – the start.
    #[default]
    Top,
    /// „Leicht“: short lines, no red.
    Light,
    /// „Dringend“: only what concerns the user.
    Urgent,
    /// One category, all of it.
    Category(i64),
}

/// Tiles of „Das Wichtigste“ by default, and the slider's range.
pub const DEFAULT_TILES: u32 = 15;
pub const MIN_TILES: u32 = 4;
pub const MAX_TILES: u32 = 40;
/// A source's tiles at most with „Höchstens 2 pro Quelle“.
pub const PER_SOURCE: usize = 2;

/// „Wie viel davon“ for a category.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Amount {
    Barely,
    Little,
    #[default]
    Medium,
    Much,
}

impl Amount {
    pub const ALL: [Amount; 4] = [Amount::Barely, Amount::Little, Amount::Medium, Amount::Much];

    pub fn key(self) -> &'static str {
        match self {
            Amount::Barely => "barely",
            Amount::Little => "little",
            Amount::Medium => "medium",
            Amount::Much => "much",
        }
    }

    pub fn from_key(key: &str) -> Option<Amount> {
        Amount::ALL.into_iter().find(|a| a.key() == key)
    }

    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Amount::Barely => crate::t!("mix.barely"),
            Amount::Little => crate::t!("mix.little"),
            Amount::Medium => crate::t!("mix.medium"),
            Amount::Much => crate::t!("mix.much"),
        }
    }

    /// Its share of the tiles against the others.
    pub fn weight(self) -> u32 {
        match self {
            Amount::Barely => 1,
            Amount::Little => 2,
            Amount::Medium => 4,
            Amount::Much => 7,
        }
    }
}

/// „Mischung“: `[mix]` in `settings.toml`, goes through the sync folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MixSettings {
    /// Tiles of „Das Wichtigste“.
    pub tiles: u32,
    /// Only articles with a real picture (no source logo).
    pub only_images: bool,
    /// The same message (same CVE) only once.
    pub same_once: bool,
    /// At most [`PER_SOURCE`] tiles per source.
    pub two_per_source: bool,
    /// Category name → [`Amount::key`]; missing: medium.
    pub amounts: BTreeMap<String, String>,
}

impl Default for MixSettings {
    fn default() -> Self {
        MixSettings {
            tiles: DEFAULT_TILES,
            only_images: true,
            same_once: true,
            two_per_source: true,
            amounts: BTreeMap::new(),
        }
    }
}

impl MixSettings {
    pub fn amount(&self, category: &str) -> Amount {
        self.amounts
            .get(category)
            .and_then(|a| Amount::from_key(a))
            .unwrap_or_default()
    }

    /// Medium is the default and is not stored.
    pub fn set_amount(&mut self, category: &str, amount: Amount) {
        if amount == Amount::Medium {
            self.amounts.remove(category);
        } else {
            self.amounts
                .insert(category.to_string(), amount.key().to_string());
        }
    }

    /// A category was renamed: its amount goes along.
    pub fn rename(&mut self, old: &str, new: &str) {
        if let Some(a) = self.amounts.remove(old) {
            self.amounts.insert(new.to_string(), a);
        }
    }

    /// Values a hand-edited file may have wrong, brought back in range.
    pub fn sanitized(mut self) -> Self {
        self.tiles = self.tiles.clamp(MIN_TILES, MAX_TILES);
        self.amounts
            .retain(|_, a| Amount::from_key(a).is_some_and(|a| a != Amount::Medium));
        self
    }

    /// The table for `settings.toml`: only what differs from the defaults.
    pub fn to_toml(&self) -> Option<toml::Value> {
        let defaults = MixSettings::default();
        let mut table = toml::Table::new();
        if self.tiles != defaults.tiles {
            table.insert("tiles".into(), i64::from(self.tiles).into());
        }
        for (key, value, default) in [
            ("only_images", self.only_images, defaults.only_images),
            ("same_once", self.same_once, defaults.same_once),
            (
                "two_per_source",
                self.two_per_source,
                defaults.two_per_source,
            ),
        ] {
            if value != default {
                table.insert(key.into(), value.into());
            }
        }
        if !self.amounts.is_empty() {
            let amounts: toml::Table = self
                .amounts
                .iter()
                .map(|(k, v)| (k.clone(), v.clone().into()))
                .collect();
            table.insert("amounts".into(), toml::Value::Table(amounts));
        }
        (!table.is_empty()).then_some(toml::Value::Table(table))
    }
}

/// The CVE numbers an article names (title and start of the text),
/// upper case, each once.
pub fn cves(row: &ArticleRow) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for text in [
        row.original_title.as_str(),
        row.title.as_str(),
        row.teaser.as_str(),
    ] {
        for cve in cves_in(text) {
            if !out.contains(&cve) {
                out.push(cve);
            }
        }
    }
    out
}

/// `CVE-2026-12345` in `text`, any case.
fn cves_in(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 13 <= bytes.len() {
        if bytes[i..i + 4].eq_ignore_ascii_case(b"CVE-")
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
        {
            let year = &bytes[i + 4..i + 8];
            if year.iter().all(u8::is_ascii_digit) && bytes[i + 8] == b'-' {
                let digits = bytes[i + 9..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                if (4..=7).contains(&digits) {
                    let end = i + 9 + digits;
                    out.push(format!(
                        "CVE-{}-{}",
                        std::str::from_utf8(year).unwrap_or_default(),
                        std::str::from_utf8(&bytes[i + 9..end]).unwrap_or_default()
                    ));
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

/// A real picture (not the source's logo): one is known and not broken.
pub fn has_image(row: &ArticleRow) -> bool {
    row.image_url.is_some() && matches!(row.image_state, ImageState::Ok | ImageState::Pending)
}

/// How much an article belongs on „Das Wichtigste“. What concerns the user
/// and big news first, then fresh things; read ones sink.
pub fn score(row: &ArticleRow, now: i64) -> i64 {
    score_held(row, now, false)
}

/// [`score`]; `held`: read since the wall was mixed, still counted as
/// unread (it keeps its place, see [`Hold`]).
fn score_held(row: &ArticleRow, now: i64, held: bool) -> i64 {
    let mut s = match row.rating {
        Some(Rating::Critical) => 100,
        Some(Rating::Relevant) => 45,
        _ => 0,
    };
    // Big news („neues grosses Modell“) stands above what concerns the
    // user: that has its own space with a number on the button.
    if row.important {
        s += 80;
    }
    if row.marks.contains(&Mark::NewModel) {
        s += 30;
    }
    // How much it matters, by the AI (stage 20): 1 nothing, 2 +25, 3 +50.
    s += significance_points(row.significance);
    if row.exploited {
        s += if row.rating == Some(Rating::Critical) {
            15
        } else {
            10
        };
    }
    s += match row.priority {
        Priority::High => 20,
        Priority::Normal => 0,
        Priority::Low => -20,
    };
    // Fresh: up to 40, down to nothing after two days.
    let hours = ((now - row.published).max(0) / 3600).min(48);
    s += 40 - hours * 40 / 48;
    if row.revised {
        s -= 15;
    }
    if row.read && !held {
        s -= 60;
    }
    s
}

/// Points for the AI's significance: 1 (small) or none 0, 2 +25, 3 +50.
pub fn significance_points(significance: Option<u8>) -> i64 {
    match significance {
        Some(3) => 50,
        Some(2) => 25,
        _ => 0,
    }
}

/// What keeps a wall still (stage 19): an article read on it stays at its
/// place (pale, with a check mark) until a refresh brings something new,
/// the day changes or the mix is changed. Then the wall mixes anew and
/// read ones sink as usual. Ages count from the moment of mixing, so the
/// order does not creep either.
#[derive(Debug, Clone, PartialEq)]
pub struct Hold {
    /// When the wall was mixed: ages and the 7 days count from here.
    at: i64,
    /// Its calendar day (local).
    day: i64,
    /// The mix it was made with.
    mix: MixSettings,
    /// Read since: still mixed as unread.
    read: HashSet<i64>,
}

impl Hold {
    pub fn new(now: i64, mix: &MixSettings) -> Hold {
        Hold {
            at: now,
            day: day_of(now),
            mix: mix.clone(),
            read: HashSet::new(),
        }
    }

    /// When the wall was mixed.
    pub fn at(&self) -> i64 {
        self.at
    }

    /// Mixes anew (forgets what was held) if a refresh brought new
    /// articles (`news`), the day changed or the mix differs; `true` if so.
    pub fn renew(&mut self, now: i64, mix: &MixSettings, news: bool) -> bool {
        if news || day_of(now) != self.day || *mix != self.mix {
            *self = Hold::new(now, mix);
            true
        } else {
            false
        }
    }

    /// The user read `id` on the wall: it keeps its place.
    pub fn note_read(&mut self, id: i64) {
        self.read.insert(id);
    }

    pub fn holds(&self, id: i64) -> bool {
        self.read.contains(&id)
    }
}

/// Calendar day of `ts` in local time (days since 1970).
fn day_of(ts: i64) -> i64 {
    crate::time::days_ago(0, ts)
}

/// A tile (or card): an article and the same message from other sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub row: usize,
    /// The same message (same CVE) elsewhere, as indices into the rows.
    pub also: Vec<usize>,
}

impl Pick {
    /// How many sources report it.
    pub fn sources(&self, rows: &[ArticleRow]) -> usize {
        let mut ids: Vec<i64> = std::iter::once(self.row)
            .chain(self.also.iter().copied())
            .map(|r| rows[r].source_id)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.len()
    }

    /// Unread if one of them is.
    pub fn unread(&self, rows: &[ArticleRow]) -> bool {
        std::iter::once(self.row)
            .chain(self.also.iter().copied())
            .any(|r| !rows[r].read)
    }
}

/// „Das Wichtigste“.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Top {
    /// The biggest first.
    pub picks: Vec<Pick>,
    /// Articles of the last 7 days („15 von 212“).
    pub of: usize,
}

fn in_window(row: &ArticleRow, now: i64) -> bool {
    row.published >= now - crate::ai::work::WINDOW_SECS
}

/// Groups `members` (best first) by CVE: each group's first is its card,
/// the rest go to `also`. Without `merge` every member is its own.
fn group(rows: &[ArticleRow], members: &[usize], merge: bool) -> Vec<Pick> {
    let mut picks: Vec<Pick> = Vec::new();
    let mut by_cve: HashMap<String, usize> = HashMap::new();
    for &ix in members {
        let numbers = if merge { cves(&rows[ix]) } else { Vec::new() };
        if let Some(&at) = numbers.iter().find_map(|c| by_cve.get(c)) {
            picks[at].also.push(ix);
            for c in numbers {
                by_cve.entry(c).or_insert(at);
            }
            continue;
        }
        let at = picks.len();
        picks.push(Pick {
            row: ix,
            also: Vec::new(),
        });
        for c in numbers {
            by_cve.entry(c).or_insert(at);
        }
    }
    picks
}

/// „Das Wichtigste“ from `rows`: [`MixSettings::tiles`] tiles, each
/// category its share by „wie viel davon“ (largest quotient, like seats
/// in a parliament), within a category the best first; then the biggest
/// first. Categories with fewer good articles leave their seats to the
/// others.
pub fn top(rows: &[ArticleRow], now: i64, mix: &MixSettings) -> Top {
    top_held(rows, &Hold::new(now, mix))
}

/// [`top`] as mixed at [`Hold::at`] with its settings: what was read
/// since keeps its place.
pub fn top_held(rows: &[ArticleRow], hold: &Hold) -> Top {
    let (now, mix) = (hold.at, &hold.mix);
    let window: Vec<usize> = (0..rows.len())
        .filter(|&ix| in_window(&rows[ix], now))
        .collect();
    let of = window.len();
    let scores: Vec<i64> = rows
        .iter()
        .map(|r| score_held(r, now, hold.holds(r.id)))
        .collect();
    let mut candidates: Vec<usize> = window
        .into_iter()
        .filter(|&ix| !mix.only_images || has_image(&rows[ix]))
        .collect();
    candidates.sort_by_key(|&ix| {
        (
            std::cmp::Reverse(scores[ix]),
            std::cmp::Reverse(rows[ix].published),
            std::cmp::Reverse(rows[ix].id),
        )
    });
    let groups = group(rows, &candidates, mix.same_once);
    // Per category its cards, best first.
    let mut queues: Vec<(i64, u32, std::collections::VecDeque<Pick>)> = Vec::new();
    for pick in groups {
        let row = &rows[pick.row];
        match queues.iter_mut().find(|(c, _, _)| *c == row.category_id) {
            Some((_, _, q)) => q.push_back(pick),
            None => queues.push((
                row.category_id,
                mix.amount(&row.category).weight(),
                std::collections::VecDeque::from([pick]),
            )),
        }
    }
    let want = mix.tiles.clamp(MIN_TILES, MAX_TILES) as usize;
    let mut taken = vec![0u32; queues.len()];
    let mut per_source: HashMap<i64, usize> = HashMap::new();
    let mut picks: Vec<Pick> = Vec::with_capacity(want);
    while picks.len() < want {
        // The category with the largest quotient weight / (taken + 1);
        // the same: the better next card.
        let next = (0..queues.len())
            .filter(|&q| !queues[q].2.is_empty())
            .max_by(|&a, &b| {
                let qa = u64::from(queues[a].1) * u64::from(taken[b] + 1);
                let qb = u64::from(queues[b].1) * u64::from(taken[a] + 1);
                qa.cmp(&qb).then_with(|| {
                    let sa = scores[queues[a].2[0].row];
                    let sb = scores[queues[b].2[0].row];
                    sa.cmp(&sb).then(b.cmp(&a))
                })
            });
        let Some(q) = next else {
            break;
        };
        let pick = queues[q].2.pop_front().expect("not empty");
        let source = rows[pick.row].source_id;
        if mix.two_per_source && per_source.get(&source).copied().unwrap_or(0) >= PER_SOURCE {
            continue;
        }
        *per_source.entry(source).or_default() += 1;
        taken[q] += 1;
        picks.push(pick);
    }
    picks.sort_by_key(|p| {
        (
            std::cmp::Reverse(scores[p.row]),
            std::cmp::Reverse(rows[p.row].published),
        )
    });
    Top { picks, of }
}

/// „Dringend“.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Urgent {
    /// What concerns the user (🔴), the same message once; unread first,
    /// then newest.
    pub cards: Vec<Pick>,
    /// Cards with something unread: the number on the button.
    pub unread: usize,
    /// Actively exploited vulnerabilities that do not concern the user
    /// (each message once): the calm line below.
    pub elsewhere: usize,
    /// The category most of them are in (the line leads there).
    pub elsewhere_category: Option<i64>,
}

/// „Dringend“ from `rows`: within the last 7 days, 🔴 only.
pub fn urgent(rows: &[ArticleRow], now: i64) -> Urgent {
    urgent_held(rows, now, &Hold::new(now, &MixSettings::default()))
}

/// [`urgent`]; the cards of articles read since the wall was mixed keep
/// their place instead of moving down.
pub fn urgent_held(rows: &[ArticleRow], now: i64, hold: &Hold) -> Urgent {
    let unread = |ix: usize| !rows[ix].read || hold.holds(rows[ix].id);
    let mut mine: Vec<usize> = (0..rows.len())
        .filter(|&ix| in_window(&rows[ix], now) && rows[ix].rating == Some(Rating::Critical))
        .collect();
    // The best of a message is its card: unread, with the AI's reason,
    // newest.
    mine.sort_by_key(|&ix| {
        let r = &rows[ix];
        (
            !unread(ix),
            r.reason.is_none(),
            std::cmp::Reverse(r.published),
            std::cmp::Reverse(r.id),
        )
    });
    let mut cards = group(rows, &mine, true);
    let card_unread = |p: &Pick| {
        std::iter::once(p.row)
            .chain(p.also.iter().copied())
            .any(unread)
    };
    cards.sort_by_key(|p| {
        (
            !card_unread(p),
            std::cmp::Reverse(rows[p.row].published),
            std::cmp::Reverse(rows[p.row].id),
        )
    });
    let unread = cards.iter().filter(|p| p.unread(rows)).count();
    let others: Vec<usize> = (0..rows.len())
        .filter(|&ix| {
            let r = &rows[ix];
            in_window(r, now) && r.exploited && r.rating != Some(Rating::Critical)
        })
        .collect();
    let elsewhere = group(rows, &others, true);
    let mut categories: Vec<(i64, usize)> = Vec::new();
    for p in &elsewhere {
        let c = rows[p.row].category_id;
        match categories.iter_mut().find(|(id, _)| *id == c) {
            Some((_, n)) => *n += 1,
            None => categories.push((c, 1)),
        }
    }
    let elsewhere_category = categories.iter().max_by_key(|(_, n)| *n).map(|(id, _)| *id);
    Urgent {
        cards,
        unread,
        elsewhere: elsewhere.len(),
        elsewhere_category,
    }
}

/// Topics that are never light.
const HEAVY: [Topic; 5] = [
    Topic::Vulnerability,
    Topic::Ransomware,
    Topic::Malware,
    Topic::Leak,
    Topic::Phishing,
];

/// Light: a news category, nothing red, no vulnerability.
pub fn is_light(row: &ArticleRow, ai: &AiSettings) -> bool {
    ai.style(&row.category) == Style::News
        && !row.exploited
        && !matches!(row.rating, Some(Rating::Critical | Rating::Relevant))
        && !HEAVY.contains(&row.topic)
        && !row.marks.contains(&Mark::Security)
}

/// „Leicht“: the light articles of the last 7 days, newest first.
pub fn light(rows: &[ArticleRow], now: i64, ai: &AiSettings) -> Vec<usize> {
    let mut out: Vec<usize> = (0..rows.len())
        .filter(|&ix| in_window(&rows[ix], now) && is_light(&rows[ix], ai))
        .collect();
    out.sort_by_key(|&ix| {
        (
            std::cmp::Reverse(rows[ix].published),
            std::cmp::Reverse(rows[ix].id),
        )
    });
    out
}

#[cfg(test)]
mod tests;
