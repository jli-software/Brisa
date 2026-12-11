//! The start view: articles in bands, floods of one source bundled.
//!
//! A pure function over the list rows (after `ai::arrange` and `ai::fold`):
//! it decides the bands, their order and what hides behind „+N weitere“.
//! The interface only shows the [`Entry`]s – the same on every desktop and
//! later on Android (plan, „Stand Etappe 9“).
//!
//! Bands from the top: **Dringend** (🔴 or actively exploited), **Gerade
//! eben** (the last hours, no revisions), **Wichtig für dich** (🟡, ⭐,
//! priority high), **Was sonst noch war** (the rest of the last 7 days),
//! **Älter** (bundled like the rest, priority high too). Within a band
//! newest first. A band can be closed by its header.
//!
//! Bundling: per band, a source shows at most [`Rules::per_source`]
//! articles (priority low: [`Rules::per_source_low`], high: all; „Dringend“
//! is never bundled). The ones shown are its most important (unread, 🟡/⭐,
//! newest), each at its place in time; right after the last of them comes
//! one [`Bundle`] with the rest. An opened bundle lists them below itself.

use std::collections::HashMap;

use crate::ai::Rating;
use crate::db::ArticleRow;
use crate::sources::Priority;

/// A band of the start view, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Band {
    /// 🔴 or actively exploited, within the last 7 days.
    Urgent,
    /// Published within [`Rules::fresh_secs`], not a revision.
    Fresh,
    /// 🟡, ⭐ or a source with priority high.
    Important,
    /// The rest of the last 7 days.
    Rest,
    /// Older than 7 days.
    Older,
}

impl Band {
    pub const ALL: [Band; 5] = [
        Band::Urgent,
        Band::Fresh,
        Band::Important,
        Band::Rest,
        Band::Older,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Band::Urgent => "urgent",
            Band::Fresh => "fresh",
            Band::Important => "important",
            Band::Rest => "rest",
            Band::Older => "older",
        }
    }

    /// Name for the interface.
    pub fn label(self) -> &'static str {
        match self {
            Band::Urgent => crate::t!("start.band_urgent"),
            Band::Fresh => crate::t!("start.band_fresh"),
            Band::Important => crate::t!("start.band_important"),
            Band::Rest => crate::t!("start.band_rest"),
            Band::Older => crate::t!("start.band_older"),
        }
    }
}

/// The numbers of the start view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// „Gerade eben“: published at most this long ago.
    pub fresh_secs: i64,
    /// Older than this: „Älter“.
    pub window_secs: i64,
    /// Articles of one source per band before the rest is bundled.
    pub per_source: usize,
    /// The same for a source with priority low.
    pub per_source_low: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            fresh_secs: 3 * 3600,
            window_secs: crate::ai::work::WINDOW_SECS,
            per_source: 3,
            per_source_low: 1,
        }
    }
}

/// What the user opened (bundles) or closed/opened (bands) since the start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Open {
    pub bundles: Vec<BundleKey>,
    /// Bands the user closed.
    pub closed: Vec<Band>,
}

impl Open {
    pub fn band_open(&self, band: Band) -> bool {
        !self.closed.contains(&band)
    }

    pub fn toggle_band(&mut self, band: Band) {
        toggle(&mut self.closed, band);
    }

    pub fn toggle_bundle(&mut self, key: BundleKey) {
        toggle(&mut self.bundles, key);
    }
}

fn toggle<T: PartialEq>(list: &mut Vec<T>, item: T) {
    match list.iter().position(|x| *x == item) {
        Some(ix) => {
            list.remove(ix);
        }
        None => list.push(item),
    }
}

/// A bundle is known by its band and its source.
pub type BundleKey = (Band, i64);

/// „+197 weitere von Cisco, davon 12 dringend“.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub band: Band,
    pub source_id: i64,
    pub source: String,
    /// The hidden articles, as indices into the rows, in band order.
    pub rows: Vec<usize>,
    /// Of them 🔴 or actively exploited (only in „Älter“ – younger ones
    /// stand under „Dringend“).
    pub urgent: usize,
    /// Of them unread.
    pub unread: usize,
    /// Opened: its articles follow it.
    pub open: bool,
}

impl Bundle {
    pub fn key(&self) -> BundleKey {
        (self.band, self.source_id)
    }
}

/// One line (list) or tile (wall) of the start view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A band begins: its name, how many articles it holds (bundled ones
    /// included) and whether it is open.
    Header {
        band: Band,
        articles: usize,
        unread: usize,
        open: bool,
    },
    /// An article: its index into the rows.
    Article {
        row: usize,
        band: Band,
    },
    Bundle(Bundle),
}

/// Urgent: 🔴 (with the safety net, see `ai::arrange`) or actively
/// exploited.
pub fn urgent(row: &ArticleRow) -> bool {
    row.rating == Some(Rating::Critical) || row.exploited
}

/// The band of one row.
pub fn band_of(row: &ArticleRow, now: i64, rules: &Rules) -> Band {
    if row.published < now - rules.window_secs {
        Band::Older
    } else if urgent(row) {
        Band::Urgent
    } else if !row.revised && row.published >= now - rules.fresh_secs {
        Band::Fresh
    } else if row.rating == Some(Rating::Relevant)
        || row.important
        || row.priority == Priority::High
    {
        Band::Important
    } else {
        Band::Rest
    }
}

/// The start view of `rows`: bands with headers, floods bundled.
pub fn arrange(rows: &[ArticleRow], now: i64, open: &Open, rules: &Rules) -> Vec<Entry> {
    let mut bands: [Vec<usize>; 5] = Default::default();
    for (ix, row) in rows.iter().enumerate() {
        bands[band_of(row, now, rules) as usize].push(ix);
    }
    let mut out = Vec::with_capacity(rows.len().min(1_000) + 10);
    for band in Band::ALL {
        let members = &mut bands[band as usize];
        if members.is_empty() {
            continue;
        }
        // Newest first; the same time: the higher id first (stable).
        members.sort_by_key(|&ix| {
            (
                std::cmp::Reverse(rows[ix].published),
                std::cmp::Reverse(rows[ix].id),
            )
        });
        let is_open = open.band_open(band);
        out.push(Entry::Header {
            band,
            articles: members.len(),
            unread: members.iter().filter(|&&ix| !rows[ix].read).count(),
            open: is_open,
        });
        if is_open {
            bundle_band(rows, band, members, open, rules, &mut out);
        }
    }
    out
}

/// Search, one source: every row in order, no bands, nothing bundled.
pub fn flat(rows: &[ArticleRow], now: i64, rules: &Rules) -> Vec<Entry> {
    rows.iter()
        .enumerate()
        .map(|(row, r)| Entry::Article {
            row,
            band: band_of(r, now, rules),
        })
        .collect()
}

/// How many articles of a source a band shows before bundling.
fn limit(priority: Priority, band: Band, rules: &Rules) -> usize {
    match (band, priority) {
        (Band::Urgent, _) => usize::MAX,
        (_, Priority::Low) => rules.per_source_low,
        // „Älter“: even a source with priority high stays short.
        (Band::Older, _) | (_, Priority::Normal) => rules.per_source,
        (_, Priority::High) => usize::MAX,
    }
}

/// The rows in the order the start view shows them (top to bottom), then
/// those that closed bundles and closed bands hide; the entries point into
/// the new order. So the n-th article on the screen is row n.
pub fn in_display_order(
    rows: Vec<ArticleRow>,
    mut entries: Vec<Entry>,
) -> (Vec<ArticleRow>, Vec<Entry>) {
    let mut order: Vec<usize> = Vec::with_capacity(rows.len());
    let mut placed = vec![false; rows.len()];
    let mut place = |ix: usize, order: &mut Vec<usize>| {
        if !placed[ix] {
            placed[ix] = true;
            order.push(ix);
        }
    };
    for e in &entries {
        if let Entry::Article { row, .. } = e {
            place(*row, &mut order);
        }
    }
    for e in &entries {
        if let Entry::Bundle(b) = e {
            for &ix in &b.rows {
                place(ix, &mut order);
            }
        }
    }
    for ix in 0..rows.len() {
        place(ix, &mut order);
    }
    let mut new_ix = vec![0; rows.len()];
    for (new, &old) in order.iter().enumerate() {
        new_ix[old] = new;
    }
    for e in &mut entries {
        match e {
            Entry::Article { row, .. } => *row = new_ix[*row],
            Entry::Bundle(b) => {
                for r in &mut b.rows {
                    *r = new_ix[*r];
                }
            }
            Entry::Header { .. } => {}
        }
    }
    let mut slots: Vec<Option<ArticleRow>> = rows.into_iter().map(Some).collect();
    let rows = order
        .into_iter()
        .map(|old| slots[old].take().expect("each row once"))
        .collect();
    (rows, entries)
}

fn bundle_band(
    rows: &[ArticleRow],
    band: Band,
    members: &[usize],
    open: &Open,
    rules: &Rules,
    out: &mut Vec<Entry>,
) {
    // Per source: its members in band order.
    let mut by_source: HashMap<i64, Vec<usize>> = HashMap::new();
    for &ix in members {
        by_source.entry(rows[ix].source_id).or_default().push(ix);
    }
    // Which members show, and after which one each bundle follows.
    let mut hidden: HashMap<i64, Vec<usize>> = HashMap::new();
    let mut shown = vec![false; rows.len()];
    let mut last_shown: HashMap<i64, usize> = HashMap::new();
    for (source, list) in &by_source {
        let keep = limit(rows[list[0]].priority, band, rules);
        if list.len() <= keep {
            for &ix in list {
                shown[ix] = true;
            }
            continue;
        }
        // The most important first: unread, worth a look, newest (the list
        // is newest first already, so a stable sort keeps that).
        let mut ranked = list.clone();
        ranked.sort_by_key(|&ix| {
            let r = &rows[ix];
            let notable = r.rating == Some(Rating::Relevant) || r.important || urgent(r);
            (r.read, !notable)
        });
        for &ix in ranked.iter().take(keep) {
            shown[ix] = true;
        }
        let rest: Vec<usize> = list.iter().copied().filter(|&ix| !shown[ix]).collect();
        let last = *list
            .iter()
            .rfind(|&&ix| shown[ix])
            .expect("keep ≥ 1 or nothing to hide");
        last_shown.insert(*source, last);
        hidden.insert(*source, rest);
    }
    for &ix in members {
        if !shown[ix] {
            continue;
        }
        out.push(Entry::Article { row: ix, band });
        let source = rows[ix].source_id;
        if last_shown.get(&source) != Some(&ix) {
            continue;
        }
        let rest = hidden.remove(&source).unwrap_or_default();
        let key = (band, source);
        let is_open = open.bundles.contains(&key);
        out.push(Entry::Bundle(Bundle {
            band,
            source_id: source,
            source: rows[ix].source_title.clone(),
            urgent: rest.iter().filter(|&&r| urgent(&rows[r])).count(),
            unread: rest.iter().filter(|&&r| !rows[r].read).count(),
            open: is_open,
            rows: rest.clone(),
        }));
        if is_open {
            out.extend(rest.into_iter().map(|row| Entry::Article { row, band }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::ImageState;

    const NOW: i64 = 1_800_000_000;
    const HOUR: i64 = 3600;

    fn row(id: i64, source: i64, age: i64) -> ArticleRow {
        ArticleRow {
            id,
            source_id: source,
            category_id: 1,
            category: "Security".into(),
            source_title: format!("Quelle {source}"),
            title: format!("Artikel {id}"),
            original_title: format!("Artikel {id}"),
            title_de: None,
            ai_rating: None,
            rating: None,
            important: false,
            marks: Vec::new(),
            published: NOW - age,
            read: false,
            image_url: None,
            image_state: ImageState::None,
            topic: crate::topic::Topic::News,
            rated: false,
            priority: Priority::Normal,
            revised: false,
            exploited: false,
            gist: None,
            teaser: String::new(),
        }
    }

    fn ids(rows: &[ArticleRow], entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                Entry::Header { band, articles, .. } => format!("#{band:?}:{articles}"),
                Entry::Article { row, .. } => rows[*row].id.to_string(),
                Entry::Bundle(b) => format!("+{}@{}", b.rows.len(), b.source_id),
            })
            .collect()
    }

    #[test]
    fn baender_und_reihenfolge() {
        let mut rows = vec![
            row(1, 1, HOUR),         // frisch
            row(2, 1, 10 * HOUR),    // Rest
            row(3, 2, 2 * 86_400),   // Rest
            row(4, 3, 9 * 86_400),   // älter
            row(5, 4, 5 * HOUR),     // 🔴
            row(6, 5, 30 * 60),      // aktiv ausgenutzt
            row(7, 6, 20 * HOUR),    // 🟡
            row(8, 7, 40 * HOUR),    // ⭐
            row(9, 8, 2 * HOUR),     // frisch, aber Überarbeitung → Rest
            row(10, 9, 3 * 86_400),  // Prio hoch → wichtig
            row(11, 4, 10 * 86_400), // 🔴, aber alt → älter
        ];
        rows[4].rating = Some(Rating::Critical);
        rows[5].exploited = true;
        rows[6].rating = Some(Rating::Relevant);
        rows[7].important = true;
        rows[8].revised = true;
        rows[9].priority = Priority::High;
        rows[10].rating = Some(Rating::Critical);
        let rules = Rules::default();
        let entries = arrange(&rows, NOW, &Open::default(), &rules);
        assert_eq!(
            ids(&rows, &entries),
            [
                "#Urgent:2",
                "6",
                "5",
                "#Fresh:1",
                "1",
                "#Important:3",
                "7",
                "8",
                "10",
                "#Rest:3",
                "9",
                "2",
                "3",
                "#Older:2",
                "4",
                "11"
            ]
        );
        // „Älter“ zugeklappt: nur noch die Überschrift.
        let mut open = Open::default();
        open.toggle_band(Band::Older);
        assert!(!open.band_open(Band::Older));
        let entries = arrange(&rows, NOW, &open, &rules);
        assert_eq!(ids(&rows, &entries)[13..], ["#Older:2"]);
        // Anzeigereihenfolge: der n-te Artikel auf dem Schirm ist Zeile n.
        let (sorted, entries) = in_display_order(rows.clone(), entries);
        let shown: Vec<usize> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Article { row, .. } => Some(*row),
                _ => None,
            })
            .collect();
        assert_eq!(shown, (0..shown.len()).collect::<Vec<_>>());
        assert_eq!(sorted[0].id, 6);
        assert_eq!(sorted.len(), rows.len(), "Verstecktes bleibt dahinter");
        // Suche, eine Quelle: alles der Reihe nach.
        assert_eq!(flat(&rows, NOW, &rules).len(), rows.len());
    }

    #[test]
    fn buendeln_hoechstens_drei_pro_quelle() {
        // 200 Meldungen einer Quelle, alle im Rest, dazwischen eine andere.
        let mut rows: Vec<ArticleRow> = (0..200).map(|i| row(i, 1, 10 * HOUR + i * 60)).collect();
        rows.push(row(500, 2, 11 * HOUR));
        rows[150].rating = Some(Rating::Relevant); // 🟡 → eigenes Band
        rows[120].read = true;
        let entries = arrange(&rows, NOW, &Open::default(), &Rules::default());
        // Keine Quelle mehr als 3 Artikel in einem Band.
        let mut per: HashMap<(Band, i64), usize> = HashMap::new();
        for e in &entries {
            if let Entry::Article { row, band } = e {
                *per.entry((*band, rows[*row].source_id)).or_default() += 1;
            }
        }
        assert!(per.values().all(|&n| n <= 3), "{per:?}");
        let bundle = entries
            .iter()
            .find_map(|e| match e {
                Entry::Bundle(b) => Some(b),
                _ => None,
            })
            .expect("ein Bündel");
        assert_eq!(bundle.source_id, 1);
        assert_eq!(bundle.band, Band::Rest);
        assert_eq!(bundle.rows.len(), 199 - 3, "200 − 🟡 − 3 gezeigt");
        assert_eq!(bundle.unread, 196 - 1, "einer gelesen");
        assert!(!bundle.open);
        // Das Bündel folgt dem letzten Gezeigten der Quelle.
        let at = entries
            .iter()
            .position(|e| matches!(e, Entry::Bundle(_)))
            .unwrap();
        assert!(matches!(entries[at - 1], Entry::Article { row, .. } if rows[row].source_id == 1));
        // Aufklappen: alle da, nach dem Bündel.
        let mut open = Open::default();
        open.toggle_bundle(bundle.key());
        let opened = arrange(&rows, NOW, &open, &Rules::default());
        let articles = opened
            .iter()
            .filter(|e| matches!(e, Entry::Article { .. }))
            .count();
        assert_eq!(articles, rows.len());
        // Gelesenes kommt nicht unter die gezeigten, solange Ungelesenes da ist.
        let shown: Vec<i64> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Article {
                    row,
                    band: Band::Rest,
                } => Some(rows[*row].id),
                _ => None,
            })
            .collect();
        assert!(!shown.contains(&120));
        assert!(shown.contains(&500));
    }

    #[test]
    fn prio_hoch_nie_tief_frueh_dringend_nie_gebuendelt() {
        let mut rows: Vec<ArticleRow> = Vec::new();
        for i in 0..10 {
            let mut high = row(i, 1, 2 * 86_400 + i);
            high.priority = Priority::High;
            rows.push(high);
            let mut low = row(100 + i, 2, 2 * 86_400 + i);
            low.priority = Priority::Low;
            rows.push(low);
            let mut hot = row(200 + i, 3, 86_400 + i);
            hot.exploited = true;
            rows.push(hot);
        }
        // Ein 🔴 von vor 9 Tagen bei der tiefen Quelle: im Bündel „Älter“ gezählt.
        for i in 0..4 {
            let mut old = row(300 + i, 2, 9 * 86_400 + i);
            old.priority = Priority::Low;
            old.rating = (i == 3).then_some(Rating::Critical);
            rows.push(old);
        }
        let entries = arrange(&rows, NOW, &Open::default(), &Rules::default());
        let count = |band: Band, source: i64| {
            entries
                .iter()
                .filter(|e| matches!(e, Entry::Article { row, band: b } if *b == band && rows[*row].source_id == source))
                .count()
        };
        assert_eq!(
            count(Band::Important, 1),
            10,
            "Prio hoch: alle, als wichtig"
        );
        assert_eq!(count(Band::Rest, 2), 1, "Prio tief: einer");
        assert_eq!(count(Band::Urgent, 3), 10, "Dringendes nie gebündelt");
        let bundles: Vec<&Bundle> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Bundle(b) => Some(b),
                _ => None,
            })
            .collect();
        assert_eq!(bundles.len(), 2);
        assert_eq!((bundles[0].band, bundles[0].rows.len()), (Band::Rest, 9));
        let older = bundles[1];
        assert_eq!((older.band, older.rows.len()), (Band::Older, 3));
        // Der 🔴 wird zuerst gezeigt (wichtigste zuerst), nicht gebündelt.
        assert_eq!(older.urgent, 0);
        assert_eq!(count(Band::Older, 2), 1);
        // Bündel aufgeklappt, in Anzeigereihenfolge: dahinter seine Artikel.
        let mut open = Open::default();
        open.toggle_bundle(older.key());
        let entries = arrange(&rows, NOW, &open, &Rules::default());
        let (_, entries) = in_display_order(rows.clone(), entries);
        let at = entries
            .iter()
            .position(|e| matches!(e, Entry::Bundle(b) if b.band == Band::Older))
            .unwrap();
        let Entry::Bundle(b) = &entries[at] else {
            unreachable!()
        };
        assert!(b.open);
        for (k, &r) in b.rows.iter().enumerate() {
            assert_eq!(
                entries[at + 1 + k],
                Entry::Article {
                    row: r,
                    band: Band::Older
                }
            );
        }
    }

    #[test]
    fn dreitausend_artikel_unter_einem_frame() {
        // 3000 Artikel aus 30 Quellen, eine davon mit 500 am Stück.
        let rows: Vec<ArticleRow> = (0..3000)
            .map(|i| {
                let source = if i < 500 { 1 } else { 2 + i % 29 };
                let mut r = row(i, source, (i * 337) % (12 * 86_400));
                r.rating = match i % 50 {
                    0 => Some(Rating::Critical),
                    1..=4 => Some(Rating::Relevant),
                    _ => None,
                };
                r
            })
            .collect();
        let rules = Rules::default();
        let open = Open::default();
        let start = std::time::Instant::now();
        let mut entries = Vec::new();
        for _ in 0..10 {
            entries = arrange(&rows, NOW, &open, &rules);
        }
        let each = start.elapsed() / 10;
        println!(
            "Bänder + Bündeln, 3000 Artikel: {each:?}, {} Einträge",
            entries.len()
        );
        // Debug-Build: grosszügig; Release misst der Plan (Ziel ≪ 16 ms).
        assert!(each.as_millis() < 200, "{each:?}");
        assert!(entries.len() < 600, "{}", entries.len());
    }
}
