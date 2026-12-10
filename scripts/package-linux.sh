#!/usr/bin/env bash
# Builds the Linux package from target/release/brisa, as attached to a
# release and installed by install.sh and Brisa's updater:
#
#   dist/brisa-linux-<arch>.tar.gz
#     brisa-linux-<arch>/
#       brisa          the binary
#       install.sh     the same installer as in the repository
#       icons/<n>.png  32 … 512 px
#       LICENSE  THIRD-PARTY-LICENSES.md  README.md
#
# Before: cargo build --release -p brisa
set -euo pipefail
cd "$(dirname "$0")/.."

arch="$(uname -m)"
[[ "$arch" == "arm64" ]] && arch="aarch64"
name="brisa-linux-$arch"
binary="target/release/brisa"
[[ -x "$binary" ]] || { echo "$binary missing – first: cargo build --release -p brisa" >&2; exit 1; }

stage="dist/$name"
rm -rf "$stage" "dist/$name.tar.gz"
mkdir -p "$stage/icons"
install -m 755 "$binary" "$stage/brisa"
install -m 755 install.sh "$stage/install.sh"
install -m 644 LICENSE THIRD-PARTY-LICENSES.md README.md "$stage/"
for size in 32x32 64x64 128x128 256x256 512x512; do
    install -m 644 "packaging/icons/$size.png" "$stage/icons/$size.png"
done
tar -czf "dist/$name.tar.gz" -C dist "$name"
rm -rf "$stage"
echo "==> dist/$name.tar.gz"
