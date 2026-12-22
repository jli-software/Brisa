//! „Weiterfragen“ (0.6): open an AI app with an article and a question.
//!
//! Brisa builds an address like `claude://claude.ai/new?q=<question>` and
//! hands it to the system; the app fills its prompt field and the user
//! sends it there (nothing is sent automatically, Brisa never talks to the
//! app itself).
//!
//! Checked 11.12.2026 against the documentation:
//! - Claude Desktop (macOS, Windows, Linux): `claude://claude.ai/new?q=`,
//!   prefilled, not sent, `q` cut at about 14'000 characters
//!   (support.claude.com, „Open Claude Desktop with a link“).
//! - ChatGPT desktop app (macOS, Windows, Linux): no `chatgpt://`, but
//!   `codex://threads/new?prompt=` (learn.chatgpt.com, „Commands“).
//! - The web addresses `https://claude.ai/new?q=` and
//!   `https://chatgpt.com/?q=` are widely used, not documented.
//!
//! What goes along: the question, the title and the link; the reading
//! version only with „Text mitgeben“. Never the profile or own keywords.
//! The article is foreign text: control characters go, it is cut, and
//! nothing of it ever becomes the address or a command – it only lands
//! percent-encoded in the query.
//!
//! Own targets are address templates with an allowed scheme (`https`,
//! `claude`, `codex`), never shell commands.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Longest address Brisa hands over (encoded). Far below what browsers
/// and Windows take; web servers often refuse more than 8 KB.
pub const MAX_URL: usize = 8000;
/// Most characters of article text with „Text mitgeben“.
pub const MAX_TEXT_CHARS: usize = 6000;
/// Longest question (own question, templates).
pub const MAX_QUESTION_CHARS: usize = 500;
/// Longest title that goes along.
pub const MAX_TITLE_CHARS: usize = 300;
/// Longer links do not go along (they would push out the question).
pub const MAX_LINK_CHARS: usize = 2000;
/// Longest name and address template of an own target.
pub const MAX_NAME_CHARS: usize = 40;
pub const MAX_TEMPLATE_CHARS: usize = 500;
/// At most this many own targets and question templates.
pub const MAX_TARGETS: usize = 10;
pub const MAX_QUESTIONS: usize = 6;

/// The question templates until the user changes them, in the interface
/// language.
pub fn default_questions() -> Vec<String> {
    default_questions_in(crate::i18n::lang())
}

fn default_questions_in(lang: crate::i18n::Lang) -> Vec<String> {
    use crate::i18n::text_in;
    [
        text_in(lang, "ask.question_explain"),
        text_in(lang, "ask.question_concerns_me"),
        text_in(lang, "ask.question_technical"),
    ]
    .map(String::from)
    .to_vec()
}

/// Schemes an address may have: the web and the checked apps.
pub const SCHEMES: [&str; 3] = ["https", "claude", "codex"];

/// Placeholders in templates (German; since 0.8.0 the English
/// [`QUESTION_EN`] and [`TITLE_EN`] work as well).
pub const QUESTION: &str = "{frage}";
pub const TITLE: &str = "{titel}";
pub const LINK: &str = "{link}";
pub const QUESTION_EN: &str = "{question}";
pub const TITLE_EN: &str = "{title}";

/// The placeholders as the interface names them, in its language.
pub fn placeholders() -> String {
    match crate::i18n::lang() {
        crate::i18n::Lang::De => format!("{QUESTION}, {TITLE}, {LINK}"),
        crate::i18n::Lang::En => format!("{QUESTION_EN}, {TITLE_EN}, {LINK}"),
    }
}

/// `{frage}` in the interface language.
pub fn question_placeholder() -> &'static str {
    match crate::i18n::lang() {
        crate::i18n::Lang::De => QUESTION,
        crate::i18n::Lang::En => QUESTION_EN,
    }
}

/// A target built into Brisa: the desktop app first, else the web.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Builtin {
    pub key: &'static str,
    pub name: &'static str,
    pub app: &'static str,
    pub web: &'static str,
}

pub const CLAUDE: Builtin = Builtin {
    key: "claude",
    name: "Claude",
    app: "claude://claude.ai/new?q={frage}",
    web: "https://claude.ai/new?q={frage}",
};

pub const CHATGPT: Builtin = Builtin {
    key: "chatgpt",
    name: "ChatGPT",
    app: "codex://threads/new?prompt={frage}",
    web: "https://chatgpt.com/?q={frage}",
};

pub const BUILTIN: [Builtin; 2] = [CLAUDE, CHATGPT];

/// An own target: a name and an address template.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomTarget {
    pub name: String,
    pub url: String,
}

/// `[ask]` in `settings.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AskSettings {
    /// The default target by its name (`claude`, `chatgpt` or an own
    /// target's name); empty or unknown: Claude.
    pub target: String,
    /// „Text mitgeben“: the reading version goes along (cut).
    pub send_text: bool,
    /// The question templates; empty: [`default_questions`].
    pub questions: Vec<String>,
    /// Own targets.
    pub targets: Vec<CustomTarget>,
}

/// A target as the menus show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// What `AskSettings::target` holds for it.
    pub key: String,
    pub name: String,
    /// Address templates to try in this order (app, then web).
    pub templates: Vec<String>,
}

impl AskSettings {
    /// The question templates in use.
    pub fn questions(&self) -> Vec<String> {
        if self.questions.is_empty() {
            default_questions()
        } else {
            self.questions.clone()
        }
    }

    /// Sets the templates; the defaults (of either language) are stored as
    /// „none“.
    pub fn set_questions(&mut self, questions: Vec<String>) {
        let questions = clean_questions(questions);
        let default = crate::i18n::Lang::ALL
            .into_iter()
            .any(|l| questions == default_questions_in(l));
        self.questions = if questions.is_empty() || default {
            Vec::new()
        } else {
            questions
        };
    }

    /// Built-in targets, then the own ones.
    pub fn targets(&self) -> Vec<Target> {
        let mut out: Vec<Target> = BUILTIN
            .iter()
            .map(|b| Target {
                key: b.key.into(),
                name: b.name.into(),
                templates: vec![b.app.into(), b.web.into()],
            })
            .collect();
        for t in &self.targets {
            out.push(Target {
                key: t.name.clone(),
                name: t.name.clone(),
                templates: vec![t.url.clone()],
            });
        }
        out
    }

    /// The default target (Claude if the stored one is gone).
    pub fn default_target(&self) -> Target {
        self.target(&self.target)
            .unwrap_or_else(|| self.targets().remove(0))
    }

    /// A target by its key (case does not matter).
    pub fn target(&self, key: &str) -> Option<Target> {
        let key = key.trim();
        self.targets()
            .into_iter()
            .find(|t| t.key.eq_ignore_ascii_case(key))
    }

    /// Values a hand-edited file may have wrong: broken own targets and
    /// questions drop out, an unknown default goes back to Claude.
    pub fn sanitized(mut self) -> Self {
        let questions = std::mem::take(&mut self.questions);
        self.set_questions(questions);
        let targets = std::mem::take(&mut self.targets);
        self.targets = clean_targets(targets);
        let target = self.target.trim().to_string();
        self.target = match self.target(&target) {
            Some(t) if t.key != CLAUDE.key => t.key,
            _ => String::new(),
        };
        self
    }

    /// `[ask]` with only what differs from the defaults; `None`: nothing.
    pub fn to_toml(&self) -> Option<toml::Value> {
        let mut table = toml::Table::new();
        if !self.target.is_empty() && !self.target.eq_ignore_ascii_case(CLAUDE.key) {
            table.insert("target".into(), self.target.clone().into());
        }
        if self.send_text {
            table.insert("send_text".into(), true.into());
        }
        if !self.questions.is_empty() {
            table.insert(
                "questions".into(),
                toml::Value::Array(self.questions.iter().cloned().map(Into::into).collect()),
            );
        }
        if !self.targets.is_empty() {
            let list = self
                .targets
                .iter()
                .map(|t| {
                    let mut entry = toml::Table::new();
                    entry.insert("name".into(), t.name.clone().into());
                    entry.insert("url".into(), t.url.clone().into());
                    toml::Value::Table(entry)
                })
                .collect();
            table.insert("targets".into(), toml::Value::Array(list));
        }
        (!table.is_empty()).then_some(toml::Value::Table(table))
    }
}

/// Question templates as kept: one line each, trimmed, without empty ones
/// and duplicates, limited.
pub fn clean_questions(questions: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for q in questions {
        let q = one_line(&q, MAX_QUESTION_CHARS);
        if !q.is_empty() && !out.contains(&q) {
            out.push(q);
        }
    }
    out.truncate(MAX_QUESTIONS);
    out
}

/// Own targets as kept: valid templates, names unique and different from
/// the built-in ones.
pub fn clean_targets(targets: Vec<CustomTarget>) -> Vec<CustomTarget> {
    let mut seen: HashSet<String> = BUILTIN.iter().map(|b| b.key.to_string()).collect();
    let mut out = Vec::new();
    for t in targets {
        let Ok(t) = check_target(&t.name, &t.url) else {
            continue;
        };
        if seen.insert(t.name.to_lowercase()) {
            out.push(t);
        }
    }
    out.truncate(MAX_TARGETS);
    out
}

/// An own target from the settings fields, checked: `Err` says what is
/// wrong, in the interface language.
pub fn check_target(name: &str, url: &str) -> Result<CustomTarget, String> {
    let name = one_line(name, usize::MAX);
    if name.is_empty() {
        return Err(crate::t!("ask.name_missing").into());
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(crate::t!("ask.name_too_long", max = MAX_NAME_CHARS));
    }
    if BUILTIN
        .iter()
        .any(|b| b.key.eq_ignore_ascii_case(&name) || b.name.eq_ignore_ascii_case(&name))
    {
        return Err(crate::t!("ask.builtin", name = name));
    }
    let url = url.trim().to_string();
    check_template(&url)?;
    Ok(CustomTarget { name, url })
}

/// An address template: allowed scheme, no spaces, placeholders only
/// after the host (they can never change where the address goes).
pub fn check_template(template: &str) -> Result<(), String> {
    if template.is_empty() {
        return Err(crate::t!("ask.address_missing").into());
    }
    if template.chars().count() > MAX_TEMPLATE_CHARS {
        return Err(crate::t!("ask.address_too_long", max = MAX_TEMPLATE_CHARS));
    }
    if template
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\')
    {
        return Err(crate::t!("ask.address_spaces").into());
    }
    let filled = fill(template, "x", "x", "x");
    if filled.contains(['{', '}']) {
        return Err(crate::t!(
            "ask.unknown_placeholder",
            allowed = placeholders()
        ));
    }
    let url = url::Url::parse(&filled).map_err(|_| crate::t!("ask.address_invalid").to_string())?;
    if !SCHEMES.contains(&url.scheme()) {
        return Err(crate::t!(
            "ask.schemes",
            schemes = SCHEMES.map(|s| format!("{s}://")).join(", ")
        ));
    }
    if !url.has_host() || url.host_str().is_none_or(str::is_empty) {
        return Err(crate::t!("ask.no_host").into());
    }
    // Before the first placeholder: scheme, host and at least the start
    // of the path or query.
    if let Some(at) = template.find('{') {
        let head = &template[..at];
        let rest = head.split_once("://").map(|(_, r)| r).unwrap_or("");
        if !rest.contains(['/', '?', '#']) {
            return Err(crate::t!(
                "ask.placeholder_after_host",
                example = format!("…/new?q={}", question_placeholder())
            ));
        }
    }
    Ok(())
}

/// The article as it goes along.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Article<'a> {
    pub title: &'a str,
    pub link: Option<&'a str>,
    /// The reading version (or the original), only with „Text mitgeben“.
    pub text: Option<&'a str>,
}

/// What to do: the addresses to try in order and the prompt. With
/// `paste`, the prompt goes into the clipboard and the user pastes it
/// (the address holds none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub target: String,
    pub urls: Vec<String>,
    pub prompt: String,
    /// The prompt is not in the address: clipboard, then paste.
    pub paste: bool,
    /// The article text was cut to fit.
    pub cut: bool,
}

/// The prompt for `question` (a template with `{titel}`/`{link}`, else
/// both are added below it) and the article text, at most `text_chars`
/// of it.
pub fn prompt(question: &str, article: &Article, text_chars: usize) -> (String, bool) {
    let title = one_line(article.title, MAX_TITLE_CHARS);
    let link = article
        .link
        .and_then(crate::links::safe_link)
        .filter(|l| l.chars().count() <= MAX_LINK_CHARS)
        .unwrap_or_default();
    let question = one_line(question, MAX_QUESTION_CHARS);
    let mut out = if [TITLE, TITLE_EN, LINK].iter().any(|p| question.contains(p)) {
        question
            .replace(TITLE, &title)
            .replace(TITLE_EN, &title)
            .replace(LINK, &link)
    } else {
        let lines: Vec<&str> = [title.as_str(), link.as_str()]
            .into_iter()
            .filter(|l| !l.is_empty())
            .collect();
        let mut q = question;
        if !lines.is_empty() {
            q.push_str("\n\n");
            q.push_str(&lines.join("\n"));
        }
        q
    };
    let mut cut = false;
    if let Some(text) = article.text {
        let text = clean_text(text);
        if !text.is_empty() && text_chars > 0 {
            let total = text.chars().count();
            let keep = total.min(text_chars);
            cut = keep < total;
            let mut part: String = text.chars().take(keep).collect();
            if cut {
                part = part.trim_end().to_string();
                part.push_str(" …");
            }
            out.push_str("\n\n");
            out.push_str(if cut {
                crate::t!("ask.article_text_cut")
            } else {
                crate::t!("ask.article_text")
            });
            out.push_str(":\n");
            out.push_str(&part);
        }
    }
    (out, cut)
}

/// The request for `target` with `question` about `article`; the text
/// only with `send_text`. Too long for an address: the prompt goes the
/// clipboard way.
pub fn request(target: &Target, question: &str, article: &Article, send_text: bool) -> Request {
    let article = Article {
        text: if send_text { article.text } else { None },
        ..article.clone()
    };
    let templates: Vec<&str> = target
        .templates
        .iter()
        .map(String::as_str)
        .filter(|t| check_template(t).is_ok())
        .collect();
    let title = one_line(article.title, MAX_TITLE_CHARS);
    let link = article
        .link
        .and_then(crate::links::safe_link)
        .unwrap_or_default();
    let build = |prompt: &str| -> Option<Vec<String>> {
        let urls: Vec<String> = templates
            .iter()
            .map(|t| fill(t, &encode(prompt), &encode(&title), &encode(&link)))
            .collect();
        urls.iter().all(|u| u.len() <= MAX_URL).then_some(urls)
    };
    let carries = templates
        .iter()
        .any(|t| t.contains(QUESTION) || t.contains(QUESTION_EN));
    let (full, full_cut) = prompt(question, &article, MAX_TEXT_CHARS);
    if carries {
        if let Some(urls) = build(&full) {
            return Request {
                target: target.name.clone(),
                urls,
                prompt: full,
                paste: false,
                cut: full_cut,
            };
        }
        // Too long: as much text as fits (the bisection keeps it fast).
        if article.text.is_some() {
            let (mut lo, mut hi) = (0usize, MAX_TEXT_CHARS);
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                if build(&prompt(question, &article, mid).0).is_some() {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            if lo > 0 {
                let (p, cut) = prompt(question, &article, lo);
                if let Some(urls) = build(&p) {
                    return Request {
                        target: target.name.clone(),
                        urls,
                        prompt: p,
                        paste: false,
                        cut,
                    };
                }
            }
        }
    }
    // The clipboard way: the address without the prompt.
    let urls = templates
        .iter()
        .filter_map(|t| bare(t))
        .filter(|u| u.len() <= MAX_URL)
        .collect();
    Request {
        target: target.name.clone(),
        urls,
        prompt: full,
        paste: true,
        cut: full_cut,
    }
}

/// A template without its placeholders: what is left before the query
/// that holds them (`https://claude.ai/new?q={frage}` → `…/new`).
fn bare(template: &str) -> Option<String> {
    let mut out = template.to_string();
    for p in [QUESTION, QUESTION_EN, TITLE, TITLE_EN, LINK] {
        out = out.replace(p, "");
    }
    // Empty query parameters drop out.
    if let Some((head, query)) = out.split_once('?') {
        let kept: Vec<&str> = query
            .split('&')
            .filter(|kv| !kv.is_empty() && !kv.ends_with('='))
            .collect();
        out = if kept.is_empty() {
            head.to_string()
        } else {
            format!("{head}?{}", kept.join("&"))
        };
    }
    checked_url(&out)
}

/// The placeholders filled with already encoded values.
fn fill(template: &str, question: &str, title: &str, link: &str) -> String {
    template
        .replace(QUESTION, question)
        .replace(QUESTION_EN, question)
        .replace(TITLE, title)
        .replace(TITLE_EN, title)
        .replace(LINK, link)
}

/// Percent-encodes everything but letters, digits and `-._~` (spaces as
/// `%20`, not `+`: the apps decode like `decodeURIComponent`).
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// One line: control characters and runs of spaces become one space,
/// cut at `max` characters.
fn one_line(text: &str, max: usize) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// Article text: paragraphs kept, other control characters (and
/// invisible direction marks) gone, at most one empty line in a row.
pub fn clean_text(text: &str) -> String {
    let mut out = String::new();
    let mut empty = 0;
    for line in text.lines() {
        let line: String = line
            .chars()
            .filter(|c| !is_invisible(*c))
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if line.is_empty() {
            empty += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if empty > 0 { "\n\n" } else { "\n" });
        }
        empty = 0;
        out.push_str(&line);
    }
    out
}

/// Bidi controls and zero-width characters (they can hide text).
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// The address as Brisa may hand it to the system: allowed scheme, a
/// host, no spaces or control characters.
pub fn checked_url(url: &str) -> Option<String> {
    if url.is_empty()
        || url.len() > MAX_URL
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let parsed = url::Url::parse(url).ok()?;
    (SCHEMES.contains(&parsed.scheme()) && parsed.host_str().is_some_and(|h| !h.is_empty()))
        .then(|| url.to_string())
}

/// Opens an address with the system; `Err`: no app for it (or it
/// failed). In tests a fake that only writes down.
pub type OpenFn = std::sync::Arc<dyn Fn(&str) -> Result<(), String> + Send + Sync>;

/// Opens `url` with the app the system has for its scheme. Checks the
/// address again; never through a shell. Desktop only: on Android the app
/// opens what [`checked_url`] lets through.
#[cfg(feature = "desktop")]
pub fn system_open(url: &str) -> Result<(), String> {
    let url = checked_url(url).ok_or(crate::t!("ask.address_not_allowed"))?;
    let scheme = url.split(':').next().unwrap_or_default().to_string();
    platform::open(&url, &scheme)
}

#[cfg(all(feature = "desktop", target_os = "macos"))]
mod platform {
    use std::process::{Command, Stdio};

    /// `open` fails („No application knows how to open URL“) when no app
    /// has the scheme.
    pub fn open(url: &str, scheme: &str) -> Result<(), String> {
        let status = Command::new("/usr/bin/open")
            .arg(url)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("open: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(crate::t!("ask.no_app", scheme = scheme))
        }
    }
}

#[cfg(all(feature = "desktop", unix, not(target_os = "macos")))]
mod platform {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// `xdg-mime` says whether an app has the scheme (else `xdg-open`
    /// might ask in a dialog or open the browser); `xdg-open` may wait for
    /// the app, so only the first seconds count.
    pub fn open(url: &str, scheme: &str) -> Result<(), String> {
        if scheme != "https" {
            let out = Command::new("xdg-mime")
                .args(["query", "default", &format!("x-scheme-handler/{scheme}")])
                .stderr(Stdio::null())
                .output()
                .map_err(|e| format!("xdg-mime: {e}"))?;
            if String::from_utf8_lossy(&out.stdout).trim().is_empty() {
                return Err(crate::t!("ask.no_app", scheme = scheme));
            }
        }
        let mut child = Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("xdg-open: {e}"))?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(_)) => return Err(crate::t!("ask.no_app", scheme = scheme)),
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(e) => return Err(format!("xdg-open: {e}")),
            }
        }
        // Still running: the app is starting. Reap it later.
        std::thread::spawn(move || child.wait());
        Ok(())
    }
}

#[cfg(all(feature = "desktop", windows))]
mod platform {
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    /// The registry says whether an app has the scheme; `url.dll` opens it
    /// (like a click on a link, no `cmd`: `&` stays part of the address).
    pub fn open(url: &str, scheme: &str) -> Result<(), String> {
        if scheme != "https" {
            let known = Command::new("reg")
                .args(["query", &format!(r"HKCR\{scheme}"), "/v", "URL Protocol"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .is_ok_and(|s| s.success());
            if !known {
                return Err(crate::t!("ask.no_app", scheme = scheme));
            }
        }
        Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| crate::t!("ask.open_failed", error = e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn article() -> Article<'static> {
        Article {
            title: "Lücke in Exchange & Outlook #1",
            link: Some("https://example.com/a?x=1&y=2#frag"),
            text: Some("Erster Absatz.\n\nZweiter\u{0007} Absatz\u{202E} mit Steuerzeichen."),
        }
    }

    fn query(url: &str, key: &str) -> String {
        url::Url::parse(url)
            .unwrap()
            .query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
            .unwrap()
    }

    #[test]
    fn kodierung_umlaute_und_sonderzeichen() {
        assert_eq!(encode("a b"), "a%20b");
        assert_eq!(encode("ü"), "%C3%BC");
        assert_eq!(encode("&#?=+/\n"), "%26%23%3F%3D%2B%2F%0A");
        assert_eq!(encode("A-z_0.9~"), "A-z_0.9~");
        let target = AskSettings::default().default_target();
        let r = request(&target, &default_questions()[0], &article(), false);
        assert!(!r.paste);
        assert_eq!(r.urls.len(), 2, "App, dann Web");
        assert!(r.urls[0].starts_with("claude://claude.ai/new?q="));
        assert!(r.urls[1].starts_with("https://claude.ai/new?q="));
        for url in &r.urls {
            assert!(!url.contains(' ') && !url.contains('\n'));
            // Genau ein Parameter: & und # aus dem Artikel bleiben drin.
            let q = query(url, "q");
            assert_eq!(q, r.prompt);
            assert!(url::Url::parse(url).unwrap().fragment().is_none());
        }
        assert_eq!(
            r.prompt,
            "Erklär mir das.\n\nLücke in Exchange & Outlook #1\nhttps://example.com/a?x=1&y=2#frag"
        );
    }

    #[test]
    fn chatgpt_app_und_web() {
        let s = AskSettings::default();
        let target = s.target("ChatGPT").unwrap();
        let r = request(&target, "Was ist neu?", &article(), false);
        assert!(r.urls[0].starts_with("codex://threads/new?prompt="));
        assert_eq!(query(&r.urls[0], "prompt"), r.prompt);
        assert!(r.urls[1].starts_with("https://chatgpt.com/?q="));
    }

    #[test]
    fn text_nur_mit_einstellung_und_bereinigt() {
        let target = AskSettings::default().default_target();
        let without = request(&target, "Erklär", &article(), false);
        assert!(!without.prompt.contains("Absatz"));
        let with = request(&target, "Erklär", &article(), true);
        assert!(
            with.prompt
                .contains("Artikeltext:\nErster Absatz.\n\nZweiter Absatz mit Steuerzeichen.")
        );
        assert!(!with.prompt.contains('\u{0007}') && !with.prompt.contains('\u{202E}'));
        assert!(!with.cut);
    }

    #[test]
    fn laengengrenze_kuerzt_den_text() {
        let long = "Wörter über Lücken ".repeat(2000);
        let a = Article {
            text: Some(&long),
            ..article()
        };
        let target = AskSettings::default().default_target();
        let r = request(&target, "Erklär", &a, true);
        assert!(!r.paste, "gekürzt passt es in die Adresse");
        assert!(r.cut);
        assert!(r.prompt.contains("Artikeltext (gekürzt):"));
        assert!(r.prompt.ends_with(" …"));
        for url in &r.urls {
            assert!(url.len() <= MAX_URL, "{}", url.len());
        }
        // Mehr Text passte nicht mehr: knapp unter der Grenze.
        assert!(r.urls[1].len() > MAX_URL - 100, "{}", r.urls[1].len());
    }

    #[test]
    fn frage_genau_einmal_in_der_adresse() {
        use crate::i18n::{Lang, pin_thread};
        for lang in Lang::ALL {
            pin_thread(lang);
            let target = AskSettings::default().default_target();
            let question = &default_questions()[0];
            let r = request(&target, question, &article(), false);
            assert_eq!(r.urls.len(), 2, "App, dann Web");
            for url in &r.urls {
                let q = query(url, "q");
                assert_eq!(q, r.prompt);
                assert_eq!(q.matches(question.as_str()).count(), 1, "{q}");
                assert_eq!(q.matches(article().title).count(), 1, "{q}");
                let pairs = url::Url::parse(url).unwrap().query_pairs().count();
                assert_eq!(pairs, 1, "{url}");
            }
        }
        pin_thread(Lang::De);
    }

    #[test]
    fn englische_platzhalter_und_vorgaben() {
        use crate::i18n::{Lang, pin_thread};
        pin_thread(Lang::En);
        assert_eq!(default_questions()[0], "Explain this to me.");
        assert_eq!(placeholders(), "{question}, {title}, {link}");
        let target = AskSettings::default().default_target();
        let r = request(
            &target,
            "What does {link} say on {title}?",
            &article(),
            false,
        );
        assert_eq!(
            r.prompt,
            "What does https://example.com/a?x=1&y=2#frag say on Lücke in Exchange & Outlook #1?"
        );
        assert!(check_target("Notes", "https://notes.example/?q={question}").is_ok());
        let e = check_target("Notes", "https://notes.example/?q={frag}").unwrap_err();
        assert!(e.starts_with("Unknown placeholder"), "{e}");
        // Die deutschen Vorgaben gelten auch auf Englisch als Vorgaben.
        let mut s = AskSettings::default();
        s.set_questions(default_questions_in(Lang::De));
        assert!(s.questions.is_empty());
        pin_thread(Lang::De);
    }

    #[test]
    fn vorlagen_mit_platzhaltern() {
        let target = AskSettings::default().default_target();
        let r = request(&target, "Was sagt {link} zu „{titel}“?", &article(), false);
        assert_eq!(
            r.prompt,
            "Was sagt https://example.com/a?x=1&y=2#frag zu „Lücke in Exchange & Outlook #1“?"
        );
        // Ohne Link: nur der Titel darunter.
        let a = Article {
            link: Some("javascript:alert(1)"),
            ..article()
        };
        let r = request(&target, "Erklär", &a, false);
        assert_eq!(r.prompt, "Erklär\n\nLücke in Exchange & Outlook #1");
        // Platzhalter in der Adresse eines eigenen Ziels.
        let t = Target {
            key: "x".into(),
            name: "X".into(),
            templates: vec!["https://ki.example/ask?t={titel}&u={link}&q={frage}".into()],
        };
        let r = request(&t, "Erklär", &article(), false);
        assert_eq!(query(&r.urls[0], "t"), "Lücke in Exchange & Outlook #1");
        assert_eq!(query(&r.urls[0], "u"), "https://example.com/a?x=1&y=2#frag");
    }

    #[test]
    fn verbotene_schemas_und_vorlagen() {
        for bad in [
            "javascript:alert({frage})",
            "file:///C:/Windows/system32/calc.exe?{frage}",
            "http://example.com/?q={frage}",
            "ms-settings://x/{frage}",
            "https://{frage}.evil.example/",
            "https://example.com{frage}",
            "https://example.com/?q={frage} && calc",
            "https://example.com/?q={unbekannt}",
            "cmd.exe /c start {frage}",
            "",
        ] {
            assert!(check_template(bad).is_err(), "{bad}");
        }
        for good in [
            "https://example.com/?q={frage}",
            "claude://claude.ai/new?q={frage}",
            "codex://threads/new?prompt={frage}",
            "https://example.com/",
        ] {
            assert!(check_template(good).is_ok(), "{good}");
        }
        assert!(check_target("Claude", "https://example.com/?q={frage}").is_err());
        assert!(check_target(" ", "https://example.com/?q={frage}").is_err());
        let ok = check_target("  Mein  KI ", " https://example.com/?q={frage} ").unwrap();
        assert_eq!(ok.name, "Mein KI");
        assert_eq!(ok.url, "https://example.com/?q={frage}");
        assert_eq!(checked_url("javascript:alert(1)"), None);
        assert_eq!(checked_url("http://example.com/"), None);
        assert_eq!(checked_url("https://example.com/a b"), None);
        assert!(checked_url("claude://claude.ai/new?q=x").is_some());
        #[cfg(feature = "desktop")]
        assert!(
            system_open("file:///etc/passwd").is_err(),
            "vor jedem Prozess geprüft"
        );
    }

    #[test]
    fn zwischenablage_ohne_platzhalter_oder_zu_lang() {
        // Eigenes Ziel ohne {frage}: Adresse wie sie ist, Frage in die
        // Zwischenablage.
        let t = Target {
            key: "x".into(),
            name: "X".into(),
            templates: vec!["https://ki.example/chat".into()],
        };
        let r = request(&t, "Erklär", &article(), false);
        assert!(r.paste);
        assert_eq!(r.urls, ["https://ki.example/chat"]);
        assert!(r.prompt.starts_with("Erklär\n\nLücke"));
        // Zu lang selbst ohne Text (riesiger Titel geht gekürzt mit, eine
        // eigene Vorlage mit vielen Platzhaltern sprengt die Grenze).
        let huge = "ü".repeat(MAX_TITLE_CHARS);
        let a = Article {
            title: &huge,
            ..article()
        };
        let many = format!(
            "https://ki.example/?{}",
            "a={titel}&".repeat(6) + "q={frage}"
        );
        let t = Target {
            key: "x".into(),
            name: "X".into(),
            templates: vec![many],
        };
        let r = request(&t, "Erklär", &a, false);
        assert!(r.paste);
        assert_eq!(r.urls, ["https://ki.example/"]);
        assert_eq!(bare(CLAUDE.web).as_deref(), Some("https://claude.ai/new"));
        assert_eq!(bare(CLAUDE.app).as_deref(), Some("claude://claude.ai/new"));
    }

    #[test]
    fn einstellungen_nur_abweichungen() {
        let s = AskSettings::default();
        assert_eq!(s.to_toml(), None);
        assert_eq!(s.questions(), default_questions());
        assert_eq!(s.default_target().name, "Claude");
        let mut s = AskSettings {
            target: "Notizen".into(),
            send_text: true,
            ..Default::default()
        };
        s.set_questions(vec![
            " Erklär\nmir das. ".into(),
            "".into(),
            "Erklär mir das.".into(),
        ]);
        assert_eq!(s.questions, ["Erklär mir das."]);
        s.set_questions(default_questions());
        assert!(s.questions.is_empty(), "Vorgaben = nichts speichern");
        s.targets = vec![CustomTarget {
            name: "Notizen".into(),
            url: "https://notes.example/ask?q={frage}".into(),
        }];
        let text = toml::to_string(&s.to_toml().unwrap()).unwrap();
        assert!(text.contains("target = \"Notizen\""), "{text}");
        assert!(text.contains("send_text = true"), "{text}");
        let back: AskSettings = toml::from_str(&text).unwrap();
        assert_eq!(back.sanitized(), s);
        assert_eq!(
            s.default_target().templates,
            ["https://notes.example/ask?q={frage}"]
        );
    }

    #[test]
    fn einstellungen_von_hand_werden_geprueft() {
        let s: AskSettings = toml::from_str(
            r#"
            target = "gibts nicht"
            questions = ["", "  "]
            [[targets]]
            name = "Böse"
            url = "file:///etc/passwd?{frage}"
            [[targets]]
            name = "Gut"
            url = "https://ki.example/?q={frage}"
            [[targets]]
            name = "gut"
            url = "https://ki.example/zwei?q={frage}"
            [[targets]]
            name = "chatgpt"
            url = "https://ki.example/?q={frage}"
            "#,
        )
        .unwrap();
        let s = s.sanitized();
        assert_eq!(s.target, "");
        assert!(s.questions.is_empty());
        assert_eq!(s.targets.len(), 1);
        assert_eq!(s.targets[0].name, "Gut");
        let chat: AskSettings = toml::from_str("target = \"ChatGPT\"").unwrap();
        assert_eq!(chat.sanitized().target, "chatgpt");
    }
}
