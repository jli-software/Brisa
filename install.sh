#!/usr/bin/env bash
# Installs Brisa for the current user on Linux or macOS from the latest
# GitHub release – or updates it: run it again.
#
#   curl -fsSL https://raw.githubusercontent.com/jli-software/Brisa/main/install.sh | bash
#   curl -fsSL .../install.sh | bash -s -- --version v0.4.0
#   curl -fsSL .../install.sh | bash -s -- --uninstall
#
# Every download is checked against Brisa's signing key (minisign, Ed25519)
# before anything is installed: with `minisign` if present, else with
# OpenSSL 3. Once Brisa has its second, post-quantum key (SLH-DSA, minisign
# 2), the `.minisig2` signature must be there too and is checked with
# minisign 2 or OpenSSL 3.5; a machine with neither gets a note and the
# classic check only – the installed Brisa then requires both on every
# update. No root needed.
#
# Linux:
#   ~/.local/bin/brisa                                the program
#   ~/.local/share/applications/brisa.desktop         launcher
#   ~/.local/share/icons/hicolor/<n>/apps/brisa.png   icon
# macOS:
#   /Applications/Brisa.app (or ~/Applications if /Applications is not writable)
#
# Articles and settings (~/.local/share/brisa, ~/Library/Application
# Support/brisa) and the AI key in the keyring are never touched – not even
# by --uninstall.
set -euo pipefail

repo="jli-software/Brisa"
# Brisa's public signing key – the same as PUBLIC_KEY in core/src/update.rs.
public_key="RWT9HqG9gsUxWuPMpgcPnJliEIqLFPWAlRzK+ILYjklmxvev4Oq5Mar9"
# The post-quantum key – the same as PUBLIC_KEY_PQ in core/src/update.rs.
public_key_pq="U0yWT4vZf7ES1KOhKWiu3VwK7GyJPapgjjz8l80bzU1UA1e/FhHzZTXj"

version=""      # empty = latest release
source_dir=""   # set = install from this folder (an extracted package), no download
action="install"

while [[ $# -gt 0 ]]; do
    case "$1" in
        --uninstall) action="uninstall"; shift ;;
        --version)   version="${2:-}"; shift 2 ;;
        --from)      source_dir="${2:-}"; shift 2 ;;
        -h|--help)
            echo "install.sh [--version vX.Y.Z] [--from DIRECTORY] [--uninstall]"
            exit 0 ;;
        *) echo "Unknown option: $1" >&2; exit 1 ;;
    esac
done
[[ -z "$version" || "$version" == v* ]] || version="v$version"

os="$(uname -s)"
machine="$(uname -m)"
case "$os/$machine" in
    Linux/x86_64)               asset="brisa-linux-x86_64.tar.gz" ;;
    Linux/aarch64|Linux/arm64)  asset="brisa-linux-aarch64.tar.gz" ;;
    Darwin/arm64)               asset="brisa-macos-arm64.tar.gz" ;;
    Darwin/*)  echo "Brisa for macOS needs Apple Silicon." >&2; exit 1 ;;
    *)  echo "install.sh supports Linux (x86_64, aarch64) and macOS. On Windows: brisa.exe from the release." >&2
        exit 1 ;;
esac

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# ------------------------------------------------------------ signature

verifier=""
openssl_bin=""
# Sets $verifier (minisign, openssl or none) and $openssl_bin.
find_verifier() {
    verifier="none"
    if command -v minisign >/dev/null; then
        verifier="minisign"
        return
    fi
    local candidate
    for candidate in openssl /opt/homebrew/opt/openssl@3/bin/openssl /usr/local/opt/openssl@3/bin/openssl; do
        command -v "$candidate" >/dev/null || continue
        # LibreSSL (macOS /usr/bin/openssl) and OpenSSL 1.x lack BLAKE2b/Ed25519 here.
        if "$candidate" version 2>/dev/null | grep -Eq '^OpenSSL ([3-9]|[1-9][0-9])\.'; then
            openssl_bin="$(command -v "$candidate")"
            verifier="openssl"
            return
        fi
    done
}

b64d() { base64 -d 2>/dev/null || base64 -D; }

# verify FILE SIGFILE → prints the trusted comment, fails on a bad signature.
verify() {
    local file="$1" sig="$2" trusted
    [[ -n "$verifier" ]] || find_verifier
    trusted="$(sed -n 's/^trusted comment: //p' "$sig" | head -n1)"
    case "$verifier" in
        minisign)
            minisign -Vq -P "$public_key" -m "$file" -x "$sig" >/dev/null \
                || { echo "Signature check failed for $(basename "$file") – nothing installed." >&2; return 1; }
            ;;
        openssl)
            verify_openssl "$file" "$sig" "$trusted" \
                || { echo "Signature check failed for $(basename "$file") – nothing installed." >&2; return 1; }
            ;;
        *)
            echo "Cannot check the signature: install minisign (apt/brew install minisign) or OpenSSL 3." >&2
            return 1 ;;
    esac
    printf '%s\n' "$trusted"
}

# minisign by hand: the signature is Ed25519 over BLAKE2b-512 of the file
# ("ED"), the global signature Ed25519 over signature + trusted comment.
verify_openssl() {
    local file="$1" sig="$2" trusted="$3" d="$tmp/sig"
    mkdir -p "$d"
    printf '%s' "$public_key" | b64d > "$d/pk.bin"
    sed -n 2p "$sig" | tr -d '\r' | b64d > "$d/sig.bin"
    sed -n 4p "$sig" | tr -d '\r' | b64d > "$d/global.bin"
    [[ "$(wc -c < "$d/pk.bin" | tr -d ' ')" == 42 && "$(wc -c < "$d/sig.bin" | tr -d ' ')" == 74 \
        && "$(wc -c < "$d/global.bin" | tr -d ' ')" == 64 ]] || return 1
    [[ "$(head -c 2 "$d/sig.bin")" == "ED" ]] || return 1
    # Same key id in key and signature.
    [[ "$(head -c 10 "$d/pk.bin" | tail -c 8 | od -An -tx1)" == "$(head -c 10 "$d/sig.bin" | tail -c 8 | od -An -tx1)" ]] || return 1
    { printf '\x30\x2a\x30\x05\x06\x03\x2b\x65\x70\x03\x21\x00'; tail -c 32 "$d/pk.bin"; } > "$d/pk.der"
    { echo "-----BEGIN PUBLIC KEY-----"; base64 < "$d/pk.der" | tr -d '\n'; echo; echo "-----END PUBLIC KEY-----"; } > "$d/pk.pem"
    tail -c 64 "$d/sig.bin" > "$d/ed.bin"
    "$openssl_bin" dgst -blake2b512 -binary "$file" > "$d/hash.bin"
    "$openssl_bin" pkeyutl -verify -pubin -inkey "$d/pk.pem" -rawin -in "$d/hash.bin" -sigfile "$d/ed.bin" >/dev/null 2>&1 || return 1
    { cat "$d/ed.bin"; printf '%s' "$trusted"; } > "$d/global.msg"
    "$openssl_bin" pkeyutl -verify -pubin -inkey "$d/pk.pem" -rawin -in "$d/global.msg" -sigfile "$d/global.bin" >/dev/null 2>&1
}

# The post-quantum signature (minisign 2, SLH-DSA-SHA2-128s): over SHA-256
# of the file followed by the trusted comment, context "minisign".
# verify_pq FILE SIGFILE → 0 ok, 1 bad, 2 no tool here.
verify_pq() {
    local file="$1" sig="$2" trusted ossl="" candidate d="$tmp/sig2"
    trusted="$(sed -n 's/^trusted comment: //p' "$sig" | head -n1)"
    if command -v minisign >/dev/null && minisign -v 2>/dev/null | grep -Eq '^minisign ([2-9]|[1-9][0-9])\.'; then
        minisign -Vq -P "$public_key_pq" -m "$file" -x "$sig" >/dev/null && return 0
        return 1
    fi
    for candidate in openssl /opt/homebrew/opt/openssl@3/bin/openssl /usr/local/opt/openssl@3/bin/openssl; do
        command -v "$candidate" >/dev/null || continue
        if "$candidate" version 2>/dev/null | grep -Eq '^OpenSSL (3\.([5-9]|[1-9][0-9])|[4-9]\.|[1-9][0-9]\.)'; then
            ossl="$(command -v "$candidate")"
            break
        fi
    done
    [[ -n "$ossl" ]] || return 2
    mkdir -p "$d"
    printf '%s' "$public_key_pq" | b64d > "$d/pk.bin"
    sed -n 2p "$sig" | tr -d '\r' | b64d > "$d/sig.bin"
    [[ "$(wc -c < "$d/pk.bin" | tr -d ' ')" == 42 && "$(wc -c < "$d/sig.bin" | tr -d ' ')" == 7866 ]] || return 1
    [[ "$(head -c 2 "$d/pk.bin")" == "SL" && "$(head -c 2 "$d/sig.bin")" == "SL" ]] || return 1
    [[ "$(head -c 10 "$d/pk.bin" | tail -c 8 | od -An -tx1)" == "$(head -c 10 "$d/sig.bin" | tail -c 8 | od -An -tx1)" ]] || return 1
    # SubjectPublicKeyInfo for SLH-DSA-SHA2-128s (OID 2.16.840.1.101.3.4.3.20).
    { printf '\x30\x30\x30\x0b\x06\x09\x60\x86\x48\x01\x65\x03\x04\x03\x14\x03\x21\x00'; tail -c 32 "$d/pk.bin"; } > "$d/pk.der"
    "$ossl" pkey -pubin -inform DER -in "$d/pk.der" -out "$d/pk.pem" 2>/dev/null || return 1
    tail -c 7856 "$d/sig.bin" > "$d/slh.bin"
    { "$ossl" dgst -sha256 -binary "$file"; printf '%s' "$trusted"; } > "$d/msg.bin"
    "$ossl" pkeyutl -verify -pubin -inkey "$d/pk.pem" -rawin -in "$d/msg.bin" -sigfile "$d/slh.bin" \
        -pkeyopt context-string:minisign >/dev/null 2>&1 || return 1
}

download() {
    command -v curl >/dev/null || { echo "curl is required." >&2; exit 1; }
    local base
    if [[ -n "$version" ]]; then
        base="https://github.com/$repo/releases/download/$version"
    else
        # Redirects to the newest release without an API call (no rate limit).
        base="https://github.com/$repo/releases/latest/download"
    fi
    echo "==> Download $asset"
    curl -fSL --progress-bar "$base/$asset" -o "$tmp/$asset"
    curl -fsSL "$base/$asset.minisig" -o "$tmp/$asset.minisig"
    find_verifier
    local trusted
    trusted="$(verify "$tmp/$asset" "$tmp/$asset.minisig")" || exit 1
    # CI signs with "brisa <version> <file>": the right file, the asked version.
    case "$trusted" in
        "brisa "*" $asset") ;;
        *) echo "Signature belongs to another file ($trusted) – nothing installed." >&2; exit 1 ;;
    esac
    if [[ -n "$version" && "$trusted" != "brisa ${version#v} $asset" ]]; then
        echo "Signature belongs to another version ($trusted) – nothing installed." >&2
        exit 1
    fi
    if [[ "$public_key_pq" != *NOT_SET* ]]; then
        curl -fsSL "$base/$asset.minisig2" -o "$tmp/$asset.minisig2" \
            || { echo "Post-quantum signature missing for $asset – nothing installed." >&2; exit 1; }
        local trusted_pq status=0
        trusted_pq="$(sed -n 's/^trusted comment: //p' "$tmp/$asset.minisig2" | head -n1)"
        [[ "$trusted_pq" == "$trusted" ]] \
            || { echo "Post-quantum signature belongs to another file or version – nothing installed." >&2; exit 1; }
        verify_pq "$tmp/$asset" "$tmp/$asset.minisig2" || status=$?
        case "$status" in
            0) echo "==> Signatures ok (Ed25519 and SLH-DSA): ${trusted% *}"; return ;;
            2) echo "    Note: post-quantum signature not checked here (needs minisign 2 or OpenSSL 3.5);" \
                    "Brisa checks both on every update." ;;
            *) echo "Post-quantum signature check failed for $asset – nothing installed." >&2; exit 1 ;;
        esac
    fi
    echo "==> Signature ok: ${trusted% *}"
}

path_hint() {
    case ":$PATH:" in
        *":$HOME/.local/bin:"*) ;;
        *)  echo "    Note: ~/.local/bin is not in PATH – start Brisa from the app menu," \
                 "or add it: echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.profile" ;;
    esac
}

# ================================================================ macOS

if [[ "$os" == "Darwin" ]]; then
    apps="${BRISA_APPS_DIR:-/Applications}"
    [[ -w "$apps" ]] || apps="$HOME/Applications"

    if [[ "$action" == "uninstall" ]]; then
        echo "==> Uninstall Brisa"
        for dir in "${BRISA_APPS_DIR:-/Applications}" "$HOME/Applications"; do
            rm -rf "$dir/Brisa.app" "$dir/Brisa.app.old"
        done
        echo "==> Removed. Articles, settings and the AI key remain."
        exit 0
    fi

    if [[ -n "$source_dir" ]]; then
        app_src="$source_dir/Brisa.app"
    else
        download
        tar -xzf "$tmp/$asset" -C "$tmp"
        app_src="$tmp/Brisa.app"
    fi
    [[ -x "$app_src/Contents/MacOS/brisa" ]] || { echo "No Brisa.app in the package." >&2; exit 1; }

    echo "==> Install Brisa.app to $apps"
    mkdir -p "$apps"
    # Replace, don't merge: an old binary must not survive inside the bundle.
    rm -rf "$apps/Brisa.app.new"
    ditto "$app_src" "$apps/Brisa.app.new"
    rm -rf "$apps/Brisa.app"
    mv "$apps/Brisa.app.new" "$apps/Brisa.app"
    # From a browser the app would carry the quarantine flag and Gatekeeper
    # would block it (ad-hoc signed, not notarized).
    xattr -dr com.apple.quarantine "$apps/Brisa.app" 2>/dev/null || true
    lsregister="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
    [[ -x "$lsregister" ]] && "$lsregister" -f "$apps/Brisa.app" || true

    echo "==> Brisa $("$apps/Brisa.app/Contents/MacOS/brisa" --version | cut -d' ' -f2) installed – Launchpad / Spotlight: Brisa"
    echo "    Updates come by themselves (Settings → Automatisch aktualisieren)."
    exit 0
fi

# ================================================================ Linux

bin="$HOME/.local/bin/brisa"
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
desktop_dir="$data_home/applications"
desktop_file="$desktop_dir/brisa.desktop"
icon_root="$data_home/icons/hicolor"
sizes=(32x32 64x64 128x128 256x256 512x512)

refresh() {
    command -v update-desktop-database >/dev/null && update-desktop-database "$desktop_dir" 2>/dev/null || true
    command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -qtf "$icon_root" 2>/dev/null || true
}

if [[ "$action" == "uninstall" ]]; then
    echo "==> Uninstall Brisa"
    rm -f "$bin" "$HOME/.local/bin/.brisa.update" "$desktop_file"
    for size in "${sizes[@]}"; do rm -f "$icon_root/$size/apps/brisa.png"; done
    refresh
    echo "==> Removed. Articles, settings ($data_home/brisa) and the AI key remain."
    exit 0
fi

# Run from an extracted package: install what lies next to it.
if [[ -z "$source_dir" && -f "${BASH_SOURCE[0]:-}" ]]; then
    own_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
    [[ -x "$own_dir/brisa" ]] && source_dir="$own_dir"
fi
if [[ -z "$source_dir" ]]; then
    command -v tar >/dev/null || { echo "tar is required." >&2; exit 1; }
    download
    tar -xzf "$tmp/$asset" -C "$tmp"
    source_dir="$tmp/${asset%.tar.gz}"
fi
[[ -x "$source_dir/brisa" ]] || { echo "No brisa program in $source_dir." >&2; exit 1; }

echo "==> $bin"
mkdir -p "$(dirname "$bin")"
# Next to it first, then rename: a running Brisa keeps its old program.
install -m 755 "$source_dir/brisa" "$bin.new"
mv -f "$bin.new" "$bin"

echo "==> Icons in $icon_root"
for size in "${sizes[@]}"; do
    if [[ -f "$source_dir/icons/$size.png" ]]; then
        mkdir -p "$icon_root/$size/apps"
        install -m 644 "$source_dir/icons/$size.png" "$icon_root/$size/apps/brisa.png"
    fi
done

echo "==> $desktop_file"
mkdir -p "$desktop_dir"
cat > "$desktop_file" <<EOF
[Desktop Entry]
Type=Application
Name=Brisa
GenericName=News Reader
Comment=Security news and tech news, summarized in German
Exec="$bin"
Icon=brisa
Terminal=false
Categories=Network;News;
Keywords=news;rss;feed;security;
StartupNotify=true
StartupWMClass=brisa
EOF
refresh

echo "==> Brisa $("$bin" --version | cut -d' ' -f2) installed – app menu: Brisa"
echo "    Updates come by themselves (Settings → Automatisch aktualisieren)."
path_hint
echo "    Uninstall: curl -fsSL https://raw.githubusercontent.com/$repo/main/install.sh | bash -s -- --uninstall"
