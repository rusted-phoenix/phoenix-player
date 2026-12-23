import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart' show TargetPlatform, debugDefaultTargetPlatformOverride;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:media_kit/media_kit.dart' show SubtitleTrack;
import 'package:phoenix/features/diagnostics/application/error_report.dart';
import 'package:phoenix/app/app.dart';
import 'package:phoenix/app/provider_cache.dart';
import 'package:phoenix/features/accounts/application/accounts_providers.dart';
import 'package:phoenix/features/accounts/presentation/accounts_section.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/details/presentation/source_picker.dart';
import 'package:phoenix/features/details/presentation/show_details_screen.dart' show showDetailProvider;
import 'package:phoenix/features/downloads/application/drop_providers.dart';
import 'package:phoenix/features/player/application/next_episode.dart';
import 'package:phoenix/features/player/application/source_fallback.dart';
import 'package:phoenix/features/player/application/stall_monitor.dart';
import 'package:phoenix/features/player/application/stream_ids.dart';
import 'package:phoenix/features/player/application/subtitle_selection.dart';
import 'package:phoenix/features/player/application/track_labels.dart';
import 'package:phoenix/features/player/presentation/player_screen.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart';
import 'package:phoenix/features/update/application/update_providers.dart';
import 'package:phoenix/features/update/presentation/update_notice_host.dart';
import 'package:phoenix/features/update/presentation/update_status_row.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/accounts.dart' as accounts_api;
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/src/rust/api/discover.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/api/update.dart'
    show
        UpdateCheckItem,
        UpdateDownloadPhase,
        UpdateDownloadStatus,
        UpdateFailure,
        UpdateInstallMethod;
import 'package:phoenix/features/update/application/update_installer.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart';
import 'package:phoenix/ui/desktop/desktop_downloads_screen.dart';
import 'package:phoenix/ui/desktop/desktop_home_screen.dart';
import 'package:phoenix/ui/desktop/desktop_movie_details.dart';
import 'package:phoenix/ui/desktop/desktop_settings_screen.dart';
import 'package:phoenix/ui/desktop/desktop_shell.dart';
import 'package:phoenix/ui/desktop/desktop_shortcuts_dialog.dart';
import 'package:phoenix/ui/desktop/desktop_show_details.dart';
import 'package:phoenix/ui/desktop/desktop_wallpaper.dart';
import 'package:phoenix/ui/desktop/details_common.dart';
import 'package:phoenix/ui/desktop/window_chrome.dart';
import 'package:phoenix/ui/theme/phoenix_glass.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/mobile/mobile_browse_screen.dart';
import 'package:phoenix/ui/mobile/mobile_details_screens.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/mobile/mobile_shell.dart';
import 'package:phoenix/ui/mobile/mobile_widgets.dart' show kMobileTopBarHeight;
import 'package:phoenix/ui/mobile/mobile_glass_header.dart';
import 'package:phoenix/ui/mobile/mobile_settings_sections.dart';

class _FakeBrowseNotifier extends BrowseNotifier {
  _FakeBrowseNotifier(super.query, this._result);

  final Future<BrowsePage> Function(BrowseQuery query) _result;

  @override
  Future<BrowsePage> build() => _result(query);
}

class _FixedContinueWatching extends ContinueWatchingNotifier {
  _FixedContinueWatching(this._initial);

  final List<WatchProgressItem> _initial;

  @override
  List<WatchProgressItem> build() => _initial;
}

const _hash720 = '1111111111111111111111111111111111111111';
const _hash1080 = '2222222222222222222222222222222222222222';

const _sampleSource720 = SourceItem(
  magnet: 'magnet:?xt=urn:btih:$_hash720',
  quality: '720p',
  height: 720,
  language: 'en',
  seeds: 42,
  peers: 10,
  title: 'Sintel.2010.720p.OpenMovie',
);

const _sampleSource1080 = SourceItem(
  magnet: 'magnet:?xt=urn:btih:$_hash1080',
  quality: '1080p',
  height: 1080,
  language: 'en',
  seeds: 5452,
  peers: 800,
  title: 'Sintel.2010.1080p.OpenMovie',
);

const _sampleMovie = MovieItem(
  imdbId: 'tt1727587',
  title: 'Sintel',
  year: 2010,
  synopsis: 'A young woman searches for her lost dragon friend across a dangerous world.',
  runtimeMinutes: 15,
  genres: ['Animation', 'Fantasy'],
  rating: 7.5,
  certification: 'PG',
  trailer: 'https://www.youtube.com/watch?v=eRsGyueVLvQ',
  directors: ['Colin Levy'],
  cast: ['Halina Reijn', 'Thom Hoffman'],
  sources: [_sampleSource720, _sampleSource1080],
);

const _sampleShow = ShowItem(
  imdbId: 'tt0000001',
  title: 'Mini Series',
  numSeasons: 1,
  rating: 8.1,
);

void main() {
  group('formatBytes & playback helpers', () {
    test('formats units cleanly', () {
      expect(formatBytes(0), '0 B');
      expect(formatBytes(512), '512 B');
      expect(formatBytes(1024), '1.0 KB');
      expect(formatBytes(1536 * 1024), '1.5 MB');
      expect(formatBytes(2.4 * 1024 * 1024 * 1024), '2.4 GB');
    });

    test('playback rate labels drop a trailing zero', () {
      expect(formatPlaybackRate(1), '1×');
      expect(formatPlaybackRate(2), '2×');
      expect(formatPlaybackRate(1.5), '1.5×');
      expect(formatPlaybackRate(0.75), '0.75×');
      expect(formatPlaybackRate(1.25), '1.25×');
    });

    test('extractInfoHash is stable across repeated (cached) lookups', () {
      const upper = 'magnet:?xt=urn:btih:A111111111111111111111111111111111111111&dn=Sintel';
      for (var i = 0; i < 3; i++) {
        expect(extractInfoHash(upper), 'a111111111111111111111111111111111111111');
        expect(extractInfoHash('magnet:?dn=no-hash'), isNull);
      }
      // More distinct magnets than the cache holds: old entries are evicted, results stay right.
      for (var i = 0; i < 3000; i++) {
        final hex = i.toRadixString(16).padLeft(40, '0');
        expect(extractInfoHash('magnet:?xt=urn:btih:$hex'), hex);
      }
      expect(extractInfoHash(upper), 'a111111111111111111111111111111111111111');
    });

    test('stream ids of one season pack share a torrent', () {
      expect(torrentOfStream('3/7'), '3');
      expect(torrentOfStream('12'), '12');
      // Episode 2 of the pack preloaded while episode 1 plays: same torrent, keep it.
      expect(sharesTorrentWith('3/0', ['3/1']), isTrue);
      expect(sharesTorrentWith('3/0', [null, '4/0']), isFalse);
      expect(sharesTorrentWith('31/0', ['3/0']), isFalse);
    });

    test('stall monitor reports a stall only while the player waits without new data', () {
      final m = StallMonitor(noDataLimitSecs: 3, openingLimitSecs: 2);
      StallReason? tick(int bytes, {bool waiting = true, int peers = 4, bool blocked = false}) =>
          m.tick(downloaded: bytes, size: 1000, peersLive: peers, waiting: waiting, blocked: blocked);
      // Data flowing: never a stall.
      for (var b = 10; b < 60; b += 10) {
        expect(tick(b), isNull);
      }
      // No new bytes, but playing from the buffer: leave it alone.
      expect(tick(50, waiting: false), isNull);
      expect(tick(50, waiting: false), isNull);
      expect(tick(50, waiting: false), isNull);
      // Buffering with no data for >= 3 s: stall (peers connected → noData).
      expect(tick(50), StallReason.noData);
      expect(tick(50, peers: 0), StallReason.noPeers);
      // "Keep waiting" silences it until data flows again.
      m.dismiss();
      expect(tick(50), isNull);
      expect(tick(60), isNull);
      for (var i = 0; i < 2; i++) {
        expect(tick(60), isNull);
      }
      expect(tick(60), StallReason.noData);
      // VPN kill switch holding torrents paused is not a stall.
      expect(tick(60, blocked: true), isNull);
      expect(tick(60), isNull);
      // A finished file never stalls.
      for (var i = 0; i < 5; i++) {
        expect(tick(1000), isNull);
      }
      // Opening: stall after the opening limit, unless blocked.
      m.reset();
      expect(m.tickOpening(), isNull);
      expect(m.tickOpening(), StallReason.noPeers);
      expect(m.tickOpening(blocked: true), isNull);
      expect(m.openingSecs, 0);
    });

    test('fallback source skips the current and tried torrents and dead swarms', () {
      const dead = SourceItem(
        magnet: 'magnet:?xt=urn:btih:3333333333333333333333333333333333333333',
        quality: '1080p',
        height: 1080,
        seeds: 0,
        peers: 0,
      );
      const uhd = SourceItem(
        magnet: 'magnet:?xt=urn:btih:4444444444444444444444444444444444444444',
        quality: '2160p',
        height: 2160,
        seeds: 900,
        peers: 50,
      );
      final calls = <(List<SourceItem>, int)>[];
      SourceItem? pick(List<SourceItem> pool, int maxHeight) {
        calls.add((pool, maxHeight));
        final under = pool.where((s) => s.height <= maxHeight).toList()
          ..sort((a, b) => b.seeds.compareTo(a.seeds));
        return under.isNotEmpty ? under.first : pool.first;
      }

      final all = [_sampleSource1080, _sampleSource720, dead, uhd, _sampleSource720];
      // Playing the 1080p: the 720p is the best live source no higher than 1080p.
      expect(
        pickFallbackSource(current: _sampleSource1080, alternatives: all, tried: {}, pick: pick),
        _sampleSource720,
      );
      expect(calls.last.$2, 1080);
      // Dead and duplicate torrents never reach the ranking.
      expect(calls.last.$1, [_sampleSource720, uhd]);
      // After the 720p failed too, only the 4K is left.
      expect(
        pickFallbackSource(
          current: _sampleSource1080,
          alternatives: all,
          tried: {sourceKey(_sampleSource720)},
          pick: pick,
        ),
        uhd,
      );
      // Nothing left.
      expect(
        pickFallbackSource(
          current: _sampleSource1080,
          alternatives: [_sampleSource1080],
          tried: {},
          pick: pick,
        ),
        isNull,
      );
    });

    test('PlayRequest.withSource keeps the title and episode', () {
      const req = PlayRequest(
        title: 'Show · S01E02',
        source: _sampleSource1080,
        season: 1,
        episode: 2,
        imdbId: 'tt0000001',
        fileIndex: 4,
        alternatives: [_sampleSource1080, _sampleSource720],
      );
      final swapped = req.withSource(_sampleSource720, resumePositionSecs: 600);
      expect(swapped.source, _sampleSource720);
      expect(swapped.title, req.title);
      expect(swapped.season, 1);
      expect(swapped.episode, 2);
      expect(swapped.resumePositionSecs, 600);
      // The old torrent's file index must not carry over to another torrent.
      expect(swapped.fileIndex, isNull);
      expect(swapped.alternatives, req.alternatives);
      expect(swapped.progressKey, 'tt0000001:S01E02#$_hash720');
    });

    test('next episode crosses seasons and skips specials and unaired episodes', () {
      EpisodeItem ep(int s, int e, {int? aired}) =>
          EpisodeItem(season: s, episode: e, title: '', overview: '', firstAired: aired, sources: const []);
      final list = [ep(0, 1), ep(1, 1), ep(1, 2), ep(2, 1), ep(2, 2, aired: 2000), ep(1, 3)];
      (int, int)? after(int s, int e, {int now = 1000}) {
        final n = nextEpisodeAfter(list, s, e, nowUnixSecs: now);
        return n == null ? null : (n.season, n.episode);
      }

      expect(after(1, 1), (1, 2));
      expect(after(1, 2), (1, 3));
      expect(after(1, 3), (2, 1));
      // S02E02 airs in the future: nothing to download yet.
      expect(after(2, 1), isNull);
      expect(after(2, 1, now: 3000), (2, 2));
      expect(episodeLabel(2, 10), 'S02E10');
    });

    test('next episode prefers the season pack that is already playing', () {
      const pack = SourceItem(
        magnet: 'magnet:?xt=urn:btih:$_hash720',
        quality: '720p',
        height: 720,
        seeds: 3,
        peers: 0,
        fileIndex: 7,
      );
      SourceItem? pick(List<SourceItem> pool, int maxHeight) =>
          pool.where((s) => s.height <= maxHeight).firstOrNull ?? pool.first;
      // The same torrent wins even over a healthier one.
      expect(
        pickNextEpisodeSource(
          sources: [_sampleSource1080, pack],
          current: _sampleSource720,
          pick: pick,
        ),
        pack,
      );
      // Otherwise: best source no higher than the current quality.
      expect(
        pickNextEpisodeSource(
          sources: [_sampleSource1080, _sampleSource720],
          current: const SourceItem(
            magnet: 'magnet:?xt=urn:btih:5555555555555555555555555555555555555555',
            quality: '720p',
            height: 720,
            seeds: 1,
            peers: 0,
          ),
          pick: pick,
        ),
        _sampleSource720,
      );
      expect(pickNextEpisodeSource(sources: const [], current: _sampleSource720, pick: pick), isNull);
    });

    group('lookUpNextEpisode', () {
      const e1 = EpisodeItem(season: 1, episode: 1, title: '', overview: '', sources: []);
      const e2 = EpisodeItem(season: 1, episode: 2, title: '', overview: '', sources: []);
      SourceItem? first(List<SourceItem> pool, int maxHeight) => pool.firstOrNull;

      Future<NextEpisodePick?> lookUp({
        required bool Function() stillWanted,
        required bool Function(SourceItem) Function() readFits,
        void Function()? whileLoadingSources,
      }) =>
          lookUpNextEpisode(
            season: 1,
            episode: 1,
            current: _sampleSource720,
            nowUnixSecs: 0,
            loadEpisodes: () async => const [e1, e2],
            loadSources: (next) async {
              whileLoadingSources?.call();
              return const [_sampleSource1080, _sampleSource720];
            },
            stillWanted: stillWanted,
            readFits: readFits,
            pick: first,
          );

      test('picks the next episode and a torrent that fits', () async {
        final found = await lookUp(
          stillWanted: () => true,
          readFits: () => (s) => s.height <= 720,
        );
        expect(found?.episode, e2);
        expect(found?.source, _sampleSource720);
        expect(found?.sources, [_sampleSource1080, _sampleSource720]);
      });

      test('the player closing mid-lookup stops it before the space check is read', () async {
        // Reading a closed page's providers throws ("Using ref when a widget ...
        // unmounted"); the lookup must stop instead.
        var open = true;
        var fitsRead = false;
        final found = await lookUp(
          stillWanted: () => open,
          whileLoadingSources: () => open = false,
          readFits: () {
            fitsRead = true;
            throw StateError('ref read after the page closed');
          },
        );
        expect(found, isNull);
        expect(fitsRead, isFalse);
      });
    });

    test('formatTimestamp and PlayRequest.progressKey scope movie & episode keys per torrent', () {
      expect(formatTimestamp(65), '1:05');
      expect(formatTimestamp(3661), '1:01:01');
      expect(extractInfoHash(_sampleSource1080.magnet), _hash1080);
      const movieReq = PlayRequest(
        title: 'Sintel',
        source: _sampleSource1080,
        imdbId: 'tt1727587',
      );
      expect(movieReq.progressKey, 'tt1727587#$_hash1080');
      const epReq = PlayRequest(
        title: 'Show · S02E05',
        source: _sampleSource720,
        imdbId: 'tt9999999',
        season: 2,
        episode: 5,
      );
      expect(epReq.progressKey, 'tt9999999:S02E05#$_hash720');
    });

    // Regression: the player body was a loose Stack inside Scaffold (loose
    // constraints). With the buffering slot collapsed to SizedBox.shrink() the
    // Stack sized itself to 0x0, so Positioned.fill(Video) got 0x0 → black
    // screen with audio (only visible while the centered OSD pill expanded it).
    testWidgets('PlayerStage keeps the video slot full-size when overlays collapse', (
      tester,
    ) async {
      const videoKey = Key('video-slot');
      await tester.pumpWidget(
        const MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: Scaffold(
            body: PlayerStage(
              children: [
                Positioned.fill(
                  child: ColoredBox(key: videoKey, color: Colors.white),
                ),
                SizedBox.shrink(), // hidden buffering spinner
              ],
            ),
          ),
        ),
      );
      final screen = tester.getSize(find.byType(Scaffold));
      expect(screen.width, greaterThan(0));
      expect(tester.getSize(find.byKey(videoKey)), screen);
    });

    test('Compatibility video mode, subtitle style, and window bounds survive store round-trip', () {
      expect(const AppSettings().softwareVideoRendering, isFalse);
      final on = const AppSettings().copyWith(
        softwareVideoRendering: true,
        defaultSubtitleLanguage: () => 'en',
        subtitleScalePct: 125,
        subtitleColor: '#F5D76E',
        subtitleBackground: 'box',
        audioPassthrough: true,
        windowX: () => 120,
        windowY: () => 80,
        windowWidth: () => 1440,
        windowHeight: () => 900,
        windowMaximized: true,
        streamAddons: const ['https://stream.example.test'],
        subtitleAddons: const ['https://subs.example.test'],
        metadataSource: MetadataSourceChoice.cinemeta,
      );
      final back = AppSettings.fromStored(on.toStored());
      expect(back.softwareVideoRendering, isTrue);
      expect(back.defaultSubtitleLanguage, 'en');
      expect(back.subtitleScalePct, 125);
      expect(back.subtitleColor, '#F5D76E');
      expect(back.subtitleBackground, 'box');
      expect(back.audioPassthrough, isTrue);
      expect(back.windowWidth, 1440);
      expect(back.windowMaximized, isTrue);
      expect(back.streamAddons, const ['https://stream.example.test']);
      expect(back.subtitleAddons, const ['https://subs.example.test']);
      expect(back.metadataSource, MetadataSourceChoice.cinemeta);
      expect(const AppSettings().metadataSource, MetadataSourceChoice.tmdb);
      expect(back.hasConfiguredStreamSources, isTrue);
      expect(const AppSettings().hasConfiguredStreamSources, isFalse);
      expect(const AppSettings().subtitleAddons, const [kDefaultSubtitleAddon]);
      expect(back.copyWith(language: 'Spanish').softwareVideoRendering, isTrue);
    });

    test('pinResumableSources pins resumable torrents (newest first), keeps peer order', () {
      final a = SourceItem(
        magnet: 'magnet:?xt=urn:btih:${'a' * 40}',
        quality: '1080p',
        height: 1080,
        seeds: 900,
        peers: 9,
      );
      final b = SourceItem(
        magnet: 'magnet:?xt=urn:btih:${'b' * 40}',
        quality: '720p',
        height: 720,
        seeds: 50,
        peers: 5,
      );
      final c = SourceItem(
        magnet: 'magnet:?xt=urn:btih:${'c' * 40}',
        quality: '2160p',
        height: 2160,
        seeds: 20,
        peers: 2,
      );
      final d = SourceItem(
        magnet: 'magnet:?xt=urn:btih:${'d' * 40}',
        quality: '480p',
        height: 480,
        seeds: 10,
        peers: 1,
      );
      WatchProgressItem prog(String h, int pos, int at) => WatchProgressItem(
        key: 'tt1#$h',
        media: LibraryEntry.movie(_sampleMovie).stored,
        infoHash: h,
        positionSecs: pos,
        durationSecs: 6000,
        updatedAt: at,
      );
      final byHash = {
        'c' * 40: prog('c' * 40, 300, 10),
        'b' * 40: prog('b' * 40, 120, 20), // most recent
        'd' * 40: prog('d' * 40, 1, 30), // < kMinResumeSecs: not resumable, not pinned
      };
      expect(pinResumableSources([a, b, c, d], byHash), [b, c, a, d]);
      expect(pinResumableSources([a, d], const {}), [a, d]);
    });

    test('defaultQualityFilter picks preferred height, else closest lower, else All', () {
      const hd = SourceItem(magnet: 'm1', quality: '1080p', height: 1080, seeds: 1, peers: 0);
      const sd = SourceItem(magnet: 'm2', quality: '720p', height: 720, seeds: 1, peers: 0);
      const uhd = SourceItem(magnet: 'm3', quality: '2160p', height: 2160, seeds: 1, peers: 0);
      expect(defaultQualityFilter([sd, hd, uhd], 1080), '1080p');
      expect(defaultQualityFilter([sd, uhd], 1080), '720p');
      expect(defaultQualityFilter([uhd], 1080), isNull);
      expect(defaultQualityFilter([sd, hd, uhd], 2160), '2160p');
      expect(defaultQualityFilter(const [], 1080), isNull);
    });

    testWidgets('TorrentSourcesList shows 8 rows plus "Show all" and never hides the selection', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1400);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final sources = [
        for (var i = 0; i < 12; i++)
          SourceItem(
            magnet: 'magnet:?xt=urn:btih:${'$i'.padLeft(40, 'a')}',
            title: 'Sintel.Row$i',
            quality: '1080p',
            height: 1080,
            seeds: 100 - i,
            peers: 0,
          ),
      ];
      Future<void> pumpList(SourceItem? selected) => tester.pumpWidget(
        MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: Scaffold(
            body: SingleChildScrollView(
              child: TorrentSourcesList(
                sources: sources,
                loading: false,
                selected: selected,
                progressByHash: const {},
                cachedHashes: const {},
                onSelect: (_) {},
                onDoubleTapPlay: (_) {},
              ),
            ),
          ),
        ),
      );

      await pumpList(sources.first);
      // No nested scroll view inside the page.
      expect(
        find.descendant(of: find.byType(TorrentSourcesList), matching: find.byType(Scrollable)),
        findsNothing,
      );
      expect(find.text('Sintel.Row7'), findsOneWidget);
      expect(find.text('Sintel.Row8'), findsNothing);
      expect(find.text('Show all 12 sources'), findsOneWidget);

      await tester.tap(find.text('Show all 12 sources'));
      await tester.pump();
      expect(find.text('Sintel.Row11'), findsOneWidget);
      expect(find.text('Show all 12 sources'), findsNothing);

      // A selection beyond the first 8 rows stays visible when collapsed.
      await tester.pumpWidget(const SizedBox());
      await pumpList(sources[10]);
      expect(find.text('Sintel.Row10'), findsOneWidget);
      expect(find.text('Sintel.Row11'), findsNothing);
    });

    test('qualitiesFor keeps a stable chip order when HD and 720p share a height', () {
      const p480 = SourceItem(magnet: 'm1', quality: '480p', height: 480, seeds: 1, peers: 0);
      const p720 = SourceItem(magnet: 'm2', quality: '720p', height: 720, seeds: 1, peers: 0);
      const hd = SourceItem(magnet: 'm3', quality: 'HD', height: 720, seeds: 1, peers: 0);
      const p1080 = SourceItem(magnet: 'm4', quality: '1080p', height: 1080, seeds: 1, peers: 0);
      const order = ['480p', '720p', 'HD', '1080p'];
      expect(qualitiesFor([hd, p1080, p720, p480]), order);
      expect(qualitiesFor([p720, hd, p480, p1080]), order);
      expect(qualitiesFor([p1080, p480, hd, p720, hd]), order);
    });

    // Real mpv track data: untagged 1080p audio, and a tagged 2160p MKV.
    test('describeTrack gives readable audio/subtitle labels', () {
      expect(
        describeTrack(number: 1, codec: 'aac', channels: '5.1', channelCount: 6),
        'Track 1 · AAC · 5.1',
      );
      expect(
        describeTrack(number: 1, language: 'eng', codec: 'aac', channels: 'unknown6', channelCount: 6),
        'English · AAC · 5.1',
      );
      expect(
        describeTrack(number: 3, language: 'fre', title: 'Canadian', codec: 'subrip', isAudio: false),
        'French · Canadian · SRT',
      );
      expect(
        describeTrack(number: 1, language: 'eng', title: 'English', codec: 'eac3', channelCount: 8),
        'English · Dolby Digital Plus · 7.1',
      );
      expect(describeTrack(number: 2, language: 'und', isAudio: false), 'Track 2');
      expect(languageName('kat'), 'Georgian');
      expect(languageName('xyz'), 'XYZ');
      expect(subtitleLangMatches('eng', 'en'), isTrue);
      expect(subtitleLangMatches('kat', 'ka'), isTrue);
      expect(subtitleLangMatches('pt-br', 'pob'), isTrue);
      expect(subtitleLangMatches('fre', 'en'), isFalse);
      expect(subtitleLangMatches('und', 'en'), isFalse);
    });

    test('friendlyAccountError strips backtraces and explains bad Trakt keys', () {
      expect(
        friendlyAccountError(
          'Trakt returned HTTP 401: {"error":"invalid_client"}\n\nStack backtrace:\n 0: <unknown>',
        ),
        contains('Settings → Accounts'),
      );
      expect(
        friendlyAccountError('OpenSubtitles.com HTTP 403 Forbidden'),
        contains('HTTP 403'),
      );
      expect(friendlyAccountError('offline\nStack backtrace:\n 0: x'), 'offline');
    });

    test('drop helpers classify .torrent & subtitle files and parse CLI torrent paths', () {
      expect(classifyDroppedPath(r'C:\Downloads\Movie.TORRENT'), DroppedFileKind.torrent);
      expect(classifyDroppedPath('/tmp/subs.srt'), DroppedFileKind.subtitle);
      expect(classifyDroppedPath('/tmp/subs.vtt'), DroppedFileKind.subtitle);
      expect(classifyDroppedPath('/tmp/notes.txt'), DroppedFileKind.unsupported);

      final picked = pickDroppedFile([r'C:\a.srt', r'C:\b.torrent']);
      expect(picked, isNotNull);
      expect(picked!.kind, DroppedFileKind.torrent);
      expect(picked.path, r'C:\b.torrent');

      expect(parseLaunchTorrentPath(const [r'C:\Downloads\test.torrent']), r'C:\Downloads\test.torrent');
      expect(parseLaunchTorrentPath(const ['--open-torrent', r'C:\a.torrent']), r'C:\a.torrent');
      expect(parseLaunchTorrentPath(const ['--play', 'magnet:?xt=urn:btih:abc']), isNull);
    });

    test('magnetFromDroppedText finds a magnet link in dropped link or text', () {
      const magnet = 'magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Sintel';
      // A browser link drop: the URL format, then the same link as plain text.
      expect(magnetFromDroppedText('$magnet\n$magnet'), magnet);
      expect(magnetFromDroppedText('  watch this: <$magnet> now'), magnet);
      expect(magnetFromDroppedText('MAGNET:?xt=urn:btih:abc'), 'MAGNET:?xt=urn:btih:abc');
      expect(magnetFromDroppedText('https://video.example.test/page'), isNull);
      expect(magnetFromDroppedText('magnet:?dn=no-hash'), isNull);
      expect(magnetFromDroppedText(''), isNull);
      expect(magnetFromDroppedText(null), isNull);
    });

    test('sanitizeWindowBounds keeps valid multi-monitor bounds and rejects minimized sentinels', () {
      final normal = sanitizeWindowBounds(x: -1200, y: 80, width: 1440, height: 900);
      expect(normal, isNotNull);
      expect(normal!.x, -1200);
      expect(normal.width, 1440);
      expect(normal.maximized, isFalse);

      // Windows minimized sentinel (-32000) drops position safely while keeping size.
      final minimizedPos = sanitizeWindowBounds(x: -32000, y: -32000, width: 1400, height: 860);
      expect(minimizedPos, isNotNull);
      expect(minimizedPos!.x, isNull);
      expect(minimizedPos.width, 1400);

      // Undersized non-maximized bounds are ignored; maximized flag alone still restores.
      expect(sanitizeWindowBounds(width: 400, height: 300), isNull);
      expect(sanitizeWindowBounds(maximized: true)?.maximized, isTrue);
    });

    test('pickInitialEpisode jumps to next unwatched episode and honors active resume', () {
      const eps = [
        EpisodeItem(season: 1, episode: 1, title: 'E1', overview: '', sources: []),
        EpisodeItem(season: 1, episode: 2, title: 'E2', overview: '', sources: []),
        EpisodeItem(season: 2, episode: 1, title: 'E3', overview: '', sources: []),
      ];
      // Nothing watched yet -> the very first episode (S01E01), not the latest season
      expect(
        pickInitialEpisode(
          allEpisodes: eps,
          lastProgress: null,
          watchedEpisodes: const {},
          showImdbId: 'tt1',
        ),
        (season: 1, episode: 1),
      );
      // Specials (season 0) are skipped for the start point
      expect(
        pickInitialEpisode(
          allEpisodes: const [
            EpisodeItem(season: 0, episode: 1, title: 'Special', overview: '', sources: []),
            ...eps,
          ],
          lastProgress: null,
          watchedEpisodes: const {},
          showImdbId: 'tt1',
        ),
        (season: 1, episode: 1),
      );
      // Watched S01E01 -> jumps straight to S01E02
      expect(
        pickInitialEpisode(
          allEpisodes: eps,
          lastProgress: null,
          watchedEpisodes: {episodeWatchedKey('tt1', 1, 1)},
          showImdbId: 'tt1',
        ),
        (season: 1, episode: 2),
      );
      // Watched all of S01 -> jumps to S02E01
      expect(
        pickInitialEpisode(
          allEpisodes: eps,
          lastProgress: null,
          watchedEpisodes: {episodeWatchedKey('tt1', 1, 1), episodeWatchedKey('tt1', 1, 2)},
          showImdbId: 'tt1',
        ),
        (season: 2, episode: 1),
      );
    });

    test('parseLaunchMovieId accepts only IMDb ids', () {
      expect(parseLaunchMovieId(const ['--open-movie', 'tt33764258']), 'tt33764258');
      expect(parseLaunchMovieId(const ['--open-movie', 'oops']), isNull);
      expect(parseLaunchMovieId(const ['--open-movie']), isNull);
      expect(parseLaunchMovieId(const []), isNull);
    });

    test('parseLaunchPlayRequest reads --play / --title', () {
      expect(parseLaunchPlayRequest(const []), isNull);
      expect(parseLaunchPlayRequest(const ['--play']), isNull);
      final req = parseLaunchPlayRequest([
        '--play',
        _sampleSource1080.magnet,
        '--title',
        'Sintel',
      ]);
      expect(req, isNotNull);
      expect(req!.title, 'Sintel');
      expect(req.source.magnet, _sampleSource1080.magnet);
      expect(req.infoHash, _hash1080);
      expect(req.imdbId, isNull);
      expect(parseLaunchPlayRequest(['--play', 'magnet:?x', '--imdb', 'tt42'])!.imdbId, 'tt42');
    });

    test('Recently added lists newest first, then same-second titles by name', () {
      LibraryEntry entry(String id, String title, int addedAt) => LibraryEntry.fromStored(
            StoredMediaItem(
              imdbId: id,
              isMovie: true,
              title: title,
              numSeasons: 0,
              addedAt: addedAt,
            ),
          );
      // A sync import without dates gives a batch one time: the order must not
      // depend on the device (map order), or Watched differs between devices.
      final sorted = [
        entry('tt3', 'Tears of Steel', 100),
        entry('tt1', 'big buck bunny', 100),
        entry('tt2', 'Sintel', 200),
      ]..sort(compareRecentlyAdded);
      expect(sorted.map((e) => e.id), ['tt2', 'tt1', 'tt3']);
    });

    test('library reload with unchanged titles does not notify watchers', () {
      final container = ProviderContainer();
      addTearDown(container.dispose);
      var notifications = 0;
      container.listen(libraryProvider, (_, _) => notifications++);
      final before = container.read(libraryProvider);
      // No bridge in tests: the store reads come back empty, like the empty state.
      container.read(libraryProvider.notifier)
        ..reload()
        ..reload();
      expect(notifications, 0);
      expect(identical(container.read(libraryProvider), before), isTrue);
    });

    testWidgets('per-title results are kept briefly after their page closes, then released',
        (tester) async {
      final container = ProviderContainer();
      addTearDown(container.dispose);
      final p = movieSourcesProvider('tt-cache-test');
      final sub = container.listen(p, (_, _) {});
      await tester.pump();
      sub.close();
      await tester.pump(perTitleCacheDuration - const Duration(seconds: 10));
      expect(container.read(p.exists), isTrue, reason: 'still cached for going back');
      await tester.pump(const Duration(seconds: 20));
      expect(container.read(p.exists), isFalse, reason: 'released after the cache time');
    });
  });

  group('Desktop UI (Cinema Noir)', () {
    testWidgets('DesktopShell renders top nav bar without NavigationRail', (tester) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            genresProvider.overrideWith(
              (ref, kind) async => const [
                GenreItem(key: 'action', title: 'Action', count: 120),
                GenreItem(key: 'drama', title: 'Drama', count: 0),
              ],
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const DesktopShell(location: '/movies', child: Text('Grid')),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.byType(PhoenixMark), findsOneWidget);
      expect(find.text('Home'), findsOneWidget);
      expect(find.text('Movies'), findsOneWidget);
      expect(find.text('Series'), findsOneWidget);
      expect(find.text('Favorites'), findsOneWidget);
      expect(find.text('Watched'), findsOneWidget);
      expect(find.byType(NavigationRail), findsNothing);
      expect(find.byType(NavigationBar), findsNothing);
    });

    testWidgets('DesktopHomeScreen renders Spotlight and Top 10 sections', (tester) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            homeFeedProvider.overrideWith(
              (ref) async => const HomeFeed(
                spotlight: [_sampleMovie],
                topTenMovies: [_sampleMovie],
                trendingShows: [_sampleShow],
              ),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: DesktopHomeScreen()),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Spotlight'), findsOneWidget);
      expect(find.text('#1 TRENDING'), findsOneWidget);
      expect(find.text('Top 10 right now'), findsOneWidget);
      expect(find.text('Sintel'), findsWidgets);
      // Ranked Top 10: the rank numeral sits behind each poster.
      expect(find.byKey(const ValueKey('top10-rank-1')), findsOneWidget);
      // Painted by _RankNumeralPainter, never as stroked text: a stroke draws
      // the overlapping contours inside variable-font glyphs (a stray mark in "2").
      final rank = find.byKey(const ValueKey('top10-rank-1'));
      expect(
        tester
            .widgetList<CustomPaint>(find.descendant(of: rank, matching: find.byType(CustomPaint)))
            .where((p) => p.painter.runtimeType.toString() == '_RankNumeralPainter'),
        hasLength(1),
      );
      expect(
        tester
            .widgetList<Text>(find.descendant(of: rank, matching: find.byType(Text)))
            .where((t) => t.style?.foreground?.style == PaintingStyle.stroke),
        isEmpty,
      );
    });

    testWidgets('DesktopHomeScreen shows personal picks with reasons, New Releases and Top Rated', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 4200);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      const picked = MovieItem(
        imdbId: 'tt9000001',
        title: 'Picked Movie',
        year: 2014,
        synopsis: '',
        genres: ['Sci-Fi'],
        directors: [],
        cast: [],
        sources: [],
      );
      const fresh = MovieItem(
        imdbId: 'tt9000002',
        title: 'Fresh Release',
        year: 2026,
        synopsis: '',
        genres: ['Action'],
        directors: [],
        cast: [],
        sources: [],
      );
      const classic = MovieItem(
        imdbId: 'tt9000003',
        title: 'All-Time Classic',
        year: 1994,
        synopsis: '',
        genres: ['Drama'],
        rating: 9.3,
        directors: [],
        cast: [],
        sources: [],
      );
      const pickedShow = ShowItem(
        imdbId: 'tt9000004',
        title: 'Picked Series',
        year: 2016,
        numSeasons: 4,
        rating: 8.4,
      );

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            homeFeedProvider.overrideWith(
              (ref) async => const HomeFeed(
                spotlight: [_sampleMovie],
                topTenMovies: [_sampleMovie],
                trendingShows: [_sampleShow],
              ),
            ),
            hasTasteHistoryProvider.overrideWithValue(true),
            recommendedMoviesProvider.overrideWith(
              (ref) async => const [
                RecommendedMovie(
                  movie: picked,
                  reason: 'Because you watched Dune',
                  reasonKind: 'because_you_watched',
                  reasonValues: ['Dune'],
                ),
              ],
            ),
            recommendedShowsProvider.overrideWith(
              (ref) async => const [
                RecommendedShow(
                  show_: pickedShow,
                  reason: 'From Denis Villeneuve',
                  reasonKind: 'from',
                  reasonValues: ['Denis Villeneuve'],
                ),
              ],
            ),
            newReleasesProvider.overrideWith((ref) async => const [fresh]),
            topRatedMoviesProvider.overrideWith((ref) async => const [classic]),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: DesktopHomeScreen()),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Top picks for you'), findsOneWidget);
      expect(find.text('Picked Movie'), findsOneWidget);
      // Short per-card reason; the full sentence is the hover tooltip.
      expect(find.text('Like Dune'), findsOneWidget);
      expect(find.byTooltip('Because you watched Dune'), findsOneWidget);
      expect(find.text('New releases'), findsOneWidget);
      expect(find.text('Fresh Release'), findsOneWidget);
      expect(find.text('Because you watched Arrival'), findsNothing); // no separate rail
      expect(find.text('Series picked for you'), findsOneWidget);
      expect(find.text('From Denis Villeneuve'), findsOneWidget);
      expect(find.text('Top rated on IMDb'), findsOneWidget);
      expect(find.text('All-Time Classic'), findsOneWidget); // Top Rated only
      expect(find.text('Best Trending Movies'), findsNothing);
    });

    testWidgets('DesktopHomeScreen hides personal rails until there is history', (tester) async {
      tester.view.physicalSize = const Size(1440, 4200);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            homeFeedProvider.overrideWith(
              (ref) async => const HomeFeed(
                spotlight: [_sampleMovie],
                topTenMovies: [_sampleMovie],
                trendingShows: [_sampleShow],
              ),
            ),
            hasTasteHistoryProvider.overrideWithValue(false),
            newReleasesProvider.overrideWith((ref) async => const [_sampleMovie]),
            topRatedMoviesProvider.overrideWith((ref) async => const [_sampleMovie]),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: DesktopHomeScreen()),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Top picks for you'), findsNothing);
      expect(find.text('Series picked for you'), findsNothing);
      expect(find.textContaining('Because you watched'), findsNothing);
      expect(find.text('New releases'), findsOneWidget);
      expect(find.text('Top rated on IMDb'), findsOneWidget);
    });

    for (final tmdb in [true, false]) {
      testWidgets('DesktopHomeScreen TMDB-only rows ${tmdb ? 'show in TMDB mode' : 'hide in Legacy mode'}', (
        tester,
      ) async {
        tester.view.physicalSize = const Size(1440, 5200);
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);
        const gem = MovieItem(imdbId: 'tt0000003', title: 'Quiet Gem', synopsis: '', genres: [], directors: [], cast: [], sources: []);
        const personalGem = MovieItem(imdbId: 'tt0000004', title: 'Matched Gem', synopsis: '', genres: ['Drama'], directors: ['Dir Sea'], cast: [], sources: []);
        await tester.pumpWidget(
          ProviderScope(
            overrides: [
              homeFeedProvider.overrideWith(
                (ref) async => const HomeFeed(spotlight: [_sampleMovie], topTenMovies: [], trendingShows: []),
              ),
              hasTasteHistoryProvider.overrideWithValue(false),
              newReleasesProvider.overrideWith((ref) async => const []),
              topRatedMoviesProvider.overrideWith((ref) async => const []),
              usesTmdbProvider.overrideWithValue(tmdb),
              hiddenGemsProvider.overrideWith(
                (ref) async => const [
                  HiddenGemItem(movie: gem, reason: '', reasonValues: []),
                  HiddenGemItem(
                    movie: personalGem,
                    reason: 'Because you watched Lighthouse',
                    reasonKind: 'because_you_watched',
                    reasonValues: ['Lighthouse'],
                  ),
                ],
              ),
            ],
            child: MaterialApp(
              localizationsDelegates: phoenixLocalizationsDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              theme: phoenixTheme(),
              home: const Scaffold(body: DesktopHomeScreen()),
            ),
          ),
        );
        await tester.pumpAndSettle();
        final shown = tmdb ? findsOneWidget : findsNothing;
        expect(find.text('Hidden gems'), shown);
        expect(find.text('Quiet Gem'), shown);
        expect(find.text('Matched Gem'), shown);
        // Personalized gem shows its truthful reason; general fallback gem does not invent one.
        expect(find.text('Like Lighthouse'), shown);
        // Collections live on the movie page; studios in the browse filter.
        expect(find.text('Complete the collection'), findsNothing);
        expect(find.textContaining('From '), findsNothing);
      });
    }

    testWidgets('DesktopBrowseScreen renders cards and toggles favorites', (tester) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          retry: (_, _) => null,
          overrides: [
            browseProvider.overrideWith2(
              (q) => _FakeBrowseNotifier(
                q,
                (_) async => const BrowsePage(items: [_sampleShow], nextPage: null),
              ),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: DesktopBrowseScreen(kind: BrowseKind.shows)),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Mini Series'), findsOneWidget);
      expect(find.text('1 season'), findsOneWidget);
      await tester.tap(find.byTooltip('Add to favorites'));
      await tester.pump();
      expect(find.byTooltip('Remove favorite'), findsOneWidget);
    });

    testWidgets('DesktopBrowseScreen keeps its filters when a filter finds nothing', (tester) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          retry: (_, _) => null,
          overrides: [
            usesTmdbProvider.overrideWithValue(true),
            yearsProvider.overrideWith((ref, kind) async => const ['2026']),
            genresProvider.overrideWith(
              (ref, kind) async => const [GenreItem(key: 'Horror', title: 'Horror', count: 0)],
            ),
            studiosProvider.overrideWith((ref, kind) async => const [StudioItem(key: 'pixar', name: 'Pixar')]),
            browseProvider.overrideWith2(
              (q) => _FakeBrowseNotifier(q, (query) async {
                // Pixar made no horror film.
                if (query.genre == 'Horror') return const BrowsePage(items: [], nextPage: null);
                return const BrowsePage(items: [_sampleMovie], nextPage: null);
              }),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: DesktopBrowseScreen(kind: BrowseKind.movies)),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Horror'));
      await tester.pumpAndSettle();

      expect(find.text('Nothing found'), findsOneWidget);
      expect(find.byTooltip('Studio'), findsOneWidget);
      expect(find.byTooltip('Sort by'), findsOneWidget);
      // The filter can be undone on the same page.
      await tester.tap(find.text('All'));
      await tester.pumpAndSettle();
      expect(find.text('Nothing found'), findsNothing);
      expect(find.text(_sampleMovie.title), findsOneWidget);
    });

    for (final tmdb in [true, false]) {
      testWidgets('DesktopBrowseScreen sorts and years (${tmdb ? 'TMDB' : 'Legacy'})', (tester) async {
        tester.view.physicalSize = const Size(1440, 900);
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);
        BrowseQuery? last;

        await tester.pumpWidget(
          ProviderScope(
            retry: (_, _) => null,
            overrides: [
              usesTmdbProvider.overrideWithValue(tmdb),
              yearsProvider.overrideWith(
                (ref, kind) async => tmdb ? const ['2026', '2025', '2020s', '1980s'] : const ['2026', '2025'],
              ),
              genresProvider.overrideWith(
                (ref, kind) async => const [GenreItem(key: 'Horror', title: 'Horror', count: 0)],
              ),
              // The bridge answers no studios with Cinemeta.
              studiosProvider.overrideWith(
                (ref, kind) async => tmdb
                    ? const [StudioItem(key: 'hbo', name: 'HBO'), StudioItem(key: 'marvel', name: 'Marvel')]
                    : const <StudioItem>[],
              ),
              browseProvider.overrideWith2(
                (q) => _FakeBrowseNotifier(q, (query) async {
                  last = query;
                  return const BrowsePage(items: [_sampleMovie], nextPage: null);
                }),
              ),
            ],
            child: MaterialApp(
              localizationsDelegates: phoenixLocalizationsDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              theme: phoenixTheme(),
              home: const Scaffold(body: DesktopBrowseScreen(kind: BrowseKind.movies)),
            ),
          ),
        );
        await tester.pumpAndSettle();

        // TMDB: a year menu beside every sort, All years by default.
        expect(find.text('All years'), tmdb ? findsOneWidget : findsNothing);
        await tester.tap(find.byTooltip('Sort by'));
        await tester.pumpAndSettle();
        expect(find.text('Hidden gems'), findsNothing);
        expect(find.text('Oldest'), tmdb ? findsOneWidget : findsNothing);
        // Popular, Top rated, Newest, Oldest from top to bottom.
        final order = [tmdb ? 'Top rated' : 'Featured', 'Newest', if (tmdb) 'Oldest'];
        for (var i = 1; i < order.length; i++) {
          expect(
            tester.getTopLeft(find.text(order[i - 1]).last).dy,
            lessThan(tester.getTopLeft(find.text(order[i]).last).dy),
            reason: '${order[i - 1]} above ${order[i]}',
          );
        }
        expect(find.text('Top rated'), tmdb ? findsOneWidget : findsNothing);
        expect(find.text('Featured'), tmdb ? findsNothing : findsOneWidget);
        await tester.tap(find.text(tmdb ? 'Top rated' : 'Newest'));
        await tester.pumpAndSettle();

        if (tmdb) {
          await tester.tap(find.text('Horror'));
          await tester.pumpAndSettle();
          await tester.tap(find.byTooltip('Year'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('1980s'));
          await tester.pumpAndSettle();
          expect(find.text('Horror · Top rated · 1980s'), findsOneWidget);
          await tester.tap(find.byTooltip('Studio'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Marvel'));
          await tester.pumpAndSettle();
          expect(last, (
            kind: BrowseKind.movies,
            keywords: '',
            sort: SortBy.featured,
            genre: 'Horror',
            year: '1980s',
            studio: 'marvel',
          ));
          expect(find.text('Marvel · Horror · Top rated · 1980s'), findsOneWidget);
        } else {
          // Legacy's Newest: one year (the newest by default), no genres.
          expect(find.text('Horror'), findsNothing);
          expect(find.text('Newest · 2026'), findsOneWidget);
          expect(last?.sort, SortBy.newest);
          expect(last?.genre, isNull);
          expect(find.text('All studios'), findsNothing);
        }
      });
    }

    testWidgets('MobileBrowseScreen picks a decade from the year chip (TMDB)', (tester) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      BrowseQuery? last;

      await tester.pumpWidget(
        ProviderScope(
          retry: (_, _) => null,
          overrides: [
            usesTmdbProvider.overrideWithValue(true),
            yearsProvider.overrideWith((ref, kind) async => const ['2026', '2020s', '1980s']),
            genresProvider.overrideWith(
              (ref, kind) async => const [GenreItem(key: 'Horror', title: 'Horror', count: 0)],
            ),
            browseProvider.overrideWith2(
              (q) => _FakeBrowseNotifier(q, (query) async {
                last = query;
                return const BrowsePage(items: [_sampleMovie], nextPage: null);
              }),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: MobileBrowseScreen(kind: BrowseKind.movies)),
          ),
        ),
      );
      await tester.pumpAndSettle();

      await tester.tap(find.text('All years'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('1980s'));
      await tester.pumpAndSettle();
      expect(last?.year, '1980s');
      // Genres still apply alongside the year.
      await tester.tap(find.text('Horror'));
      await tester.pumpAndSettle();
      expect(last?.genre, 'Horror');
      expect(last?.year, '1980s');
      expect(tester.takeException(), isNull);
    });

    testWidgets('DesktopSearchScreen shows movies and series together', (tester) async {
      tester.view.physicalSize = const Size(1440, 1000);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      Widget app(String q, {required bool empty}) => ProviderScope(
            key: ValueKey('$q$empty'),
            retry: (_, _) => null,
            overrides: [
              browseProvider.overrideWith2(
                (query) => _FakeBrowseNotifier(
                  query,
                  (q) async => BrowsePage(
                    items: empty
                        ? const []
                        : [if (q.kind == BrowseKind.movies) _sampleMovie else _sampleShow],
                    nextPage: null,
                  ),
                ),
              ),
            ],
            child: MaterialApp(
              localizationsDelegates: phoenixLocalizationsDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              theme: phoenixTheme(),
              home: Scaffold(body: DesktopSearchScreen(query: q)),
            ),
          );

      await tester.pumpWidget(app('sintel', empty: false));
      await tester.pumpAndSettle();
      expect(find.text('Search: "sintel"'), findsOneWidget);
      expect(find.text('Movies'), findsOneWidget);
      expect(find.text('Series'), findsOneWidget);
      expect(find.text('Sintel'), findsOneWidget);
      expect(find.text('Mini Series'), findsOneWidget);
      // Everything fits: no "Show all" links.
      expect(find.text('Show all movies'), findsNothing);

      await tester.pumpWidget(app('zzz', empty: true));
      await tester.pumpAndSettle();
      expect(find.text('Nothing found'), findsOneWidget);
      expect(find.text('Check the spelling or try the original title.'), findsOneWidget);
    });

    testWidgets('Empty Favorites offers a way to browse movies', (tester) async {
      await tester.pumpWidget(
        ProviderScope(
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: DesktopLibraryScreen(watched: false)),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('No favorites yet'), findsOneWidget);
      expect(find.text('Browse movies'), findsOneWidget);
    });

    testWidgets('DesktopMovieDetailsScreen shows inline torrent table and Watch Now', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            similarMoviesProvider.overrideWith((ref, id) async => const []),
            movieSourcesProvider.overrideWith((ref, id) async => emptySourceResults),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const DesktopMovieDetailsScreen(movie: _sampleMovie),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Back'), findsOneWidget);
      expect(find.text('Sintel'), findsOneWidget);
      expect(find.text('Watch now'), findsOneWidget);
      expect(find.text('Download'), findsOneWidget);
      await tester.tap(find.text('Not interested'));
      await tester.pumpAndSettle();
      expect(find.text('Show in recommendations'), findsOneWidget);
      await tester.tap(find.text('Show in recommendations'));
      await tester.pumpAndSettle();
      expect(find.text('Not interested'), findsOneWidget);
      // Casting starts from the player, which knows the subtitle and position.
      expect(find.text('Cast'), findsNothing);
      expect(find.text('Trailer'), findsOneWidget);
      expect(find.text('IMDb'), findsOneWidget);
      expect(find.textContaining('Colin Levy'), findsOneWidget);
      expect(find.textContaining('Halina Reijn'), findsOneWidget);
      expect(find.byTooltip('Copy magnet link'), findsOneWidget);
      expect(find.text('Selected'), findsOneWidget);
      // Opens filtered to Settings → Preferred quality (default 1080p).
      expect(find.text('Sintel.2010.1080p.OpenMovie'), findsOneWidget);
      expect(find.text('Sintel.2010.720p.OpenMovie'), findsNothing);

      await tester.tap(find.text('All'));
      await tester.pump();
      expect(find.text('Sintel.2010.720p.OpenMovie'), findsOneWidget);
      await tester.tap(find.text('Sintel.2010.720p.OpenMovie'));
      await tester.pump();
      expect(find.text('42 / 10'), findsOneWidget);
    });

    testWidgets('DesktopMovieDetailsScreen shows its collection, and More Like This leaves it out', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 2600);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      MovieItem film(String id, String title, int year) => MovieItem(
        imdbId: id,
        title: title,
        year: year,
        synopsis: '',
        genres: const [],
        directors: const [],
        cast: const [],
        sources: const [],
      );
      final before = film('tt0000011', 'Sintel Origins', 2008);
      final after = film('tt0000012', 'Sintel Returns', 2014);
      final other = film('tt0000013', 'Big Buck Bunny', 2008);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            similarMoviesProvider.overrideWith((ref, id) async => [after, other]),
            movieCollectionProvider.overrideWith(
              (ref, id) async => MovieCollectionItem(name: 'Open Movies', movies: [before, _sampleMovie, after]),
            ),
            movieSourcesProvider.overrideWith((ref, id) async => emptySourceResults),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const DesktopMovieDetailsScreen(movie: _sampleMovie),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('COLLECTION'), findsOneWidget);
      expect(find.text('Open Movies'), findsOneWidget);
      // The other films in release order, the open one left out.
      final origins = tester.getTopLeft(find.text('Sintel Origins'));
      final returns = tester.getTopLeft(find.text('Sintel Returns'));
      expect(origins.dx, lessThan(returns.dx));
      expect(origins.dy, returns.dy);
      // More Like This shows only what the collection row doesn't.
      expect(find.text('Sintel Returns'), findsOneWidget);
      expect(find.text('Big Buck Bunny'), findsOneWidget);
      expect(tester.getTopLeft(find.text('Big Buck Bunny')).dy, greaterThan(returns.dy));
    });

    testWidgets('DesktopMovieDetailsScreen scopes Resume & Start over to the specific torrent', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final savedOn720 = WatchProgressItem(
        key: 'tt1727587#$_hash720',
        media: LibraryEntry.movie(_sampleMovie).stored,
        infoHash: _hash720,
        magnet: _sampleSource720.magnet,
        sourceLabel: '720p',
        positionSecs: 862, // 14:22
        durationSecs: 6480,
        updatedAt: 1000,
      );

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            similarMoviesProvider.overrideWith((ref, id) async => const []),
            movieSourcesProvider.overrideWith((ref, id) async => emptySourceResults),
            cachedTorrentHashesProvider.overrideWith((ref) async => const {_hash720}),
            continueWatchingProvider.overrideWith(() => _FixedContinueWatching([savedOn720])),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const DesktopMovieDetailsScreen(movie: _sampleMovie),
          ),
        ),
      );
      await tester.pumpAndSettle();

      // Auto-preselects the torrent that has saved resume progress (720p)
      expect(find.text('Resume (14:22)'), findsOneWidget);
      expect(find.text('Start over'), findsOneWidget);
      expect(find.text('14:22'), findsOneWidget);
      expect(find.text('Cached'), findsOneWidget);

      // Opens on the resumed torrent's quality (720p) even though 1080p is preferred.
      expect(find.text('Sintel.2010.1080p.OpenMovie'), findsNothing);

      // With All, the resumable 720p torrent is pinned above the far healthier 1080p.
      await tester.tap(find.text('All'));
      await tester.pump();
      expect(
        tester.getTopLeft(find.text('Sintel.2010.720p.OpenMovie')).dy,
        lessThan(tester.getTopLeft(find.text('Sintel.2010.1080p.OpenMovie')).dy),
      );

      // Switching to Torrent #2 (1080p, no progress) resets CTA to Watch Now
      await tester.tap(find.text('Sintel.2010.1080p.OpenMovie'));
      await tester.pump();
      expect(find.text('Watch now'), findsOneWidget);
      expect(find.text('Start over'), findsNothing);
      expect(find.text('Resume (14:22)'), findsNothing);
    });

    testWidgets('DesktopShowDetailsScreen uses the shared hero, episodes and sources sections', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 1000);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      const ep1 = EpisodeItem(
        season: 2,
        episode: 1,
        title: 'Pilot Two',
        overview: 'The second season begins.',
        firstAired: 1725148800, // 2024-09-01
        sources: [_sampleSource720, _sampleSource1080],
      );
      const ep2 = EpisodeItem(season: 2, episode: 2, title: 'Fallout', overview: '', sources: []);
      const s1 = EpisodeItem(season: 1, episode: 1, title: 'Origins', overview: '', sources: []);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            showDetailProvider.overrideWith(
              (ref, id) async => const ShowDetail(
                show_: _sampleShow,
                synopsis: 'A compact test series.',
                genres: ['Drama'],
                status: 'Continuing',
                network: 'Test TV',
                creators: ['Jane Doe'],
                cast: ['Lead Actor'],
                episodes: [s1, ep1, ep2],
              ),
            ),
            episodeSourcesProvider.overrideWith((ref, q) async => emptySourceResults),
            similarShowsProvider.overrideWith(
              (ref, id) async => const [
                ShowItem(
                  imdbId: 'tt0000002',
                  title: 'Sister Series',
                  year: 2021,
                  numSeasons: 2,
                  rating: 7.9,
                ),
              ],
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const DesktopShowDetailsScreen(show: _sampleShow),
          ),
        ),
      );
      await tester.pumpAndSettle();

      // Shared hero: title, gold genre eyebrow, meta, episode-aware CTA.
      expect(find.text('Mini Series'), findsOneWidget);
      expect(find.text('DRAMA'), findsOneWidget);
      expect(find.text('Continuing'), findsOneWidget);
      expect(find.text('IMDb'), findsOneWidget);
      expect(find.textContaining('Jane Doe'), findsOneWidget);
      expect(find.textContaining('Lead Actor'), findsOneWidget);
      // Nothing watched yet: opens at the very beginning (S01E01), not the latest season.
      // One play button only (the hero CTA); the episode panel has none.
      expect(find.text('Play S01E01'), findsOneWidget);
      expect(find.text('Mark season watched'), findsOneWidget);
      expect(find.text('Season 1'), findsNWidgets(2)); // section title + chip
      await tester.tap(find.text('Season 2'));
      await tester.pumpAndSettle();
      expect(find.text('Play S02E01'), findsOneWidget);
      expect(find.text('Download'), findsOneWidget); // S02E01 has sources
      // Season chips, episode list and synopsis follow the chosen season.
      expect(find.text('Season 2'), findsNWidgets(2)); // section title + chip
      expect(find.text('Season 1'), findsOneWidget);
      expect(find.text('Pilot Two'), findsNWidgets(2)); // row + synopsis title
      expect(find.text('S02E01  ·  AIRED SEP 1, 2024'), findsOneWidget);
      // Shared sources section opens on the preferred quality (1080p).
      expect(find.text('Available sources (1)'), findsOneWidget);
      expect(find.text('Sintel.2010.1080p.OpenMovie'), findsOneWidget);

      await tester.tap(find.text('Fallout'));
      await tester.pumpAndSettle();
      expect(find.text('Play S02E02'), findsOneWidget);
      // With no stream providers configured by default, Details guides
      // the user straight to Settings → Sources & Addons.
      expect(find.text('No stream sources configured yet'), findsOneWidget);
      expect(find.text('Configure sources'), findsOneWidget);

      // Per-episode watched toggle and season watched pill work cleanly.
      await tester.tap(find.text('Mark season watched'));
      await tester.pump();
      expect(find.text('Season watched'), findsOneWidget);
      expect(find.text('EPISODES · 2  ·  2 WATCHED'), findsOneWidget);
      // Both watched episode rows plus the episode synopsis panel display Watched pills
      // and the season progress bar appears.
      expect(find.text('Watched'), findsNWidgets(3));
      expect(find.byType(LinearProgressIndicator), findsOneWidget);

      // Shows now get the same ranked "More like this" rail as movies.
      await tester.scrollUntilVisible(
        find.text('Sister Series'),
        300,
        scrollable: find.byType(Scrollable).first,
      );
      expect(find.text('More like this'), findsOneWidget);
      expect(find.text('SIMILAR TITLES'), findsOneWidget);
    });

    testWidgets('DesktopLibraryScreen filters Favorites by Movies and Series', (tester) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final container = ProviderContainer();
      addTearDown(container.dispose);
      container.read(libraryProvider.notifier)
        ..toggleFavorite(LibraryEntry.movie(_sampleMovie))
        ..toggleFavorite(LibraryEntry.show(_sampleShow));

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: DesktopLibraryScreen(watched: false)),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Favorites (2)'), findsOneWidget);
      expect(find.text('Sintel'), findsOneWidget);
      expect(find.text('Mini Series'), findsOneWidget);

      await tester.tap(find.text('Movies (1)'));
      await tester.pump();
      expect(find.text('Favorites (1)'), findsOneWidget);
      expect(find.text('Sintel'), findsOneWidget);
      expect(find.text('Mini Series'), findsNothing);

      await tester.tap(find.text('Series (1)'));
      await tester.pump();
      expect(find.text('Mini Series'), findsOneWidget);
      expect(find.text('Sintel'), findsNothing);
    });

    testWidgets('DesktopDownloadsScreen renders native .torrent picker, Inspect Files, and active downloads', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1440, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: DesktopDownloadsScreen(
              pickTorrentFile: () async => r'C:\Downloads\sample.torrent',
            ),
          ),
        ),
      );
      await tester.pump();

      // Same shared Back control as every other non-tab screen.
      expect(find.byType(PhoenixBackButton), findsOneWidget);

      expect(find.text('Downloads & custom torrents'), findsOneWidget);
      expect(find.text('Browse .torrent'), findsOneWidget);
      expect(find.text('Inspect files'), findsOneWidget);
      expect(find.text('Stream now'), findsOneWidget);
      expect(find.text('Open cache folder'), findsOneWidget);
      expect(find.text('No active torrents in the session'), findsOneWidget);

      // Every control in the custom magnet toolbar must share the exact 36px height.
      final inputRect = tester.getRect(find.byType(PhoenixTextField));
      final inputH = inputRect.height;
      final inputEditRect = tester.getRect(
        find.descendant(of: find.byType(PhoenixTextField), matching: find.byType(EditableText)),
      );
      expect((inputEditRect.center.dy - inputRect.center.dy).abs(), lessThanOrEqualTo(0.5));
      final browseH = tester
          .getSize(find.ancestor(of: find.text('Browse .torrent'), matching: find.byType(OutlinedButton)))
          .height;
      // No Paste button: Ctrl+V into the field does the same.
      expect(find.text('Paste'), findsNothing);
      final inspectH = tester
          .getSize(find.ancestor(of: find.text('Inspect files'), matching: find.byType(OutlinedButton)))
          .height;
      final streamH = tester
          .getSize(find.ancestor(of: find.text('Stream now'), matching: find.byType(PhoenixGoldButton)))
          .height;
      expect(inputH, PhoenixMetrics.controlHeight);
      expect(browseH, inputH);
      expect(inspectH, inputH);
      expect(streamH, inputH);

      await tester.tap(find.text('Browse .torrent'));
      await tester.pump();
      expect(find.text(r'C:\Downloads\sample.torrent'), findsOneWidget);
    });

    testWidgets('showKeyboardShortcutsDialog displays Navigation, Player, and Subtitle keys', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: Builder(
            builder: (ctx) => Scaffold(
              body: ElevatedButton(
                onPressed: () => showKeyboardShortcutsDialog(ctx),
                child: const Text('Open Shortcuts'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Open Shortcuts'));
      await tester.pumpAndSettle();

      expect(find.text('Keyboard & mouse shortcuts'), findsOneWidget);
      expect(find.text('NAVIGATION'), findsOneWidget);
      expect(find.text('VIDEO PLAYER'), findsOneWidget);
      expect(find.text('SUBTITLES & TORRENTS'), findsOneWidget);
      expect(find.text('Mouse Back'), findsOneWidget);
      expect(find.text('Toggle video crop-to-fill / fit'), findsOneWidget);
    });

    testWidgets('AccountsSettingsSection lets users enter Trakt & OpenSubtitles keys in-app', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            traktStatusProvider.overrideWith(
              (ref) async => const accounts_api.TraktStatusItem(
                configured: false,
                customKeys: false,
                hasBuildKeys: false,
                connected: false,
              ),
            ),
            openSubtitlesStatusProvider.overrideWith(
              (ref) async => const accounts_api.OpenSubtitlesStatusItem(
                configured: false,
                customApiKey: false,
                hasBuildKey: false,
                signedIn: false,
                vip: false,
                allowedDownloads: 0,
              ),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(
              body: SingleChildScrollView(child: AccountsSettingsSection()),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();

      // Trakt shows inline PKCE OAuth setup (Client ID only, no secret) instead of a secrets.json dead end.
      expect(find.text('Trakt.tv'), findsOneWidget);
      expect(find.text('Client ID'), findsOneWidget);
      expect(find.text('Client Secret'), findsNothing);
      expect(find.text('Save & connect'), findsOneWidget);
      expect(find.text('Save Client ID'), findsOneWidget);
      expect(find.textContaining('secrets.json'), findsNothing);

      // OpenSubtitles shows optional in-app sign-in with Username, Password, and API Key.
      expect(find.text('OpenSubtitles.com'), findsOneWidget);
      expect(find.text('Optional · keyless subtitles active'), findsOneWidget);
      expect(find.text('Username'), findsOneWidget);
      expect(find.text('Password'), findsOneWidget);
      expect(find.text('Sign in'), findsOneWidget);
      expect(find.text('Create an account'), findsOneWidget);

      // Every input (with or without eye icon) and button in Accounts must share the exact 36px height
      // and keep text vertically centered inside the box.
      for (final field in tester.widgetList<PhoenixTextField>(find.byType(PhoenixTextField))) {
        final fieldFinder = find.byWidget(field);
        final rect = tester.getRect(fieldFinder);
        expect(rect.height, PhoenixMetrics.controlHeight);
        final editableRect = tester.getRect(
          find.descendant(of: fieldFinder, matching: find.byType(EditableText)),
        );
        expect((editableRect.center.dy - rect.center.dy).abs(), lessThanOrEqualTo(0.5));
      }
      final saveConnectH = tester
          .getSize(find.ancestor(of: find.text('Save & connect'), matching: find.byType(FilledButton)))
          .height;
      final saveKeysH = tester
          .getSize(find.ancestor(of: find.text('Save Client ID'), matching: find.byType(OutlinedButton)))
          .height;
      final signInH = tester
          .getSize(find.ancestor(of: find.text('Sign in'), matching: find.byType(FilledButton)))
          .height;
      expect(saveConnectH, PhoenixMetrics.controlHeight);
      expect(saveKeysH, PhoenixMetrics.controlHeight);
      expect(signInH, PhoenixMetrics.controlHeight);
    });

    test('subtitle selection strictly prefers Embedded → Stremio v3 → OpenSubtitles.com', () {
      const forcedEn = SubtitleTrack('1', 'English (Forced)', 'eng');
      const fullEn = SubtitleTrack('2', 'English [SDH]', null); // untagged ISO, title-only
      const externalEn = SubtitleTrack('3', 'Downloaded English', 'eng');

      // Full embedded beats forced embedded; external tracks are ignored.
      expect(
        pickEmbeddedSubtitle([forcedEn, fullEn, externalEn], {'3'}, 'en')?.id,
        '2',
      );
      // Only external track in preferred language -> returns null so online fallback runs.
      expect(pickEmbeddedSubtitle([externalEn], {'3'}, 'en'), isNull);

      const oscomEn = SubtitleItem(
        id: 'oscom-1',
        langCode: 'en',
        languageName: 'English',
        url: 'opensubtitles-com://file/1',
        source: 'opensubtitles-com',
      );
      const stremioEn = SubtitleItem(
        id: 'v3-1',
        langCode: 'eng',
        languageName: 'English',
        url: 'https://opensubtitles-v3.strem.io/sub.srt',
        source: 'opensubtitles-v3',
      );

      // Even if OpenSubtitles.com appears first in input, Stremio v3 is strictly tried first.
      final candidates = pickOnlineSubtitleCandidates([oscomEn, stremioEn], 'en');
      expect(candidates.map((s) => s.id).toList(), ['v3-1', 'oscom-1']);

      // Quick toggle (`C`): Embedded -> Stremio v3 -> OpenSubtitles.com.
      final embeddedPick = pickQuickToggleSubtitle(
        allSubtitleTracks: [forcedEn, fullEn],
        externalSubIds: const {},
        onlineSubs: [oscomEn, stremioEn],
        preferredCode: 'English',
      );
      expect(embeddedPick.embedded?.id, '2');
      expect(embeddedPick.online, isNull);

      final stremioPick = pickQuickToggleSubtitle(
        allSubtitleTracks: const [],
        externalSubIds: const {},
        onlineSubs: [oscomEn, stremioEn],
        preferredCode: 'English',
      );
      expect(stremioPick.embedded, isNull);
      expect(stremioPick.online?.id, 'v3-1');

      final oscomFallback = pickQuickToggleSubtitle(
        allSubtitleTracks: const [],
        externalSubIds: const {},
        onlineSubs: [oscomEn],
        preferredCode: 'English',
      );
      expect(oscomFallback.online?.id, 'oscom-1');
    });

    testWidgets('OpenSubtitles card refreshes live quota on mount and shows guest counter', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(393, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      var remaining = 14;
      final container = ProviderContainer(
        overrides: [
          traktStatusProvider.overrideWith(
            (ref) async => const accounts_api.TraktStatusItem(
              configured: false,
              customKeys: false,
              hasBuildKeys: false,
              connected: false,
            ),
          ),
          openSubtitlesStatusProvider.overrideWith(
            (ref) async => accounts_api.OpenSubtitlesStatusItem(
              configured: true,
              customApiKey: true,
              hasBuildKey: false,
              signedIn: true,
              username: 'tester',
              vip: false,
              allowedDownloads: 20,
              remainingDownloads: remaining,
            ),
          ),
        ],
      );
      addTearDown(container.dispose);

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: SingleChildScrollView(child: AccountsSettingsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Signed in as tester · 14 of 20 downloads left today'), findsOneWidget);

      // Simulate a download decrementing quota while away from Settings, then re-opening Settings.
      remaining = 13;
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const SizedBox.shrink(),
          ),
        ),
      );
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: SingleChildScrollView(child: AccountsSettingsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Signed in as tester · 13 of 20 downloads left today'), findsOneWidget);

      // Guest mode (API key only, no login) displays guest quota counter cleanly at 393px width.
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            traktStatusProvider.overrideWith(
              (ref) async => const accounts_api.TraktStatusItem(
                configured: false,
                customKeys: false,
                hasBuildKeys: false,
                connected: false,
              ),
            ),
            openSubtitlesStatusProvider.overrideWith(
              (ref) async => const accounts_api.OpenSubtitlesStatusItem(
                configured: true,
                customApiKey: true,
                hasBuildKey: false,
                signedIn: false,
                vip: false,
                allowedDownloads: 5,
                remainingDownloads: 4,
              ),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: SingleChildScrollView(child: AccountsSettingsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('API key active (guest) · 4 of 5 downloads left today'), findsOneWidget);
      expect(find.text('Save key'), findsOneWidget);
    });

    testWidgets('DesktopSettingsScreen shows one section at a time with aligned controls', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 1400);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            traktStatusProvider.overrideWith(
              (ref) async => const accounts_api.TraktStatusItem(
                configured: false,
                customKeys: false,
                hasBuildKeys: false,
                connected: false,
              ),
            ),
            openSubtitlesStatusProvider.overrideWith(
              (ref) async => const accounts_api.OpenSubtitlesStatusItem(
                configured: false,
                customApiKey: false,
                hasBuildKey: false,
                signedIn: false,
                vip: false,
                allowedDownloads: 0,
              ),
            ),
            cacheStatsProvider.overrideWith(
              (ref) async => const CacheStatsItem(path: r'C:\Cache', sizeBytes: 1024),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const DesktopSettingsScreen(),
          ),
        ),
      );
      await tester.pumpAndSettle();

      // Same shared Back control as every other non-tab screen.
      expect(find.byType(PhoenixBackButton), findsOneWidget);

      // Everyday sections come first in the section list.
      double top(String t) => tester.getTopLeft(find.text(t).first).dy;
      expect(top('Playback'), lessThan(top('Subtitles')));
      expect(top('Subtitles'), lessThan(top('Sources & addons')));
      expect(top('Sources & addons'), lessThan(top('About')));

      // Playback is shown first, alone: its title appears in the list and as the heading.
      expect(find.text('Playback'), findsNWidgets(2));
      expect(find.text('Audio language'), findsNothing);

      // Picking an entry swaps the shown section.
      await tester.tap(find.text('Subtitles'));
      await tester.pumpAndSettle();
      expect(find.text('Subtitles'), findsNWidgets(2));
      expect(find.text('Playback'), findsOneWidget);

      Future<void> expectButtons(String section, List<String> labels) async {
        await tester.tap(find.text(section).first);
        await tester.pumpAndSettle();
        for (final label in labels) {
          final buttons = find.ancestor(of: find.text(label), matching: find.byType(OutlinedButton));
          expect(buttons, findsAtLeastNWidgets(1), reason: 'Expected OutlinedButton "$label"');
          for (final el in buttons.evaluate()) {
            final h = (el.renderObject! as RenderBox).size.height;
            expect(h, PhoenixMetrics.controlHeight, reason: '$label should be control height');
          }
        }
      }

      await expectButtons('Sources & addons', ['Import JSON / URL', 'Export config']);
      await expectButtons('Storage & cache', [
        'Browse…',
        'Save',
        'Open folder',
        'Clear cache',
        'Reset recommendations',
      ]);
      await expectButtons('About', ['Project page', 'Open-source licenses']);
      // About is for everyone: name, credits, license; no shortcut list or codec talk.
      expect(find.text('Phoenix Player'), findsOneWidget);
      expect(find.text('CREDITS'), findsOneWidget);
      expect(find.text('mpv & FFmpeg'), findsOneWidget);
      expect(find.text('View shortcuts'), findsNothing);
      expect(find.textContaining('HEVC'), findsNothing);
      await tester.tap(find.text('Language').first);
      await tester.pumpAndSettle();
      expect(find.text('Audio language'), findsOneWidget);
    });

    testWidgets('Sharing downloaded files is off by default and only offered while seeding', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 1400);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      expect(const AppSettings().shareDownloads, isFalse);

      final container = ProviderContainer(
        overrides: [settingsProvider.overrideWith(() => _FixedSettings(const AppSettings()))],
      );
      addTearDown(container.dispose);
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const DesktopSettingsScreen(),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Network').first);
      await tester.pumpAndSettle();

      Finder switchOf(String label) => find.descendant(
        of: find.ancestor(of: find.text(label), matching: find.byType(Row)).first,
        matching: find.byType(Switch),
      );
      expect(find.text('Keep sharing downloaded files'), findsOneWidget);
      expect(tester.widget<Switch>(switchOf('Keep sharing downloaded files')).value, isFalse);

      await tester.tap(switchOf('Keep sharing downloaded files'));
      await tester.pumpAndSettle();
      expect(container.read(settingsProvider).shareDownloads, isTrue);

      // No uploading at all: nothing to share, so the row goes away.
      await tester.tap(switchOf('Allow seeding while streaming'));
      await tester.pumpAndSettle();
      expect(container.read(settingsProvider).seedingEnabled, isFalse);
      expect(find.text('Keep sharing downloaded files'), findsNothing);
    });

    testWidgets('Clear Cache invalidates both cacheStatsProvider and cachedTorrentHashesProvider',
        (tester) async {
      tester.view.physicalSize = const Size(1440, 1400);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      var cleared = false;
      var cachedHashReads = 0;

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            traktStatusProvider.overrideWith(
              (ref) async => const accounts_api.TraktStatusItem(
                configured: false,
                customKeys: false,
                hasBuildKeys: false,
                connected: false,
              ),
            ),
            openSubtitlesStatusProvider.overrideWith(
              (ref) async => const accounts_api.OpenSubtitlesStatusItem(
                configured: false,
                customApiKey: false,
                hasBuildKey: false,
                signedIn: false,
                vip: false,
                allowedDownloads: 0,
              ),
            ),
            cacheStatsProvider.overrideWith(
              (ref) async => CacheStatsItem(path: r'C:\Cache', sizeBytes: cleared ? 0 : 4096),
            ),
            cachedTorrentHashesProvider.overrideWith((ref) async {
              cachedHashReads++;
              return cleared ? const <String>{} : const {_hash720};
            }),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: Consumer(
              builder: (context, ref, _) {
                final hashes = ref.watch(cachedTorrentHashesProvider).value ?? const <String>{};
                return Stack(
                  children: [
                    DesktopSettingsScreen(
                      clearCacheAction: () async {
                        cleared = true;
                        return 4096;
                      },
                    ),
                    Positioned(
                      right: 0,
                      bottom: 0,
                      child: Text('CACHED_COUNT:${hashes.length}'),
                    ),
                  ],
                );
              },
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('CACHED_COUNT:1'), findsOneWidget);
      final readsBefore = cachedHashReads;

      await tester.tap(find.text('Storage & cache'));
      await tester.pumpAndSettle();
      final clearBtn = find.text('Clear cache');
      await tester.ensureVisible(clearBtn);
      // Asks first; Cancel leaves the cache alone.
      await tester.tap(clearBtn);
      await tester.pumpAndSettle();
      expect(find.text('Clear the torrent cache?'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(find.text('CACHED_COUNT:1'), findsOneWidget);

      await tester.tap(clearBtn);
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(of: find.byType(PhoenixGlassAlert), matching: find.text('Clear cache')),
      );
      await tester.pumpAndSettle();

      expect(find.text('CACHED_COUNT:0'), findsOneWidget);
      expect(cachedHashReads, greaterThan(readsBefore));
      expect(find.textContaining('Cleared 4.0 KB'), findsOneWidget);
    });

    testWidgets('Reset recommendations confirms first and bumps recommendationResetEpochProvider',
        (tester) async {
      tester.view.physicalSize = const Size(1440, 1400);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      var resetCalls = 0;

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            cacheStatsProvider.overrideWith(
              (ref) async => const CacheStatsItem(path: r'C:\Cache', sizeBytes: 0),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: Consumer(
              builder: (context, ref, _) {
                final epoch = ref.watch(recommendationResetEpochProvider);
                return Stack(
                  children: [
                    DesktopSettingsScreen(
                      resetRecommendationsAction: () async {
                        resetCalls += 1;
                      },
                    ),
                    Positioned(
                      right: 0,
                      bottom: 0,
                      child: Text('RESET_EPOCH:$epoch'),
                    ),
                  ],
                );
              },
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('RESET_EPOCH:0'), findsOneWidget);

      await tester.tap(find.text('Storage & cache'));
      await tester.pumpAndSettle();
      final resetBtn = find.text('Reset recommendations');
      await tester.ensureVisible(resetBtn);

      // Cancel leaves the recommendation state untouched.
      await tester.tap(resetBtn);
      await tester.pumpAndSettle();
      expect(find.text('Reset recommendations?'), findsOneWidget);
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(resetCalls, 0);
      expect(find.text('RESET_EPOCH:0'), findsOneWidget);

      // Confirm invokes the reset and bumps the epoch.
      await tester.tap(resetBtn);
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(of: find.byType(PhoenixGlassAlert), matching: find.text('Reset')),
      );
      await tester.pumpAndSettle();
      expect(resetCalls, 1);
      expect(find.text('RESET_EPOCH:1'), findsOneWidget);
      expect(find.textContaining('Top picks are being worked out again'), findsOneWidget);
    });
  });

  group('Mobile UI (iOS-first Liquid Glass)', () {
    testWidgets('MobileLiquidGlassShell renders floating capsule dock', (tester) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const MobileLiquidGlassShell(location: '/home', child: Text('Feed')),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Home'), findsOneWidget);
      expect(find.text('Movies'), findsOneWidget);
      expect(find.text('Series'), findsOneWidget);
      expect(find.text('Library'), findsOneWidget);
      expect(find.byType(NavigationRail), findsNothing);
    });

    testWidgets('MobileLiquidGlassShell shows the tab wallpaper; Watched shares Library', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      const art = 'https://img.example.test/sintel-fanart.jpg';
      final container = ProviderContainer();
      addTearDown(container.dispose);
      container.read(shellWallpaperProvider('/favorites').notifier).show(art);

      Future<void> pumpAt(String location) => tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: MobileLiquidGlassShell(location: location, child: const Text('Tab')),
          ),
        ),
      );

      await pumpAt('/watched');
      expect(tester.widget<PhoenixWallpaper>(find.byType(PhoenixWallpaper)).imageUrl, art);
      await pumpAt('/home');
      expect(tester.widget<PhoenixWallpaper>(find.byType(PhoenixWallpaper)).imageUrl, isNull);
    });

    testWidgets('MobileLiquidGlassShell folds the dock to icons while scrolling down', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: MobileLiquidGlassShell(
              location: '/home',
              child: ListView(
                children: [for (var i = 0; i < 60; i++) SizedBox(height: 80, child: Text('Row $i'))],
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Movies'), findsOneWidget);

      // Scrolling down folds the dock: labels go, the tabs stay (and stay named).
      await tester.drag(find.text('Row 3'), const Offset(0, -300));
      await tester.pumpAndSettle();
      expect(find.text('Movies'), findsNothing);
      expect(find.bySemanticsLabel('Movies'), findsOneWidget);

      // Scrolling back up unfolds it.
      await tester.drag(find.text('Row 6'), const Offset(0, 120));
      await tester.pumpAndSettle();
      expect(find.text('Movies'), findsOneWidget);
    });

    testWidgets('MobileGlassHeaderPage scrolls the list under a header that frosts', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        MaterialApp(
          theme: phoenixTheme(),
          home: Scaffold(
            body: MobileGlassHeaderPage(
              header: const SizedBox(height: 120),
              body: (context, headerHeight) => ListView(
                padding: EdgeInsets.only(top: headerHeight),
                children: [for (var i = 0; i < 40; i++) SizedBox(height: 80, child: Text('Row $i'))],
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      double frost() => tester
          .widget<AnimatedOpacity>(
            find.descendant(
              of: find.byType(MobileGlassHeaderPage),
              matching: find.byType(AnimatedOpacity),
            ),
          )
          .opacity;

      // The list starts below the header, which is clear at the top.
      expect(tester.getTopLeft(find.text('Row 0')).dy, 120);
      expect(frost(), 0);

      // Scrolled: rows pass under the header, and it frosts over them.
      await tester.drag(find.text('Row 2'), const Offset(0, -200));
      await tester.pumpAndSettle();
      expect(tester.getTopLeft(find.text('Row 1')).dy, lessThan(120));
      expect(frost(), 1);

      // Back at the top: clear again.
      await tester.drag(find.text('Row 4'), const Offset(0, 400));
      await tester.pumpAndSettle();
      expect(frost(), 0);
    });

    testWidgets('Settings and Downloads on phones scroll under a top bar that frosts', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      debugDesktopHostOverride = false;
      addTearDown(() => debugDesktopHostOverride = null);

      await tester.pumpWidget(
        MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: DesktopSubpage(
            title: 'Settings',
            onBack: () {},
            child: Builder(
              builder: (context) => ListView(
                padding: EdgeInsets.only(top: DesktopSubpage.topInsetOf(context)),
                children: [for (var i = 0; i < 40; i++) SizedBox(height: 80, child: Text('Row $i'))],
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      double frost() => tester
          .widget<AnimatedOpacity>(
            find.descendant(
              of: find.byType(MobileGlassHeaderPage),
              matching: find.byType(AnimatedOpacity),
            ),
          )
          .opacity;

      // Back sits where the other phone top bars put their buttons, and the
      // page starts below the bar.
      final back = tester.getRect(find.byTooltip('Back'));
      expect(back.topLeft, const Offset(20, 12));
      expect(tester.getTopLeft(find.text('Row 0')).dy, kMobileTopBarHeight);
      expect(frost(), 0);

      await tester.drag(find.text('Row 2'), const Offset(0, -200));
      await tester.pumpAndSettle();
      expect(tester.getTopLeft(find.text('Row 1')).dy, lessThan(kMobileTopBarHeight));
      expect(tester.getRect(find.byTooltip('Back')), back);
      expect(frost(), 1);
    });

    testWidgets('MobileSettingsSections opens one category at a time', (tester) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        MaterialApp(
          theme: phoenixTheme(),
          home: const Scaffold(
            body: SingleChildScrollView(
              child: MobileSettingsSections(
                sections: [
                  (
                    icon: Icons.play_circle_outline_rounded,
                    title: 'Playback',
                    description: 'How video plays.',
                    children: [Text('Quality row')],
                  ),
                  (
                    icon: Icons.subtitles_outlined,
                    title: 'Subtitles',
                    description: 'How subtitles look.',
                    children: [Text('Size row')],
                  ),
                ],
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();

      // Closed: an overview of titles and descriptions, no settings built.
      expect(find.text('How video plays.'), findsOneWidget);
      expect(find.text('Quality row'), findsNothing);
      expect(find.text('Size row'), findsNothing);

      await tester.tap(find.text('Playback'));
      await tester.pumpAndSettle();
      expect(find.text('Quality row'), findsOneWidget);

      // Opening another closes the first.
      await tester.tap(find.text('Subtitles'));
      await tester.pumpAndSettle();
      expect(find.text('Size row'), findsOneWidget);
      expect(find.text('Quality row'), findsNothing);

      // Tapping the open one folds it.
      await tester.tap(find.text('Subtitles'));
      await tester.pumpAndSettle();
      expect(find.text('Size row'), findsNothing);
    });

    testWidgets('MobileHomeScreen renders Spotlight hero with Watch Now CTA', (tester) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            homeFeedProvider.overrideWith(
              (ref) async => const HomeFeed(
                spotlight: [_sampleMovie],
                topTenMovies: [_sampleMovie],
                // A second rail, so the page is long enough to scroll.
                trendingShows: [_sampleShow],
              ),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: MobileHomeScreen()),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Sintel'), findsWidgets);
      expect(find.text('Watch now'), findsOneWidget);
      expect(find.text('Details'), findsOneWidget);
      expect(find.byTooltip('Settings').hitTestable(), findsOneWidget);

      // The top bar stays pinned while the page scrolls (Settings reachable).
      final settingsBefore = tester.getTopLeft(find.byTooltip('Settings'));
      final heroBefore = tester.getTopLeft(find.text('Watch now'));
      await tester.drag(find.text('Watch now'), const Offset(0, -400));
      await tester.pumpAndSettle();
      expect(tester.getTopLeft(find.text('Watch now')).dy, lessThan(heroBefore.dy - 100));
      expect(tester.getTopLeft(find.byTooltip('Settings')), settingsBefore);
      expect(find.byTooltip('Settings').hitTestable(), findsOneWidget);
      // ...and has turned to frosted glass over the scrolled page.
      final frost = tester.widget<AnimatedOpacity>(
        find.descendant(
          of: find.byType(MobileGlassHeaderPage),
          matching: find.byType(AnimatedOpacity),
        ),
      );
      expect(frost.opacity, 1);
    });

    testWidgets('MobileHomeScreen keeps Settings while loading, where the other tabs have it', (tester) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      final never = Completer<HomeFeed>();

      await tester.pumpWidget(
        ProviderScope(
          overrides: [homeFeedProvider.overrideWith((ref) => never.future)],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: MobileHomeScreen()),
          ),
        ),
      );
      await tester.pump();
      expect(find.byTooltip('Settings').hitTestable(), findsOneWidget);
      final onHome = tester.getRect(find.byTooltip('Settings'));

      // Same spot as on the other tabs, so it does not jump when switching.
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            genresProvider.overrideWith((ref, kind) async => const <GenreItem>[]),
            browseProvider.overrideWith2(
              (q) => _FakeBrowseNotifier(
                q,
                (query) async => const BrowsePage(items: [], nextPage: null),
              ),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: MobileBrowseScreen(kind: BrowseKind.movies)),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.getRect(find.byTooltip('Settings')), onHome);
    });

    testWidgets('MobileMovieDetailsScreen keeps its top bar while scrolling and frosts it', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            similarMoviesProvider.overrideWith((ref, id) async => const []),
            movieSourcesProvider.overrideWith((ref, id) async => emptySourceResults),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const MobileMovieDetailsScreen(movie: _sampleMovie),
          ),
        ),
      );
      await tester.pumpAndSettle();

      final back = tester.getRect(find.byTooltip('Back'));
      final favorite = tester.getRect(find.byTooltip('Add to Favorites'));
      // Same place and margins as the tabs' top bars.
      expect(back.left, 20);
      expect(back.top, 12);
      double frost() => tester
          .widget<AnimatedOpacity>(
            find.descendant(
              of: find.byType(MobileGlassHeaderPage),
              matching: find.byType(AnimatedOpacity),
            ),
          )
          .opacity;
      expect(frost(), 0);

      await tester.drag(find.text('Sintel').first, const Offset(0, -300));
      await tester.pumpAndSettle();
      expect(tester.getRect(find.byTooltip('Back')), back);
      expect(tester.getRect(find.byTooltip('Add to Favorites')), favorite);
      expect(find.byTooltip('Back').hitTestable(), findsOneWidget);
      expect(frost(), 1);
    });

    testWidgets('MobileBrowseScreen filters by genre and searches cleanly', (tester) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          retry: (_, _) => null,
          overrides: [
            genresProvider.overrideWith(
              (ref, kind) async => const [GenreItem(key: 'comedy', title: 'Comedy', count: 50)],
            ),
            browseProvider.overrideWith2(
              (q) => _FakeBrowseNotifier(q, (query) async {
                if (query.genre == 'comedy') {
                  return const BrowsePage(items: [_sampleMovie], nextPage: null);
                }
                return const BrowsePage(items: [], nextPage: null);
              }),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: MobileBrowseScreen(kind: BrowseKind.movies)),
          ),
        ),
      );
      await tester.pumpAndSettle();

      // Settings is reachable from every tab, not only Home.
      expect(find.byTooltip('Settings'), findsOneWidget);
      expect(find.text('Nothing found'), findsOneWidget);
      await tester.tap(find.text('Comedy'));
      await tester.pumpAndSettle();
      expect(find.text('Sintel'), findsOneWidget);
    });

    testWidgets(
      'MobileLiquidGlassShell draws Android nav scrim and keeps dock pinned behind soft keyboard',
      (tester) async {
        tester.view.physicalSize = const Size(393, 852);
        tester.view.devicePixelRatio = 1.0;
        tester.view.viewPadding = const FakeViewPadding(bottom: 48);
        tester.view.padding = const FakeViewPadding(bottom: 48);
        debugDefaultTargetPlatformOverride = TargetPlatform.android;
        addTearDown(() {
          debugDefaultTargetPlatformOverride = null;
          tester.view.reset();
        });

        await tester.pumpWidget(
          ProviderScope(
            child: MaterialApp(
              localizationsDelegates: phoenixLocalizationsDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              theme: phoenixTheme(),
              home: const MobileLiquidGlassShell(location: '/movies', child: Text('Browse')),
            ),
          ),
        );
        await tester.pumpAndSettle();

        // Android gets a bottom dark scrim behind the transparent system nav bar.
        final scrim = find.byKey(const ValueKey('mobile-android-nav-scrim'));
        expect(scrim, findsOneWidget);
        expect(tester.getSize(scrim).height, 66); // 48 nav inset + 18 fade below dock

        final dockYClosed = tester.getBottomLeft(find.text('Home')).dy;

        // Open the soft keyboard: the dock must stay anchored at the bottom (behind
        // the keyboard) instead of rising up above the keyboard + nav bar inset, and
        // the nav scrim hides while the keyboard covers the bottom edge.
        tester.view.viewInsets = const FakeViewPadding(bottom: 300);
        tester.view.padding = FakeViewPadding.zero;
        await tester.pumpAndSettle();

        expect(tester.getBottomLeft(find.text('Home')).dy, dockYClosed);
        expect(scrim, findsNothing);

        // On iOS, the Android nav scrim is never rendered.
        tester.view.viewInsets = FakeViewPadding.zero;
        tester.view.padding = const FakeViewPadding(bottom: 34);
        tester.view.viewPadding = const FakeViewPadding(bottom: 34);
        debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
        await tester.pumpWidget(
          ProviderScope(
            child: MaterialApp(
              localizationsDelegates: phoenixLocalizationsDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              theme: phoenixTheme(),
              home: const MobileLiquidGlassShell(location: '/home', child: Text('Feed')),
            ),
          ),
        );
        await tester.pumpAndSettle();
        expect(scrim, findsNothing);
      },
    );

    testWidgets(
      'MobileHomeScreen renders personal picks with reasons when history exists',
      (tester) async {
        tester.view.physicalSize = const Size(393, 2800);
        tester.view.devicePixelRatio = 1.0;
        addTearDown(tester.view.reset);

        const picked = MovieItem(
          imdbId: 'tt9100001',
          title: 'Picked Mobile Movie',
          year: 2016,
          synopsis: '',
          genres: ['Sci-Fi'],
          directors: [],
          cast: [],
          sources: [],
        );
        const pickedShow = ShowItem(
          imdbId: 'tt9100002',
          title: 'Picked Mobile Series',
          year: 2022,
          numSeasons: 2,
          rating: 8.7,
        );

        await tester.pumpWidget(
          ProviderScope(
            overrides: [
              homeFeedProvider.overrideWith(
                (ref) async => const HomeFeed(
                  spotlight: [_sampleMovie],
                  topTenMovies: [_sampleMovie],
                  trendingShows: [_sampleShow],
                ),
              ),
              hasTasteHistoryProvider.overrideWithValue(true),
              recommendedMoviesProvider.overrideWith(
                (ref) async => const [
                  RecommendedMovie(
                    movie: picked,
                    reason: 'Because you watched Dune',
                    reasonKind: 'because_you_watched',
                    reasonValues: ['Dune'],
                  ),
                ],
              ),
              recommendedShowsProvider.overrideWith(
                (ref) async => const [
                  RecommendedShow(
                    show_: pickedShow,
                    reason: 'From Denis Villeneuve',
                    reasonKind: 'from',
                    reasonValues: ['Denis Villeneuve'],
                  ),
                ],
              ),
              newReleasesProvider.overrideWith((ref) async => const [_sampleMovie]),
              topRatedMoviesProvider.overrideWith((ref) async => const [_sampleMovie]),
            ],
            child: MaterialApp(
              localizationsDelegates: phoenixLocalizationsDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              theme: phoenixTheme(),
              home: const Scaffold(body: MobileHomeScreen()),
            ),
          ),
        );
        await tester.pumpAndSettle();

        expect(find.text('Top picks for you'), findsOneWidget);
        expect(find.text('Picked Mobile Movie'), findsOneWidget);
        expect(find.text('Like Dune'), findsOneWidget); // short per-card reason
        expect(find.text('Because you watched Arrival'), findsNothing);
        expect(find.text('Series picked for you'), findsOneWidget);
        expect(find.text('Picked Mobile Series'), findsOneWidget);
        expect(find.text('From Denis Villeneuve'), findsOneWidget);
      },
    );

    testWidgets('MobileHomeScreen hides personal rails until there is history', (tester) async {
      tester.view.physicalSize = const Size(393, 2800);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            homeFeedProvider.overrideWith(
              (ref) async => const HomeFeed(
                spotlight: [_sampleMovie],
                topTenMovies: [_sampleMovie],
                trendingShows: [_sampleShow],
              ),
            ),
            hasTasteHistoryProvider.overrideWithValue(false),
            newReleasesProvider.overrideWith((ref) async => const [_sampleMovie]),
            topRatedMoviesProvider.overrideWith((ref) async => const [_sampleMovie]),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: MobileHomeScreen()),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Top picks for you'), findsNothing);
      expect(find.text('Series picked for you'), findsNothing);
      expect(find.textContaining('Because you watched'), findsNothing);
      expect(find.text('New releases'), findsOneWidget);
      expect(find.text('Top rated on IMDb'), findsOneWidget);
    });

    testWidgets('MobileLibraryScreen switches between Favorites and Watched on clean matte bar', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(393, 852);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final container = ProviderContainer();
      addTearDown(container.dispose);
      container.read(libraryProvider.notifier)
        ..toggleFavorite(LibraryEntry.movie(_sampleMovie))
        ..toggleWatched(LibraryEntry.show(_sampleShow));

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: MobileLibraryScreen()),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Sintel'), findsOneWidget);
      expect(find.text('Mini Series'), findsNothing);

      await tester.tap(find.text('Watched'));
      await tester.pumpAndSettle();
      expect(find.text('Mini Series'), findsOneWidget);
      expect(find.text('Sintel'), findsNothing);
    });

    testWidgets('SourcesSettingsSection renders providers and supports removing entries', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      final container = ProviderContainer();
      addTearDown(container.dispose);
      container.read(settingsProvider.notifier)
        ..addStreamAddon('https://stream.example.test')
        ..addStreamAddon('https://stream2.example.test')
        ..addSubtitleAddon('https://subs.example.test');

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(
              body: SingleChildScrollView(
                padding: EdgeInsets.all(24),
                child: SourcesSettingsSection(),
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();

      expect(find.text('Stream addons'), findsOneWidget);
      expect(find.text('2 stream addons active'), findsOneWidget);
      expect(find.text('Stremio stream'), findsNWidgets(2));
      expect(find.text('Catalog Mirror'), findsNothing);
      // Default opensubtitles-v3.strem.io + custom subtitle addon both live in the unified list (no separate toggle).
      expect(find.text('Stremio subtitles'), findsNWidgets(2));
      expect(find.text(kDefaultSubtitleAddon), findsOneWidget);
      expect(find.text('Built-in Stremio OpenSubtitles v3'), findsNothing);
      expect(find.text('https://stream.example.test'), findsOneWidget);
      expect(find.text('Import JSON / URL'), findsOneWidget);
      expect(find.text('Export config'), findsOneWidget);

      // Removing one source updates state live.
      await tester.tap(find.byTooltip('Remove source').first);
      await tester.pumpAndSettle();
      expect(find.text('https://stream.example.test'), findsNothing);
      expect(find.text('1 stream addon active'), findsOneWidget);
    });

    test('Switching the metadata source invalidates Movies & Series browse providers', () async {
      var builds = 0;
      const q = (kind: BrowseKind.movies, keywords: '', sort: SortBy.popular, genre: null, year: null, studio: null);
      final container = ProviderContainer(
        overrides: [
          browseProvider(q).overrideWith(
            () => _FakeBrowseNotifier(q, (_) async {
              builds++;
              return BrowsePage(
                items: [
                  MovieItem(
                    imdbId: 'tt000000$builds',
                    title: builds == 1 ? 'Stale Custom Movie' : 'Fresh Default Movie',
                    synopsis: '',
                    genres: const [],
                    directors: const [],
                    cast: const [],
                    sources: const [],
                  ),
                ],
                nextPage: null,
              );
            }),
          ),
        ],
      );
      addTearDown(container.dispose);

      final before = await container.read(browseProvider(q).future);
      expect((before.items.first as MovieItem).title, 'Stale Custom Movie');
      expect(builds, 1);

      container.read(settingsProvider.notifier).setMetadataSource(MetadataSourceChoice.cinemeta);
      final after = await container.read(browseProvider(q).future);
      expect((after.items.first as MovieItem).title, 'Fresh Default Movie');
      expect(builds, 2);
    });

    testWidgets('TorrentSourcesList distinguishes unconfigured, cooling-down, and empty states', (
      tester,
    ) async {
      tester.view.physicalSize = const Size(1280, 800);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(
        MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: Scaffold(
            body: TorrentSourcesList(
              sources: const [],
              loading: false,
              selected: null,
              progressByHash: const {},
              cachedHashes: const {},
              coolingDownHosts: const ['addon.example.test (120s)'],
              onSelect: (_) {},
              onDoubleTapPlay: (_) {},
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.textContaining('Rate-limited or cooling down: addon.example.test (120s)'), findsOneWidget);
    });

    test('friendlyError strips Rust Caused by chains and Stack backtraces', () {
      const raw =
          'AnyhowException(sources network error: HTTP status client error (404 Not Found) '
          'for url (https://example.test/manifest.json)\n\n'
          'Caused by:\n    HTTP status client error (404 Not Found)\n\n'
          'Stack backtrace:\n   0: <unknown>\n   1: <unknown>)';
      final cleaned = friendlyError(raw);
      expect(cleaned, isNot(contains('Stack backtrace')));
      expect(cleaned, isNot(contains('Caused by')));
      expect(cleaned, contains('404 Not Found'));

      final generic = friendlyError(
        'AnyhowException(invalid source query: invalid addon URL: bad\n\nStack backtrace:\n  0: x)',
      );
      expect(generic, 'invalid addon URL: bad');
    });
  });

  group('Translations (l10n)', () {
    tearDown(() => currentL10n = lookupAppLocalizations(const Locale('en')));

    test('resolveUiLocale prefers the saved language, then the OS, then English', () {
      expect(resolveUiLocale('de', const [Locale('fr', 'FR')]), const Locale('de'));
      expect(resolveUiLocale(null, const [Locale('fr', 'FR')]), const Locale('fr'));
      expect(resolveUiLocale(null, const [Locale('ja'), Locale('it', 'IT')]), const Locale('it'));
      expect(resolveUiLocale('xx', const [Locale('ja')]), const Locale('en'));
      expect(resolveUiLocale(null, const []), const Locale('en'));
    });

    test('every translation has exactly the keys and placeholders of app_en.arb', () {
      Map<String, dynamic> load(String lang) =>
          jsonDecode(File('lib/l10n/app_$lang.arb').readAsStringSync()) as Map<String, dynamic>;
      final en = load('en');
      final keys = en.keys.where((k) => !k.startsWith('@')).toSet();
      Set<String> names(String v) => RegExp(r'\{(\w+)[,}]')
          .allMatches(v)
          .map((m) => m.group(1)!)
          .where((n) => !RegExp(r'^\d').hasMatch(n))
          .toSet();
      for (final (code, _) in kUiLanguages.where((l) => l.$1 != 'en')) {
        final tr = load(code);
        expect(tr.keys.where((k) => !k.startsWith('@')).toSet(), keys, reason: code);
        for (final k in keys) {
          expect(names(tr[k] as String), names(en[k] as String), reason: '$code $k');
        }
      }
      expect(AppLocalizations.supportedLocales.map((l) => l.languageCode).toSet(),
          kUiLanguages.map((l) => l.$1).toSet());
    });

    test('genre, language, status and pick reason labels translate known values only', () {
      final de = lookupAppLocalizations(const Locale('de'));
      expect(genreLabel(de, 'Sci-Fi'), 'Science-Fiction');
      expect(genreLabel(de, 'anime'), 'Anime');
      expect(languageLabel(de, 'Portuguese (BR)'), 'Portugiesisch (BR)');
      expect(languageLabel(de, 'XYZ'), 'XYZ');
      expect(showStatusLabel(de, 'Ended'), 'Beendet');
      expect(showStatusLabel(de, 'Pilot'), 'Pilot');
      expect(pickReasonLabel(de, 'because_you_watched', ['Dune'], 'x'), 'Weil du Dune gesehen hast');
      expect(pickReasonLabel(de, 'because_you_liked', ['Dune'], 'x'), 'Weil dir Dune gefallen hat');
      expect(pickReasonLabel(de, 'genres', ['Drama', 'War'], 'x'), 'Drama · Krieg');
      expect(pickReasonShort(de, 'blend', ['Drama', 'War'], 'x'), 'Drama + Krieg');
      expect(pickReasonLabel(de, 'gem', ['War'], 'x'), 'Geheimtipp · Krieg');
      expect(pickReasonLabel(de, 'recent', ['War'], 'x'), 'Zuletzt beliebt · Krieg');
      expect(pickReasonLabel(de, 'unknown', const [], 'Fallback'), 'Fallback');
      expect(pickReasonShort(de, 'theme', ['time-travel'], 'x'), 'Zeitreisen');
      expect(pickReasonLabel(de, 'based_on', ['A', 'B'], 'x'), 'Basierend auf A und B');
    });

    test('cards get a short pick reason that keeps the title readable', () {
      final en = lookupAppLocalizations(const Locale('en'));
      expect(pickReasonShort(en, 'because_you_watched', ['Demon Slayer: Kimetsu no Yaiba'], 'x'),
          'Like Demon Slayer');
      expect(pickReasonShort(en, 'because_you_liked', ['Dune'], 'x'), 'Like Dune');
      expect(pickReasonShort(en, 'from', ['Denis Villeneuve'], 'x'), 'From Denis Villeneuve');
      expect(pickReasonShort(lookupAppLocalizations(const Locale('de')), 'because_you_watched', ['Dune'], 'x'),
          'Wie Dune');
      // Short or one-word main titles keep their subtitle.
      expect(shortTitle('Mission: Impossible'), 'Mission: Impossible');
      expect(shortTitle('Mission: Impossible - Dead Reckoning'), 'Mission: Impossible');
      expect(shortTitle('Alien: Romulus'), 'Alien: Romulus');
      expect(shortTitle('Spider-Man: Across the Spider-Verse'), 'Spider-Man');
      expect(shortTitle('Star Wars: Episode IV - A New Hope'), 'Star Wars');
    });

    test('track labels follow the active UI language', () {
      currentL10n = lookupAppLocalizations(const Locale('de'));
      expect(describeTrack(number: 1, language: 'eng', codec: 'aac', channelCount: 2),
          'Englisch · AAC · Stereo');
      expect(describeTrack(number: 2, codec: 'ac3', channels: '5.1(side)'), 'Spur 2 · Dolby Digital · 5.1');
      // A title equal to the English language name is not repeated.
      expect(describeTrack(number: 1, language: 'fre', title: 'French'), 'Französisch');
    });

    test('Trakt sync summary uses singular for one item and lists titles Trakt did not find', () {
      accounts_api.TraktSyncReportItem report({
        int movies = 0,
        int episodes = 0,
        int notFound = 0,
        int showsIn = 0,
        int showsOut = 0,
        int removedHere = 0,
        int removedOnTrakt = 0,
      }) =>
          accounts_api.TraktSyncReportItem(
            importedBookmarks: 0,
            importedWatched: 0,
            importedEpisodes: 0,
            importedShows: showsIn,
            pushedBookmarks: 0,
            pushedWatched: movies,
            pushedEpisodes: episodes,
            pushedShows: showsOut,
            notFound: notFound,
            removedHere: removedHere,
            removedOnTrakt: removedOnTrakt,
          );
      expect(describeTraktSync(report(movies: 38, episodes: 1)),
          'Synced: 38 movies sent, 1 episode sent');
      expect(describeTraktSync(report(movies: 1, notFound: 2)),
          'Synced: 1 movie sent, 2 not found on Trakt');
      expect(describeTraktSync(report()), 'Already in sync');
      expect(describeTraktSync(report(showsIn: 2, showsOut: 1)),
          'Synced: 2 shows marked watched, 1 watched show sent');
      // Removals made on another device reach this one, and the other way round.
      expect(describeTraktSync(report(removedHere: 1, removedOnTrakt: 3)),
          'Synced: 1 removed here, 3 removed on Trakt');
      currentL10n = lookupAppLocalizations(const Locale('de'));
      expect(describeTraktSync(report(movies: 1, episodes: 3)),
          'Synchronisiert: 1 Film gesendet, 3 Folgen gesendet');
    });

    testWidgets('widgets render the selected locale', (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          locale: const Locale('de'),
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: Builder(
            builder: (ctx) => Scaffold(
              body: Column(
                children: [
                  DesktopDetailTopBar(onBack: () {}),
                  ElevatedButton(
                    onPressed: () => showKeyboardShortcutsDialog(ctx),
                    child: const Text('open'),
                  ),
                ],
              ),
            ),
          ),
        ),
      );
      expect(find.text('Zurück'), findsWidgets);
      await tester.tap(find.text('open'));
      await tester.pumpAndSettle();
      expect(find.text('Tastatur- & Maus-Kürzel'), findsOneWidget);
      expect(find.text('Strg'), findsWidgets);
    });
  });
  group('Update check', () {
    const newer = UpdateCheckItem(
      updateAvailable: true,
      latestVersion: '0.2.0',
      releaseUrl: 'https://github.com/example/app/releases/tag/v0.2.0',
      installMethod: UpdateInstallMethod.releasePage,
    );
    const current = UpdateCheckItem(
      updateAvailable: false,
      latestVersion: '0.1.0',
      installMethod: UpdateInstallMethod.releasePage,
    );
    UpdateCheckItem newerVia(UpdateInstallMethod method) => UpdateCheckItem(
          updateAvailable: true,
          latestVersion: '0.2.0',
          releaseUrl: newer.releaseUrl,
          installMethod: method,
        );

    Widget host({
      required UpdateChecker checker,
      required Widget child,
      List<String>? calls,
      _FakeUpdatePlatform? platform,
    }) {
      return ProviderScope(
        overrides: [
          updatePlatformProvider.overrideWithValue(platform ?? _FakeUpdatePlatform()),
          appVersionProvider.overrideWith((ref) async => '0.1.0'),
          updateCheckerProvider.overrideWithValue((version) async {
            calls?.add(version);
            return checker(version);
          }),
        ],
        child: child,
      );
    }

    Widget settingsRow(
      UpdateChecker checker, {
      List<String>? calls,
      _FakeUpdatePlatform? platform,
    }) =>
        host(
          checker: checker,
          calls: calls,
          platform: platform,
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: UpdateStatusRow()),
          ),
        );

    testWidgets('Settings row checks on demand and offers the download', (tester) async {
      final calls = <String>[];
      await tester.pumpWidget(settingsRow((_) async => newer, calls: calls));
      await tester.pumpAndSettle();
      expect(find.text('Version 0.1.0'), findsOneWidget);
      expect(find.text('Not checked yet'), findsOneWidget);
      expect(calls, isEmpty, reason: 'no request until asked');

      await tester.tap(find.text('Check now'));
      await tester.pumpAndSettle();
      expect(calls, ['0.1.0']);
      expect(find.text('Version 0.2.0 is available.'), findsOneWidget);
      expect(find.text('Download'), findsOneWidget);
      expect(find.text('Check now'), findsNothing);
    });

    testWidgets('Settings row reports up to date and failures', (tester) async {
      await tester.pumpWidget(settingsRow((_) async => current));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Check now'));
      await tester.pumpAndSettle();
      expect(find.text('You have the latest version.'), findsOneWidget);

      await tester.pumpWidget(settingsRow((_) async => throw Exception('HTTP 403')));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Check now'));
      await tester.pumpAndSettle();
      expect(find.text("Couldn't check for updates."), findsOneWidget);
      expect(find.text('Check now'), findsOneWidget, reason: 'can retry');
    });

    testWidgets('Update now downloads, shows progress, then restarts to update', (tester) async {
      final platform = _FakeUpdatePlatform();
      await tester.pumpWidget(
        settingsRow((_) async => newerVia(UpdateInstallMethod.windowsInstaller), platform: platform),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Check now'));
      await tester.pumpAndSettle();
      expect(find.text('Update now'), findsOneWidget);
      expect(find.text('Download'), findsNothing, reason: 'installs in the app');

      platform.next = _status(UpdateDownloadPhase.downloading, done: 50, total: 100);
      await tester.tap(find.text('Update now'));
      await tester.pump();
      expect(platform.started, ['0.1.0']);
      await tester.pump(kUpdatePollInterval);
      await tester.pump();
      expect(find.text('Downloading version 0.2.0… 50%'), findsOneWidget);
      expect(find.byType(LinearProgressIndicator), findsOneWidget);

      platform.next = _status(UpdateDownloadPhase.ready, done: 100, total: 100, path: 'C:/t/setup.exe');
      await tester.pump(kUpdatePollInterval);
      await tester.pump();
      expect(find.text('Version 0.2.0 is ready to install.'), findsOneWidget);
      await tester.tap(find.text('Restart to update'));
      await tester.pump();
      expect(platform.installed, [(UpdateInstallMethod.windowsInstaller, 'C:/t/setup.exe')]);
    });

    testWidgets('Android waits for installer status and allows retry after cancel', (tester) async {
      final platform = _FakeUpdatePlatform();
      final statuses = StreamController<int>.broadcast();
      addTearDown(statuses.close);
      platform.installStatuses = statuses.stream;
      await tester.pumpWidget(
        settingsRow((_) async => newerVia(UpdateInstallMethod.androidPackage), platform: platform),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Check now'));
      await tester.pumpAndSettle();
      platform.next = _status(UpdateDownloadPhase.ready, path: 'update.apk');
      await tester.tap(find.text('Update now'));
      await tester.pump(kUpdatePollInterval);
      await tester.pump(kUpdatePollInterval);
      await tester.tap(find.text('Install'));
      await tester.tap(find.text('Install'));
      await tester.pump();
      statuses.add(-1);
      await tester.pump();
      expect(platform.installed, hasLength(1));
      expect(find.text('Installing update…'), findsOneWidget);
      statuses.add(3);
      await tester.pump();
      await tester.pump();
      await tester.tap(find.text('Install'));
      await tester.pump();
      expect(platform.installed, hasLength(2));
      statuses.add(1);
      await tester.pump();
      await tester.pump();
      expect(find.text('Install'), findsOneWidget);
    });

    testWidgets('a failed safety check is reported and can be retried', (tester) async {
      final platform = _FakeUpdatePlatform();
      await tester.pumpWidget(
        settingsRow((_) async => newerVia(UpdateInstallMethod.androidPackage), platform: platform),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Check now'));
      await tester.pumpAndSettle();
      platform.next = _status(UpdateDownloadPhase.failed, failure: UpdateFailure.verification);
      await tester.tap(find.text('Update now'));
      await tester.pump();
      await tester.pump(kUpdatePollInterval);
      await tester.pump();
      expect(
        find.text("The update didn't pass the safety check, so it wasn't installed."),
        findsOneWidget,
      );
      expect(platform.installed, isEmpty);
      // Stopped polling; the button works again.
      await tester.tap(find.text('Update now'));
      await tester.pump();
      expect(platform.started, hasLength(2));
      await tester.pump(kUpdatePollInterval);
    });

    testWidgets('macOS hands the update to Sparkle', (tester) async {
      final platform = _FakeUpdatePlatform();
      await tester.pumpWidget(
        settingsRow((_) async => newerVia(UpdateInstallMethod.sparkle), platform: platform),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Check now'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Update now'));
      await tester.pump();
      expect(platform.sparkleOpened, 1);
      expect(platform.started, isEmpty);
    });

    Future<List<String>> pumpNoticeHost(
      WidgetTester tester, {
      required UpdateChecker checker,
      required bool enabled,
    }) async {
      final calls = <String>[];
      final messengerKey = GlobalKey<ScaffoldMessengerState>();
      final router = GoRouter(
        routes: [GoRoute(path: '/', builder: (_, _) => const Scaffold(body: Text('home')))],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            settingsProvider.overrideWith(() => _FixedSettings(AppSettings(checkForUpdates: enabled))),
            updatePlatformProvider.overrideWithValue(_FakeUpdatePlatform()),
            appVersionProvider.overrideWith((ref) async => '0.1.0'),
            updateCheckerProvider.overrideWithValue((version) async {
              calls.add(version);
              return checker(version);
            }),
          ],
          child: MaterialApp.router(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            routerConfig: router,
            scaffoldMessengerKey: messengerKey,
            builder: (_, child) => UpdateNoticeHost(
              messengerKey: messengerKey,
              router: router,
              child: child ?? const SizedBox.shrink(),
            ),
          ),
        ),
      );
      await tester.pump();
      expect(calls, isEmpty, reason: 'waits before checking');
      await tester.pump(kStartupUpdateCheckDelay);
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      return calls;
    }

    testWidgets('startup notice appears when a newer release exists', (tester) async {
      final calls = await pumpNoticeHost(tester, checker: (_) async => newer, enabled: true);
      expect(calls, ['0.1.0']);
      expect(find.text('Phoenix Player 0.2.0 is available.'), findsOneWidget);
      expect(find.widgetWithText(SnackBarAction, 'Download'), findsOneWidget);
    });

    testWidgets('startup notice offers Update now where the app can install', (tester) async {
      await pumpNoticeHost(
        tester,
        checker: (_) async => newerVia(UpdateInstallMethod.windowsInstaller),
        enabled: true,
      );
      expect(find.widgetWithText(SnackBarAction, 'Update now'), findsOneWidget);
      expect(find.widgetWithText(SnackBarAction, 'Download'), findsNothing);
    });

    testWidgets('no startup notice when up to date or switched off', (tester) async {
      var calls = await pumpNoticeHost(tester, checker: (_) async => current, enabled: true);
      expect(calls, ['0.1.0']);
      expect(find.byType(SnackBar), findsNothing);

      await tester.pumpWidget(const SizedBox.shrink());
      calls = await pumpNoticeHost(tester, checker: (_) async => newer, enabled: false);
      expect(calls, isEmpty, reason: 'the setting turns the request off');
      expect(find.byType(SnackBar), findsNothing);
    });
  });
}

/// Settings with fixed values, without touching the Rust store.
UpdateDownloadStatus _status(
  UpdateDownloadPhase phase, {
  int done = 0,
  int total = 0,
  String? path,
  UpdateFailure? failure,
}) =>
    UpdateDownloadStatus(
      phase: phase,
      version: '0.2.0',
      downloaded: BigInt.from(done),
      total: BigInt.from(total),
      path: path,
      failure: failure,
    );

/// Records what the in-app updater asks the platform to do.
class _FakeUpdatePlatform implements UpdatePlatform {
  UpdateDownloadStatus next = _status(UpdateDownloadPhase.idle);
  final started = <String>[];
  final installed = <(UpdateInstallMethod, String)>[];
  var sparkleOpened = 0;

  @override
  Future<void> startDownload(String currentVersion) async => started.add(currentVersion);

  @override
  Future<UpdateDownloadStatus> status() async => next;

  @override
  Future<void> install(UpdateInstallMethod method, String path) async =>
      installed.add((method, path));

  @override
  Future<void> openSparkle() async => sparkleOpened++;

  @override
  Future<void> openReleasePage(String url) async {}

  @override
  Stream<int> installStatuses = const Stream.empty();

  @override
  Future<void> cleanUp() async {}
}

class _FixedSettings extends SettingsNotifier {
  _FixedSettings(this.initial);

  final AppSettings initial;

  @override
  AppSettings build() => initial;
}
