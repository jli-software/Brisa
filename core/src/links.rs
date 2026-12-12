//! Which links Brisa opens: only `http` and `https`, in the system browser.

/// The link as Brisa may open it, or `None` (other scheme, broken URL).
pub fn safe_link(link: &str) -> Option<String> {
    let url = url::Url::parse(link.trim()).ok()?;
    let web = matches!(url.scheme(), "http" | "https");
    (web && url.host_str().is_some_and(|h| !h.is_empty())).then(|| url.to_string())
}

/// The same article behind two links: without scheme, `www.`, fragment,
/// trailing slash and tracking parameters (`utm_…`, `wt_…` …), host in
/// lower case. Two feeds of one site (SRF „Das Neueste“ and „Aktuelle
/// News“) give the same article this way (0.17.3). `None`: no web link.
pub fn same_article_key(link: &str) -> Option<String> {
    let url = url::Url::parse(link.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let tracking = |k: &str| {
        let k = k.to_ascii_lowercase();
        ["utm_", "wt_", "ns_", "at_", "mc_"]
            .iter()
            .any(|p| k.starts_with(p))
            || matches!(
                k.as_str(),
                "fbclid" | "gclid" | "cmpid" | "ref" | "source" | "from" | "rss" | "feed"
            )
    };
    let query: Vec<String> = url
        .query_pairs()
        .filter(|(k, _)| !tracking(k))
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    let path = url.path().trim_end_matches('/');
    let mut key = format!("{host}{path}");
    if !query.is_empty() {
        key.push('?');
        key.push_str(&query.join("&"));
    }
    Some(key)
}

/// Resolves a relative link against the feed address.
pub fn absolute(link: &str, base: &str) -> Option<String> {
    let link = link.trim();
    if link.is_empty() {
        return None;
    }
    match url::Url::parse(link) {
        Ok(url) => Some(url.to_string()),
        Err(url::ParseError::RelativeUrlWithoutBase) => url::Url::parse(base)
            .ok()?
            .join(link)
            .ok()
            .map(|u| u.to_string()),
        Err(_) => None,
    }
}

/// Does `link` point into the own computer or the local network
/// (`localhost`, private and link-local addresses, names without a dot,
/// `.local`, `.lan`, `.internal`, `.home.arpa`)? A broken URL counts as
/// local. Brisa fetches such addresses only when the user typed them
/// (a NAS or router feed), never because a page, a feed or a redirect
/// pointed there.
///
/// Only the written host is checked: a public name that resolves to a
/// private address is not caught here.
pub fn is_local(link: &str) -> bool {
    use std::net::IpAddr;
    let Ok(url) = url::Url::parse(link.trim()) else {
        return true;
    };
    match url.host() {
        None => true,
        Some(url::Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            !name.contains('.')
                || [
                    ".localhost",
                    ".local",
                    ".lan",
                    ".internal",
                    ".home.arpa",
                    ".intranet",
                ]
                .iter()
                .any(|end| name.ends_with(end))
        }
        Some(url::Host::Ipv4(ip)) => local_ip(IpAddr::V4(ip)),
        Some(url::Host::Ipv6(ip)) => local_ip(IpAddr::V6(ip)),
    }
}

fn local_ip(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                // Carrier-grade NAT, 100.64.0.0/10.
                || (a == 100 && (64..128).contains(&b))
                || a == 0
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return local_ip(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                // Unique local fc00::/7, link-local fe80::/10.
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
        }
    }
}

/// A link the text of an article names (stage 19: listed in the card).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextLink {
    /// The words it was set on, when they say something on their own
    /// (not „hier“, not a whole sentence).
    pub label: Option<String>,
    pub url: String,
    /// Its host without `www.`.
    pub host: String,
}

impl TextLink {
    /// What the reader shows: its words, else host and the end of the
    /// path (`stardock.com › start11`).
    pub fn shown(&self) -> String {
        if let Some(label) = &self.label {
            return label.clone();
        }
        let last = url::Url::parse(&self.url)
            .ok()
            .and_then(|u| {
                u.path_segments()
                    .and_then(|mut p| p.rfind(|s| !s.is_empty()).map(str::to_string))
            })
            .unwrap_or_default();
        if last.is_empty() {
            self.host.clone()
        } else {
            format!("{} › {last}", self.host)
        }
    }
}

/// Words a link is often set on that say nothing without the sentence.
const EMPTY_LABELS: [&str; 14] = [
    "hier",
    "here",
    "link",
    "mehr",
    "more",
    "this",
    "dies",
    "weiterlesen",
    "read more",
    "quelle",
    "source",
    "via",
    "mehr dazu",
    "more info",
];

/// The links in `text` as [`crate::html::to_text`] writes them (`Wort
/// (https://…)`) or bare, in order, each once, at most `max`. Left out:
/// the article's own address (`own`), share buttons, pictures, local
/// addresses and everything but `http`/`https`.
pub fn in_text(text: &str, own: Option<&str>, max: usize) -> Vec<TextLink> {
    let own = own.and_then(safe_link);
    // „Erschien zuerst auf …“: the start page of the article's own site.
    let home = own
        .as_deref()
        .and_then(|o| url::Url::parse(o).ok())
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_string())
        });
    let own = own.map(|o| same_key(&o));
    let mut out: Vec<TextLink> = Vec::new();
    let mut seen: Vec<String> = own.into_iter().collect();
    for line in text.lines() {
        let mut from = 0;
        while out.len() < max {
            let Some(start) = next_url(line, from) else {
                break;
            };
            let quoted = start > 0 && line.as_bytes()[start - 1] == b'(';
            let rest = &line[start..];
            let len = if quoted {
                rest.find(')').unwrap_or(rest.len())
            } else {
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                rest[..end]
                    .trim_end_matches(['.', ',', ';', ':', '!', '?', '“', '”', '»', '"', '\''])
                    .len()
            };
            let raw = &rest[..len];
            let label = if quoted {
                label_before(&line[from..start - 1])
            } else {
                None
            };
            from = start + len.max(1);
            let Some(url) = safe_link(raw) else {
                continue;
            };
            let key = same_key(&url);
            if seen.contains(&key) || is_local(&url) || unwanted(&url) || start_page(&url, &home) {
                continue;
            }
            seen.push(key);
            let host = url::Url::parse(&url)
                .ok()
                .and_then(|u| {
                    u.host_str()
                        .map(|h| h.trim_start_matches("www.").to_string())
                })
                .unwrap_or_default();
            out.push(TextLink { label, url, host });
        }
    }
    out
}

/// Where the next `http://` or `https://` in `line` starts, from `from`.
fn next_url(line: &str, from: usize) -> Option<usize> {
    let at = line.get(from..)?;
    let found = [at.find("https://"), at.find("http://")]
        .into_iter()
        .flatten()
        .min()?;
    Some(from + found)
}

/// The words before ` (https://…)`: from the last sentence break, if
/// short and not empty of meaning.
fn label_before(before: &str) -> Option<String> {
    let before = before.trim_end();
    let cut = [". ", "! ", "? ", ": ", "; ", " – ", " - ", ") "]
        .iter()
        .filter_map(|b| before.rfind(b).map(|p| p + b.len()))
        .max()
        .unwrap_or(0);
    let label = before[cut..]
        .trim_start_matches(['#', '•', '>', '-', '*'])
        .trim()
        .trim_matches(['„', '“', '"', '«', '»', ','])
        .trim();
    let words = label.split_whitespace().count();
    let empty = EMPTY_LABELS.iter().any(|e| label.eq_ignore_ascii_case(e));
    (words > 0 && words <= 8 && !empty).then(|| label.to_string())
}

/// For comparing addresses: without fragment and trailing slash.
fn same_key(url: &str) -> String {
    let url = url.split('#').next().unwrap_or(url);
    url.trim_end_matches('/').to_ascii_lowercase()
}

/// The start page of `home` (the article's own site): the footer many
/// feeds add („erschien zuerst auf …“), says nothing.
fn start_page(url: &str, home: &Option<String>) -> bool {
    let (Some(home), Ok(u)) = (home, url::Url::parse(url)) else {
        return false;
    };
    u.host_str().map(|h| h.trim_start_matches("www.")) == Some(home.as_str())
        && u.path().trim_matches('/').is_empty()
}

/// Share buttons and pictures.
fn unwanted(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else {
        return true;
    };
    let host = u.host_str().unwrap_or("").trim_start_matches("www.");
    let path = u.path().to_ascii_lowercase();
    let share = match host {
        "twitter.com" | "x.com" => path.starts_with("/intent") || path.starts_with("/share"),
        "facebook.com" => path.starts_with("/sharer") || path.starts_with("/share"),
        "linkedin.com" => path.starts_with("/share") || path.contains("sharearticle"),
        "reddit.com" => path.starts_with("/submit"),
        "t.me" => path.starts_with("/share"),
        "api.whatsapp.com" | "wa.me" => true,
        _ => false,
    };
    let picture = [".jpg", ".jpeg", ".png", ".gif", ".webp", ".svg", ".avif"]
        .iter()
        .any(|e| path.ends_with(e));
    share || picture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gleicher_artikel_gleicher_schluessel() {
        let k = |l: &str| same_article_key(l);
        let srf = k("https://www.srf.ch/news/international/belgien-regierung");
        assert_eq!(
            srf.as_deref(),
            Some("srf.ch/news/international/belgien-regierung")
        );
        assert_eq!(
            k("http://srf.ch/news/international/belgien-regierung/#top"),
            srf
        );
        // Tracking weg, echte Parameter bleiben.
        assert_eq!(
            k("https://www.heise.de/news/x-1.html?wt_mc=rss.red.ho.ho.atom.beitrag.beitrag"),
            k("https://www.heise.de/news/x-1.html?utm_source=feed&utm_medium=rss")
        );
        assert_ne!(
            k("https://site.test/a.php?id=1"),
            k("https://site.test/a.php?id=2")
        );
        assert_eq!(k("https://Site.TEST/A"), Some("site.test/A".into()));
        assert_eq!(k("ftp://x.test/a"), None);
        assert_eq!(k("kein link"), None);
    }

    #[test]
    fn links_im_text() {
        let text = "## Start11\n\nMehr auf der Produktseite (https://www.stardock.com/products/start11/). \
            Teilen: Twitter (https://twitter.com/intent/tweet?u=x) \
            Bild (https://winfuture.de/a.jpg)\n\
            Hier (https://winfuture.de/news,1.html) steht der Artikel. Siehe auch https://learn.microsoft.com/x, \
            und Start11 (https://www.stardock.com/products/start11).\n\
            Lokal (http://192.168.1.1/) und ftp (ftp://x.test/a)";
        let links = in_text(text, Some("https://winfuture.de/news,1.html#top"), 10);
        let urls: Vec<&str> = links.iter().map(|l| l.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://www.stardock.com/products/start11/",
                "https://learn.microsoft.com/x"
            ],
            "eigener Artikel, Teilen, Bild, doppelt, lokal, ftp fehlen"
        );
        assert_eq!(links[0].label.as_deref(), Some("Mehr auf der Produktseite"));
        assert_eq!(links[0].host, "stardock.com");
        assert_eq!(links[1].label, None, "nackte Adresse ohne Wort");
        assert_eq!(links[1].shown(), "learn.microsoft.com › x");
        assert_eq!(links[0].shown(), "Mehr auf der Produktseite");
        // Fusszeile „erschien zuerst auf …“ (Startseite der eigenen Seite).
        let foot = "Text. Der Beitrag erschien zuerst auf The Decoder (https://the-decoder.de/).";
        assert!(in_text(foot, Some("https://the-decoder.de/artikel-1/"), 5).is_empty());
        // Leeres Wort und Satz zu lang: ohne Wort.
        let t = "Hier (https://a.test/1) und das ist ein viel zu langer Satz mit sehr vielen Wörtern (https://b.test/2)";
        let l = in_text(t, None, 10);
        assert_eq!((l[0].label.clone(), l[1].label.clone()), (None, None));
        // Höchstens max.
        assert_eq!(
            in_text(
                "https://a.test/1 https://b.test/2 https://c.test/3",
                None,
                2
            )
            .len(),
            2
        );
    }

    #[test]
    fn nur_http_und_https() {
        assert_eq!(
            safe_link(" https://example.com/a b "),
            Some("https://example.com/a%20b".into())
        );
        assert!(safe_link("http://example.com").is_some());
        assert_eq!(safe_link("javascript:alert(1)"), None);
        assert_eq!(safe_link("file:///C:/Windows/system32/calc.exe"), None);
        assert_eq!(safe_link("ms-settings:"), None);
        assert_eq!(safe_link("data:text/html,<b>x</b>"), None);
        assert_eq!(safe_link("kein link"), None);
    }

    #[test]
    fn relative_links() {
        assert_eq!(
            absolute("/news/1", "https://example.com/feed.xml").as_deref(),
            Some("https://example.com/news/1")
        );
        assert_eq!(
            absolute("https://other.example/x", "https://example.com/").as_deref(),
            Some("https://other.example/x")
        );
        assert_eq!(absolute("  ", "https://example.com/"), None);
    }

    #[test]
    fn lokale_adressen() {
        for local in [
            "http://localhost/feed",
            "http://LOCALHOST:8080/",
            "http://app.localhost/",
            "http://127.0.0.1/",
            "http://127.1.2.3:9000/x",
            "http://10.0.0.5/",
            "http://172.16.0.1/",
            "http://192.168.1.1/rss",
            "http://169.254.169.254/latest/meta-data/",
            "http://100.64.1.1/",
            "http://0.0.0.0/",
            "http://[::1]/",
            "http://[fd00::1]/",
            "http://[fe80::1]/",
            "http://[::ffff:192.168.0.1]/",
            "http://router/",
            "http://nas.local/feed",
            "http://box.lan/",
            "http://metadata.google.internal/",
            "kaputt",
        ] {
            assert!(is_local(local), "{local}");
        }
        for public in [
            "https://www.golem.de/",
            "https://8.8.8.8/",
            "https://[2606:4700::1111]/",
            "https://100.128.0.1/",
            "https://172.32.0.1/",
        ] {
            assert!(!is_local(public), "{public}");
        }
    }
}
