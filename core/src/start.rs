//! A space's articles as the interface shows them (stage 18; bands of
//! stage 9 are gone): newest first, floods of one source bundled, for
//! „Leicht“ with a heading per day.
//!
//! A pure function over the list rows (after `ai::arrange` and `ai::fold`);
//! the interface only shows the [`Entry`]s – the same on every desktop and
//! later on Android.
//!
//! Bundling: a source shows at most [`Rules::per_source`] articles
//! (priority low: [`Rules::per_source_low`], high: all; what concerns the
//! user – 🔴 – is never bundled). The ones shown are its most important
//! (unread, 🔴/🟡/⭐, newest), each at its place in time; right after the
//! last of them comes one [`Bundle`] with the rest. An opened bundle lists
//! them below itself.

use std::collections::HashMap;

use crate::ai::Rating;
use crate::db::ArticleRow;
use crate::sources::Priority;

/// The numbers of the bundling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// Articles of one source before the rest is bundled.
    pub per_source: usize,
    /// The same for a source with priority low.
    pub per_source_low: usize,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            per_source: 3,
            per_source_low: 1,
        }
    }
}

/// The bundles the user opened since the start.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Open {
    pub bundles: Vec<BundleKey>,
}

impl Open {
    pub fn toggle_bundle(&mut self, key: BundleKey) {
        match self.bundles.iter().position(|x| *x == key) {
            Some(ix) => {
                self.bundles.remove(ix);
            }
            None => self.bundles.push(key),
        }
    }
}

/// A bundle is known by its source.
pub type BundleKey = i64;

/// „+197 weitere von Cisco, davon 12 dringend“.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub source_id: i64,
    pub source: String,
    /// The hidden articles, as indices into the rows, newest first.
    pub rows: Vec<usize>,
    /// Of them actively exploited.
    pub urgent: usize,
    /// Of them unread.
    pub unread: usize,
    /// Opened: its articles follow it.
    pub open: bool,
}

impl Bundle {
    pub fn key(&self) -> BundleKey {
        self.source_id
    }
}

/// One line (list) or tile (wall) of a space.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// „Leicht“: a day begins, `0` today, `1` yesterday …
    Day(i64),
    /// An article: its index into the rows.
    Article {
        row: usize,
    },
    Bundle(Bundle),
}

/// Urgent for the user: 🔴 (with the safety net, see `ai::arrange`) or
/// actively exploited.
pub fn urgent(row: &ArticleRow) -> bool {
    row.rating == Some(Rating::Critical) || row.exploited
}

/// The articles of `rows`: what is urgent of the last days on top (as
/// the band „Dringend“ was before stage 18), then newest first; floods
/// bundled.
pub fn arrange(rows: &[ArticleRow], now: i64, open: &Open, rules: &Rules) -> Vec<Entry> {
    let recent = now - crate::ai::work::WINDOW_SECS;
    let mut members: Vec<usize> = (0..rows.len()).collect();
    // Newest first; the same time: the higher id first (stable).
    members.sort_by_key(|&ix| {
        (
            !(urgent(&rows[ix]) && rows[ix].published >= recent),
            std::cmp::Reverse(rows[ix].published),
            std::cmp::Reverse(rows[ix].id),
        )
    });
    let mut out = Vec::with_capacity(rows.len().min(1_000) + 10);
    bundle(rows, &members, open, rules, &mut out);
    out
}

/// Search, one source, „Wichtigste“: every row in the given order, nothing
/// bundled.
pub fn flat(rows: &[ArticleRow]) -> Vec<Entry> {
    (0..rows.len()).map(|row| Entry::Article { row }).collect()
}

/// „Leicht“: the given rows (newest first) with a heading per day.
pub fn by_day(rows: &[ArticleRow], picked: &[usize], now: i64) -> Vec<Entry> {
    let mut out = Vec::with_capacity(picked.len() + 8);
    let mut day = None;
    for &row in picked {
        let d = crate::time::days_ago(rows[row].published, now);
        if day != Some(d) {
            day = Some(d);
            out.push(Entry::Day(d));
        }
        out.push(Entry::Article { row });
    }
    out
}

/// How many articles of a source show before bundling.
fn limit(priority: Priority, rules: &Rules) -> usize {
    match priority {
        Priority::Low => rules.per_source_low,
        Priority::Normal => rules.per_source,
        Priority::High => usize::MAX,
    }
}

/// The rows in the order the space shows them (top to bottom), then
/// those that closed bundles hide; the entries point into the new order.
/// So the n-th article on the screen is row n.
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
        if let Entry::Article { row } = e {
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
            Entry::Article { row } => *row = new_ix[*row],
            Entry::Bundle(b) => {
                for r in &mut b.rows {
                    *r = new_ix[*r];
                }
            }
            Entry::Day(_) => {}
        }
    }
    let mut slots: Vec<Option<ArticleRow>> = rows.into_iter().map(Some).collect();
    let rows = order
        .into_iter()
        .map(|old| slots[old].take().expect("each row once"))
        .collect();
    (rows, entries)
}

fn bundle(
    rows: &[ArticleRow],
    members: &[usize],
    open: &Open,
    rules: &Rules,
    out: &mut Vec<Entry>,
) {
    // Per source: its members in order. What concerns the user never
    // hides in a bundle.
    let mut by_source: HashMap<i64, Vec<usize>> = HashMap::new();
    for &ix in members {
        if rows[ix].rating != Some(Rating::Critical) {
            by_source.entry(rows[ix].source_id).or_default().push(ix);
        }
    }
    let mut hidden: HashMap<i64, Vec<usize>> = HashMap::new();
    let mut shown = vec![true; rows.len()];
    let mut last_shown: HashMap<i64, usize> = HashMap::new();
    for (source, list) in &by_source {
        let keep = limit(rows[list[0]].priority, rules);
        if list.len() <= keep {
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
        for &ix in ranked.iter().skip(keep) {
            shown[ix] = false;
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
        out.push(Entry::Article { row: ix });
        let source = rows[ix].source_id;
        if last_shown.get(&source) != Some(&ix) {
            continue;
        }
        let rest = hidden.remove(&source).unwrap_or_default();
        let is_open = open.bundles.contains(&source);
        out.push(Entry::Bundle(Bundle {
            source_id: source,
            source: rows[ix].source_title.clone(),
            urgent: rest.iter().filter(|&&r| rows[r].exploited).count(),
            unread: rest.iter().filter(|&&r| !rows[r].read).count(),
            open: is_open,
            rows: rest.clone(),
        }));
        if is_open {
            out.extend(rest.into_iter().map(|row| Entry::Article { row }));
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
            colors: Default::default(),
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
            short: None,
            reason: None,
            significance: None,
        }
    }

    fn ids(rows: &[ArticleRow], entries: &[Entry]) -> Vec<String> {
        entries
            .iter()
            .map(|e| match e {
                Entry::Day(d) => format!("#{d}"),
                Entry::Article { row } => rows[*row].id.to_string(),
                Entry::Bundle(b) => format!("+{}@{}", b.rows.len(), b.source_id),
            })
            .collect()
    }

    #[test]
    fn neueste_zuerst_und_anzeigereihenfolge() {
        let rows = vec![
            row(1, 1, 10 * HOUR),
            row(2, 2, HOUR),
            row(3, 3, 3 * 86_400),
            row(4, 4, 5 * HOUR),
        ];
        let entries = arrange(&rows, NOW, &Open::default(), &Rules::default());
        assert_eq!(ids(&rows, &entries), ["2", "4", "1", "3"]);
        let (sorted, entries) = in_display_order(rows.clone(), entries);
        let shown: Vec<usize> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Article { row } => Some(*row),
                _ => None,
            })
            .collect();
        assert_eq!(shown, [0, 1, 2, 3]);
        assert_eq!(sorted[0].id, 2);
        assert_eq!(flat(&rows).len(), rows.len());
        // Betrifft dich (frisch): ganz oben; alt: bei seiner Zeit.
        let mut rows = rows;
        rows[3].rating = Some(Rating::Critical);
        rows[2].exploited = true;
        rows[2].published = NOW - 9 * 86_400;
        let entries = arrange(&rows, NOW, &Open::default(), &Rules::default());
        assert_eq!(ids(&rows, &entries), ["4", "2", "1", "3"]);
    }

    #[test]
    fn buendeln_hoechstens_drei_pro_quelle() {
        // 200 Meldungen einer Quelle, dazwischen eine andere.
        let mut rows: Vec<ArticleRow> = (0..200).map(|i| row(i, 1, 10 * HOUR + i * 60)).collect();
        rows.push(row(500, 2, 11 * HOUR));
        rows[150].rating = Some(Rating::Relevant); // 🟡 → wird gezeigt
        rows[120].read = true;
        let entries = arrange(&rows, NOW, &Open::default(), &Rules::default());
        let mut per: HashMap<i64, usize> = HashMap::new();
        for e in &entries {
            if let Entry::Article { row } = e {
                *per.entry(rows[*row].source_id).or_default() += 1;
            }
        }
        assert_eq!(per[&1], 3);
        let bundle = entries
            .iter()
            .find_map(|e| match e {
                Entry::Bundle(b) => Some(b),
                _ => None,
            })
            .expect("ein Bündel");
        assert_eq!(bundle.source_id, 1);
        assert_eq!(bundle.rows.len(), 197);
        assert_eq!(bundle.unread, 196, "einer gelesen");
        assert!(!bundle.open);
        let shown: Vec<i64> = entries
            .iter()
            .filter_map(|e| match e {
                Entry::Article { row } => Some(rows[*row].id),
                _ => None,
            })
            .collect();
        assert!(shown.contains(&150), "🟡 zuerst");
        assert!(!shown.contains(&120), "Gelesenes nicht vor Ungelesenem");
        assert!(shown.contains(&500));
        // Das Bündel folgt dem letzten Gezeigten der Quelle.
        let at = entries
            .iter()
            .position(|e| matches!(e, Entry::Bundle(_)))
            .unwrap();
        assert!(matches!(entries[at - 1], Entry::Article { row } if rows[row].source_id == 1));
        // Aufklappen: alle da, nach dem Bündel.
        let mut open = Open::default();
        open.toggle_bundle(bundle.key());
        let opened = arrange(&rows, NOW, &open, &Rules::default());
        let (_, opened) = in_display_order(rows.clone(), opened);
        let at = opened
            .iter()
            .position(|e| matches!(e, Entry::Bundle(_)))
            .unwrap();
        let Entry::Bundle(b) = &opened[at] else {
            unreachable!()
        };
        assert!(b.open);
        for (k, &r) in b.rows.iter().enumerate() {
            assert_eq!(opened[at + 1 + k], Entry::Article { row: r });
        }
    }

    #[test]
    fn prio_hoch_nie_tief_frueh_betrifft_dich_nie_gebuendelt() {
        let mut rows: Vec<ArticleRow> = Vec::new();
        for i in 0..10 {
            let mut high = row(i, 1, 2 * 86_400 + i);
            high.priority = Priority::High;
            rows.push(high);
            let mut low = row(100 + i, 2, 2 * 86_400 + i);
            low.priority = Priority::Low;
            rows.push(low);
            let mut mine = row(200 + i, 3, 86_400 + i);
            mine.rating = Some(Rating::Critical);
            rows.push(mine);
            let mut hot = row(300 + i, 4, 86_400 + i);
            hot.exploited = true;
            rows.push(hot);
        }
        let entries = arrange(&rows, NOW, &Open::default(), &Rules::default());
        let count = |source: i64| {
            entries
                .iter()
                .filter(|e| matches!(e, Entry::Article { row } if rows[*row].source_id == source))
                .count()
        };
        assert_eq!(count(1), 10, "Prio hoch: alle");
        assert_eq!(count(2), 1, "Prio tief: einer");
        assert_eq!(count(3), 10, "🔴 betrifft dich: nie gebündelt");
        assert_eq!(count(4), 3, "ausgenutzt, betrifft dich nicht: gebündelt");
        let hot = entries
            .iter()
            .find_map(|e| match e {
                Entry::Bundle(b) if b.source_id == 4 => Some(b),
                _ => None,
            })
            .unwrap();
        assert_eq!(hot.urgent, 7);
    }

    #[test]
    fn leicht_mit_tagen() {
        let rows = vec![row(1, 1, HOUR), row(2, 1, 30 * HOUR), row(3, 1, 31 * HOUR)];
        let entries = by_day(&rows, &[0, 1, 2], NOW);
        let days: Vec<&Entry> = entries
            .iter()
            .filter(|e| matches!(e, Entry::Day(_)))
            .collect();
        assert!(days.len() >= 2, "{entries:?}");
        assert!(matches!(entries[0], Entry::Day(0)));
        assert_eq!(entries.len(), 3 + days.len());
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
            "Bündeln, 3000 Artikel: {each:?}, {} Einträge",
            entries.len()
        );
        // Debug-Build: grosszügig; Release misst der Plan (Ziel ≪ 16 ms).
        assert!(each.as_millis() < 200, "{each:?}");
        assert!(entries.len() < 600, "{}", entries.len());
    }
}
