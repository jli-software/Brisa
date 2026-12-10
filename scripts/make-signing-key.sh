#!/usr/bin/env bash
# Creates Brisa's release signing key (minisign, Ed25519) – once, by the
# maintainer, never by an agent:
#
#   1. a new key pair in a fresh temporary folder (no password: CI signs
#      unattended),
#   2. the private key as the GitHub secret MINISIGN_KEY,
#   3. the public key into core/src/update.rs and install.sh.
#
# Then: save the private key file in the password manager and delete the
# folder (the script prints both steps). The private key is never printed.
set -euo pipefail
cd "$(dirname "$0")/.."

repo="jli-software/Brisa"
command -v minisign >/dev/null || { echo "minisign missing: brew install minisign / apt install minisign" >&2; exit 1; }
command -v gh >/dev/null || { echo "gh missing: brew install gh" >&2; exit 1; }
# Before anything is created: gh logged in and allowed to set secrets here.
if ! gh secret list --repo "$repo" >/dev/null 2>&1; then
    echo "gh cannot reach the secrets of $repo – first: gh auth login -h github.com" >&2
    exit 1
fi
if ! grep -q 'RWQ_PUBLIC_KEY_NOT_SET_YET' core/src/update.rs install.sh; then
    echo "A public key is already set in core/src/update.rs – a new key would lock out every installed Brisa." >&2
    echo "Replace it only on purpose (edit both files by hand)." >&2
    exit 1
fi

dir="$(mktemp -d)"
chmod 700 "$dir"
# On any failure the new key is useless: remove it.
trap 'rm -rf "$dir"; echo "Failed – nothing kept, nothing changed." >&2' ERR
# Ed25519 (-E; minisign 2.x defaults to SLH-DSA): CI signs with Ubuntu's
# minisign 0.11 and install.sh may verify with OpenSSL – both Ed25519 only.
help="$(minisign -h 2>&1 || true)"   # -h exits with 2
if [[ "$help" == *$'\n-E '* ]]; then
    minisign -G -E -W -p "$dir/brisa.pub" -s "$dir/brisa.key" >/dev/null
else
    minisign -G -W -p "$dir/brisa.pub" -s "$dir/brisa.key" >/dev/null
fi
public="$(sed -n 2p "$dir/brisa.pub")"
case "$public" in
    RW*) ;;
    *) echo "Not an Ed25519 key ($public) – stopping." >&2; false ;;
esac

gh secret set MINISIGN_KEY --repo "$repo" < "$dir/brisa.key"

sed -i.bak "s|RWQ_PUBLIC_KEY_NOT_SET_YET|$public|" core/src/update.rs install.sh
rm -f core/src/update.rs.bak install.sh.bak
trap - ERR

echo
echo "Public key (now in core/src/update.rs and install.sh):"
echo "  $public"
echo
echo "Private key: $dir/brisa.key  (secret MINISIGN_KEY is set)"
echo "  1. Save the file's content in the password manager (\"Brisa minisign key\")."
echo "  2. Then delete it:  rm -rf '$dir'"
