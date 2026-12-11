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
