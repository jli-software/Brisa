//! Three-way merge: what this device has (`local`), what is in the folder
//! (`remote`) and what both had at the last sync (`base`).
//!
//! A change on one side wins over no change; the same thing changed
//! differently on both sides is a conflict: the newer side wins
//! (`prefer_local`) and a note says so. Deleted on one side and changed on
//! the other: the change stays (nothing is lost silently).

use std::collections::{BTreeMap, HashMap, HashSet};

use super::list::{
    CategoryEntry, DevEntry, GithubEntry, SourceEntry, SourceList, StatusEntry,
};

/// A settings table flattened: key path → value (tables split up, arrays
/// whole).
pub type Flat = BTreeMap<Vec<String>, toml::Value>;

pub fn flatten(table: &toml::Table) -> Flat {
    fn walk(table: &toml::Table, path: &mut Vec<String>, out: &mut Flat) {
        for (key, value) in table {
            path.push(key.clone());
            match value {
                toml::Value::Table(t) => walk(t, path, out),
                v => {
                    out.insert(path.clone(), v.clone());
                }
            }
            path.pop();
        }
    }
    let mut out = Flat::new();
    walk(table, &mut Vec::new(), &mut out);
    out
}

pub fn unflatten(flat: &Flat) -> toml::Table {
    let mut root = toml::Table::new();
    for (path, value) in flat {
        let Some((last, parents)) = path.split_last() else {
            continue;
        };
        let mut table = &mut root;
        for key in parents {
            let entry = table
                .entry(key.clone())
                .or_insert_with(|| toml::Value::Table(toml::Table::new()));
            if !entry.is_table() {
                *entry = toml::Value::Table(toml::Table::new());
            }
            table = entry.as_table_mut().expect("just made a table");
        }
        table.insert(last.clone(), value.clone());
    }
    root
}

/// One value merged; `true` if both sides changed it differently.
fn pick<T: PartialEq + Clone>(
    base: Option<&T>,
    local: Option<&T>,
    remote: Option<&T>,
    prefer_local: bool,
) -> (Option<T>, bool) {
    if local == remote || remote == base {
        (local.cloned(), false)
    } else if local == base {
        (remote.cloned(), false)
    } else {
        (if prefer_local { local } else { remote }.cloned(), true)
    }
}

/// Merges flattened settings; returns the conflicting keys too.
pub fn merge_flat(
    base: &Flat,
    local: &Flat,
    remote: &Flat,
    prefer_local: bool,
) -> (Flat, Vec<Vec<String>>) {
    let keys: std::collections::BTreeSet<&Vec<String>> = base
        .keys()
        .chain(local.keys())
        .chain(remote.keys())
        .collect();
    let mut out = Flat::new();
    let mut conflicts = Vec::new();
    for key in keys {
        let (value, conflict) = pick(base.get(key), local.get(key), remote.get(key), prefer_local);
        if conflict {
            conflicts.push(key.clone());
        }
        if let Some(v) = value {
            out.insert(key.clone(), v);
        }
    }
    (out, conflicts)
}

/// A source as the merge sees it.
#[derive(Debug, Clone, PartialEq)]
struct Src {
    title: String,
    /// Its category, lower case.
    category: String,
    interval: Option<i64>,
    priority: Option<String>,
    ticker: bool,
    extra: toml::Table,
}

#[derive(Debug, Clone, PartialEq)]
struct Cat {
    name: String,
    extra: toml::Table,
}

struct Index {
    cats: Vec<String>,
    cat: HashMap<String, Cat>,
    urls: Vec<String>,
    src: HashMap<String, Src>,
}

fn index(list: &SourceList) -> Index {
    let mut ix = Index {
        cats: Vec::new(),
        cat: HashMap::new(),
        urls: Vec::new(),
        src: HashMap::new(),
    };
    for c in &list.categories {
        let key = c.name.to_lowercase();
        ix.cats.push(key.clone());
        ix.cat.insert(
            key.clone(),
            Cat {
                name: c.name.clone(),
                extra: c.extra.clone(),
            },
        );
        for s in &c.sources {
            ix.urls.push(s.url.clone());
            ix.src.insert(
                s.url.clone(),
                Src {
                    title: s.title.clone(),
                    category: key.clone(),
                    interval: s.interval_min,
                    priority: s.priority.clone(),
                    ticker: s.ticker,
                    extra: s.extra.clone(),
                },
            );
        }
    }
    ix
}

/// The order of the merged items: from the side that reordered (both:
/// the preferred one), items only the other side has after their
/// predecessor there.
fn merge_order(
    base: &[String],
    local: &[String],
    remote: &[String],
    present: &HashSet<String>,
    prefer_local: bool,
) -> Vec<String> {
    let reordered = |side: &[String]| {
        let in_base: HashSet<&String> = base.iter().collect();
        let in_side: HashSet<&String> = side.iter().collect();
        let a: Vec<&String> = side.iter().filter(|k| in_base.contains(k)).collect();
        let b: Vec<&String> = base.iter().filter(|k| in_side.contains(k)).collect();
        a != b
    };
    let (first, second) = match (reordered(local), reordered(remote)) {
        (true, false) => (local, remote),
        (true, true) if prefer_local => (local, remote),
        _ => (remote, local),
    };
    let mut out: Vec<String> = first
        .iter()
        .filter(|k| present.contains(*k))
        .cloned()
        .collect();
    for side in [second, base] {
        for (i, key) in side.iter().enumerate() {
            if !present.contains(key) || out.contains(key) {
                continue;
            }
            // After its predecessor there, else before its successor, else
            // at the end.
            let after = side[..i]
                .iter()
                .rev()
                .find_map(|p| out.iter().position(|o| o == p));
            let before = || {
                side[i + 1..]
                    .iter()
                    .find_map(|n| out.iter().position(|o| o == n))
            };
            match (after, before()) {
                (Some(pos), _) => out.insert(pos + 1, key.clone()),
                (None, Some(pos)) => out.insert(pos, key.clone()),
                (None, None) => out.push(key.clone()),
            }
        }
    }
    out
}

/// Present after the merge? Deleted on one side and unchanged on the
/// other: gone. Deleted and changed: stays.
fn keep<T: PartialEq>(base: Option<&T>, local: Option<&T>, remote: Option<&T>) -> bool {
    match (base, local, remote) {
        (_, Some(_), Some(_)) => true,
        (None, l, r) => l.is_some() || r.is_some(),
        (Some(b), Some(l), None) => l != b,
        (Some(b), None, Some(r)) => r != b,
        (Some(_), None, None) => false,
    }
}

/// Merges source lists; the notes say what a conflict decided.
pub fn merge_sources(
    base: &SourceList,
    local: &SourceList,
    remote: &SourceList,
    prefer_local: bool,
) -> (SourceList, Vec<String>) {
    let (b, l, r) = (index(base), index(local), index(remote));
    let mut notes = Vec::new();
    let winner = if prefer_local {
        crate::t!("sync.kept_here")
    } else {
        crate::t!("sync.taken_from_other")
    };
    // Sources first: they may bring a category back.
    let all_urls: Vec<&String> = {
        let mut seen = HashSet::new();
        l.urls
            .iter()
            .chain(&r.urls)
            .chain(&b.urls)
            .filter(|u| seen.insert(*u))
            .collect()
    };
    let mut sources: HashMap<String, Src> = HashMap::new();
    for url in all_urls {
        let (bs, ls, rs) = (b.src.get(url), l.src.get(url), r.src.get(url));
        if !keep(bs, ls, rs) {
            continue;
        }
        if bs.is_some() && (ls.is_none() || rs.is_none()) {
            let s = ls.or(rs).expect("one side has it");
            notes.push(crate::t!("sync.deleted_and_changed", source = s.title));
            sources.insert(url.clone(), s.clone());
            continue;
        }
        // Title, category and interval one by one; the extra fields whole.
        let (title, c1) = pick(
            bs.map(|s| &s.title),
            ls.map(|s| &s.title),
            rs.map(|s| &s.title),
            prefer_local,
        );
        let (category, c2) = pick(
            bs.map(|s| &s.category),
            ls.map(|s| &s.category),
            rs.map(|s| &s.category),
            prefer_local,
        );
        let (interval, c3) = pick(
            bs.map(|s| &s.interval),
            ls.map(|s| &s.interval),
            rs.map(|s| &s.interval),
            prefer_local,
        );
        let (priority, c4) = pick(
            bs.map(|s| &s.priority),
            ls.map(|s| &s.priority),
            rs.map(|s| &s.priority),
            prefer_local,
        );
        let (ticker, c5) = pick(
            bs.map(|s| &s.ticker),
            ls.map(|s| &s.ticker),
            rs.map(|s| &s.ticker),
            prefer_local,
        );
        let (extra, _) = pick(
            bs.map(|s| &s.extra),
            ls.map(|s| &s.extra),
            rs.map(|s| &s.extra),
            prefer_local,
        );
        let any = ls.or(rs).expect("kept: one side has it");
        let src = Src {
            title: title.unwrap_or_else(|| any.title.clone()),
            category: category.unwrap_or_else(|| any.category.clone()),
            interval: interval.unwrap_or(any.interval),
            priority: priority.unwrap_or_else(|| any.priority.clone()),
            ticker: ticker.unwrap_or(any.ticker),
            extra: extra.unwrap_or_default(),
        };
        if c1 || c2 || c3 || c4 || c5 {
            notes.push(crate::t!(
                "sync.source_note",
                source = src.title,
                note = winner
            ));
        }
        sources.insert(url.clone(), src);
    }
    // Categories.
    let all_cats: Vec<&String> = {
        let mut seen = HashSet::new();
        l.cats
            .iter()
            .chain(&r.cats)
            .chain(&b.cats)
            .filter(|c| seen.insert(*c))
            .collect()
    };
    let mut cats: HashMap<String, Cat> = HashMap::new();
    for key in all_cats {
        let (bc, lc, rc) = (b.cat.get(key), l.cat.get(key), r.cat.get(key));
        let needed = sources.values().any(|s| &s.category == key);
        if !keep(bc, lc, rc) && !needed {
            continue;
        }
        let (name, c1) = pick(
            bc.map(|c| &c.name),
            lc.map(|c| &c.name),
            rc.map(|c| &c.name),
            prefer_local,
        );
        let (extra, _) = pick(
            bc.map(|c| &c.extra),
            lc.map(|c| &c.extra),
            rc.map(|c| &c.extra),
            prefer_local,
        );
        let any = lc.or(rc).or(bc).expect("one side has it");
        let name = name.unwrap_or_else(|| any.name.clone());
        if c1 {
            notes.push(crate::t!(
                "sync.category_note",
                category = name,
                note = winner
            ));
        }
        cats.insert(
            key.clone(),
            Cat {
                name,
                extra: extra.unwrap_or_default(),
            },
        );
    }
    let present: HashSet<String> = cats.keys().cloned().collect();
    let cat_order = merge_order(&b.cats, &l.cats, &r.cats, &present, prefer_local);
    let present_urls: HashSet<String> = sources.keys().cloned().collect();
    let url_order = merge_order(&b.urls, &l.urls, &r.urls, &present_urls, prefer_local);
    let categories = cat_order
        .iter()
        .map(|key| {
            let cat = &cats[key];
            CategoryEntry {
                name: cat.name.clone(),
                extra: cat.extra.clone(),
                sources: url_order
                    .iter()
                    .filter(|u| &sources[*u].category == key)
                    .map(|u| {
                        let s = &sources[u];
                        SourceEntry {
                            title: s.title.clone(),
                            url: u.clone(),
                            interval_min: s.interval,
                            priority: s.priority.clone(),
                            ticker: s.ticker,
                            extra: s.extra.clone(),
                        }
                    })
                    .collect(),
            }
        })
        .collect();
    let github = merge_github(base, local, remote, prefer_local, winner, &mut notes);
    let status = merge_status(base, local, remote, prefer_local);
    let dev = merge_dev(base, local, remote, prefer_local);
    // Lists of later versions: the newer side's.
    let extra = if prefer_local {
        local.extra.clone()
    } else {
        remote.extra.clone()
    };
    (
        SourceList {
            categories,
            github,
            status,
            dev,
            extra,
        },
        notes,
    )
}

/// Followed makers (stage 27): added on either side stays, gone on one
/// side unchanged on the other goes; the switched off channels as one
/// value.
fn merge_dev(
    base: &SourceList,
    local: &SourceList,
    remote: &SourceList,
    prefer_local: bool,
) -> Vec<DevEntry> {
    let find = |list: &SourceList, key: &str| -> Option<DevEntry> {
        list.dev.iter().find(|d| d.vendor == key).cloned()
    };
    let mut order: Vec<String> = Vec::new();
    for d in local.dev.iter().chain(&remote.dev).chain(&base.dev) {
        if !order.contains(&d.vendor) {
            order.push(d.vendor.clone());
        }
    }
    let mut out = Vec::new();
    for key in order {
        let (b, l, r) = (find(base, &key), find(local, &key), find(remote, &key));
        let off = |d: &Option<DevEntry>| d.as_ref().map(|d| d.off.clone());
        if !keep(off(&b).as_ref(), off(&l).as_ref(), off(&r).as_ref()) {
            continue;
        }
        let (picked, _) = pick(
            off(&b).as_ref(),
            off(&l).as_ref(),
            off(&r).as_ref(),
            prefer_local,
        );
        let mut any = if prefer_local {
            l.clone().or(r.clone())
        } else {
            r.clone().or(l.clone())
        }
        .expect("kept: one side has it");
        if let Some(o) = picked {
            any.off = o;
        }
        out.push(any);
    }
    out
}

/// Status services (stage 26): added on either side stays, gone on one
/// side unchanged on the other goes; the muted components as one value.
fn merge_status(
    base: &SourceList,
    local: &SourceList,
    remote: &SourceList,
    prefer_local: bool,
) -> Vec<StatusEntry> {
    let find = |list: &SourceList, key: &str| -> Option<StatusEntry> {
        list.status.iter().find(|s| s.url == key).cloned()
    };
    let mut order: Vec<String> = Vec::new();
    for s in local
        .status
        .iter()
        .chain(&remote.status)
        .chain(&base.status)
    {
        if !order.contains(&s.url) {
            order.push(s.url.clone());
        }
    }
    let mut out = Vec::new();
    for key in order {
        let (b, l, r) = (find(base, &key), find(local, &key), find(remote, &key));
        let muted = |s: &Option<StatusEntry>| s.as_ref().map(|s| s.muted.clone());
        if !keep(muted(&b).as_ref(), muted(&l).as_ref(), muted(&r).as_ref()) {
            continue;
        }
        let (picked, _) = pick(
            muted(&b).as_ref(),
            muted(&l).as_ref(),
            muted(&r).as_ref(),
            prefer_local,
        );
        let mut any = if prefer_local {
            l.clone().or(r.clone())
        } else {
            r.clone().or(l.clone())
        }
        .expect("kept: one side has it");
        if let Some(m) = picked {
            any.muted = m;
        }
        out.push(any);
    }
    out
}

/// Followed GitHub projects (stage 24): added on either side stays, gone
/// on one side unchanged on the other goes; the level as any value.
fn merge_github(
    base: &SourceList,
    local: &SourceList,
    remote: &SourceList,
    prefer_local: bool,
    winner: &str,
    notes: &mut Vec<String>,
) -> Vec<GithubEntry> {
    let find = |list: &SourceList, key: &str| -> Option<GithubEntry> {
        list.github
            .iter()
            .find(|g| g.repo.to_lowercase() == key)
            .cloned()
    };
    let mut order: Vec<String> = Vec::new();
    for g in local
        .github
        .iter()
        .chain(&remote.github)
        .chain(&base.github)
    {
        let key = g.repo.to_lowercase();
        if !order.contains(&key) {
            order.push(key);
        }
    }
    let mut out = Vec::new();
    for key in order {
        let (b, l, r) = (find(base, &key), find(local, &key), find(remote, &key));
        let level = |g: &Option<GithubEntry>| g.as_ref().map(|g| g.level());
        if !keep(level(&b).as_ref(), level(&l).as_ref(), level(&r).as_ref()) {
            continue;
        }
        let (picked, conflict) = pick(
            level(&b).as_ref(),
            level(&l).as_ref(),
            level(&r).as_ref(),
            prefer_local,
        );
        let any = l.clone().or(r.clone()).expect("kept: one side has it");
        if conflict {
            notes.push(crate::t!(
                "sync.github_note",
                repo = any.repo,
                note = winner
            ));
        }
        let level = picked.unwrap_or_else(|| any.level());
        out.push(GithubEntry {
            level: super::list::level_entry(level),
            ..any
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(cats: &[(&str, &[(&str, &str)])]) -> SourceList {
        SourceList {
            github: Vec::new(),
            status: Vec::new(),
            dev: Vec::new(),
            extra: Default::default(),
            categories: cats
                .iter()
                .map(|(name, sources)| CategoryEntry {
                    name: name.to_string(),
                    extra: Default::default(),
                    sources: sources
                        .iter()
                        .map(|(title, url)| SourceEntry {
                            title: title.to_string(),
                            url: format!("https://{url}/"),
                            interval_min: None,
                            priority: None,
                            ticker: false,
                            extra: Default::default(),
                        })
                        .collect(),
                })
                .collect(),
        }
    }

    fn names(list: &SourceList) -> Vec<(String, Vec<String>)> {
        list.categories
            .iter()
            .map(|c| {
                (
                    c.name.clone(),
                    c.sources.iter().map(|s| s.title.clone()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn beide_seiten_aendern_verschiedenes() {
        let base = l(&[
            ("Security", &[("A", "a"), ("B", "b")]),
            ("KI", &[("C", "c")]),
        ]);
        // Hier: A umbenannt, D neu. Dort: B gelöscht, KI zuerst, E neu.
        let local = l(&[
            ("Security", &[("A2", "a"), ("B", "b"), ("D", "d")]),
            ("KI", &[("C", "c")]),
        ]);
        let remote = l(&[
            ("KI", &[("C", "c"), ("E", "e")]),
            ("Security", &[("A", "a")]),
        ]);
        let (m, notes) = merge_sources(&base, &local, &remote, false);
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(
            names(&m),
            [
                ("KI".to_string(), vec!["C".to_string(), "E".to_string()]),
                (
                    "Security".to_string(),
                    vec!["A2".to_string(), "D".to_string()]
                ),
            ]
        );
    }

    #[test]
    fn widerspruch_neuere_gewinnt_und_loeschen_gegen_aendern() {
        let base = l(&[("Security", &[("A", "a"), ("B", "b")])]);
        let local = l(&[("Security", &[("A hier", "a"), ("B neu", "b")])]);
        let remote = l(&[("Security", &[("A dort", "a")])]);
        let (m, notes) = merge_sources(&base, &local, &remote, true);
        assert_eq!(
            names(&m),
            [(
                "Security".to_string(),
                vec!["A hier".to_string(), "B neu".to_string()]
            )]
        );
        assert_eq!(notes.len(), 2, "{notes:?}");
        let (m, _) = merge_sources(&base, &local, &remote, false);
        assert_eq!(m.categories[0].sources[0].title, "A dort");
    }

    #[test]
    fn kuenftige_listen_der_neueren_seite_bleiben() {
        // Auch `[[github_saved]]` (0.19/0.20) bleibt so, wie es ist.
        let mut newer = SourceList::default();
        newer
            .extra
            .insert("kuenftig".into(), toml::Value::Boolean(true));
        let empty = SourceList::default();
        let (m, _) = merge_sources(&empty, &empty, &newer, false);
        assert!(m.extra.contains_key("kuenftig"));
    }

    #[test]
    fn statusdienste_zusammenfuehren() {
        let st = |entries: &[(&str, &[&str])]| SourceList {
            status: entries
                .iter()
                .map(|(url, muted)| StatusEntry {
                    url: format!("https://{url}"),
                    platform: "statuspage".into(),
                    muted: muted.iter().map(|m| m.to_string()).collect(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let base = st(&[("a.example", &[]), ("b.example", &[])]);
        // Hier: b stumm geschaltet, c neu. Dort: a entfernt, d neu.
        let local = st(&[
            ("a.example", &[]),
            ("b.example", &["API"]),
            ("c.example", &[]),
        ]);
        let remote = st(&[("b.example", &[]), ("d.example", &[])]);
        let (m, _) = merge_sources(&base, &local, &remote, false);
        let got: Vec<(&str, Vec<String>)> = m
            .status
            .iter()
            .map(|s| (s.url.as_str(), s.muted.clone()))
            .collect();
        assert_eq!(
            got,
            [
                ("https://b.example", vec!["API".to_string()]),
                ("https://c.example", vec![]),
                ("https://d.example", vec![]),
            ]
        );
    }

    #[test]
    fn hersteller_zusammenfuehren() {
        let d = |entries: &[(&str, &[&str])]| SourceList {
            dev: entries
                .iter()
                .map(|(vendor, off)| DevEntry {
                    vendor: vendor.to_string(),
                    off: off.iter().map(|m| m.to_string()).collect(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let base = d(&[("openai", &[]), ("rust", &[])]);
        // Hier: Forum bei OpenAI aus, Apple neu. Dort: Rust entfernt, Gemini neu.
        let local = d(&[("openai", &["forum"]), ("rust", &[]), ("apple", &[])]);
        let remote = d(&[("openai", &[]), ("gemini", &[])]);
        let (m, _) = merge_sources(&base, &local, &remote, false);
        let got: Vec<(&str, Vec<String>)> = m
            .dev
            .iter()
            .map(|d| (d.vendor.as_str(), d.off.clone()))
            .collect();
        assert_eq!(
            got,
            [
                ("openai", vec!["forum".to_string()]),
                ("apple", vec![]),
                ("gemini", vec![]),
            ]
        );
    }

    #[test]
    fn github_projekte_zusammenfuehren() {
        use crate::github::Level;
        let g = |entries: &[(&str, Level)]| SourceList {
            categories: Vec::new(),
            status: Vec::new(),
            dev: Vec::new(),
            extra: Default::default(),
            github: entries
                .iter()
                .map(|(repo, level)| GithubEntry {
                    repo: repo.to_string(),
                    level: super::super::list::level_entry(*level),
                    extra: Default::default(),
                })
                .collect(),
        };
        let base = g(&[("a/a", Level::Important), ("b/b", Level::Important)]);
        // Hier: b entfolgt, c neu. Dort: a auf „Nur grosse“, d neu.
        let local = g(&[("a/a", Level::Important), ("c/c", Level::All)]);
        let remote = g(&[
            ("a/a", Level::Major),
            ("b/b", Level::Important),
            ("d/d", Level::Important),
        ]);
        let (m, notes) = merge_sources(&base, &local, &remote, true);
        let got: Vec<(String, Level)> = m
            .github
            .iter()
            .map(|e| (e.repo.clone(), e.level()))
            .collect();
        assert_eq!(
            got,
            [
                ("a/a".to_string(), Level::Major),
                ("c/c".to_string(), Level::All),
                ("d/d".to_string(), Level::Important),
            ]
        );
        assert!(notes.is_empty(), "{notes:?}");
        // Beide ändern die Stufe: die bevorzugte Seite gewinnt.
        let local = g(&[("a/a", Level::All)]);
        let remote = g(&[("a/a", Level::Major)]);
        let base = g(&[("a/a", Level::Important)]);
        let (m, notes) = merge_sources(&base, &local, &remote, false);
        assert_eq!(m.github[0].level(), Level::Major);
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn kategorie_geloescht_aber_dort_neue_quelle() {
        let base = l(&[("Security", &[("A", "a")]), ("Alt", &[("B", "b")])]);
        let local = l(&[("Security", &[("A", "a")])]);
        let remote = l(&[
            ("Security", &[("A", "a")]),
            ("Alt", &[("B", "b"), ("C", "c")]),
        ]);
        let (m, _) = merge_sources(&base, &local, &remote, false);
        assert_eq!(
            names(&m),
            [
                ("Security".to_string(), vec!["A".to_string()]),
                ("Alt".to_string(), vec!["C".to_string()]),
            ]
        );
    }

    #[test]
    fn einstellungen_pro_schluessel() {
        let t = |s: &str| flatten(&toml::from_str(s).unwrap());
        let base = t("[ai]\nbudget_chf = 2.0\nproducts = [\"A\"]\n");
        let local = t("[ai]\nbudget_chf = 3.0\nproducts = [\"A\"]\n[view]\ntheme = \"dark\"\n");
        let remote = t("[ai]\nbudget_chf = 4.0\nproducts = [\"A\", \"B\"]\n");
        let (m, conflicts) = merge_flat(&base, &local, &remote, false);
        let back = unflatten(&m);
        assert_eq!(back["ai"]["budget_chf"].as_float(), Some(4.0));
        assert_eq!(back["ai"]["products"].as_array().unwrap().len(), 2);
        assert_eq!(back["view"]["theme"].as_str(), Some("dark"));
        assert_eq!(
            conflicts,
            [vec!["ai".to_string(), "budget_chf".to_string()]]
        );
    }
}
