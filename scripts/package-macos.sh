#!/usr/bin/env bash
# Builds the Mac app from target/release/brisa and packs it:
#
#   dist/Brisa.app                    the app (ad-hoc signed, not notarized)
#   dist/brisa-macos-<arch>.tar.gz    for install.sh and Brisa's updater
#   dist/brisa-macos-<arch>.dmg       to drag into Applications
#
#   ./scripts/package-macos.sh [--no-dmg]
#
# Before: cargo build --release -p brisa
set -euo pipefail
cd "$(dirname "$0")/.."

version="$(./scripts/version.sh)"
short="${version%%-*}"
arch="$(uname -m)"
[[ "$arch" == "x86_64" ]] || arch="arm64"
binary="target/release/brisa"
[[ -x "$binary" ]] || { echo "$binary missing – first: cargo build --release -p brisa" >&2; exit 1; }

app="dist/Brisa.app"
rm -rf "$app" "dist/brisa-macos-$arch.tar.gz" "dist/brisa-macos-$arch.dmg"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$binary" "$app/Contents/MacOS/brisa"
install -m 644 packaging/icons/brisa.icns "$app/Contents/Resources/brisa.icns"
sed -e "s/@VERSION@/$version/g" -e "s/@SHORT_VERSION@/$short/g" \
    packaging/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" >/dev/null

# Ad-hoc signature over the whole app: Apple Silicon starts nothing
# unsigned, and the signature must cover Info.plist and icon.
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"

# The tarball holds Brisa.app itself (the updater swaps the whole app).
COPYFILE_DISABLE=1 tar --no-mac-metadata -czf "dist/brisa-macos-$arch.tar.gz" -C dist Brisa.app
echo "==> dist/brisa-macos-$arch.tar.gz"

if [[ "${1:-}" != "--no-dmg" ]]; then
    stage="$(mktemp -d)"
    trap 'rm -rf "$stage"' EXIT
    cp -R "$app" "$stage/"
    ln -s /Applications "$stage/Applications"
    hdiutil create -quiet -volname "Brisa $version" -srcfolder "$stage" -ov \
        -format UDZO "dist/brisa-macos-$arch.dmg"
    echo "==> dist/brisa-macos-$arch.dmg"
fi
