#!/usr/bin/env bash
# Builds the ffmpeg and ffprobe programs the Android app runs to convert casts (the same
# job the bundled FFmpeg does on Windows and macOS), from pinned sources, with the
# Android NDK. Runs on Linux (CI, or WSL on Windows).
#
#   ANDROID_NDK_HOME=/path/to/ndk tools/build-ffmpeg-android.sh [abi ...]
#
# ABIs default to arm64-v8a armeabi-v7a x86_64 (x86_64: the emulator). The programs land
# in the git-ignored third_party/ffmpeg/android/<abi>/ as libffmpeg.so / libffprobe.so:
# Android runs an app's programs only from its native library folder, so they are named
# like libraries and packed like them (app/android/app/build.gradle.kts).
#
# Static, trimmed build: only the formats, filters and encoders cast conversion uses.
# Encoders: the phone's MediaCodec (hardware), x264 as the fallback; zimg for HDR tone
# mapping. GPLv3 as a whole, like the desktop builds. Idempotent: an ABI whose build
# stamp matches this script's pins is skipped. To move to newer sources, change the
# version/commit and its checksum together.
set -euo pipefail

FFMPEG_VERSION="9.1"
FFMPEG_SHA256="1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433"
X264_REPO="https://code.videolan.org/videolan/x264.git"
X264_COMMIT="b35605ace3ddf7c1a5d67a2eb553f034aef41d55" # stable branch
ZIMG_REPO="https://github.com/sekrit-twc/zimg.git"
ZIMG_COMMIT="f819b14e8f39d1282400b0d9543e8ef73c1b2bbd" # release-3.0.6
# Oldest Android the programs run on (the MediaCodec calls are looked up at run time).
API=24

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/third_party/ffmpeg/android"
WORK="${PHOENIX_FFMPEG_WORK:-$HOME/.cache/phoenix-ffmpeg-android}"
NDK="${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}"
[[ -n "$NDK" && -d "$NDK/toolchains/llvm/prebuilt" ]] ||
  { echo "Set ANDROID_NDK_HOME to an Android NDK (r27 or newer)." >&2; exit 1; }
TC="$(echo "$NDK"/toolchains/llvm/prebuilt/*)"
JOBS="$(nproc)"
STAMP="ffmpeg $FFMPEG_VERSION x264 $X264_COMMIT zimg $ZIMG_COMMIT api $API $(sha256sum "$0" | cut -c1-16)"

if [[ $# -gt 0 ]]; then ABIS=("$@"); else ABIS=(arm64-v8a armeabi-v7a x86_64); fi
mkdir -p "$WORK" "$OUT"

# --- sources ----------------------------------------------------------------------
fetch_git() { # dir repo commit
  if [[ "$(git -C "$WORK/$1" rev-parse HEAD 2>/dev/null)" != "$3" ]]; then
    rm -rf "$WORK/$1"
    git init -q "$WORK/$1"
    git -C "$WORK/$1" fetch -q --depth 1 "$2" "$3"
    git -C "$WORK/$1" checkout -q FETCH_HEAD
  fi
  # The commit id pins the content.
  [[ "$(git -C "$WORK/$1" rev-parse HEAD)" == "$3" ]]
}

tarball="$WORK/ffmpeg-$FFMPEG_VERSION.tar.xz"
if [[ ! -f "$tarball" ]] || ! echo "$FFMPEG_SHA256  $tarball" | sha256sum -c --quiet - 2>/dev/null; then
  echo "Downloading FFmpeg $FFMPEG_VERSION ..."
  curl -fsSL --retry 3 -o "$tarball" "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz"
  echo "$FFMPEG_SHA256  $tarball" | sha256sum -c --quiet - ||
    { echo "FFmpeg source checksum mismatch" >&2; rm -f "$tarball"; exit 1; }
fi
fetch_git x264 "$X264_REPO" "$X264_COMMIT"
fetch_git zimg "$ZIMG_REPO" "$ZIMG_COMMIT"
if [[ ! -f "$WORK/zimg/configure" ]]; then (cd "$WORK/zimg" && ./autogen.sh >/dev/null); fi

# --- what goes in -------------------------------------------------------------------
list() { local IFS=,; echo "$*"; }
DEMUXERS=(matroska mov avi mpegts mpegps flv asf ogg mp3 aac ac3 eac3 dts truehd flac wav)
DECODERS=(h264 hevc mpeg4 mpeg1video mpeg2video msmpeg4v3 vc1 wmv3 vp8 vp9 av1
  h264_mediacodec hevc_mediacodec vp9_mediacodec av1_mediacodec
  aac aac_latm ac3 eac3 dca truehd mlp flac alac mp1 mp2 mp3 opus vorbis wmav2 wmapro
  pcm_s16le pcm_s24le pcm_s32le pcm_f32le pcm_s16be pcm_bluray pcm_dvd
  wrapped_avframe rawvideo)
ENCODERS=(aac libx264 h264_mediacodec hevc_mediacodec wrapped_avframe pcm_s16le)
MUXERS=(mpegts hls mp4 mov null)
PARSERS=(h264 hevc mpeg4video mpegvideo vc1 vp8 vp9 av1 aac aac_latm ac3 dca mlp flac
  mpegaudio opus vorbis)
BSFS=(h264_mp4toannexb hevc_mp4toannexb aac_adtstoasc extract_extradata h264_metadata
  hevc_metadata vp9_superframe_split dump_extradata)
FILTERS=(scale format zscale tonemap null anull aresample aformat copy setpts fps
  testsrc2 sine trim atrim)
PROTOCOLS=(file pipe http tcp)

# --- per ABI ------------------------------------------------------------------------
build_abi() {
  local abi="$1" triple arch cpu x264_host
  case "$abi" in
    arm64-v8a) triple=aarch64-linux-android; arch=aarch64; cpu=armv8-a; x264_host=aarch64-linux-android ;;
    armeabi-v7a) triple=armv7a-linux-androideabi; arch=arm; cpu=armv7-a; x264_host=arm-linux-androideabi ;;
    x86_64) triple=x86_64-linux-android; arch=x86_64; cpu=x86-64; x264_host=x86_64-linux-android ;;
    *) echo "Unknown ABI $abi" >&2; exit 1 ;;
  esac
  local dest="$OUT/$abi"
  if [[ "$(cat "$dest/BUILD" 2>/dev/null)" == "$STAMP" && -f "$dest/libffmpeg.so" && -f "$dest/libffprobe.so" ]]; then
    echo "$abi: up to date"
    return
  fi
  echo "$abi: building ..."
  local cc="$TC/bin/$triple$API-clang" cxx="$TC/bin/$triple$API-clang++"
  local prefix="$WORK/$abi/prefix"
  rm -rf "$WORK/$abi" && mkdir -p "$prefix"
  export AR="$TC/bin/llvm-ar" RANLIB="$TC/bin/llvm-ranlib" STRIP="$TC/bin/llvm-strip" NM="$TC/bin/llvm-nm"

  # zimg (C++; linked statically with the NDK's static libc++)
  cp -r "$WORK/zimg" "$WORK/$abi/zimg"
  (cd "$WORK/$abi/zimg" &&
    CC="$cc" CXX="$cxx" ./configure -q --host="$triple" --prefix="$prefix" \
      --disable-shared --enable-static --with-pic >/dev/null &&
    make -s -j"$JOBS" >/dev/null && make -s install >/dev/null)
  # zimg.pc names the GNU C++ library; the NDK's is libc++.
  sed -i 's/-lstdc++/-lc++_static -lc++abi/' "$prefix/lib/pkgconfig/zimg.pc"

  # x264
  cp -r "$WORK/x264" "$WORK/$abi/x264"
  local x264_asm=()
  [[ "$abi" == armeabi-v7a ]] && x264_asm=(--disable-asm) # its ARM asm wants GNU as
  (cd "$WORK/$abi/x264" &&
    CC="$cc" ./configure --host="$x264_host" --prefix="$prefix" --enable-static \
      --enable-pic --disable-cli --disable-opencl --sysroot="$TC/sysroot" \
      "${x264_asm[@]}" >/dev/null &&
    make -s -j"$JOBS" >/dev/null 2>&1 && make -s install >/dev/null)

  # FFmpeg
  mkdir -p "$WORK/$abi/ffmpeg"
  tar xf "$tarball" -C "$WORK/$abi/ffmpeg" --strip-components=1
  local asm=()
  [[ "$abi" == x86_64 ]] && asm=(--x86asmexe=nasm)
  (cd "$WORK/$abi/ffmpeg" &&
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
      --disable-everything \
      --enable-demuxer="$(list "${DEMUXERS[@]}")" \
      --enable-decoder="$(list "${DECODERS[@]}")" \
      --enable-encoder="$(list "${ENCODERS[@]}")" \
      --enable-muxer="$(list "${MUXERS[@]}")" \
      --enable-parser="$(list "${PARSERS[@]}")" \
      --enable-bsf="$(list "${BSFS[@]}")" \
      --enable-filter="$(list "${FILTERS[@]}")" \
      --enable-protocol="$(list "${PROTOCOLS[@]}")" \
      --enable-indev=lavfi \
      "${asm[@]}" >"$WORK/$abi/configure.log" 2>&1 ||
      { tail -30 "$WORK/$abi/configure.log"; tail -40 ffbuild/config.log; exit 1; }
    make -s -j"$JOBS" ffmpeg ffprobe >"$WORK/$abi/make.log" 2>&1 ||
      { grep -m20 -B2 -A5 "error" "$WORK/$abi/make.log"; exit 1; })

  mkdir -p "$dest"
  "$STRIP" -o "$dest/libffmpeg.so" "$WORK/$abi/ffmpeg/ffmpeg"
  "$STRIP" -o "$dest/libffprobe.so" "$WORK/$abi/ffmpeg/ffprobe"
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
