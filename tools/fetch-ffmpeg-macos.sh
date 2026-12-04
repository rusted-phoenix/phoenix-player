#!/usr/bin/env bash
# Downloads the pinned FFmpeg build that ships inside the macOS app (cast conversion).
#
# One exact, versioned static build for Apple Silicon (GPLv3 configuration, with
# VideoToolbox and x264), checked against pinned SHA-256 sums. The result goes to
# third_party/ffmpeg/macos-arm64 (git-ignored); tools/bundle-ffmpeg-macos.sh copies it
# into "Phoenix Player.app/Contents/Resources/ffmpeg". Idempotent.
#
# To move to a newer FFmpeg, change VERSION, BASE and both sums together.
set -euo pipefail

VERSION="9.1"
BASE="https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1"
FFMPEG_SHA256="1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1"
FFPROBE_SHA256="6ef2df5f575042923a28537ab37adf936f28bf3e7b85de23a1447ed447ec1dbd"
SOURCE_URL="https://ffmpeg.org/releases/ffmpeg-$VERSION.tar.xz"

root="$(cd "$(dirname "$0")/.." && pwd)"
dest="$root/third_party/ffmpeg/macos-arm64"

if [[ "${1:-}" != "--force" && -x "$dest/ffmpeg" && -x "$dest/ffprobe" &&
      "$(cat "$dest/VERSION" 2>/dev/null)" == "$VERSION" ]]; then
  echo "FFmpeg $VERSION already in $dest"
  exit 0
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fetch() { # name sha256
  echo "Downloading $1 $VERSION ..."
  curl -fsSL --retry 3 -o "$tmp/$1.zip" "$BASE/$1.zip"
  local got
  got="$(shasum -a 256 "$tmp/$1.zip" | cut -d' ' -f1)"
  if [[ "$got" != "$2" ]]; then
    echo "$1 checksum mismatch: got $got, want $2" >&2
    exit 1
  fi
  mkdir -p "$tmp/$1"
  unzip -q "$tmp/$1.zip" -d "$tmp/$1"
  local bin
  bin="$(find "$tmp/$1" -type f -name "$1" | head -n 1)"
  [[ -n "$bin" ]] || { echo "no $1 binary in the archive" >&2; exit 1; }
  cp "$bin" "$dest/$1"
  chmod 755 "$dest/$1"
}

rm -rf "$dest"
mkdir -p "$dest"
fetch ffmpeg "$FFMPEG_SHA256"
fetch ffprobe "$FFPROBE_SHA256"
cat > "$dest/README.txt" <<TXT
FFmpeg $VERSION (static build for Apple Silicon, GPLv3 configuration), used by Phoenix
Player to convert videos for Chromecast and DLNA TVs that can't play the original file.
FFmpeg is free software licensed under the GNU GPL version 3 or later.
Source code: $SOURCE_URL
Build: $BASE
TXT
echo "$VERSION" > "$dest/VERSION"
echo "FFmpeg $VERSION ready in $dest"
