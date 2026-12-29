<p align="center">
  <img src="app/assets/images/icon.png" width="96" alt="">
</p>

<h1 align="center">Phoenix Player</h1>

<p align="center">A video player for BitTorrent on desktop, phones and Android TV, built with Rust, Flutter and mpv.</p>

<p align="center">
  <a href="https://rusted-phoenix.github.io/phoenix-player/">Website</a> ·
  <a href="#download">Download</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

![Phoenix Player home screen](docs/screenshots/home.jpg)

Phoenix Player streams a torrent while it downloads, so you can start watching before
the whole file is there. Skip ahead and it fetches that part first. On a computer you can
open a `.torrent` file or a magnet link; on every device you can add Stremio addons and
play from movie and show pages.

It comes with no stream sources, has no server behind it, needs no Phoenix account and
sends no telemetry.

## Download

| Platform | File | Notes |
|---|---|---|
| Windows 10/11 (x64) | [`Phoenix-windows-x64-setup.exe`](../../releases/latest/download/Phoenix-windows-x64-setup.exe) | Installs for your user only, no admin rights needed. |
| macOS 12+ on Apple Silicon | [`Phoenix-macos-arm64.dmg`](../../releases/latest/download/Phoenix-macos-arm64.dmg) | Drag `Phoenix Player.app` to Applications. Intel Macs aren't supported. |
| Android 7.0+ | [`Phoenix-android-arm64-v8a.apk`](../../releases/latest/download/Phoenix-android-arm64-v8a.apk) | Fits almost every phone. Older 32-bit phones need [`armeabi-v7a`](../../releases/latest/download/Phoenix-android-armeabi-v7a.apk). |
| Android TV, Google TV | the same APKs | Many TVs and TV boxes run 32-bit Android: if `arm64-v8a` doesn't install, use `armeabi-v7a`. |
| iOS 15+ | [`Phoenix-ios-unsigned.ipa`](../../releases/latest/download/Phoenix-ios-unsigned.ipa) | Sideload it with AltStore, SideStore or Sideloadly. |

Windows gets the most testing. Android and iOS have been tried on real phones.

**First start.** The desktop apps aren't signed with a paid certificate, so the system
warns you once:

- **Windows:** SmartScreen says "Windows protected your PC". Click **More info → Run anyway**.
- **macOS:** go to **System Settings → Privacy & Security** and click **Open Anyway**, or run
  `xattr -dr com.apple.quarantine "/Applications/Phoenix Player.app"`.

**Updates.** Phoenix tells you when a new version is out. On Windows, macOS, Android and
Android TV it installs from inside the app; on iOS, sideload the new file.

**Coming from 1.x.** New versions install over the old one and keep your settings, library
and addons. Two things changed in 2.0: the portable Windows zip is gone, so use the
installer instead, and custom catalog addresses are ignored.

**Check a download.** Each [release](../../releases) has a `SHA256SUMS.txt`. To confirm that a
file was built by this repository's release workflow, use the GitHub CLI:
`gh attestation verify <file> --repo rusted-phoenix/phoenix-player`.

## Features

**Playback**

- mpv under the hood: HEVC, 10-bit and HDR video, MKV, and AC3/DTS/TrueHD passthrough to
  your receiver.
- The seek bar shows which parts are already downloaded. If a stream stalls, the next-best
  source gets ready in the background, so switching to it is quick.
- Subtitles from the file, from Stremio addons or from your OpenSubtitles.com account.
  **Sync automatically** matches them to the dialogue.
- Dialogue boost, audio delay, and a volume boost for quiet films. Each series remembers
  the audio and subtitles you chose.
- Casting to Chromecast and DLNA TVs. Phoenix converts what the TV can't play by itself.

**Finding something to watch**

- Personal picks ranked on your device, each with its reason. In
  **Settings → Recommendations** you decide what counts, pin or ignore titles from your
  history, and preview the result before you apply it.
- **More Like This** looks for titles that share what a film is really about, not just its
  genre or a famous actor.
- **New episodes** on Home shows what to watch next in the shows you follow. Movies that
  aren't out yet carry an **Upcoming** badge.
- With TMDB: browse by genre, studio or network, and decade, see a movie's whole collection,
  and find lesser-known films in **Hidden gems**.

**Your library**

- Resume points, watched markers, favorites, and optional two-way sync with Trakt.tv.
- A VPN kill switch that pauses every torrent while your VPN is down.
- In English, German, Spanish, French and Italian.

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/player.jpg" alt="Playing Sintel, with the downloaded parts on the seek bar"></td>
    <td width="50%"><img src="docs/screenshots/for-you.jpg" alt="Personal picks, each with its reason"></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/show.jpg" alt="Show page with watched episodes"></td>
    <td><img src="site/img/shots/tv-home-half.webp" alt="Home on Android TV"></td>
  </tr>
</table>

<p align="center">
  <img src="site/img/shots/phone-home-half.webp" width="24%" alt="Home on a phone">
  <img src="site/img/shots/phone-movies-half.webp" width="24%" alt="Movies on a phone, top rated of the 1920s">
  <img src="site/img/shots/phone-film-half.webp" width="24%" alt="A movie page on a phone">
  <img src="site/img/shots/phone-tune-half.webp" width="24%" alt="Recommendation settings on a phone">
</p>

<sub>The screenshots show version 2.0 with a sample library. Its films are free to share: the
Blender Foundation open movies <a href="https://durian.blender.org/">Sintel</a>, Cosmos
Laundromat and Tears of Steel (CC BY), the series Pioneer One by Josh Bernhard and Bracey
Smith (CC BY-NC-SA), and films in the US public domain.</sub>

### What works where

Browsing, streaming from addons, recommendations, subtitles and Trakt work everywhere. The
rest depends on the device:

| | Windows, macOS | Android, iOS | Android TV |
|---|:---:|:---:|:---:|
| Open `.torrent` files and magnet links | ✓ | – | – |
| Downloads page | ✓ | – | – |
| Load a subtitle file from the device | ✓ | – | – |
| Styled (ASS) and picture (PGS) subtitles as the file has them | ✓ | – | – |
| Hand off to VLC or mpv | ✓ | – | – |
| Mini player, playback stats, keyboard shortcuts (press `?`) | ✓ | – | – |
| Download the next episode in advance | ✓ | ✓ | – |
| Cast to Chromecast and DLNA | ✓ | ✓ | – |
| Screens made for the remote, setup from your phone | – | – | ✓ |

## Sources

Phoenix Player comes with no stream sources. There are two ways to play something:

- **On a computer,** drag a `.torrent` file or magnet link onto the window, or paste a link
  under **Downloads**.
- **On any device,** add a Stremio addon under **Settings → Sources & addons**. Its streams
  then show on movie and show pages. Use a public addon you trust or run your own, for example
  `http://127.0.0.1:7000/manifest.json`.

Phoenix plays torrent streams only. It skips web links (HTTP or debrid) that an addon returns.

You can export your stream and subtitle addons as JSON and import them on another device:

```json
{
  "stream_addons": ["https://addon.example/manifest.json"],
  "subtitle_addons": ["https://opensubtitles-v3.strem.io"]
}
```

**Movie and show information** comes from TMDB. Under **Settings → Sources & addons →
Metadata source** you can use your own TMDB token or switch to Cinemeta. Episode lists
normally come from Cinemeta in both cases, so episode numbers match your addons and watch
history.

**Trakt** needs a free Trakt app of your own. **Settings → Accounts** walks you through it;
you make it once and use the same Client ID on all your devices.

Plenty of video is legally shared over BitTorrent: open films like Sintel and Big Buck
Bunny, public-domain movies, much of the Internet Archive, conference talks, and your own
recordings. Only stream what you have the right to watch.

## Common questions

**Why does a movie page show no sources?** You haven't added a stream addon yet, or yours
has nothing for that title. Problems with what an addon returns go to that addon's author.

**Can I open a magnet link on my phone or TV?** Not at the moment. There, streams come from
addons.

**Does Phoenix upload?** Yes, while you watch, as BitTorrent apps normally do. Turn off
**Allow seeding while streaming** in Settings and almost nothing is uploaded. Finished
downloads are shared only if you switch on **Keep sharing downloaded files**.

**Where is my data, and how do I remove it?** Uninstalling on Windows keeps your settings and
history in `%LOCALAPPDATA%\Phoenix Player`. Delete that folder to start fresh.

**How do I report a problem?** Open an [issue](../../issues/new/choose) and paste the log from
**Settings → About → Copy log**. It holds only fixed codes and the app version, nothing
personal and no addon details.

## Privacy

- **No middleman.** Requests go straight from your device to TMDB or Cinemeta, your addons,
  the subtitle services and Trakt. Nothing passes through a server of ours.
- **BitTorrent is public.** Other peers in a swarm see your IP address, and you upload to them
  while you watch (see above). Use a VPN if that matters to you. The VPN kill switch in
  Settings pauses torrents when the VPN drops, but doesn't route traffic through it.
- **Recommendations are made on your device.** To learn about your titles, Phoenix looks them
  up at the metadata source and keeps the details locally. With TMDB it also searches for
  subjects that recur in your library; those searches contain only subject IDs. Your settings,
  pins and ignored titles never leave the device.
- **Search happens on your device first.** What you type goes to TMDB or Cinemeta only when you
  press Enter, or when nothing on your device matches. For this the app downloads a list of
  well-known titles. Nothing you searched for is saved.
- **Wikidata** is asked about themes only in Cinemeta mode, by IMDb ID, for titles you open,
  More Like This candidates and public lists. Facts about the 33,000 best-known titles come
  with the app and need no request. Your watch history is never sent to Wikidata.
- **Update check.** Shortly after launch Phoenix asks GitHub whether a newer release exists.
  It downloads nothing until you press **Update now**, and installs the file only if its checksum
  is signed with the project's update key. You can turn the check off in **Settings → Updates**.
- **Credentials** (TMDB token, Trakt, OpenSubtitles.com) and the addresses of your addons are
  kept in Windows Credential Manager, the iOS Keychain, or private app storage on Android and
  macOS.
- **The error log** stays on your device. It stores fixed codes, never error texts, titles,
  addon details or device information.

## How it works

The interface is written in Flutter and everything behind it in Rust. When you press play,
librqbit starts the torrent and a small HTTP server on your device offers the video file. mpv
reads from that address like any other web video. When you seek, mpv asks for a different part
of the file, and the torrent engine fetches those pieces first. A random token in the address
keeps other devices on your network from reading streams they weren't handed.

| Part | Built with |
|---|---|
| Core | Rust, one crate per job (`crates/`) |
| Interface | Flutter, Riverpod, `go_router` (`app/`) |
| Bridge between them | `flutter_rust_bridge` |
| Player | libmpv through `media_kit` |
| BitTorrent | librqbit |
| Cast conversion | FFmpeg |

[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) goes through the crates, casting and the platforms
in detail.

## Building and contributing

On Windows, this installs the toolchain and starts the app:

```powershell
powershell -ExecutionPolicy Bypass -File tools\setup-windows.ps1
# open a new terminal, then:
cd app
flutter run -d windows
```

A build of your own has no TMDB token and uses Cinemeta until you add one.
[CONTRIBUTING.md](CONTRIBUTING.md) covers that, the macOS, iOS and Android builds, tests,
translations and releases.

Please don't post links to addons, trackers or torrents in issues or pull requests. They'll
be removed.

## Credits

Built on [mpv](https://mpv.io/), [FFmpeg](https://ffmpeg.org/),
[librqbit](https://github.com/ikatson/rqbit),
[media_kit](https://github.com/media-kit/media-kit), [Flutter](https://flutter.dev/),
[flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge) and the
[Stremio addon protocol](https://github.com/Stremio/stremio-addon-sdk).

Titles, artwork and ratings come from [TMDB](https://www.themoviedb.org/) or Cinemeta,
subtitles from [OpenSubtitles](https://www.opensubtitles.com/), watch history sync from
[Trakt](https://trakt.tv/), and facts about films and series from
[Wikidata](https://www.wikidata.org).

This product uses the TMDB API but is not endorsed or certified by TMDB.

## Legal

Phoenix Player is a general-purpose BitTorrent video player and Stremio protocol client.
This repository doesn't host, index or link to any media, torrents, magnet links or addons.

Whatever torrents, magnet links or addons you open are your choice and come from third
parties this project doesn't control. You're responsible for following the copyright law
where you live.

Phoenix Player isn't affiliated with TMDB, Stremio, Trakt, OpenSubtitles or IMDb. Their names
are used only to describe compatibility.

If you think a file in this repository infringes your rights,
[open an issue](../../issues/new/choose) and it will be looked at and removed if needed.

## License

[GPL-3.0-or-later](LICENSE). The bundled facts about films and series come from Wikidata and
are in the public domain (CC0).
