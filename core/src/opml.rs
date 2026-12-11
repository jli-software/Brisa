//! OPML: the usual file to move feeds between readers.
//!
//! Import: every folder (`<outline>` without `xmlUrl`) becomes a category,
//! every `<outline xmlUrl="…">` a source; feeds outside a folder land in
//! [`LOOSE`]. Nested folders count as the innermost one (Brisa's categories
//! are flat). Export writes one folder per category.

use crate::html;

/// Category for feeds that stand outside any folder.
pub const LOOSE: &str = "Importiert";
/// Most feeds one file may bring (a reader's whole export has a few
/// hundred; more is a mistake or an attack).
pub const MAX_FEEDS: usize = 2000;
/// Largest OPML file Brisa reads.
pub const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;

/// Reads and parses an OPML file from disk ([`MAX_FILE_BYTES`] at most).
pub fn read_file(path: &std::path::Path) -> Result<Vec<Folder>, String> {
    let size = std::fs::metadata(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(crate::t!("opml.too_big", mb = MAX_FILE_BYTES / 1024 / 1024));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text)
}

/// A folder of the file: the category name and its feeds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub name: String,
    pub feeds: Vec<Feed>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    pub title: String,
    pub url: String,
}

/// Reads an OPML file. `Err` if it is no OPML or names no feed.
pub fn parse(text: &str) -> Result<Vec<Folder>, String> {
    if !text.to_ascii_lowercase().contains("<opml") {
        return Err(crate::t!("opml.not_opml").into());
    }
    let mut folders: Vec<Folder> = Vec::new();
    // Open outlines: `Some(name)` a folder, `None` a feed written with a
    // closing tag.
    let mut open: Vec<Option<String>> = Vec::new();
    let mut count = 0usize;
    for outline in html::elements(text, &["outline"]) {
        if outline.closing {
            open.pop();
            continue;
        }
        let label = outline.attr("title").or_else(|| outline.attr("text"));
        // Only web addresses: never `file:` or `javascript:` from a file.
        match outline.attr("xmlurl").map(|u| crate::links::safe_link(&u)) {
            Some(None) => {
                if !outline.self_closing {
                    open.push(None);
                }
            }
            Some(Some(url)) => {
                count += 1;
                if count > MAX_FEEDS {
                    return Err(crate::t!("opml.too_many", n = MAX_FEEDS));
                }
                let folder = open
                    .iter()
                    .rev()
                    .flatten()
                    .next()
                    .cloned()
                    .unwrap_or_else(|| LOOSE.to_string());
                let feed = Feed {
                    title: label
                        .map(|l| html::to_line(&l))
                        .unwrap_or_else(|| url.clone()),
                    url,
                };
                match folders.iter_mut().find(|f| f.name == folder) {
                    Some(f) => f.feeds.push(feed),
                    None => folders.push(Folder {
                        name: folder,
                        feeds: vec![feed],
                    }),
                }
                if !outline.self_closing {
                    open.push(None);
                }
            }
            None if !outline.self_closing => {
                let name = label
                    .map(|l| html::to_line(&l))
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| LOOSE.to_string());
                open.push(Some(name));
            }
            None => {}
        }
    }
    if folders.iter().all(|f| f.feeds.is_empty()) {
        return Err(crate::t!("opml.no_feeds").into());
    }
    Ok(folders)
}

/// The OPML text for these folders.
pub fn write(folders: &[Folder]) -> String {
    let attr = |s: &str| html_escape::encode_double_quoted_attribute(s).into_owned();
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head>\n    \
         <title>Brisa</title>\n  </head>\n  <body>\n",
    );
    for folder in folders {
        let name = attr(&folder.name);
        out.push_str(&format!("    <outline text=\"{name}\" title=\"{name}\">\n"));
        for feed in &folder.feeds {
            let title = attr(&feed.title);
            out.push_str(&format!(
                "      <outline type=\"rss\" text=\"{title}\" title=\"{title}\" xmlUrl=\"{}\"/>\n",
                attr(&feed.url)
            ));
        }
        out.push_str("    </outline>\n");
    }
    out.push_str("  </body>\n</opml>\n");
    out
}

/// Categories and sources of the database as folders, in their order.
pub fn from_db(db: &crate::db::Db) -> rusqlite::Result<Vec<Folder>> {
    let sources = db.sources()?;
    Ok(db
        .categories()?
        .into_iter()
        .map(|c| Folder {
            feeds: sources
                .iter()
                .filter(|s| s.category_id == c.id)
                .map(|s| Feed {
                    title: s.title.clone(),
                    url: s.url.clone(),
                })
                .collect(),
            name: c.name,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn testdatei() -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../testdaten/quellen.opml"),
        )
        .unwrap()
    }

    #[test]
    fn ordner_werden_kategorien() {
        let folders = parse(&testdatei()).unwrap();
        let names: Vec<_> = folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["Hersteller", "Linux", "Security", LOOSE]);
        assert_eq!(folders[0].feeds.len(), 2);
        assert_eq!(folders[0].feeds[0].title, "Cisco Security Advisories");
        assert_eq!(
            folders[0].feeds[1].url, "https://example.org/feed?a=1&b=2",
            "Entitäten dekodiert"
        );
        // Verschachtelt: der innerste Ordner zählt.
        assert_eq!(folders[1].feeds[0].title, "Debian DSA");
        // Feed mit schliessendem Tag, danach wieder im richtigen Ordner.
        assert_eq!(folders[2].feeds.len(), 2);
        // Ohne Titel: die URL.
        assert_eq!(folders[3].feeds[0].title, "https://lose.example/feed");
        assert!(parse("<html></html>").is_err());
        assert!(parse("<opml><body></body></opml>").is_err());
    }

    #[test]
    fn hin_und_zurueck() {
        let folders = parse(&testdatei()).unwrap();
        let text = write(&folders);
        assert!(text.contains("&amp;b=2"), "{text}");
        assert!(text.contains("„Zitat“ &amp; mehr"), "{text}");
        assert_eq!(parse(&text).unwrap(), folders);
    }

    #[test]
    fn zu_viele_oder_fremde_adressen() {
        let many: String = (0..=MAX_FEEDS)
            .map(|i| format!(r#"<outline text="F{i}" xmlUrl="https://f.example/{i}.xml"/>"#))
            .collect();
        let err = parse(&format!("<opml><body>{many}</body></opml>")).unwrap_err();
        assert!(err.contains("2000"), "{err}");

        let odd = r#"<opml><body><outline text="Ordner">
            <outline text="Skript" xmlUrl="javascript:alert(1)"/>
            <outline text="Datei" xmlUrl="file:///etc/passwd"></outline>
            <outline text="Gut" xmlUrl="https://gut.example/feed"/>
        </outline></body></opml>"#;
        let folders = parse(odd).unwrap();
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].name, "Ordner");
        assert_eq!(folders[0].feeds.len(), 1);
        assert_eq!(folders[0].feeds[0].url, "https://gut.example/feed");

        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("gross.opml");
        std::fs::write(&big, vec![b' '; (MAX_FILE_BYTES + 1) as usize]).unwrap();
        assert!(read_file(&big).unwrap_err().contains("MB"));
        let ok = dir.path().join("ok.opml");
        std::fs::write(&ok, odd).unwrap();
        assert_eq!(read_file(&ok).unwrap()[0].feeds.len(), 1);
    }
}
