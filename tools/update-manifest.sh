#!/usr/bin/env bash
# Writes the in-app update files for a release into its upload folder:
#   phoenix-update.json      version + size + SHA-256 of every release file
#   phoenix-update.json.sig  base64 Ed25519 signature of phoenix-update.json
#   appcast.xml              Sparkle feed (macOS) with the .dmg's EdDSA signature
#
# The app installs an update only when phoenix-update.json is signed with the key
# built into it (UPDATE_PUBLIC_KEY in crates/phoenix-update, SUPublicEDKey on macOS).
#
# Usage: UPDATE_SIGNING_KEY="$(cat key.pem)" \
#          bash tools/update-manifest.sh <dist-dir> <version> <build-number> [release-notes.md]
# GITHUB_REPOSITORY (owner/name) picks the download addresses; default is this repo.
set -euo pipefail

fail() { echo "::error::$1" >&2; exit 1; }

dist=${1:?dist folder}
version=${2:?version}
build=${3:?build number}
notes=${4:-}
repo=${GITHUB_REPOSITORY:-rusted-phoenix/phoenix-player}

[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "version must be MAJOR.MINOR.PATCH, got '$version'"
[[ "$build" =~ ^[0-9]+$ ]] || fail "build number must be digits, got '$build'"
[[ -n "${UPDATE_SIGNING_KEY:-}" ]] || fail "UPDATE_SIGNING_KEY is not set (tools/new-update-key.ps1)"

manifest="$dist/phoenix-update.json"
signature="$dist/phoenix-update.json.sig"
appcast="$dist/appcast.xml"
dmg_name="Phoenix-macos-arm64.dmg"

for required in Phoenix-windows-x64-setup.exe Phoenix-android-arm64-v8a.apk \
  Phoenix-android-armeabi-v7a.apk "$dmg_name"; do
  [[ -f "$dist/$required" ]] || fail "$required is missing from $dist"
done

key_file=$(mktemp)
trap 'rm -f "$key_file" "$key_file.sig"' EXIT
printf '%s\n' "$UPDATE_SIGNING_KEY" >"$key_file"

# Raw 64-byte Ed25519 signature of a file, base64 on one line (Sparkle's edSignature).
sign() {
  openssl pkeyutl -sign -rawin -inkey "$key_file" -in "$1" -out "$key_file.sig"
  base64 <"$key_file.sig" | tr -d '\n'
}

file_size() { wc -c <"$1" | tr -d ' '; }

# --- phoenix-update.json --------------------------------------------------------
entries=()
for path in "$dist"/*; do
  name=$(basename "$path")
  case "$name" in
    phoenix-update.json | phoenix-update.json.sig | appcast.xml | SHA256SUMS.txt) continue ;;
  esac
  [[ -f "$path" ]] || continue
  [[ "$name" =~ ^[A-Za-z0-9._-]+$ ]] || fail "unexpected file name '$name'"
  sha=$(sha256sum <"$path" | cut -d' ' -f1)
  entries+=("    \"$name\": { \"size\": $(file_size "$path"), \"sha256\": \"$sha\" }")
done
{
  printf '{\n  "version": "%s",\n  "files": {\n' "$version"
  for i in "${!entries[@]}"; do
    sep=","
    (( i == ${#entries[@]} - 1 )) && sep=""
    printf '%s%s\n' "${entries[$i]}" "$sep"
  done
  printf '  }\n}\n'
} >"$manifest"
sign "$manifest" >"$signature"
echo >>"$signature"

# --- appcast.xml ----------------------------------------------------------------
dmg="$dist/$dmg_name"
dmg_sig=$(sign "$dmg")
pub_date=$(LC_ALL=C date -u '+%a, %d %b %Y %H:%M:%S +0000')
release_url="https://github.com/$repo/releases/tag/v$version"
dmg_url="https://github.com/$repo/releases/download/v$version/$dmg_name"
description=""
if [[ -n "$notes" && -f "$notes" ]]; then
  # CDATA can't hold "]]>": split it across two sections.
  body=$(sed 's/]]>/]]]]><![CDATA[>/g' "$notes")
  description="      <description sparkle:format=\"markdown\"><![CDATA[$body]]></description>"
fi
{
  cat <<EOF
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>Phoenix Player</title>
    <link>https://github.com/$repo/releases</link>
    <item>
      <title>Phoenix Player $version</title>
      <link>$release_url</link>
      <sparkle:version>$build</sparkle:version>
      <sparkle:shortVersionString>$version</sparkle:shortVersionString>
      <pubDate>$pub_date</pubDate>
EOF
  [[ -n "$description" ]] && printf '%s\n' "$description"
  cat <<EOF
      <enclosure url="$dmg_url" sparkle:edSignature="$dmg_sig" length="$(file_size "$dmg")" type="application/octet-stream"/>
    </item>
  </channel>
</rss>
EOF
} >"$appcast"

echo "Wrote $manifest, $signature and $appcast for $version (build $build)."
