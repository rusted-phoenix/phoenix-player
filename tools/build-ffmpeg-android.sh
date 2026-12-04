#!/usr/bin/env bash
# Builds the ffmpeg and ffprobe programs the Android app runs to convert casts (the same
# job the bundled FFmpeg does on Windows and macOS), from pinned sources, with the
# Android NDK. Runs on Linux (CI, or WSL on Windows).
#
#   ANDROID_NDK_HOME=/path/to/ndk tools/build-ffmpeg-android.sh [--in-app] [abi ...]
#
# ABIs default to arm64-v8a armeabi-v7a x86_64 (x86_64: the emulator). The programs land
# in the git-ignored third_party/ffmpeg/android/<abi>/ as libffmpeg.so / libffprobe.so:
# Android runs an app's programs only from its native library folder, so they are named
# like libraries and packed like them (app/android/app/build.gradle.kts).
#
# --in-app (testing only): builds instead the in-app FFmpeg that iOS uses (the tools
# linked into the app as functions, see tools/build-ffmpeg-ios.sh) into
# third_party/ffmpeg/android-inapp/<abi>/, so that code path can be tested on an Android
# device or emulator: build the Rust code with PHOENIX_FFTOOLS_DIR set to that folder.
#
# Static, trimmed build: only the formats, filters and encoders cast conversion uses
# (tools/ffmpeg-common.sh). Encoders: the phone's MediaCodec (hardware), x264 as the
# fallback; zimg for HDR tone mapping. GPLv3 as a whole, like the desktop builds.
# Idempotent: an ABI whose build stamp matches the scripts and pins is skipped.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=tools/ffmpeg-common.sh
source "$ROOT/tools/ffmpeg-common.sh"

IN_APP=0
if [[ "${1:-}" == --in-app ]]; then IN_APP=1; shift; fi
# Oldest Android the programs run on (the MediaCodec calls are looked up at run time).
API=24

OUT="$ROOT/third_party/ffmpeg/android"
[[ $IN_APP == 1 ]] && OUT="$ROOT/third_party/ffmpeg/android-inapp"
WORK="${PHOENIX_FFMPEG_WORK:-$HOME/.cache/phoenix-ffmpeg-android}"
NDK="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}"
[[ -n "$NDK" && -d "$NDK/toolchains/llvm/prebuilt" ]] ||
  { echo "Set ANDROID_NDK_HOME to an Android NDK (r27 or newer)." >&2; exit 1; }
TC="$(echo "$NDK"/toolchains/llvm/prebuilt/*)"
JOBS="$(cpus)"
STAMP="ffmpeg $FFMPEG_VERSION x264 $X264_COMMIT zimg $ZIMG_COMMIT api $API in-app $IN_APP $(scripts_hash "$0")"

if [[ $# -gt 0 ]]; then ABIS=("$@"); else ABIS=(arm64-v8a armeabi-v7a x86_64); fi
mkdir -p "$WORK" "$OUT"
fetch_sources x264

# --- per ABI ------------------------------------------------------------------------
build_abi() {
  local abi="$1" triple arch cpu x264_host
  case "$abi" in
    arm64-v8a) triple=aarch64-linux-android; arch=aarch64; cpu=armv8-a; x264_host=aarch64-linux-android ;;
    armeabi-v7a) triple=armv7a-linux-androideabi; arch=arm; cpu=armv7-a; x264_host=arm-linux-androideabi ;;
    x86_64) triple=x86_64-linux-android; arch=x86_64; cpu=x86-64; x264_host=x86_64-linux-android ;;
    *) echo "Unknown ABI $abi" >&2; exit 1 ;;
  esac
  local dest="$OUT/$abi" built="$OUT/$abi/libffmpeg.so"
  [[ $IN_APP == 1 ]] && built="$dest/libphoenix_fftools.a"
  if [[ "$(cat "$dest/BUILD" 2>/dev/null)" == "$STAMP" && -f "$built" ]]; then
    echo "$abi: up to date"
    return
  fi
  echo "$abi: building ..."
  local cc="$TC/bin/$triple$API-clang" cxx="$TC/bin/$triple$API-clang++"
  local build="$WORK/$abi"
  [[ $IN_APP == 1 ]] && build="$WORK/$abi-inapp"
  local prefix="$build/prefix"
  rm -rf "$build" && mkdir -p "$prefix"
  export AR="$TC/bin/llvm-ar" RANLIB="$TC/bin/llvm-ranlib" STRIP="$TC/bin/llvm-strip" NM="$TC/bin/llvm-nm"

  # zimg (C++; linked statically with the NDK's static libc++)
  cp -r "$WORK/zimg" "$build/zimg"
  (cd "$build/zimg" &&
    CC="$cc" CXX="$cxx" ./configure -q --host="$triple" --prefix="$prefix" \
      --disable-shared --enable-static --with-pic >/dev/null &&
    make -s -j"$JOBS" >/dev/null && make -s install >/dev/null)
  # zimg.pc names the GNU C++ library; the NDK's is libc++.
  sed -i 's/-lstdc++/-lc++_static -lc++abi/' "$prefix/lib/pkgconfig/zimg.pc"

  # x264
  cp -r "$WORK/x264" "$build/x264"
  local x264_asm=()
  [[ "$abi" == armeabi-v7a ]] && x264_asm=(--disable-asm) # its ARM asm wants GNU as
  (cd "$build/x264" &&
    CC="$cc" ./configure --host="$x264_host" --prefix="$prefix" --enable-static \
      --enable-pic --disable-cli --disable-opencl --sysroot="$TC/sysroot" \
      "${x264_asm[@]}" >/dev/null &&
    make -s -j"$JOBS" >/dev/null 2>&1 && make -s install >/dev/null)

  # FFmpeg
  mkdir -p "$build/ffmpeg"
  tar xf "$tarball" -C "$build/ffmpeg" --strip-components=1
  local asm=()
  [[ "$abi" == x86_64 ]] && asm=(--x86asmexe=nasm)
  cd "$build/ffmpeg"
  [[ $IN_APP == 1 ]] && patch_fftools
  # shellcheck disable=SC2046
  PKG_CONFIG_LIBDIR="$prefix/lib/pkgconfig" ./configure \
    --prefix="$prefix" --target-os=android --arch="$arch" --cpu="$cpu" \
    --enable-cross-compile --sysroot="$TC/sysroot" \
    --cc="$cc" --cxx="$cxx" --ld="$cxx" --ar="$AR" --nm="$NM" --ranlib="$RANLIB" \
    --strip="$STRIP" --pkg-config=pkg-config --pkg-config-flags=--static \
    --extra-cflags="-O2 -I$prefix/include" \
    --extra-ldflags="-L$prefix/lib -static-libstdc++" \
    --enable-gpl --enable-version3 --enable-static --disable-shared --enable-pic \
    --disable-doc --disable-debug --disable-ffplay --enable-ffmpeg --enable-ffprobe \
    --disable-autodetect --enable-zlib --enable-mediacodec --enable-jni \
    --enable-libx264 --enable-libzimg \
    $(component_args "h264_mediacodec hevc_mediacodec vp9_mediacodec av1_mediacodec" \
      "libx264 h264_mediacodec hevc_mediacodec") \
    "${asm[@]}" >"$build/configure.log" 2>&1 ||
    { tail -30 "$build/configure.log"; tail -40 ffbuild/config.log; exit 1; }

  if [[ $IN_APP == 1 ]]; then
    export LD_RELOCATABLE="$TC/bin/ld.lld" OBJCOPY="$TC/bin/llvm-objcopy"
    cp "$prefix/lib/libzimg.a" "$prefix/lib/libx264.a" "$build/"
    pack_fftools "$dest" elf "$(printf 'static=x264\nstatic=zimg\n'; system_link_lines)"
    cp "$build/libzimg.a" "$build/libx264.a" "$dest/"
    echo "$STAMP" >"$dest/BUILD"
    du -h "$dest"/*.a
    cd "$ROOT"
    return
  fi

  make -s -j"$JOBS" ffmpeg ffprobe >"$build/make.log" 2>&1 ||
    { grep -m20 -B2 -A5 "error" "$build/make.log"; exit 1; }
  mkdir -p "$dest"
  "$STRIP" -o "$dest/libffmpeg.so" ffmpeg
  "$STRIP" -o "$dest/libffprobe.so" ffprobe
  cd "$ROOT"
  cat >"$dest/README.txt" <<EOF
FFmpeg $FFMPEG_VERSION (ffmpeg and ffprobe programs, $abi), used by Phoenix Player to
convert videos for cast devices. Built from source by tools/build-ffmpeg-android.sh with
x264 ($X264_COMMIT) and zimg ($ZIMG_COMMIT). The build as a whole is licensed GPLv3;
sources: https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz,
$X264_REPO, $ZIMG_REPO.
EOF
  echo "$STAMP" >"$dest/BUILD"
  du -h "$dest"/*.so
}

for abi in "${ABIS[@]}"; do build_abi "$abi"; done
