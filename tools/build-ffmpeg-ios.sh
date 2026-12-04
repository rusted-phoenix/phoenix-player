#!/usr/bin/env bash
# Builds the in-app FFmpeg the iOS app converts casts with (the job the bundled FFmpeg
# programs do on the other platforms): iOS apps can't start programs, so the ffmpeg and
# ffprobe tools are linked into the app's Rust library and called as functions
# (crates/phoenix-fftools). From pinned sources (tools/ffmpeg-common.sh), with Xcode, on
# macOS (CI, or a Mac).
#
#   tools/build-ffmpeg-ios.sh
#
# Output: the git-ignored third_party/ffmpeg/ios/aarch64-apple-ios/ (iPhone, arm64):
# libphoenix_fftools.a, the FFmpeg libraries, zimg and link.txt, which
# crates/phoenix-fftools/build.rs and app/rust_builder/ios/phoenix_bridge.podspec read.
# The Simulator gets none: casts there send the original file only.
#
# Encoder: VideoToolbox (every iPhone has it); zimg for HDR tone mapping. No x264:
# conversions need the hardware encoder. Idempotent: skipped when the build stamp matches.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=tools/ffmpeg-common.sh
source "$ROOT/tools/ffmpeg-common.sh"

TARGET=aarch64-apple-ios
# Oldest iOS the app runs on (IPHONEOS_DEPLOYMENT_TARGET in app/ios/Runner.xcodeproj).
MIN_IOS=15.0
OUT="$ROOT/third_party/ffmpeg/ios/$TARGET"
WORK="${PHOENIX_FFMPEG_WORK:-$HOME/.cache/phoenix-ffmpeg-ios}"
STAMP="ffmpeg $FFMPEG_VERSION zimg $ZIMG_COMMIT ios $MIN_IOS $(scripts_hash "$0")"
if [[ "$(cat "$OUT/BUILD" 2>/dev/null)" == "$STAMP" && -f "$OUT/libphoenix_fftools.a" ]]; then
  echo "$TARGET: up to date"
  exit 0
fi
mkdir -p "$WORK"
fetch_sources

SDK="$(xcrun -sdk iphoneos --show-sdk-path)"
CC="$(xcrun -sdk iphoneos -f clang)"
CXX="$(xcrun -sdk iphoneos -f clang++)"
FLAGS="-arch arm64 -isysroot $SDK -miphoneos-version-min=$MIN_IOS"
export AR="$(xcrun -sdk iphoneos -f ar)" RANLIB="$(xcrun -sdk iphoneos -f ranlib)"
export NM="$(xcrun -sdk iphoneos -f nm)"
JOBS="$(cpus)"
build="$WORK/$TARGET"
prefix="$build/prefix"
rm -rf "$build" && mkdir -p "$prefix"
echo "$TARGET: building ..."

# zimg (C++)
cp -r "$WORK/zimg" "$build/zimg"
(cd "$build/zimg" &&
  CC="$CC $FLAGS" CXX="$CXX $FLAGS" ./configure -q --host=aarch64-apple-darwin \
    --prefix="$prefix" --disable-shared --enable-static --with-pic >/dev/null &&
  make -s -j"$JOBS" >/dev/null && make -s install >/dev/null)
# zimg.pc may name the GNU C++ library; Apple's is libc++.
sed -i.orig 's/-lstdc++/-lc++/' "$prefix/lib/pkgconfig/zimg.pc"
grep -q -- '-lc++' "$prefix/lib/pkgconfig/zimg.pc" ||
  sed -i.orig 's/^Libs.private:/Libs.private: -lc++/' "$prefix/lib/pkgconfig/zimg.pc"

# FFmpeg
mkdir -p "$build/ffmpeg"
tar xf "$tarball" -C "$build/ffmpeg" --strip-components=1
cd "$build/ffmpeg"
patch_fftools
# shellcheck disable=SC2046
PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig" ./configure \
  --prefix="$prefix" --enable-cross-compile --target-os=darwin --arch=aarch64 \
  --sysroot="$SDK" --cc="$CC" --cxx="$CXX" --ar="$AR" --nm="$NM" --ranlib="$RANLIB" \
  --pkg-config=pkg-config --pkg-config-flags=--static \
  --extra-cflags="$FLAGS -O2 -I$prefix/include" --extra-cxxflags="$FLAGS" \
  --extra-ldflags="$FLAGS -L$prefix/lib" \
  --enable-static --disable-shared --enable-pic \
  --disable-doc --disable-debug --disable-ffplay --enable-ffmpeg --enable-ffprobe \
  --disable-autodetect --enable-zlib --enable-videotoolbox --enable-libzimg \
  $(component_args "" "h264_videotoolbox hevc_videotoolbox") \
  >"$build/configure.log" 2>&1 ||
  { tail -30 "$build/configure.log"; tail -40 ffbuild/config.log; exit 1; }

pack_fftools "$OUT" apple "$(echo static=zimg; system_link_lines)"
cp "$prefix/lib/libzimg.a" "$OUT/"
cd "$ROOT"
cat >"$OUT/README.txt" <<EOF
FFmpeg $FFMPEG_VERSION (libraries, and the ffmpeg/ffprobe tools as functions) for iOS
arm64, used by Phoenix Player to convert videos for cast devices. Built from source by
tools/build-ffmpeg-ios.sh with zimg ($ZIMG_COMMIT). Licensed LGPL 2.1 or later;
sources: https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz, $ZIMG_REPO.
EOF
echo "$STAMP" >"$OUT/BUILD"
du -h "$OUT"/*.a
cat "$OUT/link.txt"
