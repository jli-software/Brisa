//! Fetching over HTTP: timeout, size limit, neutral user agent.
//!
//! Four kinds of requests ([`Kind`]): feeds, an address the user typed
//! (a feed or a page that names one), the head of an article page (for its
//! preview image) and images.
//!
//! Feeds are fetched conditionally: the fetcher remembers `ETag` and
//! `Last-Modified` of each feed (in memory, for this run) and sends them
//! along; an unchanged feed answers 304 without a body
//! ([`Fetched::not_modified`]).

use std::collections::HashMap;
use std::io::Read as _;
use std::sync::Mutex;
use std::time::Duration;

/// Largest answer Brisa accepts (feeds, images).
pub const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// Most of an article page Brisa reads, looking for its head.
pub const PAGE_MAX_BYTES: u64 = 1024 * 1024;
/// Whole request, including the body.
pub const TIMEOUT: Duration = Duration::from_secs(30);
/// Pages and images: shorter, they only decorate.
pub const IMAGE_TIMEOUT: Duration = Duration::from_secs(20);
/// Feeds tried while looking for a site's feeds: many at once, the user
/// waits.
pub const CANDIDATE_TIMEOUT: Duration = Duration::from_secs(10);
/// Most redirects Brisa follows.
pub const MAX_REDIRECTS: usize = 5;

/// What a request is for: decides the accepted types and the limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// RSS/Atom/JSON Feed, at most [`MAX_BYTES`]; conditional.
    Feed,
    /// An address the user typed: a feed or a web page, at most
    /// [`MAX_BYTES`], never conditional.
    Check,
    /// A feed or feed overview page Brisa tries while looking for a site's
    /// feeds ([`crate::discover`]): like [`Kind::Check`], with a shorter
    /// timeout and never into the local network.
    Candidate,
    /// An HTML page, read only up to `</head>` (at most [`PAGE_MAX_BYTES`]).
    Page,
    /// The whole page of an article ([`crate::page`]): HTML, at most
    /// [`ARTICLE_MAX_BYTES`], [`CANDIDATE_TIMEOUT`] (the reader waits),
    /// never into the local network.
    Article,
    /// An image: `Content-Type: image/*` without SVG, at most [`MAX_BYTES`].
    Image,
    /// The logo of a site, at most [`MAX_BYTES`]. Servers send icons under
    /// any type (`text/plain`, none at all), so only a page or an SVG is
    /// refused here; what it really is shows when it is decoded.
    Icon,
    /// A whole page, feed or API answer of GitHub (stage 24): HTML, Atom
    /// or JSON, at most [`MAX_BYTES`], never conditional, only from
    /// `github.com` and `api.github.com`.
    Github,
    /// A status page or its API (stage 26): JSON, a feed or HTML, at most
    /// [`MAX_BYTES`], [`STATUS_TIMEOUT`], never into the local network;
    /// conditional, and on a `304` the body of the last answer comes back
    /// (with [`Fetched::not_modified`] set), so adapters always read one.
    Status,
    /// A maker's changelog, deprecation page or feed (stage 27): Markdown,
    /// HTML, a feed (also one sent as `text/plain`), at most
    /// [`CHANGELOG_MAX_BYTES`] (the Codex feed has 4.6 MB, Graph 5 MB),
    /// never into the local network; conditional like a feed.
    Changelog,
}

/// Largest changelog Brisa reads.
pub const CHANGELOG_MAX_BYTES: u64 = 12 * 1024 * 1024;

/// Largest article page Brisa reads.
pub const ARTICLE_MAX_BYTES: u64 = 3 * 1024 * 1024;

/// Status pages: short, Brisa asks again soon anyway.
pub const STATUS_TIMEOUT: Duration = Duration::from_secs(15);

/// Headers a status page is recognised by ([`crate::status::detect`]).
pub const KEPT_HEADERS: [&str; 4] = [
    "x-statuspage-version",
    "content-security-policy",
    "x-status-page-id",
    "server",
];

/// An answer: its `Content-Type` and body.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fetched {
    pub content_type: Option<String>,
    pub body: Vec<u8>,
    /// HTTP 304: the feed is as it was at the last fetch; no body.
    pub not_modified: bool,
    /// Where the answer came from after redirects, if not from the
    /// requested URL (relative links resolve against it).
    pub final_url: Option<String>,
    /// [`KEPT_HEADERS`] of the answer (names in lower case), only for
    /// [`Kind::Check`] and [`Kind::Status`].
    pub headers: Vec<(String, String)>,
}

/// Fetches a URL; in the app [`Fetcher::fetch`], in tests a fake.
pub type FetchFn<'a> = dyn Fn(&str, Kind) -> Result<Fetched, String> + Sync + 'a;

/// Errors that mean „no network right now“: try again later instead of
/// giving up on an image.
pub fn is_offline(error: &str) -> bool {
    use crate::i18n::{Lang, text_in};
    // In either language: the language may have changed meanwhile.
    Lang::ALL
        .into_iter()
        .any(|l| error == text_in(l, "fetch.timeout") || error == text_in(l, "fetch.no_connection"))
}

/// ETag and Last-Modified of a feed's last answer.
type Validators = (Option<String>, Option<String>);

/// Validators and body of a status page's last answer.
type Kept = (Validators, Option<String>, Vec<u8>);

/// An HTTP client for feeds. Blocking: call it from a background thread.
pub struct Fetcher {
    client: reqwest::blocking::Client,
    /// `ETag` and `Last-Modified` of each feed fetched in this run.
    validators: Mutex<HashMap<String, Validators>>,
    /// Status pages: validators, content type and body of the last answer.
    status: Mutex<HashMap<String, Kept>>,
}

impl Fetcher {
    pub fn new() -> Result<Self, String> {
        let client = crate::net::builder(TIMEOUT)
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                let first = attempt.previous().first().map(|u| u.as_str());
                match redirect_check(first, attempt.url(), attempt.previous().len()) {
                    Ok(()) => attempt.follow(),
                    Err(stop) => attempt.error(stop),
                }
            }))
            .https_only(false)
            .build()
            .map_err(|e| format!("HTTP-Client: {e}"))?;
        Ok(Self {
            client,
            validators: Mutex::new(HashMap::new()),
            status: Mutex::new(HashMap::new()),
        })
    }

    /// The body of a feed at `url`, at most [`MAX_BYTES`].
    pub fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        self.fetch(url, Kind::Feed).map(|f| f.body)
    }

    /// Fetches `url` as `kind`.
    pub fn fetch(&self, url: &str, kind: Kind) -> Result<Fetched, String> {
        if crate::links::safe_link(url).is_none() {
            return Err(crate::t!("error.only_http").into());
        }
        // Only what the user typed or chose as a source may be local; a
        // page, a feed or an image must not make Brisa knock on the router.
        if kind == Kind::Github && !is_github(url) {
            return Err(crate::t!("fetch.not_github").into());
        }
        if matches!(
            kind,
            Kind::Candidate
                | Kind::Page
                | Kind::Article
                | Kind::Image
                | Kind::Icon
                | Kind::Status
                | Kind::Changelog
        ) && crate::links::is_local(url)
        {
            return Err(crate::t!("fetch.local").into());
        }
        let (accept, timeout) = match kind {
            Kind::Feed => (
                "application/rss+xml, application/atom+xml, application/feed+json, \
                 application/xml;q=0.9, text/xml;q=0.9, */*;q=0.5",
                TIMEOUT,
            ),
            Kind::Check => (
                "application/rss+xml, application/atom+xml, application/feed+json, \
                 application/xml;q=0.9, text/xml;q=0.9, text/html;q=0.8, */*;q=0.5",
                TIMEOUT,
            ),
            Kind::Candidate => (
                "application/rss+xml, application/atom+xml, application/feed+json, \
                 application/xml;q=0.9, text/xml;q=0.9, text/html;q=0.8, */*;q=0.5",
                CANDIDATE_TIMEOUT,
            ),
            Kind::Page => ("text/html, application/xhtml+xml;q=0.9", IMAGE_TIMEOUT),
            Kind::Article => ("text/html, application/xhtml+xml;q=0.9", CANDIDATE_TIMEOUT),
            Kind::Github => (
                "text/html, application/json;q=0.9, application/atom+xml;q=0.9",
                TIMEOUT,
            ),
            Kind::Image => (
                "image/webp, image/jpeg, image/png, image/gif;q=0.9",
                IMAGE_TIMEOUT,
            ),
            Kind::Icon => (
                "image/png, image/webp, image/x-icon, image/*;q=0.8, */*;q=0.5",
                IMAGE_TIMEOUT,
            ),
            Kind::Changelog => (
                "text/markdown, text/plain;q=0.9, application/rss+xml;q=0.9, \
                 application/atom+xml;q=0.9, application/xml;q=0.8, text/xml;q=0.8, \
                 text/html;q=0.7, */*;q=0.5",
                TIMEOUT,
            ),
            Kind::Status => (
                "application/json, application/atom+xml;q=0.9, application/rss+xml;q=0.9, \
                 text/xml;q=0.8, text/html;q=0.7, */*;q=0.5",
                STATUS_TIMEOUT,
            ),
        };
        let mut request = self
            .client
            .get(url)
            .header(reqwest::header::ACCEPT, accept)
            .timeout(timeout);
        if matches!(kind, Kind::Feed | Kind::Changelog)
            && let Some((etag, modified)) = self
                .validators
                .lock()
                .ok()
                .and_then(|v| v.get(url).cloned())
        {
            if let Some(etag) = etag {
                request = request.header(reqwest::header::IF_NONE_MATCH, etag);
            }
            if let Some(modified) = modified {
                request = request.header(reqwest::header::IF_MODIFIED_SINCE, modified);
            }
        }
        if kind == Kind::Status
            && let Some(((etag, modified), _, _)) =
                self.status.lock().ok().and_then(|v| v.get(url).cloned())
        {
            if let Some(etag) = etag {
                request = request.header(reqwest::header::IF_NONE_MATCH, etag);
            }
            if let Some(modified) = modified {
                request = request.header(reqwest::header::IF_MODIFIED_SINCE, modified);
            }
        }
        let response = request.send().map_err(describe)?;
        let status = response.status();
        let final_url = Some(response.url().to_string()).filter(|u| u != url);
        if matches!(kind, Kind::Feed | Kind::Changelog)
            && status == reqwest::StatusCode::NOT_MODIFIED
        {
            return Ok(Fetched {
                not_modified: true,
                final_url,
                ..Fetched::default()
            });
        }
        if kind == Kind::Status
            && status == reqwest::StatusCode::NOT_MODIFIED
            && let Some((_, content_type, body)) =
                self.status.lock().ok().and_then(|v| v.get(url).cloned())
        {
            return Ok(Fetched {
                content_type,
                body,
                not_modified: true,
                final_url,
                headers: Vec::new(),
            });
        }
        if !status.is_success() {
            return Err(http_error(status.as_u16(), response.headers()));
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|v| v.trim().to_ascii_lowercase());
        check_type(kind, content_type.as_deref())?;
        let header = |name| {
            response
                .headers()
                .get(name)
                .and_then(|v: &reqwest::header::HeaderValue| v.to_str().ok())
                .map(str::to_string)
        };
        let validators = (
            header(reqwest::header::ETAG),
            header(reqwest::header::LAST_MODIFIED),
        );
        let headers: Vec<(String, String)> = if matches!(kind, Kind::Check | Kind::Status) {
            KEPT_HEADERS
                .iter()
                .filter_map(|name| {
                    response
                        .headers()
                        .get(*name)
                        .and_then(|v| v.to_str().ok())
                        .map(|v| (name.to_string(), v.to_string()))
                })
                .collect()
        } else {
            Vec::new()
        };
        let body = match kind {
            Kind::Page => read_head(response, PAGE_MAX_BYTES)?,
            Kind::Article => read_limited(response, ARTICLE_MAX_BYTES)?,
            Kind::Changelog => {
                if response
                    .content_length()
                    .is_some_and(|n| n > CHANGELOG_MAX_BYTES)
                {
                    return Err(too_big());
                }
                read_limited(response, CHANGELOG_MAX_BYTES)?
            }
            Kind::Feed
            | Kind::Check
            | Kind::Candidate
            | Kind::Image
            | Kind::Icon
            | Kind::Github
            | Kind::Status => {
                if response.content_length().is_some_and(|n| n > MAX_BYTES) {
                    return Err(too_big());
                }
                read_limited(response, MAX_BYTES)?
            }
        };
        if matches!(kind, Kind::Feed | Kind::Changelog)
            && let Ok(mut known) = self.validators.lock()
        {
            if validators == (None, None) {
                known.remove(url);
            } else {
                known.insert(url.to_string(), validators.clone());
            }
        }
        if kind == Kind::Status
            && let Ok(mut kept) = self.status.lock()
        {
            if validators == (None, None) {
                kept.remove(url);
            } else {
                kept.insert(
                    url.to_string(),
                    (validators, content_type.clone(), body.clone()),
                );
            }
        }
        Ok(Fetched {
            content_type,
            body,
            not_modified: false,
            final_url,
            headers,
        })
    }
}

/// `HTTP 404`; for 403 and 429 with how long to wait, if the server says
/// (`HTTP 429 retry-after=60`, `HTTP 403 reset=1797000000`; read by
/// [`crate::github::rate::pause_until`]).
pub fn http_error(status: u16, headers: &reqwest::header::HeaderMap) -> String {
    let mut text = format!("HTTP {status}");
    if status == 403 || status == 429 || status == 503 {
        let number = |name: &str| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<i64>().ok())
        };
        if let Some(seconds) = number("retry-after") {
            text.push_str(&format!(" retry-after={seconds}"));
        }
        if let Some(reset) = number("x-ratelimit-reset") {
            text.push_str(&format!(" reset={reset}"));
        }
    }
    text
}

/// Only GitHub itself (pages, feeds, download lists, the search API).
pub fn is_github(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && matches!(u.host_str(), Some("github.com" | "api.github.com"))
            && u.port().is_none()
    })
}

/// Is `content_type` right for `kind`? Feeds: anything (servers send all
/// sorts). Pages: HTML. Images: `image/*`, but never SVG.
pub fn check_type(kind: Kind, content_type: Option<&str>) -> Result<(), String> {
    let ct = content_type.unwrap_or("").to_ascii_lowercase();
    match kind {
        Kind::Feed | Kind::Check | Kind::Candidate | Kind::Status | Kind::Changelog => Ok(()),
        Kind::Page | Kind::Article if ct.is_empty() || ct.contains("html") => Ok(()),
        Kind::Page | Kind::Article => Err(crate::t!("fetch.not_html", kind = ct)),
        Kind::Github
            if ct.is_empty()
                || ct.contains("html")
                || ct.contains("json")
                || ct.contains("xml") =>
        {
            Ok(())
        }
        Kind::Github => Err(crate::t!("fetch.not_html", kind = ct)),
        Kind::Image if ct.starts_with("image/") && !ct.contains("svg") => Ok(()),
        Kind::Icon if !ct.contains("svg") && !ct.contains("html") => Ok(()),
        Kind::Image | Kind::Icon => Err(crate::t!(
            "fetch.not_raster",
            kind = if ct.is_empty() {
                crate::t!("fetch.no_type")
            } else {
                &ct
            }
        )),
    }
}

/// Reads a page up to its `</head>` (or `<body`), at most `limit` bytes.
/// A longer page is not an error: the head is what counts.
pub fn read_head(mut reader: impl std::io::Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    while (body.len() as u64) < limit {
        let want = chunk.len().min((limit - body.len() as u64) as usize);
        let n = reader
            .read(&mut chunk[..want])
            .map_err(|e| crate::t!("fetch.read_aborted", error = e))?;
        if n == 0 {
            break;
        }
        // Look only at the new part (plus a little before it).
        let from = body.len().saturating_sub(8);
        body.extend_from_slice(&chunk[..n]);
        let window = String::from_utf8_lossy(&body[from..]).to_ascii_lowercase();
        if window.contains("</head") || window.contains("<body") {
            break;
        }
    }
    Ok(body)
}

/// Reads at most `limit` bytes; more is an error, not a cut.
pub fn read_limited(reader: impl std::io::Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut body)
        .map_err(|e| crate::t!("fetch.read_aborted", error = e))?;
    if body.len() as u64 > limit {
        return Err(too_big());
    }
    Ok(body)
}

/// Why Brisa stops following redirects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedirectStop {
    /// More than [`MAX_REDIRECTS`].
    TooMany,
    /// To something other than `http`/`https` (`file:`, `javascript:` …).
    NotWeb,
    /// From a public address into the local network ([`crate::links::is_local`]).
    IntoLocal,
}

impl std::fmt::Display for RedirectStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            RedirectStop::TooMany => crate::t!("fetch.redirects"),
            RedirectStop::NotWeb => crate::t!("error.only_http"),
            RedirectStop::IntoLocal => crate::t!("fetch.local_redirect"),
        })
    }
}

impl std::error::Error for RedirectStop {}

/// May Brisa follow a redirect to `next`? `first` is the URL it started
/// at, `hops` how many redirects it followed so far.
pub fn redirect_check(
    first: Option<&str>,
    next: &url::Url,
    hops: usize,
) -> Result<(), RedirectStop> {
    if hops >= MAX_REDIRECTS {
        return Err(RedirectStop::TooMany);
    }
    if !matches!(next.scheme(), "http" | "https") {
        return Err(RedirectStop::NotWeb);
    }
    if crate::links::is_local(next.as_str()) && !first.is_some_and(crate::links::is_local) {
        return Err(RedirectStop::IntoLocal);
    }
    Ok(())
}

fn too_big() -> String {
    crate::t!("fetch.too_big", mb = MAX_BYTES / 1024 / 1024)
}

fn describe(e: reqwest::Error) -> String {
    if e.is_timeout() {
        crate::t!("fetch.timeout").into()
    } else if e.is_connect() {
        crate::t!("fetch.no_connection").into()
    } else if e.is_redirect() {
        // Our own reason, if the redirect policy stopped it.
        let mut source = std::error::Error::source(&e);
        while let Some(err) = source {
            if let Some(stop) = err.downcast_ref::<RedirectStop>() {
                return stop.to_string();
            }
            source = err.source();
        }
        crate::t!("fetch.redirects").into()
    } else {
        // Without the URL: it is already in the source.
        e.without_url().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grenze_wird_eingehalten() {
        let data = [b'x'; 100];
        assert_eq!(read_limited(&data[..], 100).unwrap().len(), 100);
        let err = read_limited(&data[..], 99).unwrap_err();
        assert!(err.contains("grösser als"), "{err}");
    }

    #[test]
    fn seitenkopf_reicht() {
        let mut page =
            b"<html><head><meta property=\"og:image\" content=\"x\"></head><body>".to_vec();
        page.extend(std::iter::repeat_n(b'x', 100_000));
        let head = read_head(&page[..], 1024 * 1024).unwrap();
        assert!(head.len() < 40_000, "{}", head.len());
        assert!(String::from_utf8_lossy(&head).contains("</head>"));
        // Ohne </head>: höchstens bis zur Grenze, kein Fehler.
        let long = vec![b'y'; 50_000];
        assert_eq!(read_head(&long[..], 20_000).unwrap().len(), 20_000);
    }

    #[test]
    fn nur_rasterbilder() {
        assert!(check_type(Kind::Image, Some("image/jpeg")).is_ok());
        assert!(check_type(Kind::Image, Some("image/webp")).is_ok());
        assert!(check_type(Kind::Image, Some("image/svg+xml")).is_err());
        assert!(check_type(Kind::Image, Some("text/html; charset=utf-8")).is_err());
        assert!(check_type(Kind::Image, None).is_err());
        // Icons kommen mit jedem Typ, nur nicht als Seite oder SVG.
        assert!(check_type(Kind::Icon, Some("text/plain")).is_ok());
        assert!(check_type(Kind::Icon, None).is_ok());
        assert!(check_type(Kind::Icon, Some("text/html")).is_err());
        assert!(check_type(Kind::Icon, Some("image/svg+xml")).is_err());
        assert!(check_type(Kind::Page, Some("text/html; charset=utf-8")).is_ok());
        assert!(check_type(Kind::Page, Some("application/pdf")).is_err());
        assert!(check_type(Kind::Feed, Some("text/plain")).is_ok());
        assert!(is_offline("Keine Verbindung"));
        assert!(!is_offline("HTTP 404"));
    }

    #[test]
    fn nur_web_adressen() {
        let fetcher = Fetcher::new().unwrap();
        assert!(fetcher.get("file:///C:/Windows/win.ini").is_err());
        assert!(fetcher.get("ftp://example.com/feed").is_err());
    }

    #[test]
    fn user_agent_ohne_persoenliche_daten() {
        assert_eq!(crate::user_agent(), format!("Brisa/{}", crate::VERSION));
    }

    #[test]
    fn weiterleitungen_pruefen() {
        let u = |s: &str| url::Url::parse(s).unwrap();
        let public = Some("https://news.example/feed");
        assert!(redirect_check(public, &u("https://www.news.example/feed"), 0).is_ok());
        assert_eq!(
            redirect_check(public, &u("https://a.example/"), MAX_REDIRECTS),
            Err(RedirectStop::TooMany)
        );
        assert_eq!(
            redirect_check(public, &u("file:///etc/passwd"), 1),
            Err(RedirectStop::NotWeb)
        );
        assert_eq!(
            redirect_check(public, &u("ftp://a.example/"), 1),
            Err(RedirectStop::NotWeb)
        );
        for local in [
            "http://127.0.0.1:8080/",
            "http://localhost/",
            "http://192.168.1.1/admin",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]/",
        ] {
            assert_eq!(
                redirect_check(public, &u(local), 1),
                Err(RedirectStop::IntoLocal),
                "{local}"
            );
        }
        // Lokal zu lokal: der Nutzer hat die lokale Adresse selbst eingegeben.
        assert!(
            redirect_check(
                Some("http://nas.local/feed"),
                &u("http://192.168.1.5/feed"),
                1
            )
            .is_ok()
        );
        assert!(RedirectStop::IntoLocal.to_string().contains("lokale Netz"));
    }

    #[test]
    fn lokal_nur_fuer_eigene_adressen() {
        let fetcher = Fetcher::new().unwrap();
        // Ohne Netz: wird vor dem Abruf abgelehnt.
        for kind in [
            Kind::Candidate,
            Kind::Page,
            Kind::Image,
            Kind::Icon,
            Kind::Status,
        ] {
            let err = fetcher.fetch("http://127.0.0.1:9/x", kind).unwrap_err();
            assert!(err.contains("lokalen Netz"), "{kind:?}: {err}");
        }
    }

    #[test]
    fn gzip_bombe_gilt_nach_dem_entpacken() {
        use std::io::Write as _;
        // 20 MB Nullen, gepackt rund 20 KB: reqwest entpackt beim Lesen,
        // `read_limited` zählt die entpackten Bytes.
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        let zeros = vec![0u8; 1024 * 1024];
        for _ in 0..20 {
            packed.write_all(&zeros).unwrap();
        }
        let packed = packed.finish().unwrap();
        assert!(packed.len() < 100_000, "{}", packed.len());
        let err = read_limited(flate2::read::GzDecoder::new(&packed[..]), MAX_BYTES).unwrap_err();
        assert!(err.contains("grösser als"), "{err}");
    }
}
