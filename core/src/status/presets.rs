//! Ready services, one click each (checked 14.12.2026).

use super::Platform;

/// A ready service: name, page, platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    /// `https://host` of the page (after redirects).
    pub base: &'static str,
    pub platform: Platform,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        name: "Claude",
        base: "https://status.claude.com",
        platform: Platform::Statuspage,
    },
    Preset {
        name: "OpenAI",
        base: "https://status.openai.com",
        platform: Platform::IncidentIo,
    },
    Preset {
        name: "GitHub",
        base: "https://www.githubstatus.com",
        platform: Platform::Statuspage,
    },
    Preset {
        name: "Cloudflare",
        base: "https://www.cloudflarestatus.com",
        platform: Platform::Statuspage,
    },
    Preset {
        name: "npm",
        base: "https://status.npmjs.org",
        platform: Platform::Statuspage,
    },
    Preset {
        name: "crates.io",
        base: "https://status.crates.io",
        platform: Platform::Statuspage,
    },
    Preset {
        name: "Proton",
        base: "https://status.proton.me",
        platform: Platform::Statuspage,
    },
    Preset {
        name: "Tailscale",
        base: "https://status.tailscale.com",
        platform: Platform::IncidentIo,
    },
    Preset {
        name: "Google Cloud",
        base: "https://status.cloud.google.com",
        platform: Platform::GoogleCloud,
    },
    Preset {
        name: "Azure",
        base: "https://azure.status.microsoft",
        platform: Platform::Azure,
    },
    Preset {
        name: "Microsoft 365",
        base: "https://status.cloud.microsoft",
        platform: Platform::Microsoft365,
    },
];

/// The preset of a page, by its host.
pub fn by_base(base: &str) -> Option<&'static Preset> {
    let host = super::host_of(base);
    PRESETS
        .iter()
        .find(|p| super::host_of(p.base) == host || aliases(&host) == Some(p.base))
}

/// Old or other hosts of a preset (they redirect to it).
fn aliases(host: &str) -> Option<&'static str> {
    Some(match host {
        "status.anthropic.com" => "https://status.claude.com",
        "githubstatus.com" => "https://www.githubstatus.com",
        "cloudflarestatus.com" => "https://www.cloudflarestatus.com",
        "status.azure.com" | "azure.status.microsoft.com" => "https://azure.status.microsoft",
        "status.office.com" | "status.office365.com" => "https://status.cloud.microsoft",
        _ => return None,
    })
}
