//! The makers Brisa knows, each with its channels (all addresses checked
//! 14.12.2026). One click adds all of a maker's channels; single ones can
//! be switched off. Filters are data here, not code elsewhere.

use super::Format;

/// A channel of a maker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    /// Unique within the maker; in `quellen.toml` (switched off ones).
    pub key: &'static str,
    /// For the interface (brand and product names, the same in both
    /// languages).
    pub name: &'static str,
    pub url: &'static str,
    pub format: Format,
    /// Only entries whose title contains one of these words (case
    /// ignored); empty: all.
    pub only: &'static [&'static str],
    /// Leave out previews (alpha, beta, rc, nightly …).
    pub skip_pre: bool,
}

/// A maker and its channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Vendor {
    /// In the database and in `quellen.toml`.
    pub key: &'static str,
    pub name: &'static str,
    pub channels: &'static [Channel],
}

const fn ch(key: &'static str, name: &'static str, url: &'static str, format: Format) -> Channel {
    Channel {
        key,
        name,
        url,
        format,
        only: &[],
        skip_pre: false,
    }
}

const fn rel(key: &'static str, name: &'static str, url: &'static str) -> Channel {
    Channel {
        key,
        name,
        url,
        format: Format::Releases,
        only: &[],
        skip_pre: true,
    }
}

/// The makers in the order the interface shows them.
pub const VENDORS: &[Vendor] = &[
    Vendor {
        key: "openai",
        name: "OpenAI",
        channels: &[
            ch(
                "api",
                "API-Changelog",
                "https://developers.openai.com/api/docs/changelog.md",
                Format::Changelog,
            ),
            ch(
                "deprecations",
                "Deprecations",
                "https://developers.openai.com/api/docs/deprecations.md",
                Format::Deprecations,
            ),
            Channel {
                key: "codex",
                name: "Codex",
                url: "https://developers.openai.com/codex/changelog/rss.xml",
                format: Format::Feed,
                only: &["Codex"],
                skip_pre: true,
            },
            rel(
                "sdk-python",
                "SDK Python",
                "https://github.com/openai/openai-python/releases.atom",
            ),
            rel(
                "sdk-node",
                "SDK Node",
                "https://github.com/openai/openai-node/releases.atom",
            ),
            ch(
                "forum",
                "Forum",
                "https://community.openai.com/c/announcements/6.rss",
                Format::Feed,
            ),
        ],
    },
    Vendor {
        key: "anthropic",
        name: "Anthropic",
        channels: &[
            ch(
                "notes",
                "Release Notes",
                "https://platform.claude.com/docs/en/release-notes/feed.xml",
                Format::Feed,
            ),
            // Served as text/plain: read by its content.
            ch(
                "claude-code",
                "Claude Code",
                "https://raw.githubusercontent.com/anthropics/claude-code/main/feed.xml",
                Format::Releases,
            ),
            ch(
                "deprecations",
                "Deprecations",
                "https://platform.claude.com/docs/en/about-claude/model-deprecations.md",
                Format::Deprecations,
            ),
            rel(
                "sdk-python",
                "SDK Python",
                "https://github.com/anthropics/anthropic-sdk-python/releases.atom",
            ),
            rel(
                "sdk-typescript",
                "SDK TypeScript",
                "https://github.com/anthropics/anthropic-sdk-typescript/releases.atom",
            ),
        ],
    },
    Vendor {
        key: "gemini",
        name: "Gemini",
        channels: &[
            ch(
                "api",
                "API-Changelog",
                "https://ai.google.dev/gemini-api/docs/changelog.md.txt",
                Format::Changelog,
            ),
            ch(
                "deprecations",
                "Deprecations",
                "https://ai.google.dev/gemini-api/docs/deprecations.md.txt",
                Format::Deprecations,
            ),
            rel(
                "sdk-python",
                "SDK Python",
                "https://github.com/googleapis/python-genai/releases.atom",
            ),
            rel(
                "sdk-js",
                "SDK JS",
                "https://github.com/googleapis/js-genai/releases.atom",
            ),
            rel(
                "gemini-cli",
                "Gemini CLI",
                "https://github.com/google-gemini/gemini-cli/releases.atom",
            ),
        ],
    },
    Vendor {
        key: "mistral",
        name: "Mistral",
        channels: &[
            // Only HTML: its text has a line with the date before each entry.
            ch(
                "changelog",
                "Changelog",
                "https://docs.mistral.ai/getting-started/changelog/",
                Format::Changelog,
            ),
            rel(
                "sdk-python",
                "SDK Python",
                "https://github.com/mistralai/client-python/releases.atom",
            ),
        ],
    },
    Vendor {
        key: "github",
        name: "GitHub",
        channels: &[ch(
            "changelog",
            "Changelog",
            "https://github.blog/changelog/feed/",
            Format::Feed,
        )],
    },
    Vendor {
        key: "graph",
        name: "Microsoft Graph",
        channels: &[
            ch(
                "changelog",
                "Changelog",
                "https://developer.microsoft.com/en-us/graph/changelog/rss",
                Format::Feed,
            ),
            ch(
                "entra",
                "Entra – Neuerungen",
                "https://github.com/MicrosoftDocs/entra-docs/commits/main/docs/fundamentals/whats-new.md.atom",
                Format::Feed,
            ),
        ],
    },
    Vendor {
        key: "rust",
        name: "Rust",
        channels: &[ch(
            "blog",
            "Blog",
            "https://blog.rust-lang.org/feed.xml",
            Format::Feed,
        )],
    },
    Vendor {
        key: "apple",
        name: "Apple",
        channels: &[ch(
            "news",
            "Developer News",
            "https://developer.apple.com/news/rss/news.rss",
            Format::Feed,
        )],
    },
];

/// The maker with this key.
pub fn vendor(key: &str) -> Option<&'static Vendor> {
    VENDORS.iter().find(|v| v.key == key.trim())
}

/// Key of a maker the user added by address: `site:<address>`.
pub fn custom_key(url: &str) -> String {
    format!("site:{url}")
}

/// The address of a maker the user added (`site:<address>`).
pub fn custom_url(key: &str) -> Option<&str> {
    key.strip_prefix("site:")
}

/// The one channel key of a maker the user added.
pub const CUSTOM_CHANNEL: &str = "main";
