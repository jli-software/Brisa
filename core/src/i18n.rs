//! Interface texts in German and English (0.8.0).
//!
//! Every text the user sees comes from a table per language,
//! `core/locales/<code>.toml`, built into the binary and read once on first
//! use. Code names a text by its key: `t!("status.fetching")`, with values
//! `t!("status.count", n = 3)` (`{n}` in the text), singular/plural with
//! `tn!("sources.count", n)` (keys `….one` and `….other`). German is the
//! main language (Swiss spelling, no ß), English runs alongside; another
//! language is one more file and one more [`Lang`].
//!
//! Tests (below) check that both tables have the same keys, none empty,
//! the same placeholders, and that every key the code names exists – and
//! every key in the tables is used.
//!
//! The language is one value for the whole process ([`set_lang`]), so
//! background threads (fetching, AI, sync) write their messages in it too.
//! Tests pin their own thread ([`pin_thread`]) and switch only that one.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// A language of the interface.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Lang {
    #[default]
    De,
    En,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::De, Lang::En];

    /// The code in `settings.toml` and the file name of its table.
    pub fn code(self) -> &'static str {
        match self {
            Lang::De => "de",
            Lang::En => "en",
        }
    }

    /// `de`, `de-CH`, `en_US.UTF-8` → the language; others → `None`.
    pub fn from_code(tag: &str) -> Option<Lang> {
        let code = tag
            .trim()
            .split(['-', '_', '.', '@'])
            .next()?
            .to_ascii_lowercase();
        Lang::ALL.into_iter().find(|l| l.code() == code)
    }

    /// The language's own name: the same in every interface language
    /// („Deutsch“, „English“), so everyone finds theirs.
    pub fn name(self) -> &'static str {
        match self {
            Lang::De => "Deutsch",
            Lang::En => "English",
        }
    }

    fn index(self) -> u8 {
        match self {
            Lang::De => 0,
            Lang::En => 1,
        }
    }

    fn from_index(ix: u8) -> Lang {
        match ix {
            1 => Lang::En,
            _ => Lang::De,
        }
    }

    fn table(self) -> &'static str {
        match self {
            Lang::De => include_str!("../locales/de.toml"),
            Lang::En => include_str!("../locales/en.toml"),
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

thread_local! {
    /// A test's own language: set by [`pin_thread`], then [`set_lang`] on
    /// this thread changes only this.
    static PINNED: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// The language texts are in now.
pub fn lang() -> Lang {
    PINNED
        .with(Cell::get)
        .unwrap_or_else(|| Lang::from_index(CURRENT.load(Ordering::Relaxed)))
}

/// Switches the language: every text after this is in `lang`.
pub fn set_lang(lang: Lang) {
    if PINNED.with(Cell::get).is_some() {
        PINNED.with(|p| p.set(Some(lang)));
    } else {
        CURRENT.store(lang.index(), Ordering::Relaxed);
    }
}

/// For tests, which run side by side in one process: this thread gets its
/// own language, starting with `lang`, and [`set_lang`] here leaves the
/// others alone.
pub fn pin_thread(lang: Lang) {
    PINNED.with(|p| p.set(Some(lang)));
}

/// The system's language, if Brisa has it: the first of the user's
/// preferred languages that is German or English (macOS: the language
/// list; Windows: the display languages; Linux: `LANGUAGE`, `LC_ALL`,
/// `LC_MESSAGES`, `LANG`). Neither: English.
pub fn system() -> Lang {
    from_locales(sys_locale::get_locales())
}

/// The language for a tag the system hands in (`de-CH`; Android knows a
/// language per app that [`system`] does not see). Neither: English.
pub fn from_tag(tag: &str) -> Lang {
    from_locales([tag.to_string()])
}

fn from_locales(locales: impl IntoIterator<Item = String>) -> Lang {
    locales
        .into_iter()
        .find_map(|l| Lang::from_code(&l))
        .unwrap_or(Lang::En)
}

fn flatten(prefix: &str, table: toml::Table, out: &mut HashMap<String, String>) {
    for (key, value) in table {
        let key = if prefix.is_empty() {
            key
        } else {
            format!("{prefix}.{key}")
        };
        match value {
            toml::Value::Table(t) => flatten(&key, t, out),
            toml::Value::String(s) => {
                out.insert(key, s);
            }
            other => {
                out.insert(key, other.to_string());
            }
        }
    }
}

fn texts(lang: Lang) -> &'static HashMap<String, String> {
    static TABLES: [OnceLock<HashMap<String, String>>; 2] = [OnceLock::new(), OnceLock::new()];
    TABLES[usize::from(lang.index())].get_or_init(|| {
        let mut out = HashMap::new();
        // The tables are part of the binary and tested: never broken.
        let table: toml::Table = toml::from_str(lang.table()).unwrap_or_default();
        flatten("", table, &mut out);
        out
    })
}

fn lookup(lang: Lang, key: &str) -> Option<&'static str> {
    texts(lang)
        .get(key)
        .or_else(|| texts(Lang::De).get(key))
        .map(String::as_str)
}

/// The text of `key` in the current language (German if the other table
/// lacks it, the key itself if both do – the tests make sure none does).
pub fn text(key: &'static str) -> &'static str {
    text_in(lang(), key)
}

/// The text of `key` in `lang`.
pub fn text_in(lang: Lang, key: &'static str) -> &'static str {
    lookup(lang, key).unwrap_or(key)
}

/// `key.one` for 1, else `key.other`, with `{n}` filled in.
pub fn plural(key: &'static str, n: i64) -> String {
    let form = if n == 1 { "one" } else { "other" };
    let template = lookup(lang(), &format!("{key}.{form}")).unwrap_or(key);
    fill(template, &[("n", &n)])
}

/// `template` with each `{name}` replaced by its value; unknown names stay.
pub fn fill(template: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match values.iter().find(|(n, _)| *n == name) {
                    Some((_, value)) => out.push_str(&value.to_string()),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// A text by its key: `t!("key")` is a `&'static str`, `t!("key", name =
/// value, …)` a `String` with `{name}` filled in.
#[macro_export]
macro_rules! t {
    ($key:literal) => {
        $crate::i18n::text($key)
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::fill(
            $crate::i18n::text($key),
            &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+],
        )
    };
}

/// Singular or plural by `n`: `tn!("key", n)` uses `key.one` or
/// `key.other` with `{n}`; more values as with [`t!`].
#[macro_export]
macro_rules! tn {
    ($key:literal, $n:expr) => {
        $crate::i18n::plural($key, ($n) as i64)
    };
    ($key:literal, $n:expr, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::fill(
            &$crate::i18n::plural($key, ($n) as i64),
            &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+],
        )
    };
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    use super::*;

    fn keys(lang: Lang) -> BTreeSet<&'static str> {
        texts(lang).keys().map(String::as_str).collect()
    }

    fn placeholders(text: &str) -> BTreeSet<String> {
        let re = regex::Regex::new(r"\{([a-z_]+)\}").unwrap();
        re.captures_iter(text).map(|c| c[1].to_string()).collect()
    }

    #[test]
    fn beide_tabellen_lesbar_und_gleich() {
        for lang in Lang::ALL {
            let parsed: Result<toml::Table, _> = toml::from_str(lang.table());
            assert!(parsed.is_ok(), "{}.toml: {:?}", lang.code(), parsed.err());
        }
        let de = keys(Lang::De);
        let en = keys(Lang::En);
        let only_de: Vec<_> = de.difference(&en).collect();
        let only_en: Vec<_> = en.difference(&de).collect();
        assert!(only_de.is_empty(), "fehlt in en.toml: {only_de:?}");
        assert!(only_en.is_empty(), "fehlt in de.toml: {only_en:?}");
        for lang in Lang::ALL {
            for (key, text) in texts(lang) {
                assert!(!text.trim().is_empty(), "{}: {key} ist leer", lang.code());
            }
        }
        for key in &de {
            assert_eq!(
                placeholders(texts(Lang::De)[*key].as_str()),
                placeholders(texts(Lang::En)[*key].as_str()),
                "Platzhalter von {key}"
            );
        }
    }

    #[test]
    fn deutsch_ohne_scharfes_s() {
        for (key, text) in texts(Lang::De) {
            assert!(!text.contains('ß'), "{key}: {text}");
        }
    }

    /// Every `t!`/`tn!` key in the code (core, app and ffi) exists, and every
    /// key of the tables is used.
    #[test]
    fn schluessel_im_code_und_in_den_tabellen() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        for dir in ["src", "../app/src", "../ffi/src"].map(|d| root.join(d)) {
            collect_rs(&dir, &mut files);
        }
        assert!(files.len() > 20, "Quellen gefunden: {}", files.len());
        let re =
            regex::Regex::new(r#"\b(?:(tn?)!\(|text_in\([^,()]+,)\s*"([A-Za-z0-9_.]+)""#).unwrap();
        let de = keys(Lang::De);
        let mut used: BTreeMap<String, String> = BTreeMap::new();
        for file in &files {
            let code: String = std::fs::read_to_string(file)
                .unwrap()
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            for c in re.captures_iter(&code) {
                let mac = c.get(1).map_or("t", |m| m.as_str());
                used.insert(c[2].to_string(), mac.to_string());
            }
        }
        let mut missing = Vec::new();
        for (key, mac) in &used {
            let need: Vec<String> = if mac == "tn" {
                vec![format!("{key}.one"), format!("{key}.other")]
            } else {
                vec![key.clone()]
            };
            for k in need {
                if !de.contains(k.as_str()) {
                    missing.push(k);
                }
            }
        }
        assert!(missing.is_empty(), "Schlüssel fehlen: {missing:?}");
        let unused: Vec<_> = de
            .iter()
            .filter(|k| {
                !used.contains_key(**k)
                    && !k
                        .strip_suffix(".one")
                        .or_else(|| k.strip_suffix(".other"))
                        .is_some_and(|base| used.contains_key(base))
            })
            .collect();
        assert!(unused.is_empty(), "nie benutzt: {unused:?}");
    }

    fn collect_rs(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_rs(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    #[test]
    fn platzhalter_einzahl_mehrzahl() {
        assert_eq!(
            fill("{n} von {total}, {x}", &[("n", &3), ("total", &"5")]),
            "3 von 5, {x}"
        );
        assert_eq!(fill("offen {", &[]), "offen {");
        pin_thread(Lang::De);
        assert_eq!(tn!("count.sources", 1), "1 Quelle");
        assert_eq!(tn!("count.sources", 3), "3 Quellen");
        set_lang(Lang::En);
        assert_eq!(lang(), Lang::En);
        assert_eq!(tn!("count.sources", 1), "1 source");
        assert_eq!(tn!("count.sources", 0), "0 sources");
        // Other threads keep the process language.
        let other = std::thread::spawn(lang).join().unwrap();
        assert_eq!(other, Lang::from_index(CURRENT.load(Ordering::Relaxed)));
    }

    #[test]
    fn systemsprache() {
        assert_eq!(from_locales(["de-CH".to_string()]), Lang::De);
        assert_eq!(from_locales(["en-US".to_string()]), Lang::En);
        assert_eq!(
            from_locales(["fr-CH".to_string(), "de-CH".to_string()]),
            Lang::De,
            "erste, die Brisa kann"
        );
        assert_eq!(from_locales(["fr-FR".to_string()]), Lang::En);
        assert_eq!(from_tag("de-CH"), Lang::De);
        assert_eq!(from_tag("it"), Lang::En);
        assert_eq!(from_locales(Vec::new()), Lang::En);
        assert_eq!(Lang::from_code("de_CH.UTF-8"), Some(Lang::De));
        assert_eq!(Lang::from_code("C"), None);
    }
}
