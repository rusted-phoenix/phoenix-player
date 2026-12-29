# Contributing

How to build Phoenix Player, find your way around the code and send a change. For how the
parts work together, read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

Please don't post links to addons, trackers or torrents in issues or pull requests, and don't
add any to the code. Test data uses open films such as Sintel and made-up addresses
(`*.example.test`).

- [Set up on Windows](#set-up-on-windows)
- [API keys](#api-keys)
- [Where things are](#where-things-are)
- [Everyday work](#everyday-work)
- [Checks before a pull request](#checks-before-a-pull-request)
- [Building for each platform](#building-for-each-platform)
- [Troubleshooting output](#troubleshooting-output)
- [Releases](#releases)

## Set up on Windows

Windows is the main development platform.

```powershell
powershell -ExecutionPolicy Bypass -File tools\setup-windows.ps1
```

The script installs what is missing: the Visual Studio C++ build tools, Rust, Flutter, JDK 21,
the Android SDK and NDK, the bridge generator, and the FFmpeg build used for casting. Add
`-SkipAndroid` if you only work on the desktop app. Then open a **new** terminal and run:

```powershell
cd app
flutter run -d windows
```

`rust-toolchain.toml` pins the Rust version. CI uses the Flutter version named in
`.github/workflows/ci.yml` (`FLUTTER_VERSION`).

To run a second copy with its own settings and library, set `PHOENIX_DATA_DIR` to an empty
folder first (desktop only). Without it, a second start on Windows only brings the open copy
to the front, also while an installed Phoenix is running.

## API keys

The repository contains no keys, and the app builds and runs without them. To build some in,
copy `secrets.example.json` to `secrets.json` (ignored by git) and fill in what you have. The
environment variables override the file.

| Field | Environment variable | Without it |
|---|---|---|
| `tmdb_token` | `PHOENIX_TMDB_TOKEN` | The app uses Cinemeta, so there are no studio and decade filters, collections or Hidden gems. |
| `trakt_client_id` | `PHOENIX_TRAKT_CLIENT_ID` | You enter a Client ID in **Settings → Accounts**, as in the released app. |
| `opensubtitles_api_key` | `PHOENIX_OPENSUBTITLES_API_KEY` | You enter a key in **Settings → Accounts**. Subtitle addons work without one. |

The TMDB field takes the *API Read Access Token*, not the shorter API key. You can also skip the
file and paste your token in the app under **Settings → Sources & addons → Metadata source**.

## Where things are

| Path | What |
|---|---|
| `app/lib/features/` | Flutter: state and logic by feature, plus the shared player |
| `app/lib/ui/` | Flutter: the screens for `desktop`, `mobile` and `tv`, and the shared `theme` |
| `app/lib/l10n/` | Texts in five languages |
| `app/lib/src/rust/` | Generated bindings, never edited by hand |
| `app/rust/` | `phoenix_bridge`, the only Rust API the Flutter side sees |
| `crates/` | The Rust core, one crate per job ([list](docs/ARCHITECTURE.md#rust-crates)) |
| `patches/` | Patched copies of dependencies. Each has a `PHOENIX-PATCH.md` with what changed and why |
| `tools/` | Setup, check, FFmpeg and packaging scripts |
| `site/` | The [website](https://rusted-phoenix.github.io/phoenix-player/) |
| `docs/` | [Architecture](docs/ARCHITECTURE.md), [catalog and addon protocols](docs/API_NOTES.md), [Apple builds from Windows](docs/APPLE_BUILDS_ON_WINDOWS.md) |

[app/README.md](app/README.md) describes the Flutter side in more detail.

Two rules keep the parts separate:

- The Flutter side never talks to the network or to torrents itself. Everything goes through
  `phoenix_bridge`.
- Rust crates depend downward only. A new capability gets its own crate with its own trait and a
  thin module in the bridge.

## Everyday work

**Changing the Rust API.** After editing `app/rust/src/api/`, generate the Dart bindings again
and commit them with your change:

```powershell
cd app
flutter_rust_bridge_codegen generate
```

The generator must have the same version as `flutter_rust_bridge` in `app/pubspec.yaml`. If it
doesn't, install that one:
`cargo install flutter_rust_bridge_codegen --version <version> --locked`.

**Adding or changing text.** Nothing the user reads is written in the code. Add the key to
`app/lib/l10n/app_en.arb` and to `app_de.arb`, `app_es.arb`, `app_fr.arb` and `app_it.arb`, then
use `context.l10n.yourKey`. `flutter pub get` regenerates the Dart files. Rust sends data, not
sentences.

**Trying the core without the app.** A command-line tool browses the catalog and streams a
torrent:

```powershell
cargo run -p phoenix-cli -- movies --limit 5
cargo run -p phoenix-cli -- stream "<magnet>"
```

The second command prints a local address that mpv or VLC can open. `--help` lists the rest.

**Running tests.**

```powershell
cargo test --workspace
cargo test -p phoenix-torrent     # one crate
cd app
flutter analyze
flutter test
```

A bug fix comes with a test that fails without it.

## Checks before a pull request

```powershell
powershell -ExecutionPolicy Bypass -File tools\check.ps1
```

This runs formatting, clippy, all Rust and Flutter tests, and the Flutter analyzer. If
`cargo-deny` is installed (`cargo install cargo-deny --locked`), it also checks licenses and
security advisories. `-SkipRust` and `-SkipFlutter` run one half. CI runs the same kinds of checks
on Linux and Windows.

If you change how the Windows app starts or closes (`app/windows/runner`), make a release build and
run `tools\win-one-copy-check.ps1`: it starts real copies on a hidden desktop and checks that only one
ever works on a library.

If your change touches platform code or a build script, `tools\pre-push-check.ps1` also builds the
Windows and Android apps, and the macOS and iOS apps if you have set up the
[macOS virtual machine](docs/APPLE_BUILDS_ON_WINDOWS.md). Leave steps out with
`-Skip apple,android`.

In the pull request:

- Say what you tested and on which devices. For playback changes, play a stream and seek in it.
- Add a line to `CHANGELOG.md` for anything a user would notice, in their words. Refactors, tests
  and docs don't need one.
- New dependencies must have a license that fits GPL-3.0. `deny.toml` lists the allowed ones.

## Building for each platform

### Windows

```powershell
cd app
flutter build windows --release
```

The result is in `app\build\windows\x64\runner\Release`. For the installer, get Inno Setup 6
(`winget install JRSoftware.InnoSetup`) and run this from the repository root. It writes
`dist\Phoenix-windows-x64-setup.exe`.

```powershell
powershell -ExecutionPolicy Bypass -File tools\package-windows.ps1 -Version 2.0.0
```

### Android and Android TV

```powershell
cd app
flutter build apk --release --split-per-abi --target-platform android-arm,android-arm64
```

The same APKs run on phones and TVs. Without a release keystore they are signed with the debug key,
so they can't be installed over a released version.

**JDK 21 or newer is required.** On an older one, release builds fail in `lintVitalAnalyzeRelease`
with `NoSuchMethodError: ... List.removeLast()`, while debug builds still work. The setup script
installs JDK 21. To point Flutter at it by hand, run the command below, and set `JAVA_HOME` to the
same folder for Gradle runs outside Flutter.

```powershell
flutter config --jdk-dir "C:\Program Files\Microsoft\jdk-21.<version>-hotspot"
```

**Cast conversion** needs FFmpeg programs built by `tools/build-ffmpeg-android.sh` on Linux or WSL,
with `ANDROID_NDK_HOME` set. Without them the app still builds, and casts send the original file.

### macOS

You need a Mac with Xcode, CocoaPods, Rust (through rustup) and Flutter. Only Apple Silicon is
supported. From the repository root:

```bash
rustup target add aarch64-apple-darwin
flutter config --enable-macos-desktop --enable-macos-arm64-only
(cd app && flutter pub get && flutter build macos --release)
bash tools/fetch-ffmpeg-macos.sh
bash tools/bundle-ffmpeg-macos.sh "app/build/macos/Build/Products/Release/Phoenix Player.app"
```

The last two lines add FFmpeg for cast conversion.

### iOS

On the same Mac, with Xcode's iOS platform installed:

```bash
rustup target add aarch64-apple-ios
brew install autoconf automake libtool pkgconf
bash tools/build-ffmpeg-ios.sh
(cd app && flutter pub get && flutter build ios --release --no-codesign)
```

This makes an unsigned `Runner.app` in `app/build/ios/iphoneos`. To install it, put it into a folder
named `Payload`, zip that folder as an `.ipa` and sideload it.

## Troubleshooting output

The error log in **Settings → About** saves only fixed severity, operation and failure codes, so it
is safe to paste into an issue. **Copy log** adds the app version, the last 100 groups of events with
their repeat counts, and suggested checks. Repeated warnings may be left out.

For live output, set `RUST_LOG` before starting the app. `error` and `warn` show less; `info` adds
startup and playback milestones, which never go into the saved log. The console is off by default and
uses the same fixed codes.

```powershell
$env:RUST_LOG = "info"
```

## Releases

For maintainers. The version is in `app/pubspec.yaml`, and work for it is collected in
`CHANGELOG.md` under `## [X.Y.Z] - Unreleased`.

1. Replace `Unreleased` in that heading with the date. The section becomes the release notes, and
   the build fails if it is missing, empty or still says `Unreleased`.
2. Run `tools\pre-push-check.ps1 -Release`, then commit and push to `main`.
3. Tag that commit and push the tag: `git tag vX.Y.Z`, then `git push origin vX.Y.Z`.
4. The Release workflow runs every check, builds all platforms, signs the update list, adds
   checksums and a build attestation, and creates a **draft** release. Review and publish it.

Pull requests from a branch of this repository get test builds of every platform while they carry the
`pre-release` label. Forks don't, because the builds need the repository's keys.
