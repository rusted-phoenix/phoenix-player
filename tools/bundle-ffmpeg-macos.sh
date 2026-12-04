#!/usr/bin/env bash
# Puts the fetched FFmpeg (tools/fetch-ffmpeg-macos.sh) into a built macOS app as
# Contents/Resources/ffmpeg and signs it so the sandboxed app may run it:
# each program gets the sandbox + inherit entitlements (it runs inside the app's
# sandbox), then the app is signed again (ad-hoc, keeping its entitlements).
#
# Usage: tools/bundle-ffmpeg-macos.sh "app/build/macos/Build/Products/Release/Phoenix Player.app"
set -euo pipefail

app="${1:?path to the .app}"
root="$(cd "$(dirname "$0")/.." && pwd)"
src="$root/third_party/ffmpeg/macos-arm64"
entitlements="$root/app/macos/Runner/FfmpegHelper.entitlements"

[[ -x "$src/ffmpeg" && -x "$src/ffprobe" ]] || {
  echo "No FFmpeg in $src; run tools/fetch-ffmpeg-macos.sh first" >&2
  exit 1
}
[[ -d "$app/Contents" ]] || { echo "Not an app bundle: $app" >&2; exit 1; }
# Check the programs run before signing them: once they carry the inherit entitlement,
# macOS stops them (SIGTRAP) unless the sandboxed app itself starts them.
"$src/ffmpeg" -hide_banner -version | head -n 1

dest="$app/Contents/Resources/ffmpeg"
rm -rf "$dest"
mkdir -p "$dest"
cp "$src/ffmpeg" "$src/ffprobe" "$src/README.txt" "$dest/"
for bin in ffmpeg ffprobe; do
  codesign --force --sign - --entitlements "$entitlements" "$dest/$bin"
done
codesign --force --sign - --preserve-metadata=entitlements,requirements,flags "$app"
codesign --verify --strict --verbose=2 "$app"
codesign --display --entitlements - "$dest/ffmpeg"
