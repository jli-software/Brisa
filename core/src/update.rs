//! Updates from GitHub Releases, without login and without a GUI.
//!
//! [`Updater::update`] asks the GitHub API for the newest release, downloads
//! the package for this platform with its minisign signature, checks the
//! signature against [`PUBLIC_KEY`] and replaces Brisa on disk:
//!
//! - Linux: `brisa` from `brisa-linux-<arch>.tar.gz`, written next to the
//!   running binary and renamed over it (atomic; the running Brisa keeps
//!   the old file open).
//! - macOS: `Brisa.app` from `brisa-macos-arm64.tar.gz`, unpacked next to
//!   the running app; the old app moves to `Brisa.app.old`, the new one
//!   takes its place.
//! - Windows: `brisa.exe` is renamed to `brisa.old.exe` (Windows lets a
//!   running program be renamed, not overwritten), the new one takes its
//!   name.
//!
//! The new version starts with the next start; [`clean_up`] removes what
//! the old one left behind. Never a downgrade, pre-releases (`-rc`) only on
//! request, nothing without a valid signature, and the signature's trusted
//! comment must name exactly this version and file (`brisa 0.4.1
//! brisa.exe`), so an older signed package cannot pass as a newer one.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use minisign_verify::{PublicKey, Signature};
use semver::Version;

/// The GitHub API of Brisa's repository.
pub const REPO_API: &str = "https://api.github.com/repos/jli-software/Brisa";

/// Brisa's public signing key (minisign, Ed25519). The private key is a
/// GitHub secret; CI signs every package of a release with it.
pub const PUBLIC_KEY: &str = "RWT9HqG9gsUxWuPMpgcPnJliEIqLFPWAlRzK+ILYjklmxvev4Oq5Mar9";

/// How often a running Brisa looks again.
pub const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// Largest package Brisa downloads.
const MAX_PACKAGE: u64 = 200 * 1024 * 1024;
/// Largest API answer or signature.
const MAX_SMALL: u64 = 2 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(300);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// The platforms with a release package.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    LinuxX86_64,
    LinuxAarch64,
    MacosArm64,
    WindowsX86_64,
}

impl Platform {
    /// This build's platform, if releases exist for it.
    pub fn current() -> Option<Self> {
        match (std::env::consts::OS, std::env::consts::ARCH) {
            ("linux", "x86_64") => Some(Self::LinuxX86_64),
            ("linux", "aarch64") => Some(Self::LinuxAarch64),
            ("macos", "aarch64") => Some(Self::MacosArm64),
            ("windows", "x86_64") => Some(Self::WindowsX86_64),
            _ => None,
        }
    }

    /// The release asset the updater installs.
    pub fn asset(self) -> &'static str {
        match self {
            Self::LinuxX86_64 => "brisa-linux-x86_64.tar.gz",
            Self::LinuxAarch64 => "brisa-linux-aarch64.tar.gz",
            Self::MacosArm64 => "brisa-macos-arm64.tar.gz",
            Self::WindowsX86_64 => "brisa.exe",
        }
    }
}

/// One file of a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
}

/// A release: its version (from the tag) and its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub assets: Vec<Asset>,
}

impl Release {
    fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|a| a.name == name)
    }
}

/// What [`Updater::update`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing newer.
    UpToDate,
    /// Installed; active with the next start.
    Installed(Version),
}

/// Asks GitHub, downloads, checks and installs.
pub struct Updater {
    api: String,
    key: PublicKey,
    current: Version,
    prerelease: bool,
    platform: Platform,
    client: reqwest::blocking::Client,
}

impl Updater {
    /// The real updater: Brisa's repository and key, this build's version
    /// and platform.
    pub fn new(prerelease: bool) -> Result<Self, String> {
        let platform = Platform::current().ok_or(crate::t!("update.no_platform"))?;
        Self::with(REPO_API, PUBLIC_KEY, crate::VERSION, prerelease, platform)
    }

    /// An updater against another API (tests: a local server) and key.
    pub fn with(
        api: &str,
        public_key: &str,
        current: &str,
        prerelease: bool,
        platform: Platform,
    ) -> Result<Self, String> {
        let key =
            PublicKey::from_base64(public_key).map_err(|_| crate::t!("update.bad_public_key"))?;
        let current = Version::parse(current).map_err(|e| format!("Version {current}: {e}"))?;
        let client = reqwest::blocking::Client::builder()
            .user_agent(crate::user_agent())
            .timeout(TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|e| format!("HTTP-Client: {e}"))?;
        Ok(Self {
            api: api.trim_end_matches('/').to_string(),
            key,
            current,
            prerelease,
            platform,
            client,
        })
    }

    /// Checks, downloads and installs over `exe` (see [`installed_exe`]).
    pub fn update(&self, exe: &Path) -> Result<Outcome, String> {
        let Some(release) = self.check()? else {
            return Ok(Outcome::UpToDate);
        };
        let package = self.download(&release)?;
        install(self.platform, &package, exe)?;
        Ok(Outcome::Installed(release.version))
    }

    /// The newest release if it is newer than this Brisa and has a package
    /// for this platform.
    pub fn check(&self) -> Result<Option<Release>, String> {
        let releases = if self.prerelease {
            // `releases/latest` never names a pre-release.
            let text = self.get_text(&format!("{}/releases?per_page=20", self.api))?;
            parse_releases(&text)?
        } else {
            let text = self.get_text(&format!("{}/releases/latest", self.api))?;
            parse_release(&serde_json::from_str(&text).map_err(|e| format!("GitHub: {e}"))?)
                .into_iter()
                .collect()
        };
        Ok(newest(releases, &self.current, self.prerelease)
            .filter(|r| r.asset(self.platform.asset()).is_some()))
    }

    /// The package of `release` for this platform, its signature checked.
    pub fn download(&self, release: &Release) -> Result<Vec<u8>, String> {
        let name = self.platform.asset();
        let package = release
            .asset(name)
            .ok_or_else(|| crate::t!("update.missing_in_release", name = name))?;
        let signature = release
            .asset(&format!("{name}.minisig"))
            .ok_or_else(|| crate::t!("update.signature_missing", name = name))?;
        let signature = self.get(&signature.url, MAX_SMALL)?;
        let bytes = self.get(&package.url, MAX_PACKAGE)?;
        verify(&self.key, &bytes, &signature, &release.version, name)?;
        Ok(bytes)
    }

    fn get_text(&self, url: &str) -> Result<String, String> {
        String::from_utf8(self.get(url, MAX_SMALL)?)
            .map_err(|_| crate::t!("update.not_text").into())
    }

    fn get(&self, url: &str, max: u64) -> Result<Vec<u8>, String> {
        if crate::links::safe_link(url).is_none() {
            return Err(crate::t!("error.only_http").into());
        }
        let response = self
            .client
            .get(url)
            .header(
                "Accept",
                "application/vnd.github+json, application/octet-stream",
            )
            .send()
            .map_err(|e| {
                if e.is_timeout() {
                    crate::t!("fetch.timeout").to_string()
                } else if e.is_connect() {
                    crate::t!("fetch.no_connection").to_string()
                } else {
                    crate::t!("update.request", error = e)
                }
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        if response.content_length().is_some_and(|n| n > max) {
            return Err(crate::t!("update.too_large").into());
        }
        let mut body = Vec::new();
        response
            .take(max + 1)
            .read_to_end(&mut body)
            .map_err(|e| crate::t!("update.reading", error = e))?;
        if body.len() as u64 > max {
            return Err(crate::t!("update.too_large").into());
        }
        Ok(body)
    }
}

/// The trusted comment CI writes into every signature.
pub fn trusted_comment(version: &Version, asset: &str) -> String {
    format!("brisa {version} {asset}")
}

/// Checks `signature` (a `.minisig` file) over `bytes`, and that it was
/// made for exactly this version and file.
pub fn verify(
    key: &PublicKey,
    bytes: &[u8],
    signature: &[u8],
    version: &Version,
    asset: &str,
) -> Result<(), String> {
    let text =
        std::str::from_utf8(signature).map_err(|_| crate::t!("update.signature_unreadable"))?;
    let signature =
        Signature::decode(text).map_err(|_| crate::t!("update.signature_unreadable"))?;
    key.verify(bytes, &signature, false)
        .map_err(|_| crate::t!("update.signature_invalid", asset = asset))?;
    if signature.trusted_comment() != trusted_comment(version, asset) {
        return Err(crate::t!(
            "update.signature_other_version",
            asset = asset,
            version = version
        ));
    }
    Ok(())
}

/// One release from the GitHub API; `None` for drafts and tags that are no
/// version.
fn parse_release(value: &serde_json::Value) -> Option<Release> {
    if value["draft"].as_bool() == Some(true) {
        return None;
    }
    let tag = value["tag_name"].as_str()?;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
    let assets = value["assets"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    Some(Asset {
                        name: a["name"].as_str()?.to_string(),
                        url: a["browser_download_url"].as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Release { version, assets })
}

fn parse_releases(text: &str) -> Result<Vec<Release>, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("GitHub: {e}"))?;
    Ok(value
        .as_array()
        .map(|list| list.iter().filter_map(parse_release).collect())
        .unwrap_or_default())
}

/// The highest release above `current`; pre-releases only if `prerelease`.
fn newest(releases: Vec<Release>, current: &Version, prerelease: bool) -> Option<Release> {
    releases
        .into_iter()
        .filter(|r| prerelease || r.version.pre.is_empty())
        .filter(|r| r.version > *current)
        .max_by(|a, b| a.version.cmp(&b.version))
}

// ---- On disk -----------------------------------------------------------------

/// The running Brisa as the updater replaces it: the binary, symlinks
/// resolved (`~/.local/bin/brisa` may point elsewhere).
pub fn installed_exe() -> Option<PathBuf> {
    std::env::current_exe().ok()?.canonicalize().ok()
}

/// Why Brisa at `exe` must not update itself, if it must not: a build from
/// source (`target/debug`, `target/release` of a Cargo project), a folder
/// Brisa cannot write to (e.g. `Program Files`), or a Mac binary outside
/// `Brisa.app`.
pub fn skip_reason(platform: Platform, exe: &Path) -> Option<Skip> {
    let built = exe.ancestors().any(|dir| {
        dir.file_name().is_some_and(|n| n == "target")
            && dir.parent().is_some_and(|p| p.join("Cargo.toml").is_file())
    });
    if built {
        return Some(Skip::SelfBuilt);
    }
    let dir = match platform {
        Platform::MacosArm64 => match app_bundle(exe) {
            Some(bundle) => bundle.parent()?.to_path_buf(),
            None => return Some(Skip::NotInApp),
        },
        _ => exe.parent()?.to_path_buf(),
    };
    if !writable(&dir) {
        return Some(Skip::NotWritable);
    }
    None
}

/// Why this binary is not replaced (see [`skip_reason`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    /// Built with cargo, in a project's `target`.
    SelfBuilt,
    /// On the Mac outside of `Brisa.app`.
    NotInApp,
    /// The folder cannot be written.
    NotWritable,
}

impl Skip {
    /// In the interface language (asked each time: it can switch).
    pub fn describe(self) -> &'static str {
        match self {
            Skip::SelfBuilt => crate::t!("update.self_built"),
            Skip::NotInApp => crate::t!("update.not_in_app"),
            Skip::NotWritable => crate::t!("update.folder_not_writable"),
        }
    }
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".brisa-schreibtest-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// `…/Brisa.app` for `…/Brisa.app/Contents/MacOS/brisa`.
fn app_bundle(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let is_bundle = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app";
    is_bundle.then(|| bundle.to_path_buf())
}

/// Puts the checked `package` in place of Brisa at `exe`.
pub fn install(platform: Platform, package: &[u8], exe: &Path) -> Result<(), String> {
    match platform {
        Platform::LinuxX86_64 | Platform::LinuxAarch64 => install_binary(package, exe),
        Platform::MacosArm64 => install_bundle(package, exe),
        Platform::WindowsX86_64 => install_exe(package, exe),
    }
}

/// Linux: the `brisa` inside the tarball, renamed over `exe`.
fn install_binary(package: &[u8], exe: &Path) -> Result<(), String> {
    let binary = file_in_tar(package, "brisa")?;
    let dir = exe.parent().ok_or(crate::t!("update.folder_missing"))?;
    let new = dir.join(".brisa.update");
    std::fs::write(&new, &binary).map_err(|e| format!("{}: {e}", new.display()))?;
    make_executable(&new)?;
    std::fs::rename(&new, exe).map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("{}: {e}", exe.display())
    })
}

/// macOS: the new `Brisa.app` next to the running one, then swapped.
fn install_bundle(package: &[u8], exe: &Path) -> Result<(), String> {
    let bundle = app_bundle(exe).ok_or(crate::t!("update.not_in_app"))?;
    let parent = bundle.parent().ok_or(crate::t!("update.folder_missing"))?;
    let stage = parent.join(".brisa-update");
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;
    let result = (|| {
        tar::Archive::new(flate2::read::GzDecoder::new(package))
            .unpack(&stage)
            .map_err(|e| crate::t!("update.unpack", error = e))?;
        let new = stage.join("Brisa.app");
        if !new.join("Contents/MacOS/brisa").is_file() {
            return Err(crate::t!("update.app_missing").to_string());
        }
        let old = old_bundle(&bundle);
        let _ = std::fs::remove_dir_all(&old);
        std::fs::rename(&bundle, &old).map_err(|e| format!("{}: {e}", bundle.display()))?;
        if let Err(e) = std::fs::rename(&new, &bundle) {
            let _ = std::fs::rename(&old, &bundle);
            return Err(format!("{}: {e}", bundle.display()));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&stage);
    result
}

/// Windows: `brisa.exe` → `brisa.old.exe`, the new one as `brisa.exe`.
fn install_exe(package: &[u8], exe: &Path) -> Result<(), String> {
    if !package.starts_with(b"MZ") {
        return Err(crate::t!("update.exe_not_program").into());
    }
    let dir = exe.parent().ok_or(crate::t!("update.folder_missing"))?;
    let new = dir.join("brisa.new.exe");
    let old = old_exe(exe);
    std::fs::write(&new, package).map_err(|e| format!("{}: {e}", new.display()))?;
    let _ = std::fs::remove_file(&old);
    if let Err(e) = std::fs::rename(exe, &old) {
        let _ = std::fs::remove_file(&new);
        return Err(format!("{}: {e}", exe.display()));
    }
    if let Err(e) = std::fs::rename(&new, exe) {
        let _ = std::fs::rename(&old, exe);
        let _ = std::fs::remove_file(&new);
        return Err(format!("{}: {e}", exe.display()));
    }
    Ok(())
}

fn old_exe(exe: &Path) -> PathBuf {
    exe.with_file_name("brisa.old.exe")
}

fn old_bundle(bundle: &Path) -> PathBuf {
    let mut name = bundle.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    bundle.with_file_name(name)
}

/// At start: removes what an update left behind (`brisa.old.exe`,
/// `Brisa.app.old`, half-written files).
pub fn clean_up(platform: Platform, exe: &Path) {
    match platform {
        Platform::WindowsX86_64 => {
            let _ = std::fs::remove_file(old_exe(exe));
            let _ = std::fs::remove_file(exe.with_file_name("brisa.new.exe"));
        }
        Platform::MacosArm64 => {
            if let Some(bundle) = app_bundle(exe) {
                let _ = std::fs::remove_dir_all(old_bundle(&bundle));
                if let Some(parent) = bundle.parent() {
                    let _ = std::fs::remove_dir_all(parent.join(".brisa-update"));
                }
            }
        }
        Platform::LinuxX86_64 | Platform::LinuxAarch64 => {
            let _ = std::fs::remove_file(exe.with_file_name(".brisa.update"));
        }
    }
}

/// The file named `name` (any folder) inside a `.tar.gz`.
fn file_in_tar(package: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(package));
    let entries = archive
        .entries()
        .map_err(|e| crate::t!("update.package", error = e))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| crate::t!("update.package", error = e))?;
        let is_it = entry.header().entry_type().is_file()
            && entry
                .path()
                .ok()
                .is_some_and(|p| p.file_name().is_some_and(|n| n == name));
        if is_it {
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .map_err(|e| crate::t!("update.package", error = e))?;
            return Ok(bytes);
        }
    }
    Err(crate::t!("update.missing_in_package", name = name))
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests;
