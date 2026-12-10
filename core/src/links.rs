//! Which links Brisa opens: only `http` and `https`, in the system browser.

/// The link as Brisa may open it, or `None` (other scheme, broken URL).
pub fn safe_link(link: &str) -> Option<String> {
    let url = url::Url::parse(link.trim()).ok()?;
    let web = matches!(url.scheme(), "http" | "https");
    (web && url.host_str().is_some_and(|h| !h.is_empty())).then(|| url.to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
