#!/usr/bin/env bash
# Creates the key that signs Brisa's Android app – once, by the maintainer,
# never by an agent:
#
#   1. a new key (RSA 4096, 100 years) in a fresh temporary folder, with a
#      random password,
#   2. key and password as the GitHub secrets ANDROID_KEYSTORE (Base64) and
#      ANDROID_KEYSTORE_PASSWORD,
#   3. the fingerprint of its certificate into android/signing-certificate.txt
#      (the release job checks every APK against it) and README.md.
#
# Then: save the file and the password in the password manager, delete the
# folder, commit and push the two files (the script prints the steps).
# Neither is ever printed.
#
# Android updates an app only if the same key signed it. If the key is
# lost, every installed Brisa has to be removed, with its data, before a
# new one can be installed.
#
# Needs a JDK (keytool) and gh (logged in, allowed to set secrets of the
# repository).
set -euo pipefail
cd "$(dirname "$0")/.."

repo="jli-software/Brisa"
pinned="android/signing-certificate.txt"
placeholder="ANDROID_CERTIFICATE_NOT_SET_YET"

keytool=""
for candidate in "${JAVA_HOME:-}/bin/keytool" \
    /opt/homebrew/opt/openjdk@21/bin/keytool "$(command -v keytool || true)"; do
    # macOS has a keytool that only says that Java is missing.
    if [ -x "$candidate" ] && "$candidate" -help >/dev/null 2>&1; then
        keytool="$candidate"
        break
    fi
done
[ -n "$keytool" ] || { echo "keytool missing: install a JDK (brew install openjdk@21)" >&2; exit 1; }
command -v gh >/dev/null || { echo "gh missing: brew install gh" >&2; exit 1; }
# Before anything is created: gh logged in and allowed to set secrets here.
if ! secrets="$(gh secret list --repo "$repo" 2>/dev/null)"; then
    echo "gh cannot reach the secrets of $repo – first: gh auth login -h github.com" >&2
    exit 1
fi
if ! grep -q "$placeholder" "$pinned" || ! grep -q "$placeholder" README.md \
    || grep -q '^ANDROID_KEYSTORE' <<<"$secrets"; then
    echo "There is an Android key already ($pinned, README.md or the secrets of $repo)." >&2
    echo "A new one would lock out every installed Brisa." >&2
    exit 1
fi

dir="$(mktemp -d)"
chmod 700 "$dir"
# On any failure the new key is useless: remove it, and what is set of it.
trap 'rm -rf "$dir"
    gh secret delete ANDROID_KEYSTORE --repo "$repo" >/dev/null 2>&1 || true
    gh secret delete ANDROID_KEYSTORE_PASSWORD --repo "$repo" >/dev/null 2>&1 || true
    echo "Failed – nothing kept, nothing changed." >&2' ERR
umask 077

# From a file, never as an argument: others could read that.
password="$(head -c 4096 /dev/urandom | LC_ALL=C tr -dc 'A-Za-z0-9')"
[ "${#password}" -ge 40 ]
printf '%s' "${password:0:40}" > "$dir/password.txt"
unset password
"$keytool" -genkeypair -keystore "$dir/brisa-android.p12" -storetype PKCS12 \
    -storepass:file "$dir/password.txt" -alias brisa \
    -keyalg RSA -keysize 4096 -sigalg SHA256withRSA -validity 36500 \
    -dname "CN=Brisa" >/dev/null 2>&1
fingerprint="$("$keytool" -list -v -keystore "$dir/brisa-android.p12" \
    -storepass:file "$dir/password.txt" -alias brisa 2>/dev/null \
    | sed -n 's/^[[:space:]]*SHA256: *//p' | head -n 1)"
[[ "$fingerprint" =~ ^([0-9A-F]{2}:){31}[0-9A-F]{2}$ ]]

base64 < "$dir/brisa-android.p12" | tr -d '\n' | gh secret set ANDROID_KEYSTORE --repo "$repo"
gh secret set ANDROID_KEYSTORE_PASSWORD --repo "$repo" < "$dir/password.txt"

sed -i.bak "s|$placeholder|$fingerprint|" "$pinned" README.md
rm -f "$pinned.bak" README.md.bak
trap - ERR

echo
echo "Fingerprint of the certificate (now in $pinned and README.md):"
echo "  $fingerprint"
echo
echo "Key:      $dir/brisa-android.p12"
echo "Password: $dir/password.txt"
echo "  (the secrets ANDROID_KEYSTORE and ANDROID_KEYSTORE_PASSWORD are set)"
echo "  1. Save both in the password manager (\"Brisa Android signing key\"): the file as an"
echo "     attachment, the content of password.txt as the password."
echo "  2. Then delete them:  rm -rf '$dir'"
echo "  3. Commit and push both files:"
echo "     git commit -m 'Set the certificate of the Android app' -- $pinned README.md && git push"
echo "  4. Add the APK to the release that is out already: GitHub → Actions → the run of the"
echo "     latest tag → job \"release\" → re-run."
