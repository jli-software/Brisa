#!/usr/bin/env bash
# Creates Brisa's second, post-quantum release signing key (minisign 2,
# SLH-DSA-SHA2-128s) – once, by the maintainer, never by an agent:
#
#   1. a new key pair in a fresh temporary folder (no password: CI signs
#      unattended),
#   2. the private key as the GitHub secret MINISIGN_KEY_PQ,
#   3. the public key into core/src/update.rs (PUBLIC_KEY_PQ) and install.sh
#      (public_key_pq).
#
# The first key (MINISIGN_KEY, Ed25519) stays as it is. Then: save the
# private key in the password manager, delete the folder, commit and push
# the two files (the script prints the steps). The private key is never
# printed. From the next release on, CI signs every file twice, and every
# Brisa built with the key requires both signatures.
#
# Needs cargo and gh (logged in, allowed to set secrets of the repository).
set -euo pipefail
cd "$(dirname "$0")/.."

repo="jli-software/Brisa"
code="core/src/update.rs"
placeholder="PQ_PUBLIC_KEY_NOT_SET_YET"
command -v cargo >/dev/null || { echo "cargo missing" >&2; exit 1; }
command -v gh >/dev/null || { echo "gh missing: brew install gh" >&2; exit 1; }
# Before anything is created: gh logged in and allowed to set secrets here.
if ! gh secret list --repo "$repo" >/dev/null 2>&1; then
    echo "gh cannot reach the secrets of $repo – first: gh auth login -h github.com" >&2
    exit 1
fi
if ! grep -q "$placeholder" "$code" || ! grep -q "$placeholder" install.sh; then
    echo "A post-quantum key is already set in $code / install.sh – a new one would lock out" >&2
    echo "every Brisa that knows the old one. Replace it only on purpose (edit both files by hand)." >&2
    exit 1
fi

echo "Building the signing tool …"
cargo build --quiet --release --locked -p brisa-core --example sign
sign="${CARGO_TARGET_DIR:-target}/release/examples/sign"
[ -x "$sign" ] || sign="$sign.exe"

dir="$(mktemp -d)"
chmod 700 "$dir"
# On any failure the new key is useless: remove it.
trap 'rm -rf "$dir"; echo "Failed – nothing kept, nothing changed." >&2' ERR

"$sign" keygen-pq "$dir" >/dev/null
public="$(tr -d '\r\n' < "$dir/brisa-pq.pub")"
# The scheme sits in the decoded bytes ("SL"), not in a fixed Base64 prefix.
scheme="$(printf '%s' "$public" | { base64 -d 2>/dev/null || base64 -D; } | head -c 2)"
[ "$scheme" = "SL" ] || { echo "Not an SLH-DSA key ($public) – stopping." >&2; false; }

gh secret set MINISIGN_KEY_PQ --repo "$repo" < "$dir/brisa-pq.key"

sed -i.bak "s|$placeholder|$public|" "$code" install.sh
rm -f "$code.bak" install.sh.bak
trap - ERR

echo
echo "Post-quantum public key (now in $code and install.sh):"
echo "  $public"
echo
echo "Private key: $dir/brisa-pq.key  (secret MINISIGN_KEY_PQ is set)"
echo "  1. Save the file's content in the password manager (\"Brisa minisign key SLH-DSA\")."
echo "  2. Then delete it:  rm -rf '$dir'"
echo "  3. Commit and push both files:"
echo "     git commit -m 'Set the post-quantum update key' -- $code install.sh && git push"
