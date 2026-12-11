//! The updater against a local fake GitHub (a tiny HTTP server on
//! 127.0.0.1) with a test key – never against the real GitHub.

use std::collections::HashMap;
use std::io::Write as _;
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use minisign::{KeyAlgorithm, KeyPair};

use super::*;

/// Serves fixed answers by path, as long as the test runs.
struct FakeGitHub {
    base: String,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl FakeGitHub {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let served = files.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&request);
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                let body = served.lock().unwrap().get(&path).cloned();
                let (status, body) = match body {
                    Some(b) => ("200 OK", b),
                    None => ("404 Not Found", b"not found".to_vec()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        Self { base, files }
    }

    fn put(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.files.lock().unwrap().insert(path.into(), body.into());
    }

    fn api(&self) -> String {
        format!("{}/repos/jli-software/Brisa", self.base)
    }

    /// A release `tag` with `asset` and its signature (signed by `keys`,
    /// trusted comment for `signed_as`), as GitHub's API describes it.
    fn release(
        &self,
        tag: &str,
        asset: &str,
        package: &[u8],
        keys: &KeyPair,
        signed_as: &str,
    ) -> serde_json::Value {
        let version = Version::parse(signed_as).unwrap();
        let signature = sign(keys, package, &trusted_comment(&version, asset));
        let file = format!("/download/{tag}/{asset}");
        self.put(&file, package.to_vec());
        self.put(&format!("{file}.minisig"), signature);
        serde_json::json!({
            "tag_name": tag,
            "draft": false,
            "prerelease": tag.contains('-'),
            "assets": [
                {"name": asset, "browser_download_url": format!("{}{file}", self.base)},
                {"name": format!("{asset}.minisig"), "browser_download_url": format!("{}{file}.minisig", self.base)},
            ],
        })
    }
}

fn keys() -> KeyPair {
    KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap()
}

fn sign(keys: &KeyPair, data: &[u8], trusted: &str) -> Vec<u8> {
    minisign::sign(
        Some(&keys.pk),
        &keys.sk,
        data,
        Some(trusted),
        Some("Brisa Test"),
    )
    .unwrap()
    .into_string()
    .into_bytes()
}

/// A `.tar.gz` with `files` (path → content).
fn tar_gz(files: &[(&str, &[u8])]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut builder = tar::Builder::new(encoder);
    for (path, content) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, path, *content).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

fn linux_package(content: &[u8]) -> Vec<u8> {
    tar_gz(&[
        ("brisa-linux-x86_64/brisa", content),
        ("brisa-linux-x86_64/install.sh", b"#!/bin/sh\n"),
    ])
}

fn updater(
    github: &FakeGitHub,
    keys: &KeyPair,
    current: &str,
    pre: bool,
    platform: Platform,
) -> Updater {
    Updater::with(&github.api(), &keys.pk.to_base64(), current, pre, platform).unwrap()
}

fn installed(dir: &Path, content: &[u8]) -> std::path::PathBuf {
    let exe = dir.join("brisa");
    std::fs::write(&exe, content).unwrap();
    exe
}

#[test]
fn neueres_release_wird_installiert() {
    let github = FakeGitHub::start();
    let keys = keys();
    let latest = github.release(
        "v0.4.1",
        "brisa-linux-x86_64.tar.gz",
        &linux_package(b"neu 0.4.1"),
        &keys,
        "0.4.1",
    );
    github.put(
        "/repos/jli-software/Brisa/releases/latest",
        latest.to_string(),
    );
    let dir = tempfile::tempdir().unwrap();
    let exe = installed(dir.path(), b"alt 0.4.0");

    let outcome = updater(&github, &keys, "0.4.0", false, Platform::LinuxX86_64)
        .update(&exe)
        .unwrap();
    assert_eq!(outcome, Outcome::Installed(Version::new(0, 4, 1)));
    assert_eq!(std::fs::read(&exe).unwrap(), b"neu 0.4.1");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "ausführbar");
    }
    assert!(!dir.path().join(".brisa.update").exists());
}

#[test]
fn kein_downgrade_und_gleiche_version_bleibt() {
    let github = FakeGitHub::start();
    let keys = keys();
    let latest = github.release(
        "v0.4.0",
        "brisa-linux-x86_64.tar.gz",
        &linux_package(b"0.4.0"),
        &keys,
        "0.4.0",
    );
    github.put(
        "/repos/jli-software/Brisa/releases/latest",
        latest.to_string(),
    );
    let dir = tempfile::tempdir().unwrap();
    for current in ["0.4.0", "0.5.0"] {
        let exe = installed(dir.path(), b"meins");
        let outcome = updater(&github, &keys, current, false, Platform::LinuxX86_64)
            .update(&exe)
            .unwrap();
        assert_eq!(outcome, Outcome::UpToDate, "{current}");
        assert_eq!(std::fs::read(&exe).unwrap(), b"meins");
    }
}

#[test]
fn vorabversion_nur_mit_schalter() {
    let github = FakeGitHub::start();
    let keys = keys();
    let stable = github.release(
        "v0.4.1",
        "brisa-linux-x86_64.tar.gz",
        &linux_package(b"0.4.1"),
        &keys,
        "0.4.1",
    );
    let rc = github.release(
        "v0.5.0-rc.1",
        "brisa-linux-x86_64.tar.gz",
        &linux_package(b"rc"),
        &keys,
        "0.5.0-rc.1",
    );
    github.put(
        "/repos/jli-software/Brisa/releases/latest",
        stable.to_string(),
    );
    github.put(
        "/repos/jli-software/Brisa/releases?per_page=20",
        serde_json::json!([rc, stable, {"tag_name": "nightly", "draft": false, "assets": []}])
            .to_string(),
    );
    let without = updater(&github, &keys, "0.4.0", false, Platform::LinuxX86_64);
    assert_eq!(
        without.check().unwrap().unwrap().version.to_string(),
        "0.4.1"
    );
    let with = updater(&github, &keys, "0.4.0", true, Platform::LinuxX86_64);
    assert_eq!(
        with.check().unwrap().unwrap().version.to_string(),
        "0.5.0-rc.1"
    );
}

#[test]
fn falsche_signatur_installiert_nichts() {
    let github = FakeGitHub::start();
    let ours = keys();
    let theirs = keys();
    let latest = github.release(
        "v0.4.1",
        "brisa-linux-x86_64.tar.gz",
        &linux_package(b"boese"),
        &theirs,
        "0.4.1",
    );
    github.put(
        "/repos/jli-software/Brisa/releases/latest",
        latest.to_string(),
    );
    let dir = tempfile::tempdir().unwrap();
    let exe = installed(dir.path(), b"alt");
    let err = updater(&github, &ours, "0.4.0", false, Platform::LinuxX86_64)
        .update(&exe)
        .unwrap_err();
    assert!(err.contains("ungültig"), "{err}");
    assert_eq!(std::fs::read(&exe).unwrap(), b"alt");
}

#[test]
fn altes_signiertes_paket_gilt_nicht_als_neues() {
    // Jemand legt das echte, signierte 0.4.0-Paket als 0.4.1 hin.
    let github = FakeGitHub::start();
    let keys = keys();
    let latest = github.release(
        "v0.4.1",
        "brisa-linux-x86_64.tar.gz",
        &linux_package(b"0.4.0"),
        &keys,
        "0.4.0",
    );
    github.put(
        "/repos/jli-software/Brisa/releases/latest",
        latest.to_string(),
    );
    let dir = tempfile::tempdir().unwrap();
    let exe = installed(dir.path(), b"alt");
    let err = updater(&github, &keys, "0.4.0", false, Platform::LinuxX86_64)
        .update(&exe)
        .unwrap_err();
    assert!(err.contains("gehört nicht zu Version 0.4.1"), "{err}");
    assert_eq!(std::fs::read(&exe).unwrap(), b"alt");
}

#[test]
fn ohne_signatur_oder_paket_kein_update() {
    let github = FakeGitHub::start();
    let keys = keys();
    let mut latest = github.release(
        "v0.4.1",
        "brisa-linux-x86_64.tar.gz",
        &linux_package(b"x"),
        &keys,
        "0.4.1",
    );
    latest["assets"].as_array_mut().unwrap().pop();
    github.put(
        "/repos/jli-software/Brisa/releases/latest",
        latest.to_string(),
    );
    let dir = tempfile::tempdir().unwrap();
    let exe = installed(dir.path(), b"alt");
    let err = updater(&github, &keys, "0.4.0", false, Platform::LinuxX86_64)
        .update(&exe)
        .unwrap_err();
    assert!(err.contains("Signatur"), "{err}");
    // Kein Paket für diese Plattform: nichts zu tun.
    let none = updater(&github, &keys, "0.4.0", false, Platform::LinuxAarch64);
    assert_eq!(none.update(&exe).unwrap(), Outcome::UpToDate);
    assert_eq!(std::fs::read(&exe).unwrap(), b"alt");
}

#[test]
fn windows_benennt_um_und_raeumt_auf() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("brisa.exe");
    std::fs::write(&exe, b"MZ alt").unwrap();
    install(Platform::WindowsX86_64, b"MZ neu", &exe).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"MZ neu");
    assert_eq!(
        std::fs::read(dir.path().join("brisa.old.exe")).unwrap(),
        b"MZ alt"
    );
    // Ein zweites Update ersetzt die alte Kopie.
    install(Platform::WindowsX86_64, b"MZ neuer", &exe).unwrap();
    assert_eq!(
        std::fs::read(dir.path().join("brisa.old.exe")).unwrap(),
        b"MZ neu"
    );
    // Kein Programm: nichts angefasst.
    assert!(install(Platform::WindowsX86_64, b"<html>", &exe).is_err());
    assert_eq!(std::fs::read(&exe).unwrap(), b"MZ neuer");
    clean_up(Platform::WindowsX86_64, &exe);
    assert!(!dir.path().join("brisa.old.exe").exists());
    assert!(exe.exists());
}

#[test]
fn mac_tauscht_die_app() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = dir.path().join("Brisa.app");
    let macos = bundle.join("Contents/MacOS");
    std::fs::create_dir_all(&macos).unwrap();
    let exe = macos.join("brisa");
    std::fs::write(&exe, b"alt").unwrap();
    std::fs::write(bundle.join("Contents/Info.plist"), b"alt").unwrap();
    let package = tar_gz(&[
        ("Brisa.app/Contents/MacOS/brisa", b"neu"),
        ("Brisa.app/Contents/Info.plist", b"neu"),
    ]);
    install(Platform::MacosArm64, &package, &exe).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"neu");
    assert_eq!(
        std::fs::read(bundle.join("Contents/Info.plist")).unwrap(),
        b"neu"
    );
    assert!(
        dir.path()
            .join("Brisa.app.old/Contents/MacOS/brisa")
            .exists()
    );
    assert!(!dir.path().join(".brisa-update").exists());
    clean_up(Platform::MacosArm64, &exe);
    assert!(!dir.path().join("Brisa.app.old").exists());
    // Ein Paket ohne App lässt die alte stehen.
    let broken = tar_gz(&[("anderes/datei", b"x")]);
    assert!(install(Platform::MacosArm64, &broken, &exe).is_err());
    assert_eq!(std::fs::read(&exe).unwrap(), b"neu");
}

#[test]
fn selbst_gebaut_oder_fremder_ordner_wird_nicht_ersetzt() {
    let dir = tempfile::tempdir().unwrap();
    // cargo: target/release in einem Projekt.
    std::fs::write(dir.path().join("Cargo.toml"), b"[workspace]\n").unwrap();
    let release = dir.path().join("target/release");
    std::fs::create_dir_all(&release).unwrap();
    let built = installed(&release, b"x");
    assert_eq!(
        skip_reason(Platform::LinuxX86_64, &built),
        Some(Skip::SelfBuilt)
    );
    // Installiert: darf.
    let bin = tempfile::tempdir().unwrap();
    let exe = installed(bin.path(), b"x");
    assert_eq!(skip_reason(Platform::LinuxX86_64, &exe), None);
    // Mac nur in Brisa.app.
    assert_eq!(
        skip_reason(Platform::MacosArm64, &exe),
        Some(Skip::NotInApp)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(bin.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
        let reason = skip_reason(Platform::LinuxX86_64, &exe);
        std::fs::set_permissions(bin.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        // Als root ist jeder Ordner beschreibbar.
        if !writable_as_root() {
            assert_eq!(reason, Some(Skip::NotWritable));
            assert_eq!(
                Skip::NotWritable.describe(),
                crate::i18n::text_in(crate::i18n::lang(), "update.folder_not_writable")
            );
        }
    }
}

#[cfg(unix)]
fn writable_as_root() -> bool {
    std::env::var("USER").is_ok_and(|u| u == "root")
}

#[test]
fn falscher_schluessel_im_code_wird_gemeldet() {
    let err = Updater::with(
        "http://127.0.0.1:1",
        "kein-schluessel",
        "0.4.0",
        false,
        Platform::LinuxX86_64,
    )
    .err()
    .unwrap();
    assert!(err.contains("Schlüssel"), "{err}");
}

#[test]
fn echter_schluessel_ist_gueltig_und_gleich_wie_in_install_sh() {
    assert!(PublicKey::from_base64(PUBLIC_KEY).is_ok(), "{PUBLIC_KEY}");
    assert!(PUBLIC_KEY.starts_with("RW"), "Ed25519");
    let script = include_str!("../../../install.sh");
    assert!(script.contains(&format!("public_key=\"{PUBLIC_KEY}\"")));
}
