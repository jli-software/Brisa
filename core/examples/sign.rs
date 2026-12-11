//! Brisa's post-quantum release signature (minisign 2, SLH-DSA-SHA2-128s):
//! make the key, sign, and check a release exactly as the updater does.
//! Runs in CI (job `release`) and in `scripts/make-pq-signing-key.sh` – never
//! part of Brisa itself.
//!
//! ```text
//! sign keygen-pq <FOLDER>                         new key pair (once, by the maintainer)
//! sign sign-pq --version V --key KEYFILE FILE…    writes FILE.minisig2
//! sign verify --version V FILE…                   .minisig (+ .minisig2) as the updater
//! ```
//!
//! The classic Ed25519 signature (`.minisig`) is still made by `minisign`
//! in CI. Private keys are never printed.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use brisa_core::update::{self, Keys, PUBLIC_KEY_PQ, SIG, SIG_PQ};
use minisign::{KeyAlgorithm, KeyPair, PublicKey, SecretKeyBox};
use semver::Version;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("keygen-pq") => keygen(&args[1..]),
        Some("sign-pq") => sign(&args[1..]),
        Some("verify") => verify(&args[1..]),
        _ => Err("usage: sign keygen-pq|sign-pq|verify (see the source)".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("sign: {e}");
            ExitCode::FAILURE
        }
    }
}

/// A new SLH-DSA key pair without password (CI signs unattended) in `dir`:
/// `brisa-pq.key` (private, 0600, never overwritten) and `brisa-pq.pub`.
fn keygen(args: &[String]) -> Result<(), String> {
    let [dir] = args else {
        return Err("keygen-pq <FOLDER>".into());
    };
    let dir = PathBuf::from(dir);
    let key = dir.join("brisa-pq.key");
    if key.exists() {
        return Err(format!("{} exists – nothing overwritten", key.display()));
    }
    let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::SlhDsa).map_err(text)?;
    let secret = pair
        .sk
        .to_box(Some(
            "Brisa release key SLH-DSA – private, GitHub secret only",
        ))
        .map_err(text)?
        .into_string();
    write_private(&key, &secret)?;
    let public = pair.pk.to_base64();
    std::fs::write(dir.join("brisa-pq.pub"), format!("{public}\n")).map_err(text)?;
    println!("{public}");
    Ok(())
}

/// Every file signed with the SLH-DSA key whose public half is in the code
/// (any other key could not be checked by an installed Brisa).
fn sign(args: &[String]) -> Result<(), String> {
    let (values, files) = options(args, &["--version", "--key"])?;
    let version = Version::parse(values[0]).map_err(|e| format!("--version: {e}"))?;
    let secret = std::fs::read_to_string(values[1]).map_err(|e| format!("{}: {e}", values[1]))?;
    let sk = SecretKeyBox::from_string(secret.trim())
        .and_then(|b| b.into_unencrypted_secret_key())
        .map_err(|_| format!("{}: no unencrypted minisign key", values[1]))?;
    if sk.algorithm() != KeyAlgorithm::SlhDsa {
        return Err(format!("{}: not an SLH-DSA key", values[1]));
    }
    let pk = PublicKey::from_secret_key(&sk).map_err(text)?;
    if pk.to_base64() != PUBLIC_KEY_PQ {
        return Err("the key does not belong to PUBLIC_KEY_PQ in core/src/update.rs".into());
    }
    for file in files {
        let name = file_name(file)?;
        let data = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
        let comment = update::trusted_comment(&version, &name);
        let signature = minisign::sign(
            Some(&pk),
            &sk,
            data.as_slice(),
            Some(&comment),
            Some(&format!("Brisa {version}")),
        )
        .map_err(text)?;
        std::fs::write(format!("{file}{SIG_PQ}"), signature.into_string())
            .map_err(|e| format!("{file}{SIG_PQ}: {e}"))?;
        println!("{name}{SIG_PQ}");
    }
    Ok(())
}

/// Checks every file with the keys in the code, through the updater's own
/// [`update::verify`]: `.minisig` always, `.minisig2` once the key is set.
fn verify(args: &[String]) -> Result<(), String> {
    let (values, files) = options(args, &["--version"])?;
    let version = Version::parse(values[0]).map_err(|e| format!("--version: {e}"))?;
    let keys = Keys::embedded()?;
    for file in files {
        let name = file_name(file)?;
        let read = |path: String| std::fs::read(&path).map_err(|e| format!("{path}: {e}"));
        let data = read(file.to_string())?;
        let classic = read(format!("{file}{SIG}"))?;
        let pq = match keys.requires_pq() {
            true => Some(read(format!("{file}{SIG_PQ}"))?),
            false => None,
        };
        update::verify(&keys, &data, &classic, pq.as_deref(), &version, &name)?;
        let what = if keys.requires_pq() {
            "Ed25519 + SLH-DSA"
        } else {
            "Ed25519"
        };
        println!("{name}: ok ({what})");
    }
    Ok(())
}

/// `--name VALUE` pairs from `args`; the rest are files.
fn options<'a>(args: &'a [String], names: &[&str]) -> Result<(Vec<&'a str>, Vec<&'a str>), String> {
    let mut values = vec![""; names.len()];
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match names.iter().position(|n| arg == n) {
            Some(i) => values[i] = it.next().ok_or(format!("{arg} without value"))?,
            None if arg.starts_with("--") => return Err(format!("unknown: {arg}")),
            None => files.push(arg.as_str()),
        }
    }
    if let Some(i) = values.iter().position(|v| v.is_empty()) {
        return Err(format!("{} missing", names[i]));
    }
    if files.is_empty() {
        return Err("no file given".into());
    }
    Ok((values, files))
}

fn file_name(path: &str) -> Result<String, String> {
    Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| format!("{path}: no file name"))
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[cfg(unix)]
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}
