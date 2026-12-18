# Shared by tools/build-ffmpeg-android.sh and tools/build-ffmpeg-ios.sh (sourced, not run):
# the pinned sources, what goes into the trimmed FFmpeg build, and the steps that turn the
# ffmpeg/ffprobe command-line tools into functions the app can call (iOS can't start
# programs; see crates/phoenix-fftools). To move to newer sources, change the
# version/commit and its checksum together.

FFMPEG_VERSION="9.1"
FFMPEG_SHA256="1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433"
X264_REPO="https://code.videolan.org/videolan/x264.git"
X264_COMMIT="b35605ace3ddf7c1a5d67a2eb553f034aef41d55" # stable branch
ZIMG_REPO="https://github.com/sekrit-twc/zimg.git"
ZIMG_COMMIT="f819b14e8f39d1282400b0d9543e8ef73c1b2bbd" # release-3.0.6

COMMON_SCRIPT="${BASH_SOURCE[0]}"

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
cpus() { nproc 2>/dev/null || sysctl -n hw.ncpu; }
# Hash of the build scripts: a changed script rebuilds.
scripts_hash() { cat "$COMMON_SCRIPT" "$@" | sha256 | cut -c1-16; }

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

fetch_sources() { # [x264]
  tarball="$WORK/ffmpeg-$FFMPEG_VERSION.tar.xz"
  if [[ ! -f "$tarball" ]] || ! echo "$FFMPEG_SHA256  $tarball" | sha256 -c --quiet - 2>/dev/null; then
    echo "Downloading FFmpeg $FFMPEG_VERSION ..."
    curl -fsSL --retry 3 -o "$tarball" "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz"
    echo "$FFMPEG_SHA256  $tarball" | sha256 -c --quiet - ||
      { echo "FFmpeg source checksum mismatch" >&2; rm -f "$tarball"; exit 1; }
  fi
  [[ "${1:-}" == x264 ]] && fetch_git x264 "$X264_REPO" "$X264_COMMIT"
  fetch_git zimg "$ZIMG_REPO" "$ZIMG_COMMIT"
  if [[ ! -f "$WORK/zimg/configure" ]]; then (cd "$WORK/zimg" && ./autogen.sh >/dev/null); fi
}

# --- what goes in -------------------------------------------------------------------
list() { local IFS=,; echo "$*"; }
DEMUXERS=(matroska mov avi mpegts mpegps flv asf ogg mp3 aac ac3 eac3 dts truehd flac wav)
DECODERS=(h264 hevc mpeg4 mpeg1video mpeg2video msmpeg4v3 vc1 wmv3 vp8 vp9 av1
  aac aac_latm ac3 eac3 dca truehd mlp flac alac mp1 mp2 mp3 opus vorbis wmav2 wmapro
  pcm_s16le pcm_s24le pcm_s32le pcm_f32le pcm_s16be pcm_bluray pcm_dvd
  wrapped_avframe rawvideo)
ENCODERS=(aac wrapped_avframe pcm_s16le)
# pcm_s16le: `-f s16le`, raw PCM for subtitle sync (crates/phoenix-transcode/src/speech.rs).
MUXERS=(mpegts hls mp4 mov null pcm_s16le)
PARSERS=(h264 hevc mpeg4video mpegvideo vc1 vp8 vp9 av1 aac aac_latm ac3 dca mlp flac
  mpegaudio opus vorbis)
BSFS=(h264_mp4toannexb hevc_mp4toannexb aac_adtstoasc extract_extradata h264_metadata
  hevc_metadata vp9_superframe_split dump_extradata noise)
# The second line: speech for subtitle sync. A test checks that every filter, format
# and bitstream filter the app's commands use is listed here (trimmed_build.rs).
FILTERS=(scale format zscale tonemap null anull aresample aformat copy setpts fps
  testsrc2 sine trim atrim asetnsamples asplit pan amerge highpass lowpass)
PROTOCOLS=(file pipe http tcp)

# configure arguments for the component lists above (plus extra decoders/encoders).
component_args() { # "extra decoders" "extra encoders"
  local decoders=("${DECODERS[@]}") encoders=("${ENCODERS[@]}")
  # shellcheck disable=SC2206
  decoders+=($1); encoders+=($2)
  echo --disable-everything \
    --enable-demuxer="$(list "${DEMUXERS[@]}")" \
    --enable-decoder="$(list "${decoders[@]}")" \
    --enable-encoder="$(list "${encoders[@]}")" \
    --enable-muxer="$(list "${MUXERS[@]}")" \
    --enable-parser="$(list "${PARSERS[@]}")" \
    --enable-bsf="$(list "${BSFS[@]}")" \
    --enable-filter="$(list "${FILTERS[@]}")" \
    --enable-protocol="$(list "${PROTOCOLS[@]}")" \
    --enable-indev=lavfi
}

# --- the tools as functions -----------------------------------------------------------
# Renames each tool's main and adds what running ffmpeg again in the same process needs:
# a reset of its globals (cleanup frees them but leaves counts and option values) and a
# cancel that works like Ctrl+C. Run in an unpacked FFmpeg source tree, before building.
patch_fftools() {
  sed -i.orig 's/^int main(int argc, char \*\*argv)$/int phoenix_ffmpeg_main(int argc, char **argv); int phoenix_ffmpeg_main(int argc, char **argv)/' fftools/ffmpeg.c
  sed -i.orig 's/^int main(int argc, char \*\*argv)$/int phoenix_ffprobe_main(int argc, char **argv); int phoenix_ffprobe_main(int argc, char **argv)/' fftools/ffprobe.c
  grep -q "^int phoenix_ffmpeg_main(.*); int" fftools/ffmpeg.c && grep -q "^int phoenix_ffprobe_main(.*); int" fftools/ffprobe.c ||
    { echo "fftools patch: main() not found" >&2; exit 1; }
  cat >>fftools/ffmpeg_opt.c <<'EOF'

/* Phoenix Player: option values back to their defaults before the next in-app run. */
void phoenix_ffmpeg_opt_reset(void);
void phoenix_ffmpeg_opt_reset(void)
{
    filter_hw_device = NULL; vstats_filename = NULL;
    dts_delta_threshold = 10; dts_error_threshold = 3600*30; frame_drop_threshold = 0;
    do_benchmark = 0; do_benchmark_all = 0; do_hex_dump = 0; do_pkt_dump = 0;
    copy_ts = 0; start_at_zero = 0; copy_tb = -1; debug_ts = 0; exit_on_error = 0;
    abort_on_flags = 0; print_stats = -1; stdin_interaction = 1; max_error_rate = 2.0/3;
    filter_nbthreads = NULL; filter_complex_nbthreads = 0; filter_buffered_frames = 0;
    vstats_version = 2; print_graphs = 0; print_graphs_file = NULL;
    print_graphs_format = NULL; auto_conversion_filters = 1; stats_period = 500000;
    file_overwrite = 0; no_file_overwrite = 0; ignore_unknown_streams = 0;
    copy_unknown_streams = 0; recast_media = 0;
}
EOF
  cat >>fftools/ffmpeg.c <<'EOF'

/* Phoenix Player: ffmpeg run as a function inside the app, one run at a time. */
void phoenix_ffmpeg_opt_reset(void);
void phoenix_ffmpeg_reset(void);
void phoenix_ffmpeg_cancel(void);
void phoenix_ffmpeg_reset(void)
{
    received_sigterm = 0;
    received_nb_signals = 0;
    atomic_store(&transcode_init_done, 0);
    ffmpeg_exited = 0;
    copy_ts_first_pts = AV_NOPTS_VALUE;
    atomic_store(&nb_output_dumped, 0);
    progress_avio = NULL;
    vstats_file = NULL;
    input_files = NULL; nb_input_files = 0;
    output_files = NULL; nb_output_files = 0;
    filtergraphs = NULL; nb_filtergraphs = 0;
    decoders = NULL; nb_decoders = 0;
    hide_banner = 0;
    phoenix_ffmpeg_opt_reset();
}
void phoenix_ffmpeg_cancel(void)
{
    received_sigterm = SIGTERM;
    received_nb_signals = 2;
}
EOF
}

# Builds the libraries and the tools' objects (in a configured, patched tree) and packs
# them into $1: libphoenix_fftools.a (each tool one object, only its entry points left
# global so the two tools' copies of the shared fftools code don't clash), the FFmpeg
# libraries, and link.txt for crates/phoenix-fftools/build.rs. $2: apple or elf.
# Extra static libraries (zimg, x264) and system libraries come from $3 (link.txt lines).
pack_fftools() { # dest style "extra link lines"
  local dest="$1" style="$2" extra="$3" libs=(avdevice avfilter avformat avcodec swresample swscale avutil)
  printf 'print-%%: ; @echo $($*)\n' >"$WORK/print.mk"
  local ffmpeg_objs ffprobe_objs
  ffmpeg_objs="$(make -s -f Makefile -f "$WORK/print.mk" print-OBJS-ffmpeg | tail -n1)"
  ffprobe_objs="$(make -s -f Makefile -f "$WORK/print.mk" print-OBJS-ffprobe | tail -n1)"
  local lib_files=() l
  for l in "${libs[@]}"; do lib_files+=("lib$l/lib$l.a"); done
  # shellcheck disable=SC2086
  make -s -j"$(cpus)" $ffmpeg_objs $ffprobe_objs "${lib_files[@]}" >"$WORK/make-inapp.log" 2>&1 ||
    { grep -m20 -B2 -A5 "error" "$WORK/make-inapp.log"; exit 1; }
  rm -rf "$dest" && mkdir -p "$dest"
  pack_tool ffmpeg "$style" "$dest" phoenix_ffmpeg_main phoenix_ffmpeg_reset phoenix_ffmpeg_cancel -- $ffmpeg_objs
  pack_tool ffprobe "$style" "$dest" phoenix_ffprobe_main -- $ffprobe_objs
  "$AR" rcs "$dest/libphoenix_fftools.a" "$dest/ffmpeg_tool.o" "$dest/ffprobe_tool.o"
  rm "$dest"/*_tool.o
  for l in "${libs[@]}"; do cp "lib$l/lib$l.a" "$dest/"; done
  {
    echo "static=phoenix_fftools"
    for l in "${libs[@]}"; do echo "static=$l"; done
    echo "$extra"
  } >"$dest/link.txt"
}

pack_tool() { # name style dest keep... -- objects...
  local name="$1" style="$2" dest="$3"; shift 3
  local keep=() sym
  while [[ "$1" != -- ]]; do keep+=("$1"); shift; done
  shift
  local out="$dest/${name}_tool.o"
  if [[ "$style" == apple ]]; then
    for sym in "${keep[@]}"; do echo "_$sym"; done >"$WORK/$name.keep"
    # -r with an export list: everything else becomes a local symbol of this object.
    if ! xcrun ld -r -arch arm64 -exported_symbols_list "$WORK/$name.keep" -o "$out" "$@" ||
      ! only_globals "$out" "${keep[@]}"; then
      echo "$name: ld -r with an export list didn't work, trying nmedit" >&2
      xcrun ld -r -arch arm64 -o "$out.tmp" "$@"
      xcrun nmedit -s "$WORK/$name.keep" -o "$out" "$out.tmp"
      rm "$out.tmp"
    fi
  else
    for sym in "${keep[@]}"; do echo "$sym"; done >"$WORK/$name.keep"
    "$LD_RELOCATABLE" -r -o "$out.tmp" "$@"
    "$OBJCOPY" --keep-global-symbols="$WORK/$name.keep" "$out.tmp" "$out"
    rm "$out.tmp"
  fi
  only_globals "$out" "${keep[@]}" ||
    { echo "$name: unexpected global symbols:" >&2; "$NM" -g --defined-only "$out" >&2; exit 1; }
}

# Whether the object's only defined global symbols are the given ones.
only_globals() { # object symbol...
  local out="$1"; shift
  [[ "$("$NM" -g --defined-only "$out" | awk 'NF>=3 {print $3}' | sed 's/^_//' | sort)" ==      "$(printf '%s
' "$@" | sort)" ]]
}


# System libraries the configured FFmpeg needs (link.txt lines), from its config.mak.
system_link_lines() {
  local tok next=0
  for tok in $(sed -n 's/^EXTRALIBS[^=]*=//p' ffbuild/config.mak); do
    if [[ $next == 1 ]]; then echo "framework=$tok"; next=0; continue; fi
    case "$tok" in
      -framework) next=1 ;;
      -lavdevice|-lavfilter|-lavformat|-lavcodec|-lswresample|-lswscale|-lavutil|-lzimg|-lx264) ;;
      -l*) echo "${tok#-l}" ;;
    esac
  done | awk '!seen[$0]++'
}
