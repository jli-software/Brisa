//! The sign-in of the Codex CLI, read along and renewed like Codex does.
//!
//! `codex login` (ChatGPT) writes `auth.json` into the Codex home
//! (`$CODEX_HOME`, else `~/.codex`; on Windows `%USERPROFILE%\.codex`):
//! `tokens.access_token` (a JWT, valid for some days), `tokens.refresh_token`
//! and `tokens.account_id`. Brisa reads it for every request. When the access
//! token runs out (less than five minutes left) or the server says 401, Brisa
//! renews it as Codex does (source: `openai/codex`, `codex-rs/login`,
//! `auth/manager.rs`, 11.12.2026): `POST https://auth.openai.com/oauth/token`
//! with JSON `client_id`, `grant_type: refresh_token`, `refresh_token`,
//! `refresh_reason`.
//!
//! The refresh token can be used **once**: if Codex and Brisa renewed with
//! the same one, the second would be refused and the user would have to sign
//! in again. So Brisa
//!
//! - reads the file again right before renewing (Codex may have done it),
//! - renews one at a time within Brisa ([`Auth`] holds a lock),
//! - writes back under Codex' own lock files (`auth.lock`, then
//!   `auth.json.lock`) and only if the file still holds the tokens it
//!   started from (else Codex or a new sign-in changed it: Brisa keeps the
//!   new tokens in memory and leaves the file alone),
//! - writes atomically next to the file (temporary file, then rename),
//!   keeps its permissions, follows a symbolic link to its target, and
//!   refuses read-only or hard-linked files (as Codex).
//!
//! Every other field of `auth.json` stays as it is. Tokens never appear in
//! a log, an error or `Debug` output.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::AiError;

/// Where Codex renews tokens.
pub const TOKEN_URL: &str = "https://auth.openai.com/oauth/token";
/// The public client id of the Codex CLI (`CLIENT_ID` in Codex).
pub const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
/// An access token with less left than this is renewed first (Codex: 5
/// minutes).
pub const EXPIRY_MARGIN_SECS: i64 = 5 * 60;
/// Codex' own wait for its lock files.
const LOCK_WAIT: Duration = Duration::from_secs(5);
/// Largest `auth.json` Brisa reads (Codex': about 4 KB).
const MAX_AUTH_BYTES: u64 = 1024 * 1024;

/// The Codex home: `$CODEX_HOME`, else `~/.codex` (desktop only; without
/// the feature `desktop` there is none).
pub fn home() -> Option<PathBuf> {
    match std::env::var_os("CODEX_HOME") {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        #[cfg(feature = "desktop")]
        _ => dirs::home_dir().map(|h| h.join(".codex")),
        #[cfg(not(feature = "desktop"))]
        _ => None,
    }
}

pub fn auth_file(home: &Path) -> PathBuf {
    home.join("auth.json")
}

/// Why Codex cannot be used. Never holds a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginProblem {
    /// No `auth.json`: Codex not installed or never signed in.
    Missing,
    /// `auth.json` without ChatGPT tokens (signed in with an API key, or
    /// Codex keeps the sign-in in the keyring).
    NoChatGpt,
    /// `auth.json` cannot be read or is no JSON.
    Broken,
    /// The renewal was refused (expired, used, revoked): sign in again.
    Expired,
    /// `auth.json` cannot be written back (read-only, hard link, lock
    /// busy, disk): the reason without paths of the user.
    Unwritable(String),
}

impl LoginProblem {
    pub fn describe(&self) -> String {
        match self {
            LoginProblem::Missing => crate::t!("codex.login_missing").into(),
            LoginProblem::NoChatGpt => crate::t!("codex.login_no_chatgpt").into(),
            LoginProblem::Broken => crate::t!("codex.login_broken").into(),
            LoginProblem::Expired => crate::t!("codex.login_expired").into(),
            LoginProblem::Unwritable(e) => crate::t!("codex.login_unwritable", error = e),
        }
    }
}

/// The tokens of one sign-in. `Debug` shows none of them.
#[derive(Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
    pub account: Option<String>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens { *** }")
    }
}

impl Tokens {
    /// The access token runs out within the margin (or its time is
    /// unreadable: then the server decides, a 401 renews it).
    pub fn expiring(&self, now: i64) -> bool {
        jwt_exp(&self.access).is_some_and(|exp| exp - now < EXPIRY_MARGIN_SECS)
    }
}

/// Whether Codex is signed in with ChatGPT, read from `auth.json` (for the
/// settings and the status line; no network).
pub fn login_state(home: &Path) -> Result<(), LoginProblem> {
    read(home).map(|_| ())
}

/// `auth.json` as JSON and its tokens.
pub fn read(home: &Path) -> Result<(Value, Tokens), LoginProblem> {
    let path = auth_file(home);
    let file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(LoginProblem::Missing),
        Err(_) => return Err(LoginProblem::Broken),
    };
    let bytes =
        crate::fetch::read_limited(file, MAX_AUTH_BYTES).map_err(|_| LoginProblem::Broken)?;
    let data: Value = serde_json::from_slice(&bytes).map_err(|_| LoginProblem::Broken)?;
    let tokens = tokens_of(&data).ok_or(LoginProblem::NoChatGpt)?;
    Ok((data, tokens))
}

fn tokens_of(data: &Value) -> Option<Tokens> {
    if !data.is_object() {
        return None;
    }
    let mode = data["auth_mode"].as_str().unwrap_or_default();
    if mode.eq_ignore_ascii_case("apikey") || mode.eq_ignore_ascii_case("api_key") {
        return None;
    }
    let field = |key: &str| {
        data["tokens"][key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    Some(Tokens {
        access: field("access_token")?,
        refresh: field("refresh_token")?,
        account: field("account_id"),
    })
}

/// The `exp` claim of a JWT (without checking its signature: only to know
/// when to renew).
pub fn jwt_exp(token: &str) -> Option<i64> {
    let payload = token.split('.').nth(1)?;
    let bytes = base64url(payload)?;
    serde_json::from_slice::<Value>(&bytes).ok()?["exp"].as_i64()
}

/// Base64url without padding (JWT parts); `None` for anything else.
fn base64url(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0;
    for c in text.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Why a renewal is wanted (Codex sends it along, for its statistics).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The token runs out soon.
    Expiry,
    /// The server answered 401.
    Unauthorized,
}

impl Reason {
    fn key(self) -> &'static str {
        match self {
            Reason::Expiry => "proactive_expiry",
            Reason::Unauthorized => "unauthorized_recovery",
        }
    }
}

/// Reads and renews the sign-in in one Codex home.
pub struct Auth {
    home: PathBuf,
    token_url: String,
    client: reqwest::blocking::Client,
    /// One renewal at a time within Brisa (two requests run at once).
    renewing: Mutex<()>,
}

impl Auth {
    pub fn new(home: PathBuf, token_url: &str, client: reqwest::blocking::Client) -> Self {
        Self {
            home,
            token_url: token_url.to_string(),
            client,
            renewing: Mutex::new(()),
        }
    }

    /// Valid tokens: from the file, renewed first if they run out.
    pub fn tokens(&self, now: i64) -> Result<Tokens, AiError> {
        let (_, tokens) = read(&self.home).map_err(AiError::CodexLogin)?;
        if tokens.expiring(now) {
            return self.renew(&tokens, Reason::Expiry, now);
        }
        Ok(tokens)
    }

    /// Renews `stale` (the tokens a request used). If the file already
    /// holds others (Codex or the other request renewed meanwhile), those
    /// are taken without asking the server.
    pub fn renew(&self, stale: &Tokens, reason: Reason, now: i64) -> Result<Tokens, AiError> {
        let _one = self.renewing.lock().unwrap_or_else(|e| e.into_inner());
        let (_, current) = read(&self.home).map_err(AiError::CodexLogin)?;
        if current.access != stale.access && !current.expiring(now) {
            return Ok(current);
        }
        let (fresh, id_token) = self.ask_server(&current, reason)?;
        match self.write_back(&current, &fresh, id_token) {
            Ok(()) | Err(WriteBack::Changed) => Ok(fresh),
            Err(WriteBack::Failed(e)) => Err(AiError::CodexLogin(LoginProblem::Unwritable(e))),
        }
    }

    /// The new tokens and, if the server sent one, the new id token.
    fn ask_server(
        &self,
        current: &Tokens,
        reason: Reason,
    ) -> Result<(Tokens, Option<String>), AiError> {
        let body = json!({
            "client_id": CLIENT_ID,
            "grant_type": "refresh_token",
            "refresh_token": current.refresh,
            "refresh_reason": reason.key(),
        });
        let response = self
            .client
            .post(&self.token_url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .map_err(super::network)?;
        let status = response.status().as_u16();
        let bytes = crate::fetch::read_limited(response, 64 * 1024).map_err(AiError::Network)?;
        // The answer may echo tokens: only its error code is looked at.
        let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if !(200..300).contains(&status) {
            return Err(refresh_error(status, &value));
        }
        let new = |key: &str| {
            value[key]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let access = new("access_token")
            .ok_or_else(|| AiError::BadResponse(crate::t!("codex.refresh_unreadable").into()))?;
        let tokens = Tokens {
            access,
            refresh: new("refresh_token").unwrap_or_else(|| current.refresh.clone()),
            account: current.account.clone(),
        };
        Ok((tokens, new("id_token")))
    }

    /// Puts `fresh` into `auth.json` if it still holds `started`.
    fn write_back(
        &self,
        started: &Tokens,
        fresh: &Tokens,
        id_token: Option<String>,
    ) -> Result<(), WriteBack> {
        let path = resolve_link(auth_file(&self.home)).map_err(failed)?;
        let _codex = lock_file(&self.home.join("auth.lock")).map_err(failed)?;
        let _file = lock_file(&path.with_extension("json.lock")).map_err(failed)?;
        let (mut data, now_there) = match read_at(&path) {
            Ok(v) => v,
            Err(_) => return Err(WriteBack::Changed),
        };
        if now_there.access != started.access || now_there.refresh != started.refresh {
            return Err(WriteBack::Changed);
        }
        let tokens = data["tokens"].as_object_mut().ok_or(WriteBack::Changed)?;
        tokens.insert("access_token".into(), fresh.access.clone().into());
        tokens.insert("refresh_token".into(), fresh.refresh.clone().into());
        if let Some(id) = id_token {
            tokens.insert("id_token".into(), id.into());
        }
        data["last_refresh"] = chrono::Utc::now()
            .to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
            .into();
        let text = serde_json::to_string_pretty(&data).map_err(|e| failed(e.to_string()))?;
        replace(&path, text.as_bytes()).map_err(failed)
    }
}

enum WriteBack {
    /// The file changed meanwhile: left alone.
    Changed,
    Failed(String),
}

fn failed(e: impl ToString) -> WriteBack {
    WriteBack::Failed(e.to_string())
}

/// A refused renewal. 401, `invalid_grant` and the known `refresh_token_*`
/// codes mean: sign in again (as Codex); 429 and 5xx are worth another try,
/// any other refusal also asks for a new sign-in.
fn refresh_error(status: u16, body: &Value) -> AiError {
    let code = body["error"]["code"]
        .as_str()
        .or_else(|| body["error"].as_str())
        .or_else(|| body["code"].as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let permanent = status == 401
        || code.starts_with("refresh_token_")
        || (status == 400 && code == "invalid_grant");
    if !permanent && (status == 429 || status >= 500) {
        AiError::Busy {
            status,
            retry_after: None,
        }
    } else {
        AiError::CodexLogin(LoginProblem::Expired)
    }
}

/// `auth.json` at `path` (the link already followed).
fn read_at(path: &Path) -> Result<(Value, Tokens), LoginProblem> {
    let bytes = std::fs::read(path).map_err(|_| LoginProblem::Broken)?;
    let data: Value = serde_json::from_slice(&bytes).map_err(|_| LoginProblem::Broken)?;
    let tokens = tokens_of(&data).ok_or(LoginProblem::NoChatGpt)?;
    Ok((data, tokens))
}

/// Follows symbolic links to the real file (as Codex: at most 40).
fn resolve_link(mut path: PathBuf) -> Result<PathBuf, String> {
    for _ in 0..40 {
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.file_type().is_symlink() => {
                let target = std::fs::read_link(&path).map_err(|e| e.to_string())?;
                path = if target.is_absolute() {
                    target
                } else {
                    path.parent().map(|p| p.join(&target)).unwrap_or(target)
                };
            }
            Ok(_) => return Ok(path),
            Err(e) => return Err(e.kind().to_string()),
        }
    }
    Err(crate::t!("codex.too_many_links").into())
}

/// Opens (creates) a lock file and takes it, waiting up to five seconds.
fn lock_file(path: &Path) -> Result<std::fs::File, String> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(path).map_err(|e| e.kind().to_string())?;
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(crate::t!("codex.lock_busy").into());
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e.kind().to_string()),
        }
    }
}

/// Replaces the file atomically with `bytes`, keeping its permissions.
fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| e.kind().to_string())?;
    if meta.permissions().readonly() {
        return Err(crate::t!("codex.read_only").into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if meta.nlink() > 1 {
            return Err(crate::t!("codex.hard_link").into());
        }
    }
    let dir = path.parent().ok_or("auth.json")?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(".auth-brisa-{}-{nanos}.tmp", std::process::id()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
        options.mode(meta.permissions().mode() & 0o777);
    }
    let written = options.open(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    let renamed = written.and_then(|()| std::fs::rename(&tmp, path));
    if let Err(e) = renamed {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.kind().to_string());
    }
    Ok(())
}
