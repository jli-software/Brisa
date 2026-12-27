//! HTML from feeds → plain text.
//!
//! Feed content is untrusted. Brisa never renders it: tags become paragraph
//! breaks, links become text (`label (https://…)`), scripts, styles and
//! embedded objects disappear, entities are decoded. The result is plain
//! text with paragraphs separated by one blank line.
//!
//! Blocks keep a simple mark at the start of the line, so the reader can
//! set them apart without ever rendering HTML ([`blocks`]):
//!
//! - `## ` a heading (`h1`–`h6`)
//! - `• ` an item of a list
//! - `> ` a line of a quote (`blockquote`)

use std::borrow::Cow;

/// Longest text Brisa keeps per article (characters).
pub const MAX_CHARS: usize = 200_000;

/// Elements that start and end a paragraph.
const BLOCK: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "dd",
    "div",
    "dl",
    "dt",
    "figcaption",
    "figure",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "tr",
    "ul",
];

/// Elements whose content is dropped completely.
const SKIP: &[&str] = &[
    "button", "embed", "form", "head", "iframe", "math", "noscript", "object", "script", "select",
    "style", "svg", "template", "textarea", "title", "video", "audio",
];

/// Converts feed HTML (or plain text) to plain text with block marks.
pub fn to_text(input: &str) -> String {
    convert(input, true)
}

fn convert(input: &str, marks: bool) -> String {
    if !looks_like_html(input) {
        return finish(normalize_plain(&decode(input)));
    }
    let mut w = Writer {
        marks,
        ..Writer::default()
    };
    let mut skip_until: Option<String> = None;
    // Open `<a>` elements: link target and where its text starts.
    let mut links: Vec<(Option<String>, usize)> = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let rest = &input[i..];
        if rest.starts_with("<!--") {
            i += rest.find("-->").map(|p| p + 3).unwrap_or(rest.len());
            continue;
        }
        if rest.starts_with('<')
            && let Some(tag) = parse_tag(rest)
        {
            i += tag.len;
            if let Some(name) = &skip_until {
                if tag.closing && &tag.name == name {
                    skip_until = None;
                }
                continue;
            }
            handle_tag(&tag, &mut w, &mut skip_until, &mut links);
            continue;
        }
        // Text up to the next `<` (a lone `<` is text, too).
        let start = usize::from(rest.starts_with('<'));
        let end = rest[start..]
            .find('<')
            .map(|p| p + start)
            .unwrap_or(rest.len());
        if skip_until.is_none() {
            w.text(&decode(&rest[..end]));
        }
        i += end;
    }
    finish(w.out)
}

/// Converts a title: like [`to_text`], but on one line and without marks.
pub fn to_line(input: &str) -> String {
    convert(input, false)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Byte ranges of link targets that [`to_text`] wrote as `(https://…)`,
/// so the reader can show them quieter than the text.
pub fn link_ranges(line: &str) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut from = 0;
    while let Some(start) = line[from..].find("(http").map(|p| p + from) {
        let rest = &line[start..];
        if !(rest.starts_with("(http://") || rest.starts_with("(https://")) {
            from = start + 1;
            continue;
        }
        let Some(end) = rest.find(')').map(|p| start + p + 1) else {
            break;
        };
        ranges.push(start..end);
        from = end;
    }
    ranges
}

/// Does the text contain a tag (`<p`, `</p`, `<br/>`, `<!--`)?
pub fn looks_like_html(s: &str) -> bool {
    s.match_indices('<').any(|(i, _)| {
        s[i + 1..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '/' || c == '!')
    })
}

fn decode(s: &str) -> Cow<'_, str> {
    html_escape::decode_html_entities(s)
}

fn handle_tag(
    tag: &Tag,
    w: &mut Writer,
    skip_until: &mut Option<String>,
    links: &mut Vec<(Option<String>, usize)>,
) {
    let name = tag.name.as_str();
    if SKIP.contains(&name) {
        if !tag.closing && !tag.self_closing {
            *skip_until = Some(tag.name.clone());
        }
        return;
    }
    match name {
        "br" => w.line_break(),
        "li" if !tag.closing => {
            w.newlines(1);
            w.bullet = true;
            w.items += 1;
        }
        "li" => {
            w.newlines(1);
            w.bullet = false;
            w.items = w.items.saturating_sub(1);
        }
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            w.newlines(2);
            w.heading = !tag.closing;
        }
        "blockquote" => {
            w.newlines(2);
            if tag.closing {
                w.quote = w.quote.saturating_sub(1);
            } else if !tag.self_closing {
                w.quote += 1;
            }
        }
        "td" | "th" if tag.closing => w.pending_space = true,
        "a" if !tag.closing => links.push((tag.href.clone(), w.out.len())),
        "a" => {
            if let Some((Some(href), start)) = links.pop()
                && crate::links::safe_link(&href).is_some()
            {
                let label = w.out.get(start..).unwrap_or("").trim();
                if !label.is_empty() && !label.contains(href.as_str()) {
                    w.out.push_str(" (");
                    w.out.push_str(&href);
                    w.out.push(')');
                }
            }
        }
        // Inside a list item or a quote a paragraph only starts a new line,
        // so the item or the quote stays one block.
        _ if BLOCK.contains(&name) => w.newlines(if w.items > 0 || w.quote > 0 { 1 } else { 2 }),
        _ => {}
    }
}

#[derive(Default)]
struct Writer {
    out: String,
    pending_space: bool,
    /// Write block marks (`## `, `• `, `> `).
    marks: bool,
    /// Inside `h1`–`h6`.
    heading: bool,
    /// The next text starts a list item.
    bullet: bool,
    /// Depth of `blockquote`.
    quote: usize,
    /// Depth of open `li`.
    items: usize,
}

impl Writer {
    fn text(&mut self, text: &str) {
        for c in text.chars() {
            if c.is_whitespace() {
                if !self.out.is_empty() && !self.out.ends_with(['\n', ' ']) {
                    self.pending_space = true;
                }
            } else {
                if self.out.is_empty() || self.out.ends_with('\n') {
                    self.line_marks();
                } else if self.pending_space && !self.out.ends_with(' ') {
                    self.out.push(' ');
                }
                self.pending_space = false;
                self.out.push(c);
            }
        }
    }

    /// Marks at the start of a line with text: they appear only once there
    /// is text, so an empty heading or list item leaves no mark behind.
    fn line_marks(&mut self) {
        if !self.marks {
            self.bullet = false;
            return;
        }
        if self.quote > 0 {
            self.out.push_str(QUOTE);
        }
        if self.heading {
            self.out.push_str(HEADING);
        } else if std::mem::take(&mut self.bullet) {
            self.out.push_str(BULLET);
        }
    }

    fn trailing_newlines(&self) -> usize {
        self.out.chars().rev().take_while(|c| *c == '\n').count()
    }

    /// Ends the line so that at least `n` newlines follow the text.
    fn newlines(&mut self, n: usize) {
        self.pending_space = false;
        let trimmed = self.out.trim_end_matches(' ').len();
        self.out.truncate(trimmed);
        if self.out.is_empty() {
            return;
        }
        for _ in self.trailing_newlines()..n {
            self.out.push('\n');
        }
    }

    /// `<br>`: one more line, at most one blank line.
    fn line_break(&mut self) {
        self.pending_space = false;
        let trimmed = self.out.trim_end_matches(' ').len();
        self.out.truncate(trimmed);
        if !self.out.is_empty() && self.trailing_newlines() < 2 {
            self.out.push('\n');
        }
    }
}

/// Mark of a heading in the stored text.
pub const HEADING: &str = "## ";
/// Mark of a list item.
pub const BULLET: &str = "• ";
/// Mark of a quoted line.
pub const QUOTE: &str = "> ";

/// A block of an article's text, for the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading(String),
    /// Lines of a paragraph.
    Paragraph(Vec<String>),
    /// Items of a list.
    List(Vec<String>),
    /// Lines of a quote, without the mark.
    Quote(Vec<String>),
}

/// Splits stored text into blocks. Within a paragraph, a run of list items
/// becomes its own list; text in front of or after it stays a paragraph.
pub fn blocks(text: &str) -> Vec<Block> {
    let mut out = Vec::new();
    for para in text.split("\n\n") {
        let lines: Vec<&str> = para.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        if let [line] = lines.as_slice()
            && let Some(heading) = line.strip_prefix(HEADING)
        {
            out.push(Block::Heading(heading.to_string()));
            continue;
        }
        if lines.iter().all(|l| l.starts_with(QUOTE.trim_end())) {
            let quoted = lines
                .iter()
                .map(|l| l[1..].trim_start().to_string())
                .collect();
            out.push(Block::Quote(quoted));
            continue;
        }
        let mut plain = Vec::new();
        let mut items = Vec::new();
        for line in lines {
            if let Some(item) = line.strip_prefix(BULLET) {
                if !plain.is_empty() {
                    out.push(Block::Paragraph(std::mem::take(&mut plain)));
                }
                items.push(item.to_string());
            } else {
                if !items.is_empty() {
                    out.push(Block::List(std::mem::take(&mut items)));
                }
                plain.push(line.to_string());
            }
        }
        if !plain.is_empty() {
            out.push(Block::Paragraph(plain));
        }
        if !items.is_empty() {
            out.push(Block::List(items));
        }
    }
    out
}

/// Estimated reading time in whole minutes (200 words a minute, at least 1).
pub fn reading_minutes(text: &str) -> usize {
    let words = text
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .count();
    words.div_ceil(200).max(1)
}

/// An `<img>` in feed HTML.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageTag {
    pub src: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

/// All `<img>` tags in `input`, in order (`src`, else the first `srcset`
/// entry; also `data-src` of lazy-loading pages).
pub fn images(input: &str) -> Vec<ImageTag> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(p) = input[i..].find('<') {
        let start = i + p;
        let rest = &input[start..];
        if rest.starts_with("<!--") {
            i = start + rest.find("-->").map(|q| q + 3).unwrap_or(rest.len());
            continue;
        }
        match parse_tag(rest) {
            Some(tag) => {
                if tag.name == "img" && !tag.closing {
                    let attrs = &rest[..tag.len];
                    let src = ["src", "data-src"]
                        .iter()
                        .filter_map(|a| attribute_of(attrs, a))
                        .find(|v| !v.trim().is_empty() && !v.trim().starts_with("data:"))
                        .or_else(|| {
                            attribute_of(attrs, "srcset")
                                .and_then(|s| s.split_whitespace().next().map(str::to_string))
                        });
                    if let Some(src) = src {
                        let size = |a| {
                            attribute_of(attrs, a).and_then(|v| {
                                v.trim().trim_end_matches("px").trim().parse::<u32>().ok()
                            })
                        };
                        out.push(ImageTag {
                            src: decode(src.trim()).into_owned(),
                            width: size("width"),
                            height: size("height"),
                        });
                    }
                }
                i = start + tag.len;
            }
            None => i = start + 1,
        }
    }
    out
}

/// The preview image a page names in its head: `og:image`
/// (`og:image:secure_url`, `og:image:url`), else `twitter:image`.
/// Reads only up to `</head>`.
pub fn preview_image(page: &str) -> Option<String> {
    let head_end = page
        .find("</head")
        .or_else(|| page.find("</HEAD"))
        .unwrap_or(page.len());
    let head = &page[..head_end];
    let mut og = None;
    let mut twitter = None;
    let mut i = 0;
    while let Some(p) = head[i..].find('<') {
        let start = i + p;
        let rest = &head[start..];
        let Some(tag) = parse_tag(rest) else {
            i = start + 1;
            continue;
        };
        i = start + tag.len;
        if tag.name != "meta" || tag.closing {
            continue;
        }
        let attrs = &rest[..tag.len];
        let key = attribute_of(attrs, "property")
            .or_else(|| attribute_of(attrs, "name"))
            .map(|k| k.trim().to_ascii_lowercase());
        let Some(content) = attribute_of(attrs, "content")
            .map(|c| decode(c.trim()).into_owned())
            .filter(|c| !c.is_empty())
        else {
            continue;
        };
        match key.as_deref() {
            Some("og:image" | "og:image:secure_url" | "og:image:url") => {
                og.get_or_insert(content);
            }
            Some("twitter:image" | "twitter:image:src") => {
                twitter.get_or_insert(content);
            }
            _ => {}
        }
    }
    og.or(twitter)
}

/// Icons a page names in its head (`<link rel="icon" …>`), best first: the
/// large ones (`apple-touch-icon` before others), then by size; SVG left out.
pub fn page_icons(page: &str) -> Vec<String> {
    let head_end = page.find("</head").unwrap_or(page.len());
    let head = &page[..head_end];
    let mut found: Vec<(bool, bool, u32, String)> = Vec::new();
    let mut i = 0;
    while let Some(p) = head[i..].find('<') {
        let start = i + p;
        let rest = &head[start..];
        let Some(tag) = parse_tag(rest) else {
            i = start + 1;
            continue;
        };
        i = start + tag.len;
        if tag.name != "link" || tag.closing {
            continue;
        }
        let attrs = &rest[..tag.len];
        let rel = attribute_of(attrs, "rel")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let Some(href) = attribute_of(attrs, "href")
            .map(|h| decode(h.trim()).into_owned())
            .filter(|h| !h.is_empty())
        else {
            continue;
        };
        let kind = attribute_of(attrs, "type").unwrap_or_default();
        if kind.contains("svg") || href.to_ascii_lowercase().ends_with(".svg") {
            continue;
        }
        let apple = rel.contains("apple-touch-icon");
        if !apple && !rel.split_whitespace().any(|r| r == "icon") {
            continue;
        }
        // „32x32“, „16x16 48x48“; without: what such icons usually have.
        let side = attribute_of(attrs, "sizes")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .split_whitespace()
            .filter_map(|s| s.split_once('x')?.0.parse::<u32>().ok())
            .max()
            .unwrap_or(if apple { 180 } else { 32 });
        found.push((side < crate::images::LOGO_GOOD, !apple, side, href));
    }
    found.sort_by_key(|(small, other, side, _)| (*small, *other, std::cmp::Reverse(*side)));
    found.into_iter().map(|(.., href)| href).collect()
}

/// A tag found by [`elements`]: its name, whether it closes or closes
/// itself, and its attributes (HTML entities decoded).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// Lower-case name.
    pub name: String,
    pub closing: bool,
    pub self_closing: bool,
    raw: String,
}

impl Element {
    /// The value of attribute `name` (any case), decoded and trimmed.
    pub fn attr(&self, name: &str) -> Option<String> {
        attribute_of(&self.raw, name)
            .map(|v| decode(v.trim()).trim().to_string())
            .filter(|v| !v.is_empty())
    }
}

/// The tags named `names` in `text`, in order (simple XML like OPML, or the
/// head of an HTML page).
pub fn elements(text: &str, names: &[&str]) -> Vec<Element> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(p) = text[i..].find('<') {
        let start = i + p;
        let rest = &text[start..];
        let Some(tag) = parse_tag(rest) else {
            i = start + 1;
            continue;
        };
        i = start + tag.len;
        if names.contains(&tag.name.as_str()) {
            out.push(Element {
                name: tag.name,
                closing: tag.closing,
                self_closing: tag.self_closing,
                raw: rest[..tag.len].to_string(),
            });
        }
    }
    out
}

/// Feeds a web page names in its head
/// (`<link rel="alternate" type="application/rss+xml" href="…" title="…">`,
/// also Atom and JSON Feed): absolute URL and title, in page order, each
/// URL once.
pub fn feed_links(page: &str, base: &str) -> Vec<(String, Option<String>)> {
    let mut found: Vec<(String, Option<String>)> = Vec::new();
    // The whole page: some put it after the head (a video site does).
    for link in elements(page, &["link"]) {
        if link.closing {
            continue;
        }
        let rel = link.attr("rel").unwrap_or_default().to_ascii_lowercase();
        let kind = link.attr("type").unwrap_or_default().to_ascii_lowercase();
        let is_feed = kind.contains("rss+xml")
            || kind.contains("atom+xml")
            || kind.contains("rdf+xml")
            || kind.contains("feed+json")
            || kind == "application/json+feed";
        if !rel.split_whitespace().any(|r| r == "alternate") || !is_feed {
            continue;
        }
        let Some(url) = link
            .attr("href")
            .and_then(|h| crate::links::absolute(&h, base))
        else {
            continue;
        };
        if !found.iter().any(|(u, _)| *u == url) {
            found.push((url, link.attr("title").map(|t| to_line(&t))));
        }
    }
    found
}

/// Links on a page that look like feeds (`<a href>` with `rss`, `atom`,
/// `feed` or `.xml` in the address), on the same site as `base` (its
/// domain or a subdomain of it), absolute, at most `max`. Feed overview
/// pages list their feeds like this.
pub fn feed_anchors(page: &str, base: &str, max: usize) -> Vec<String> {
    let site = |u: &str| {
        url::Url::parse(u)
            .ok()
            .and_then(|u| u.host_str().map(registrable))
    };
    let Some(home) = site(base) else {
        return Vec::new();
    };
    let mut found: Vec<String> = Vec::new();
    for a in elements(page, &["a"]) {
        if found.len() >= max {
            break;
        }
        if a.closing {
            continue;
        }
        let Some(mut parsed) = a
            .attr("href")
            .and_then(|h| crate::links::absolute(&h, base))
            .and_then(|u| crate::links::safe_link(&u))
            .and_then(|u| url::Url::parse(&u).ok())
        else {
            continue;
        };
        // `#main` is the same page.
        parsed.set_fragment(None);
        let url = parsed.to_string();
        let tail = format!(
            "{}?{}",
            parsed.path().to_ascii_lowercase(),
            parsed.query().unwrap_or_default().to_ascii_lowercase()
        );
        let feed_host = parsed
            .host_str()
            .is_some_and(|h| h.split('.').any(|l| matches!(l, "feeds" | "feed" | "rss")));
        let looks = (feed_host
            || ["rss", "atom", "/feed", "feed=", ".xml"]
                .iter()
                .any(|w| tail.contains(w)))
            && !["feedback", "feedview", "sitemap", "oembed"]
                .iter()
                .any(|w| tail.contains(w));
        if url.trim_end_matches('/') == base.split('#').next().unwrap_or(base).trim_end_matches('/')
        {
            continue;
        }
        if looks && site(&url).as_deref() == Some(home.as_str()) && !found.contains(&url) {
            found.push(url);
        }
    }
    found
}

/// The last two labels of a host (`news.example.com` → `example.com`):
/// near enough to „the same site“ for feed links.
fn registrable(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    labels[labels.len().saturating_sub(2)..].join(".")
}

/// The site's own name: `og:site_name`, else `application-name`.
pub fn site_name(page: &str) -> Option<String> {
    let head_end = page.find("</head").unwrap_or(page.len());
    elements(&page[..head_end], &["meta"])
        .into_iter()
        .find_map(|m| {
            let key = m
                .attr("property")
                .or_else(|| m.attr("name"))?
                .to_ascii_lowercase();
            matches!(key.as_str(), "og:site_name" | "application-name")
                .then(|| m.attr("content"))
                .flatten()
        })
        .map(|n| to_line(&n))
        .filter(|n| !n.is_empty() && !n.contains('/') && n.chars().count() <= 60)
}

/// Plain text: unify line ends, keep paragraphs.
fn normalize_plain(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

/// Trims every line, at most one blank line in a row, cuts very long texts.
fn finish(text: String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(&line);
    }
    if out.chars().count() > MAX_CHARS {
        let cut = out
            .char_indices()
            .nth(MAX_CHARS)
            .map(|(i, _)| i)
            .unwrap_or(out.len());
        out.truncate(cut);
        out.push_str(" …");
    }
    out
}

pub(crate) struct Tag {
    /// Bytes from `<` to `>` inclusive.
    pub(crate) len: usize,
    /// Lower-case element name; `!` for `<!DOCTYPE …>`, `?` for `<?xml …?>`.
    pub(crate) name: String,
    pub(crate) closing: bool,
    pub(crate) self_closing: bool,
    href: Option<String>,
}

/// Reads a tag at the start of `s` (which starts with `<`). `None` if it is
/// not a tag, e.g. `a < b`.
pub(crate) fn parse_tag(s: &str) -> Option<Tag> {
    let bytes = s.as_bytes();
    let mut pos = 1;
    let closing = bytes.get(pos) == Some(&b'/');
    if closing {
        pos += 1;
    }
    let name_start = pos;
    match bytes.get(pos) {
        Some(b'!') | Some(b'?') => pos += 1,
        Some(c) if c.is_ascii_alphabetic() => {
            while bytes
                .get(pos)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b':')
            {
                pos += 1;
            }
        }
        _ => return None,
    }
    let name = s[name_start..pos].to_ascii_lowercase();
    // Find the closing `>`, outside quotes.
    let mut quote = None;
    let mut end = None;
    for (i, &c) in bytes.iter().enumerate().skip(pos) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => quote = Some(c),
            None if c == b'>' => {
                end = Some(i);
                break;
            }
            None => {}
        }
    }
    let end = end?;
    let attrs = &s[pos..end];
    let self_closing = attrs.trim_end().ends_with('/');
    let href = if name == "a" && !closing {
        attribute(attrs, "href").map(|v| decode(v.trim()).into_owned())
    } else {
        None
    };
    Some(Tag {
        len: end + 1,
        name,
        closing,
        self_closing,
        href,
    })
}

/// The value of attribute `wanted` in a whole tag (`<img src="…">`).
pub(crate) fn attribute_of(tag: &str, wanted: &str) -> Option<String> {
    let inner = tag.strip_prefix('<')?.strip_suffix('>')?;
    let name_end = inner
        .find(|c: char| c.is_whitespace() || c == '/')
        .unwrap_or(inner.len());
    attribute(&inner[name_end..], wanted).map(str::to_string)
}

/// The value of attribute `wanted` in `attrs` (` href="…" class=x`).
fn attribute<'a>(attrs: &'a str, wanted: &str) -> Option<&'a str> {
    let mut rest = attrs;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            return None;
        }
        let name_end = rest
            .find(|c: char| c.is_whitespace() || c == '=' || c == '/')
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        rest = rest[name_end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (v, remaining) = match after.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let inner = &after[1..];
                    let close = inner.find(q).unwrap_or(inner.len());
                    (&inner[..close], inner.get(close + 1..).unwrap_or(""))
                }
                _ => {
                    let close = after.find(char::is_whitespace).unwrap_or(after.len());
                    (&after[..close], &after[close..])
                }
            };
            value = v;
            rest = remaining;
        }
        if name.eq_ignore_ascii_case(wanted) {
            return Some(value);
        }
        if name.is_empty() {
            // Stray character: skip it so the loop ends.
            rest = rest.get(1..).unwrap_or("");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feeds_im_kopf_einer_seite() {
        let page = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../testdaten/seite-mit-feeds.html"),
        )
        .unwrap();
        let feeds = feed_links(&page, "https://news.example/blog/");
        assert_eq!(
            feeds,
            [
                (
                    "https://news.example/feed/".to_string(),
                    Some("News Example – Alle Artikel".to_string())
                ),
                ("https://news.example/blog/atom.xml".to_string(), None),
                (
                    "https://news.example/feed.json".to_string(),
                    Some("JSON".to_string())
                ),
            ]
        );
        assert!(feed_links("<html><body>nichts</body></html>", "https://x.example/").is_empty());
    }

    #[test]
    fn absaetze_und_zeilen() {
        let html =
            "<p>Erster  Absatz\n mit Umbruch.</p><p>Zweiter<br>Zeile zwei</p><div>Drei</div>";
        assert_eq!(
            to_text(html),
            "Erster Absatz mit Umbruch.\n\nZweiter\nZeile zwei\n\nDrei"
        );
    }

    #[test]
    fn links_werden_text() {
        let html = r#"<p>Siehe <a href="https://example.com/a?x=1&amp;y=2">den Bericht</a>.</p>"#;
        assert_eq!(
            to_text(html),
            "Siehe den Bericht (https://example.com/a?x=1&y=2)."
        );
        // Link, dessen Text schon die Adresse ist: nicht doppelt.
        let html = r#"<a href="https://example.com">https://example.com</a>"#;
        assert_eq!(to_text(html), "https://example.com");
        // Nur http/https erscheint als Adresse.
        let html = r#"<a href="javascript:alert(1)">Klick</a>"#;
        assert_eq!(to_text(html), "Klick");
    }

    #[test]
    fn skripte_stile_und_bilder_verschwinden() {
        let html = "<script>alert('x<p>')</script><style>p{color:red}</style>\
                    <p>Text<img src=\"https://tracker.example/p.gif\" alt=\"x\"/></p>\
                    <iframe src=\"https://evil.example\">innen</iframe>";
        assert_eq!(to_text(html), "Text");
    }

    #[test]
    fn entities_und_kommentare() {
        let html = "<p>Gr&uuml;ezi &amp; Hoi&nbsp;Z&#252;rich &lt;script&gt;</p><!-- weg -->";
        assert_eq!(to_text(html), "Grüezi & Hoi Zürich <script>");
    }

    #[test]
    fn listen_und_ueberschriften() {
        let html = "<h2>Titel</h2><ul><li>eins</li><li>zwei</li></ul><p>Ende</p>";
        assert_eq!(to_text(html), "## Titel\n\n• eins\n• zwei\n\nEnde");
    }

    #[test]
    fn bloecke_werden_markiert() {
        let html = "<p>Einstieg.</p><h3>Was <b>passiert</b> ist</h3>\
                    <p>Text davor:</p><ul><li><p>eins</p></li><li>zwei <a href=\"https://a.example\">Link</a></li></ul>\
                    <blockquote><p>Zitat eins</p><p>Zitat zwei</p></blockquote><h2><img src=\"x.png\"></h2><p>Ende</p>";
        let text = to_text(html);
        assert_eq!(
            text,
            "Einstieg.\n\n## Was passiert ist\n\nText davor:\n\n• eins\n• zwei Link (https://a.example)\n\n\
             > Zitat eins\n> Zitat zwei\n\nEnde"
        );
        assert_eq!(
            blocks(&text),
            vec![
                Block::Paragraph(vec!["Einstieg.".into()]),
                Block::Heading("Was passiert ist".into()),
                Block::Paragraph(vec!["Text davor:".into()]),
                Block::List(vec!["eins".into(), "zwei Link (https://a.example)".into()]),
                Block::Quote(vec!["Zitat eins".into(), "Zitat zwei".into()]),
                Block::Paragraph(vec!["Ende".into()]),
            ]
        );
    }

    #[test]
    fn bloecke_aus_gemischtem_absatz() {
        let text = "Vorher:\n• a\n• b\nNachher\n\n> zitiert\n> weiter";
        assert_eq!(
            blocks(text),
            vec![
                Block::Paragraph(vec!["Vorher:".into()]),
                Block::List(vec!["a".into(), "b".into()]),
                Block::Paragraph(vec!["Nachher".into()]),
                Block::Quote(vec!["zitiert".into(), "weiter".into()]),
            ]
        );
        assert!(blocks("").is_empty());
    }

    #[test]
    fn titel_ohne_markierung() {
        assert_eq!(
            to_line("<h2>Titel</h2><blockquote>x</blockquote>"),
            "Titel x"
        );
    }

    #[test]
    fn lesezeit() {
        assert_eq!(reading_minutes(""), 1);
        assert_eq!(reading_minutes(&"Wort ".repeat(200)), 1);
        assert_eq!(reading_minutes(&"Wort ".repeat(201)), 2);
        assert_eq!(reading_minutes("• - — ## >"), 1);
    }

    #[test]
    fn bilder_im_html() {
        let html = r#"<p>x</p><img width="1" height="1" src="https://px.example/p.gif">
            <!-- <img src="https://kommentar.example/a.jpg"> -->
            <img data-src="/bild.jpg" src="data:image/gif;base64,R0l" width="800px">
            <IMG SRCSET="https://a.example/s.webp 1x, https://a.example/l.webp 2x">"#;
        let found = images(html);
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(found[0].width, Some(1));
        assert_eq!(found[1].src, "/bild.jpg");
        assert_eq!(found[1].width, Some(800));
        assert_eq!(found[2].src, "https://a.example/s.webp");
    }

    #[test]
    fn vorschaubild_und_icons_aus_dem_kopf() {
        let page = r#"<html><head><meta name="twitter:image" content="https://t.example/t.jpg">
            <meta property="og:image" content="https://o.example/o.jpg?a=1&amp;b=2" />
            <link rel="icon" type="image/svg+xml" href="/icon.svg">
            <link rel="shortcut icon" href="/favicon.ico">
            <link rel="apple-touch-icon" sizes="180x180" href="/apple.png">
            </head><body><meta property="og:image" content="https://body.example/x.jpg"></body>"#;
        assert_eq!(
            preview_image(page).as_deref(),
            Some("https://o.example/o.jpg?a=1&b=2")
        );
        assert_eq!(page_icons(page), ["/apple.png", "/favicon.ico"]);
        // Das grösste zuerst; ein kleines apple-touch-icon geht nicht vor.
        let sizes = r#"<head><link rel="icon" sizes="16x16" href="/16.png">
            <link rel="icon" sizes="32x32 48x48" href="/48.ico">
            <link rel="apple-touch-icon" sizes="57x57" href="/57.png">
            <link rel="icon" sizes="192x192" href="/192.png"></head>"#;
        assert_eq!(
            page_icons(sizes),
            ["/192.png", "/57.png", "/48.ico", "/16.png"]
        );
        let only_twitter = r#"<head><meta name="twitter:image:src" content="/t.png"></head>"#;
        assert_eq!(preview_image(only_twitter).as_deref(), Some("/t.png"));
        assert_eq!(preview_image("<head><title>x</title></head>"), None);
    }

    #[test]
    fn klartext_bleibt_mit_absaetzen() {
        assert_eq!(
            to_text("Zeile 1\r\nZeile 2\n\n\n\nAbsatz &amp; mehr"),
            "Zeile 1\nZeile 2\n\nAbsatz & mehr"
        );
        assert!(!looks_like_html("a < b und c > d"));
        assert_eq!(to_text("a < b und c > d"), "a < b und c > d");
    }

    #[test]
    fn kaputtes_html_haengt_nicht() {
        assert_eq!(to_text("<p>offen <a href=\"x"), "offen <a href=\"x");
        assert_eq!(to_text("<b>fett</i> <unbekannt>x</unbekannt>"), "fett x");
    }

    #[test]
    fn linkziele_finden() {
        let line = "Siehe Bericht (https://a.example/x) und (Klammer) (http://b.example).";
        let ranges = link_ranges(line);
        assert_eq!(ranges.len(), 2);
        assert_eq!(&line[ranges[0].clone()], "(https://a.example/x)");
        assert_eq!(&line[ranges[1].clone()], "(http://b.example)");
        assert!(link_ranges("(httpx) ohne").is_empty());
        assert!(link_ranges("offen (https://a.example").is_empty());
    }

    #[test]
    fn titel_auf_einer_zeile() {
        assert_eq!(
            to_line("<b>Neue</b>\n  Lücke &amp; Patch"),
            "Neue Lücke & Patch"
        );
    }

    #[test]
    fn sehr_lange_texte_werden_gekuerzt() {
        let long = "x".repeat(MAX_CHARS + 10);
        let text = to_text(&long);
        assert!(text.ends_with(" …"));
        assert_eq!(text.chars().count(), MAX_CHARS + 2);
    }
}
