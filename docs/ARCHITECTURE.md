# Architecture

## Goals

1. Playback that just works: any codec/container/audio (HEVC, 10-bit, HDR,
   AC3/E-AC3/DTS/TrueHD, MKV, PGS/ASS subtitles), instant exact seeking.
2. One codebase for Windows, macOS, Android, Android TV and iOS.
3. Small, testable modules that can be worked on in isolation.

## Big picture

```
┌─ Flutter app (app/lib) ────────────────────────────────────────────────────┐
│ ui/desktop, ui/mobile, ui/tv   screens per kind of device                  │
│ features/*                     Riverpod providers, shared player screen    │
│ media_kit (libmpv)             plays http://127.0.0.1:PORT/s/TOKEN/…       │
└────────────────────────────────────────────────────────────────────────────┘
        │ flutter_rust_bridge (generated)          ▲ video over HTTP
        ▼                                          │
┌─ phoenix_bridge (app/rust), one module per topic in src/api ───────────────┐
│ app  catalog  discover  recommendations  sources  stream  subtitles        │
│ store  accounts  cast  phone_setup  update  diagnostics                    │
└────────────────────────────────────────────────────────────────────────────┘
        │                                          │
        ▼                                          │
┌─ Rust crates (crates/) ────────────────────────────────────────────────────┐
│ Titles and picks   phoenix-catalog, phoenix-tmdb, phoenix-recommend        │
│ Streams            phoenix-sources, phoenix-torrent (serves the video)     │
│ Subtitles          phoenix-subtitles                                       │
│ TVs                phoenix-cast, phoenix-transcode, phoenix-fftools        │
│ Accounts           phoenix-trakt, phoenix-secrets, phoenix-phone-setup     │
│ App                phoenix-store, phoenix-update, phoenix-diagnostics      │
│ Shared types       phoenix-core                                            │
└────────────────────────────────────────────────────────────────────────────┘
```

### Why the player reads from a local HTTP URL

libmpv on every platform can open an `http://` URL with Range requests; it
handles buffering and seeking itself. The torrent engine exposes each selected
file at `http://127.0.0.1:<port>/s/<token>/stream/<torrent-id>/<file-index>`,
where `<token>` is a random per-session secret. The server listens on all
interfaces so a TV on the same network can play it when casting; the token keeps
other devices from reading streams they weren't given. A seek in mpv becomes a
Range request; the engine reprioritises pieces at that offset.
This keeps the player and the torrent engine fully decoupled (either can be
swapped) and works the same on mobile.

### Casting formats

A Chromecast or TV plays the stream with its own decoder, and most of them can't
play what torrent releases usually are (MKV with HEVC 10-bit, DTS, TrueHD, AV1). So
a cast first probes the file and climbs down a ladder until the device plays it:

1. **Direct**: the original URL, only when the device surely plays container + codecs.
   Devices list codecs they surely play and ones they likely play (HEVC on DLNA TVs,
   HEVC/VP9/4K on Chromecast-enabled TVs of unknown model); a likely codec is tried
   repackaged, with the next step to fall back on.
2. **Remux**: copy what the device plays, convert only the rest (often just the audio
   to AAC; surround sound is mixed down to stereo for Chromecasts other than the Ultra /
   Google TV models, since TVs with Chromecast built in may refuse 5.1 AAC). Cheap. Video the device can't take as it is becomes HEVC Main 10 up to 4K
   with HDR kept when the device decodes 4K HEVC, the source is taller than 1080p or
   HDR, and the PC's graphics card writes HEVC (checked once with a short test encode);
   otherwise it is converted as in the next step.
3. **Full**: H.264 8-bit ≤1080p + AAC stereo, HDR tone-mapped. Uses the GPU encoder
   when there is one.

A device that refuses the load (Chromecast `LOAD_FAILED`, DLNA SOAP fault) or stops
without ever playing gets the next step automatically. A device that drops the
connection mid-load gets the same step once more, then the next one. A cast that only
played further down the ladder is remembered per device and kind of file (container,
video codec / 10-bit / 4K / HDR, audio codec / surround) in `cast-devices.json` in the
app's data folder, so the next such file starts at the step that played. A Chromecast
starts its player app while the file is still being probed (the TV takes ~3 s for it). DLNA TVs get MPEG-TS streamed
live from `ffmpeg`'s output. Chromecasts get HLS (the Default Media Receiver never
starts a long progressive MP4 that is still being written). When the video is
re-encoded, the playlist is the whole film in 4 s MPEG-TS segments (VOD), and a segment
is converted when the device asks for it: `ffmpeg` runs from there (`-ss`, film-time
timestamps via `-output_ts_offset`, forced key frames so every segment starts where the
playlist says; HEVC conversions use fragmented MP4 segments instead, written per run
and moved to film time by the server, which rewrites each fragment's decode time) and
goes on at about playback speed after a one-minute head start. When the video is
copied, the playlist is the whole film too if the file's key frames are known (a
Matroska file's own index, `Cues`, or an MP4 file's sample tables in `moov`, read
with a few range requests): segments start at
key frames at least 4 s apart, a run writes a file at every key frame
(`-hls_time 0.001`) and the server joins them into the playlist's segments, using the
run's own playlist to know which file holds which time. Either way the device is told
where to begin, shows the film's own time and seeks by itself. Without a key frame
index, copied video gets a playlist that grows as `ffmpeg` writes from the start time.
Segments far from the device are deleted, and the folder when the cast moves on. A
DLNA stream offers time seeking (`DLNA.ORG_OP=10`): when the TV seeks, it asks the
stream again with `TimeSeekRange.dlna.org: npt=<time>-`, and the server runs `ffmpeg`
from there with timestamps still on the stream's clock and says what it serves in the
same header. A seek from the app tells the TV to seek (`AVTransport` `Seek`) and waits
up to 5 s for that request; a TV that doesn't make it, a seek before the stream's
start, and growing playlists instead restart `ffmpeg` at the new time and reload the
device (after two misses in a row a cast only reloads). Positions are counted from
the load's start. FFmpeg (GPLv3 build, pinned by
checksum in `tools/fetch-ffmpeg.ps1`) ships in an `ffmpeg\` folder next to the Windows
executable; on macOS a static build (`tools/fetch-ffmpeg-macos.sh`) sits in
`Contents/Resources/ffmpeg`, signed to run inside the app's sandbox
(`tools/bundle-ffmpeg-macos.sh`). On Android, `tools/build-ffmpeg-android.sh` builds
static `ffmpeg`/`ffprobe` from pinned sources with the NDK (FFmpeg + x264 + zimg, only what
casting uses); they ship in the APK as `libffmpeg.so`/`libffprobe.so`, since Android runs an
app's programs only from its extracted native library folder, which the Rust side finds
from `/proc/self/maps`. Phones encode with MediaCodec (8-bit input only, so no HEVC 10-bit
conversions; a key frame every second, as it ignores forced key frames). iOS apps can't
start programs, so there `tools/build-ffmpeg-ios.sh` builds the FFmpeg libraries and the
`ffmpeg`/`ffprobe` tools as functions (each tool's `main` renamed, a reset of its globals
and a cancel added, each tool packed into one object so their shared code doesn't clash),
linked into the app by `crates/phoenix-fftools`, the workspace's only `unsafe` code. Every
start of `ffmpeg`/`ffprobe` goes through `phoenix-transcode`'s runner, which runs the
programs or, on iOS, the in-app tools: one conversion at a time (the newest takes over),
each on its own thread, the DLNA stream through a pipe. The encoder there is
VideoToolbox. Without FFmpeg casts send the original file only.

Subtitles go as a separate file, never burned in: Chromecasts get a WebVTT text track in
the LOAD request (`rust_cast` patched under `patches/rust_cast`), DLNA TVs every form TVs
read (SRT and VTT `<res>`, `sec:CaptionInfoEx`/`sec:CaptionInfo`, `pv:subtitleFileUri`,
and a `CaptionInfo.sec` response header when the TV asks with `getCaptionInfo.sec`).
Both stream servers serve a subtitle as `.vtt` and `.srt`. An embedded track can't be
pulled from a file that is still downloading, so the player sends an online subtitle in
its language instead. A new pick while casting reloads the device at its position.

### Rust crates

| Crate | Responsibility | Depends on |
|---|---|---|
| `phoenix-core` | Pure domain types (`Movie` w/ `directors`/`cast`, `Show` w/ `creators`/`cast`, `Episode`, `TorrentSource`, `Quality`), when a movie counts as released (`Release`, `Day`), peer-health-prioritized `best_source`, the media-file picker (`pick_video_file`), shared error types. No I/O, no async. | serde, thiserror |
| `phoenix-catalog` | `CatalogClient`: metadata catalog client (app default TMDB via `phoenix-tmdb`, Cinemeta for Legacy mode and episode numbering, Cinemeta fallback for missing or rejected tokens), bounded memory + persistent disk cache (`catalog_cache/`, 7d movie / 6h show / 30m listings), per-host `429`/`403`/`503` cooldowns, bounded hydration concurrency (`6`), shared normalized title matching (`matching.rs`), `similar.rs` keyless content-based "More Like This" ranking (with TMDB keywords weighted by rarity, `tmdb/keywords.rs`, or keyless Wikidata facts weighted the same way, `facts.rs`; those of the 33,000 best-known titles ship in `data/title_facts.bin`, read by `bundle.rs`; watched titles left out, capped personalization, and up to 72 candidates drawn from multiple sources), `tmdb/rows.rs` personalized Hidden gems with a 14-day page rotation, `discover.rs` Home "New Releases" / "Top Rated", `titles/` the list of well-known titles the search matches on the device (loaded from TMDB, or Cinemeta's own list in Legacy, in the background into the source's cache folder and renewed weekly or monthly; `matching.rs` forgives typos), and `tmdb/theme_filters.rs` the themes Movies and Series can be filtered by. | core, tmdb, reqwest |
| `phoenix-tmdb` | The parts of a TMDB client that need no network: `TmdbToken` (hidden in debug output, sent only as a Bearer header, never in a URL), request URLs, response models and parsers, the genre table and image URLs. `phoenix-catalog` sends the requests. | serde, thiserror, url |
| `phoenix-recommend` | `Recommender`: on-device personal picks learned only from the user's real watch, repeat completions, playback progress (`>= 10%`), and favorite history (browsing/details views are ignored). `taste.rs` builds a `TasteProfile` with per-signal timestamps, `LikeOrigin` (`Watched`/`Favorited`), deterministic pin slots (`8` per kind), up to `100` `extra_anchors` beyond the strongest 40, with everyday themes and stray titles counting less as a library grows; `library.rs` looks up every history title once in the background (4 at a time, paced) and keeps the details per metadata source in `recommendations/library-*.json`, and favourite themes (with TMDB, `CatalogClient::taste_titles` searches the keywords of up to 10 favourites and of the subjects that stand out in a large library, whose TMDB counts `library.rs` keeps in the same file; with Cinemeta, `local_taste_titles` searches the bundled Wikidata facts of up to 20 favourites on the device, zero history requests to Wikidata); `rank.rs` uses shared `matching.rs` with bounded multi-title support, user-configurable `SignalWeights` / recency / cross-kind / familiarity, truthful reasons, MMR diversity, frozen zero-I/O `PreviewSnapshot` re-ranking, capped Details preference projection, and shared scoring for TMDB Hidden gems. Bridge: `api/discover.rs`, `api/recommendations.rs`. | catalog, core |
| `phoenix-sources` | `TorrentSourceProvider` trait + `SourceAggregator`. Ships with no providers: queries the Stremio stream addons the user added, in parallel, with per-host `429`/`403`/`503` cooldowns, a straggler grace window, `/manifest.json` inspection, deduplication by `(info_hash, file_index)`, and swarm-health sorting. Magnets carry only trackers the addon supplied; otherwise peers come from DHT. Streams with web links (`http(s)://`, debrid or HTTP) are skipped; each result carries its own web-only and throttled hosts alongside the source list, including for cached and concurrent searches. | core, reqwest, tokio |
| `phoenix-store` | `AppStore` trait + atomic `JsonFileStore` for persisted settings, validated versioned `recommendation_preferences` (optimistic revision conflict handling, lenient corrupt-block recovery, per-target overrides, pins and ignores), favorites, watched titles, per-episode `watched_episodes` with `watched_episode_dates` timestamps (auto-marked at ≥ 90%), credible session-keyed `play_counts`, a show's own watched mark kept in step with its aired episodes (`fill_watched_show_episodes`, `sync_show_watched`; the episode list comes from the catalog in the bridge, `Show::aired_episodes`), per-torrent resume positions (`MIN_RESUME_SECS = 2`), zero-alloc `has_recommendation_history`, insert-missing imports (Trakt), and best-effort torrent cache disk stats/cleanup. Addon addresses, which can carry a personal key, are saved in an `AddonVault` instead of the state file (`addons.rs`; the bridge puts them in the `SecretStore`, `app/rust/src/addon_vault.rs`). | serde, thiserror |
| `phoenix-subtitles` | `SubtitleProvider` trait + keyless Stremio subtitle client (`opensubtitles-v3.strem.io` removable default + any user-configured Stremio subtitle addons, with 5-min in-memory search cache and `429`/`403`/`503` cooldown) + optional `OpenSubtitlesComProvider` (official API, guest key or signed-in), preferred-language ranking, SSRF-validated caching download, SRT→WebVTT. | reqwest, serde, tokio |
| `phoenix-secrets` | `SecretStore` trait for user-entered API keys, account tokens, and logins: `KeyringSecretStore` (OS keychain: Windows Credential Manager / iOS Keychain) or `FileSecretStore` (owner-only file in the app's private storage: Android, and macOS, where the ad-hoc signed app would be asked for keychain access after every update; old keychain items are moved over once with `move_secrets`). `SplitSecretStore` keeps values longer than one Windows credential in parts. | keyring, serde_json |
| `phoenix-diagnostics` | `ErrorLog` stores only predefined severity, operation and failure codes. The bridge accepts no exception or stack. The tracing layer ignores all event fields and limits repeats per call site to once every ten minutes. Each generation is bounded at 256 KiB. On startup and read, incompatible files are discarded. Copy groups adjacent identical records across both files, keeps the latest 100 groups and adds fixed checks from the same code tables plus the numeric app version from the build. No dynamic messages, timestamps or machine metadata enter the report. Clear removes both generations. A separate opt-in stderr layer reads only event metadata. `RUST_LOG=error`, `warn` and `info` select increasing detail. `debug` and `trace` are capped at the same approved milestones as `info`. Unknown filters disable it. The CLI uses the same diagnostic layer and keeps requested command results on stdout. | tracing-subscriber |
| `phoenix-trakt` | Trakt.tv: OAuth 2.0 Authorization Code + PKCE (`S256`, Client ID only, desktop `127.0.0.1` loopback listener + mobile `phoenix://trakt/callback`), token refresh, scrobble start/pause/stop, watchlist/history, two-way sync of favorites, movies, shows & episodes against what the last sync saw (`plan_list`, `next_synced`; the bridge keeps watched favorites that Trakt took off the watchlist). | secrets, axum, reqwest, tokio, sha2, base64, rand, url |
| `phoenix-update` | Update check: anonymous `GET /repos/{owner}/{repo}/releases/latest` on the GitHub API (`ReleaseFeed` trait), `vMAJOR.MINOR.PATCH` tags only, drafts/pre-releases/non-github.com pages ignored, 404 = no release yet. In-app updates (`install.rs`): the release's `phoenix-update.json` (sizes + SHA-256) must carry a valid Ed25519 signature (`.sig`, key built in) and the release's version; the Windows installer / Android APK is then downloaded, hashed and handed to the installer (Windows: silent Inno Setup run that restarts the app; Android: `PackageInstaller`). macOS uses Sparkle 2 with the release's `appcast.xml` (same key), behind the app's own update window (`UpdateDriver.swift` answers Sparkle, Dart polls its state). The release's text, without what GitHub adds below it, is the "What's new" of that window (Dart `features/update`); it is unsigned and only shown as text; iOS and the 1.x portable zip (no longer published) only link to the release page. | reqwest, serde_json, ring, sha2 |
| `phoenix-phone-setup` | Account setup from a phone for TVs: a one-time page on the TV's LAN address (random token in the URL, form-size limit, closes with the TV screen or after 30 minutes without use) where the phone adds / imports / removes sources & addons, pastes the user's TMDB token and types the Trakt Client ID and the OpenSubtitles.com key and login. One card per service; a small same-origin script (`page.js`) polls `/live` and swaps the cards that changed, and forms also work without it; `SetupHandler` trait implemented by the bridge; QR matrix for the TV to draw. Trakt signs in with its device code flow (Client ID only): the page links to trakt.tv/activate with the code filled in, both screens show the code, and the TV waits for the approval, then syncs. The TV screen follows the phone with one cheap status call (`phone_setup_status`). | axum, qrcode |
| `phoenix-cast` | `CastController` trait + `PhoenixCastManager`: pure-Rust DLNA/UPnP SSDP discovery & `AVTransport:1` SOAP control, Chromecast mDNS + Cast v2 (`rust_cast` over rustls), a unicast sweep of the local /24 (`sweep.rs`: unicast `M-SEARCH` and unicast mDNS queries, for iOS without the multicast entitlement and networks that drop multicast); on iOS the Flutter side also browses `_googlecast._tcp` with the system's Bonjour (`nsd` plugin, allowed by `NSBonjourServices` without that entitlement) and merges those Chromecasts into the list, plus local external player launch (`VLC`, `mpv`) with `--no-one-instance`, resume timestamps (`--start-time`/`--start`), child exit detection, 500ms loopback HTTP/IPC playback polling, and `last_ended_external` snapshot preservation on close. Before a network cast it probes the file and, when the device can't play it, casts a conversion instead (see "Casting formats"). | mdns-sd, rust_cast, reqwest, tokio, phoenix-transcode |
| `phoenix-transcode` | Converts videos for Chromecast and DLNA TVs with a bundled FFmpeg: `ffprobe` probe (`MediaInfo`), device profiles and the Direct → Remux → Full plan (`plan.rs`), hardware encoder pick (NVENC, Quick Sync, AMF, VideoToolbox, else x264), and a LAN HTTP server that runs one `ffmpeg` per request (`/t/{token}/{job}/{start}/video.{mp4,ts}` + shifted `sub.vtt` / `sub.srt`). | axum, tokio (process), core, fftools |
| `phoenix-fftools` | FFmpeg's `ffmpeg` and `ffprobe` linked into the app and run as functions, for iOS, where apps can't start programs. One run of each at a time, with cancel. Holds the workspace's only `unsafe` code. `build.rs` links the libraries `tools/build-ffmpeg-ios.sh` leaves in `third_party/ffmpeg/ios/`; without them the crate builds empty and `LINKED` is false. | none |
| `phoenix-torrent` | `TorrentEngine` trait + `RqbitEngine`. Add magnet or `.torrent` bytes, inspect files (multi-file picker), queue background downloads (`queue_download_input`, protected from playback exit cleanup), pause kept streams on exit, optional sharing of finished torrents (`share.rs`: off by default, a finished torrent no player has open is paused so it stops uploading; on, finished torrents keep running after the player closes and after a restart), purge all managed torrents on cache clear (`clear_all_torrents`), verify cached files exist on disk (`has_cached_file_on_disk`) & auto-recover deleted-file handles, live rate limits, LAN-accessible HTTP (`0.0.0.0`, Range + CORS + DLNA headers), blocks fetched in the order the player needs them (`readahead.rs` says how much video to have around the position, by bitrate: the next 10 s are urgent, 45 s come before anything else; the patched librqbit shares those blocks among all peers, asks a second peer for late ones and takes back requests a jump made useless; `index_hint.rs` fetches the index of a long MP4 with its first block), an optional VPN kill switch (`netguard.rs`: pauses every torrent while a chosen network interface is down), and torrents kept between app runs (`persist.rs`: librqbit's JSON session store with fastresume in `.phoenix-session/` inside the download folder, plus `downloads.json` listing background downloads; everything is restored paused so nothing touches the network before the kill switch is set, then running downloads resume (finished ones, and finished kept streams, only with sharing on) and, when downloaded files aren't kept, restored streams are deleted). Before a stream or queued download starts it checks free space (`fs4`): the chosen file plus a 300 MiB reserve must fit next to what running torrents still have to download, else `NotEnoughSpace { needed, available }`; for a stream, when downloaded files aren't kept, it first deletes earlier streams of this run, oldest first (downloads never delete anything, and queued downloads are never deleted). `storage_space()` lets the UI grey out sources that won't fit. librqbit 9.1 listens and dials over TCP and uTP on the first free port of 42000-42099. Patched `librqbit` under `patches/librqbit` schedules single blocks around the player's position (`src/torrent_state/live/STATE.md` there), calls peers so that addresses nobody answers at don't hold up the others (`src/dial_slots.rs`), keeps finished torrents seeding (known peers are tried again every 5 minutes, `EngineConfig::seed_retry_interval`) and trusts Mozilla's root list for HTTPS on Android; patched `librqbit-utp` under `patches/librqbit-utp` keeps uTP alive after Windows `WSAECONNRESET` (10054) on its UDP socket (see each `PHOENIX-PATCH.md`). | core, librqbit, axum/tokio |
| `phoenix-cli` | Developer tool for headless checks. | catalog, torrent, subtitles, transcode |
| `phoenix_bridge` (`app/rust`) | The Flutter-facing API. Thin: converts to bridge-friendly structs and owns a single global `AppState` (runtime, engine, catalog, personal `recommender`, sources, store, subtitles, cast, secrets, runtime-mutable `RwLock` Trakt & OpenSubtitles.com providers, plus OS helpers `open_external_url` / `open_cache_dir`). `build.rs` reads optional build-time defaults from git-ignored `secrets.json` / env vars. | all crates above, flutter_rust_bridge |

Rule: crates depend downward only. New capabilities (subtitles/OpenSubtitles,
Trakt sync, casting, watch history, personal recommendations) get their own crate
and trait, then a thin `phoenix_bridge::api::<thing>` module.

### Flutter app

Shared Riverpod state + separated platform presentation surfaces:

```
app/lib/
  main.dart                     # init RustLib, MediaKit, ProviderScope, router
  app/                          # platform-aware GoRouter (UiMode.desktop / UiMode.tv / UiMode.mobile)
  features/<feature>/
    application/                # Riverpod providers / notifiers (shared by Desktop & Mobile)
    presentation/               # shared player screen & helpers
  ui/
    theme/                      # Tokens (film black #070709, ember-red accent #EF4A3C for
                                #   selection, amber ratings; PhoenixMetrics: 40px controls,
                                #   52px islands, 40px page gutter); glass (PhoenixWallpaper,
                                #   PhoenixGlass/Frost, glass dialogs), shared controls
                                #   (phoenix_controls.dart), frosted menus (phoenix_menu.dart)
    desktop/                    # Windows/macOS UI (top bar, page bar + Back button + window
                                #   buttons in window_chrome.dart, DesktopDropHost window bounds/drop/
                                #   shortcuts, Spotlight, media cards, Downloads, settings);
                                #   the search window over any page (desktop_search_window.dart),
                                #   details_common.dart = shared Movie/Show details parts
    mobile/                     # iOS-first Liquid Glass UI (floating glass capsule dock,
                                #   full-bleed hero, genre pills, Search tab, 3-col grid, mobile details)
    tv/                         # Android TV: side-rail shell, launcher-style Home (hero follows the
                                #   focused card), search, movie & series pages, sources side panel,
                                #   hold-OK quick actions (tv_widgets.dart), Settings (section list +
                                #   big rows, choices in a side panel), the player's TV controls
                                #   (tv_player_chrome.dart); one page of titles (tv_title_page.dart) for
                                #   Movies & Series (tv_browse_screen.dart), Favorites & Watched
                                #   (tv_library_screen.dart) and search, filters in a side panel
                                #   (tv_browse_filters.dart);
                                #   tv_watch_next.dart keeps the TV home screen's Watch Next row
                                #   equal to Continue Watching (WatchNext.kt, androidx.tvprovider)
  l10n/                         # UI translations: app_*.arb (en template + de/es/fr/it),
                                #   generated app_localizations*.dart, l10n.dart helpers
  src/rust/                     # GENERATED by flutter_rust_bridge, don't edit
```

- State: Riverpod (`flutter_riverpod`, no codegen to keep the toolchain simple).
- Translations: Flutter `gen_l10n` (ARB files, ICU plurals). The interface language is a
  persisted setting (`ui_language`, empty = follow the OS). Rust returns data, not UI
  sentences (e.g. recommendation reasons come as a kind + values and are worded in Dart).
- Windows render watchdog (`app/render_watchdog.dart`): while frames flow it rasterizes a
  1x1 picture every 5 s; if that fails twice (the GPU driver lost the ANGLE/D3D11 context,
  which Flutter never recreates) it asks in a native message box to restart, and the runner
  starts the new instance only after the old one is gone (`--wait-for-pid`).
- Navigation: `go_router`, routed by `uiModeProvider` (`UiMode.desktop` on
  Windows/macOS/Linux; `UiMode.tv` on Android TV: its own side-rail shell, Home, search,
  Movies, Series, Favorites and Watched lists, movie/series pages and Settings in `ui/tv/`,
  no Downloads page (like
  phones), and the shared player with its own TV controls (`TvPlayerChrome`: title, time of
  day, a seek bar with elapsed / remaining / "ends at", big buttons, a full-height subtitles &
  audio panel; OK pauses, Left/Right move a seek target that is applied a moment later, held
  = bigger steps, Up/Down show the controls, Back hides them first; playback logic stays
  shared and other platforms keep their controls); `UiMode.mobile` on iOS/Android), wrapped on desktop by
  `DesktopDropHost` (`.torrent`/magnet-link/subtitle drag-and-drop; `desktop_drop` is
  patched under `patches/desktop_drop` to pass dropped text and links; window bounds persistence,
  Mouse Back navigation, and global shortcuts `Esc`/`Ctrl+S`/`Ctrl+F`/`Ctrl+,`/`?`; macOS uses `⌘` for `Ctrl`, `app/shortcut_keys.dart`).
- Search (`features/search`): one search with three views (a window on desktop, a tab on
  phones, a page on TV). While typing, `search_session.dart` asks only the device
  (`api/search.rs`: the user's titles and the title list) and matches themes, genres and
  studios in Dart, where their translated names are (`search_topics.dart`). The metadata
  source is asked for the search page, and by itself only when nothing on the device fits.
- Player screen: `media_kit_video` `Video` widget (H/W texture; the Windows UI renders
  with Skia, other platforms with Impeller; S/W via Settings → Compatibility video mode)
  inside `PlayerStage`
  (`Stack(fit: StackFit.expand)`) with custom
  controls, audio/subtitle panel (labels from `track_labels.dart`, mpv
  `track-list` facts), default subtitle auto-load & persistent styling,
  `audio-spdif` passthrough, playback speed (`J`/`K`/`L`), crop-to-fill (`C`),
  coarse seek (`Shift`/`Ctrl`+arrows, `⌘` on macOS), mouse-wheel volume, `V` subtitle toggle,
  Up Next countdown + background preloading, external player (`VLC`/`mpv`) resume
  handoff + live Continue Watching/Trakt sync + auto-close on exit, ordered
  stream teardown (`castStop` + `_player.stop` + `_finalizeStream` before
  invalidating cache providers), and Trakt scrobbling.

## Platform notes

| Platform | Rust build | libmpv | Notes |
|---|---|---|---|
| Windows | MSVC via cargokit (FRB) | `media_kit_libs_windows_video` bundles DLLs | Primary dev platform. Inno Setup installer via `tools/package-windows.ps1` (no portable zip since 2.0) (bundles the VC++ runtime and FFmpeg for cast conversion); unsigned |
| macOS | cargokit, Apple Silicon only (arm64) | `media_kit_libs_macos_video` | Needs a Mac/CI to build. `.dmg` from CI, ad-hoc signed, not notarized |
| Android | cargokit + NDK 30, compile/target SDK 37 (arm64, armv7) | `media_kit_libs_android_video` | APK via `flutter build apk --split-per-abi`, signed with one stable release key (repo secrets) |
| iOS | cargokit (aarch64-apple-ios) | `media_kit_libs_ios_video` | Unsigned IPA from CI; sideload (AltStore/Sideloadly re-sign) |

Release versions come from the `vMAJOR.MINOR.PATCH` tag (`tools/release-version.sh`):
build number `MAJOR*10000 + MINOR*100 + PATCH`, so the Android versionCode always grows.
Other builds use the version in `app/pubspec.yaml`.

Mobile specifics:

- Settings, library and resume points live in the app support folder, because phones may
  empty the cache folder. Videos and catalog caches go into the cache folder.
- The screen stays on while a video plays and for the whole of a cast (`keep_awake.dart`):
  the phone serves the cast, and a locked phone would suspend it.
- The app declares no iOS background mode, so iOS suspends it, and a cast it serves, when it
  leaves the screen.
