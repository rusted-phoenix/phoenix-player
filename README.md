<p align="center">
  <img src="app/assets/images/icon.png" width="96" alt="">
</p>

<h1 align="center">Phoenix Player</h1>

<p align="center">A desktop and mobile video player for BitTorrent, built with Rust, Flutter and mpv.</p>

![Phoenix Player home screen](docs/screenshots/home.jpg)

Phoenix Player streams a torrent while it downloads, so you can start watching a
video before the whole file is there. Point it at a `.torrent` file or a magnet
link and it plays. Seeking jumps straight to the part you asked for. It also
speaks the Stremio addon protocol, so you can choose your own subtitle and
stream sources.

The core is written in Rust, the interface in Flutter, and playback goes through
libmpv. There is no server behind it, no account to create and no telemetry.

## Features

- Plays a torrent while it downloads. Seeking asks for the right pieces first,
  so you don't wait for the whole file.
- mpv under the hood: HEVC, 10-bit and HDR video, MKV, ASS and PGS subtitles,
  and AC3/DTS/TrueHD passthrough to your receiver.
- Subtitles from the file itself, from Stremio subtitle addons, from your own
  OpenSubtitles.com account, or from an `.srt`/`.vtt` you drop on the window.
  Size, color and timing can be adjusted while you watch.
- Movie and show pages with episode lists, watched markers and resume points.
  The New episodes row on Home helps you catch up on shows you follow.
- Personal picks ranked on your device, with a reason for each pick. In
  **Settings → Recommendations**, adjust what counts, pin or ignore titles
  from your history and preview the results before applying changes.
- With TMDB, browse by studio or decade, explore a movie's collection and
  find lesser-known films in Hidden gems.
- A dark, frosted-glass interface that takes its colours from the artwork on
  screen, with keyboard shortcuts for everything (press `?`).
- Background downloads, optional Trakt.tv sync, Chromecast and DLNA casting,
  and handoff to VLC or mpv if you prefer an external player.

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/player.jpg" alt="Playing Sintel"></td>
    <td width="50%"><img src="docs/screenshots/for-you.jpg" alt="Personal picks, each with its reason"></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/show.jpg" alt="Show page with watched episodes"></td>
    <td valign="middle"><sub>The screenshots show version 2.0 with a sample library. Its films are
    free to share: the Blender Foundation open movies
    <a href="https://durian.blender.org/">Sintel</a>, Cosmos Laundromat and Tears of Steel
    (CC BY), the series Pioneer One by Josh Bernhard and Bracey Smith (CC BY-NC-SA), and films
    in the US public domain.</sub></td>
  </tr>
</table>

## Sources

Phoenix Player comes with no stream sources. You can open a `.torrent` file or
magnet link directly by dragging it onto the window, or paste a link under
**Downloads**.

The app uses TMDB for movie and show information by default. Under
**Settings → Sources & addons → Metadata source**, you can also use your own
TMDB token or switch to Cinemeta. Episode lists normally come from Cinemeta
in both modes to keep episode numbers consistent with your watch history.

To see streams on movie and show pages, add a Stremio addon under
**Settings → Sources & addons**. You can use a public addon you trust or run your
own, for example `http://127.0.0.1:7000/manifest.json`. You can export your
stream and subtitle add-ons as plain JSON and import them on another device.
The metadata source is a separate setting.

```json
{
  "stream_addons": ["https://addon.example/manifest.json"],
  "subtitle_addons": ["https://opensubtitles-v3.strem.io"]
}
```

Plenty of video is legally shared over BitTorrent: open films like Sintel and Big
Buck Bunny, public-domain movies, much of the Internet Archive, conference talks,
and your own recordings. Only stream what you have the right to watch.

## Downloads

Releases are on the [Releases](../../releases) page, each with a `SHA256SUMS.txt` to
check the files against. What changed in each version is in [CHANGELOG.md](CHANGELOG.md).

| Platform | File | Notes |
|---|---|---|
| Windows 10/11 (x64) | `Phoenix-windows-x64-setup.exe` | Installs for your user only (no admin rights), adds a Start menu entry and, if you leave the box ticked, adds Phoenix to "Open with" for `.torrent` files. New versions install over the old one and keep your settings. |
| Android | `Phoenix-android-arm64-v8a.apk` | `arm64-v8a` fits almost every phone; `Phoenix-android-armeabi-v7a.apk` is for older 32-bit ones. Android 7.0 or newer. New versions install over the old one. |
| Android TV | the same APKs | The Android APKs install on Android TV and Google TV too, with screens made for the remote. Many TV boxes and TVs run 32-bit Android: if `arm64-v8a` doesn't install, use `armeabi-v7a`. |
| iOS 15+ | `Phoenix-ios-unsigned.ipa` | Sideload it with AltStore, SideStore or Sideloadly. |
| macOS 12+ on Apple Silicon (M1 or later) | `Phoenix-macos-arm64.dmg` | Open it and drag `Phoenix Player.app` to Applications. Intel Macs aren't supported. |

Windows gets the most testing. Android and iOS have been tried on real phones.

The desktop builds aren't signed with a paid certificate, so the first launch shows a
warning:

- **Windows:** SmartScreen says "Windows protected your PC". Click **More info → Run
  anyway**.
- **macOS:** the app is blocked the first time. Go to **System Settings → Privacy &
  Security** and click **Open Anyway**, or run
  `xattr -dr com.apple.quarantine "/Applications/Phoenix Player.app"` once.

Uninstalling (Windows: Settings → Apps) keeps your settings and history. To remove
those as well, delete `%LOCALAPPDATA%\Phoenix Player` (see Privacy below).

## Privacy

- Requests go straight from your device to the catalog, subtitle, Trakt and addon
  addresses you set up. Nothing passes through a server of ours.
- Phoenix ranks picks on your device. To look up missing details, it can ask
  the catalog for individual titles from your history, and it keeps those
  details on your device. With TMDB, it also searches for the subjects of your
  favorites, and for subjects that recur across your library, to find similar
  titles. Those searches contain only subject IDs. Your recommendation
  settings, pins and ignored titles stay on your device.
- In Cinemeta mode, Phoenix asks Wikidata (`query.wikidata.org`) about themes
  using IMDb IDs from titles you open, More Like This candidates and public
  catalog lists, unless they are among the 33,000 best-known titles whose facts
  come with the app. Personal picks use only those facts and cached themes, so
  your watch history is never sent to Wikidata.
- A few seconds after launch the app asks GitHub (`api.github.com`) whether a newer
  release exists and what's new in it, and offers it. Nothing is downloaded or installed on its own:
  only when you press **Update now** (on Android TV also the update button on Home) does
  the app download the new version from GitHub, and it installs it only if its checksums
  are signed with the project's update key.
  Turn the check off in **Settings → Updates**.
- BitTorrent shows your IP address to the other peers in a swarm. Use a VPN if
  that matters to you.
- Phoenix keeps your TMDB token and Trakt and OpenSubtitles.com credentials
  in Windows Credential Manager, the iOS Keychain or private app storage on
  Android and macOS.
- On Windows, settings and history live in `%LOCALAPPDATA%\Phoenix Player`.
  Delete that folder to start fresh.
- The local error log saves fixed severity, operation and failure codes. It
  excludes error messages, personal data, addon details and device information.
  **Settings → About → Copy log** includes the exporting app version, the last
  100 groups of events in order, consecutive repeat counts and suggested checks.
  Counts reflect logged events. Repeated warnings may be suppressed.
  Phoenix never uploads them. Older free-text error logs are discarded on startup.
- The diagnostic console is off by default. For live troubleshooting, set
  `RUST_LOG=info` before starting the app. Use `warn` or `error` for less
  output. The console uses fixed codes and adds startup and playback milestones.
  These milestones stay out of the saved error log.

## How playback works

When you press play, librqbit starts the torrent and serves the video file over a
small HTTP server on your machine. mpv reads from that address like any other web
video. When you seek, mpv asks for a different byte range and librqbit fetches
those pieces first. A random token in the address keeps other devices on your
network from reading streams they weren't handed.

## Building from source

On Windows:

```powershell
powershell -ExecutionPolicy Bypass -File tools\setup-windows.ps1
cd app
flutter run -d windows
```

A release build is `flutter build windows --release`; the output lands in
`app\build\windows\x64\runner\Release`. To package it as the installer
(in `dist\`), install Inno Setup 6 (`winget install JRSoftware.InnoSetup`)
and run:

```powershell
powershell -ExecutionPolicy Bypass -File tools\package-windows.ps1 -Version 0.1.0
```

### Android

**What you need:** a JDK 21 or newer, the Android SDK and NDK (the NDK version is pinned
as `ndkVersion` in `app/android/app/build.gradle.kts`). `tools\setup-windows.ps1` installs
Microsoft OpenJDK 21 and the SDK command-line tools for you.

**Why JDK 21:** the Android Gradle Plugin's lint step, which runs on every release build,
uses Java 21 APIs. On an older JDK, `flutter build apk --release` fails in
`lintVitalAnalyzeRelease` with `NoSuchMethodError: ... List.removeLast()`. Debug builds
skip that step, so they still work on JDK 17, which makes the problem easy to miss until
release time. The app itself still targets Java 17; only the build tools need 21.

**How:** if you already had an older JDK, install 21 and point Flutter at it:

```powershell
winget install --exact Microsoft.OpenJDK.21
flutter config --jdk-dir "C:\Program Files\Microsoft\jdk-21.<version>-hotspot"
flutter doctor          # Android toolchain should be green
```

Set `JAVA_HOME` to the same folder too, so Gradle runs started outside Flutter use it.
Then build the release APKs (one per CPU type; unsigned builds fall back to the debug key):

```powershell
cd app
flutter build apk --release --split-per-abi --target-platform android-arm,android-arm64
```

Casting conversion on Android uses FFmpeg programs built by
`tools/build-ffmpeg-android.sh`, which runs on Linux or WSL. Without them the app still
builds; casts then send the original file without converting it.

Pushing a `v0.1.0`-style tag builds every platform and creates a draft release.

There is also a small command-line tool for poking at the catalog or streaming a
torrent without the UI: `cargo run -p phoenix-cli -- --help`.

| | |
|---|---|
| Core | Rust (`crates/`) |
| UI | Flutter 3, Riverpod, `go_router` |
| Bridge | `flutter_rust_bridge` v2 |
| Player | libmpv through `media_kit` |
| BitTorrent | librqbit |

## Contributing

Start with [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). The Rust crates only
depend downward, and the Flutter side never talks to the network or to torrents
itself; everything goes through `phoenix_bridge`. Run `tools\check.ps1` before you
open a pull request. Protocol details are in [docs/API_NOTES.md](docs/API_NOTES.md).

On Windows, `tools\pre-push-check.ps1` runs what the CI and Release workflows run (tests,
changelog, Windows, Android and, if you have one, macOS and iOS) and stops at the first
failure, so a push doesn't come back red. The macOS and iOS builds can be checked from
Windows too, in a local macOS virtual machine:
[docs/APPLE_BUILDS_ON_WINDOWS.md](docs/APPLE_BUILDS_ON_WINDOWS.md).

Please don't post links to addons, trackers or torrents in issues or pull
requests. They'll be removed.

## Credits

Built on [libmpv](https://mpv.io/), [librqbit](https://github.com/ikatson/rqbit),
[media_kit](https://github.com/media-kit/media-kit),
[flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge), the
[Stremio addon protocol](https://github.com/Stremio/stremio-addon-sdk) and
[OpenSubtitles](https://www.opensubtitles.com/).

## Legal

Phoenix Player is a general-purpose BitTorrent video player and Stremio protocol
client. This repository doesn't host, index or link to any media, torrents,
magnet links or addons.

Whatever torrents, magnet links or addons you open are your choice and come from
third parties this project doesn't control. You're responsible for following the
copyright law where you live.

Phoenix Player isn't affiliated with Stremio, Trakt, OpenSubtitles or IMDb. Their
names are used only to describe compatibility.

If you think a file in this repository infringes your rights, open an issue and
it will be looked at and removed if needed.

## License

[GPL-3.0-or-later](LICENSE). The bundled facts about films and series come from
[Wikidata](https://www.wikidata.org) and are in the public domain (CC0).
