import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/player/application/playback_stats.dart';
import 'package:phoenix/features/player/presentation/playback_stats_panel.dart';
import 'package:phoenix/l10n/app_localizations.dart';
import 'package:phoenix/src/rust/api/types.dart';

StreamProgress _progress({int downloaded = 512, int size = 2048}) => StreamProgress(
      state: 'live',
      downloaded: downloaded,
      size: size,
      downloadBps: 3 * 1024 * 1024,
      uploadBps: 0,
      peersLive: 12,
      peersSeen: 48,
    );

const _playing = {
  'video-params/w': '1920',
  'video-params/h': '1080',
  'video-params/pixelformat': 'yuv420p10',
  'estimated-vf-fps': '23.976024',
  'container-fps': '23.976',
  'video-format': 'hevc',
  'video-codec': 'hevc (H.265 / HEVC)',
  'hwdec-current': 'd3d11va',
  'frame-drop-count': '3',
  'decoder-frame-drop-count': '0',
  'demuxer-cache-duration': '14.25',
  'paused-for-cache': 'no',
};

void main() {
  group('PlaybackStats.parse', () {
    test('reads what mpv and the torrent report while playing', () {
      final s = PlaybackStats.parse(_playing, _progress());
      expect(s.width, 1920);
      expect(s.height, 1080);
      expect(s.fps, closeTo(23.976, 0.001));
      expect(s.codec, 'hevc');
      expect(s.pixelFormat, 'yuv420p10');
      expect(s.hwdec, 'd3d11va');
      expect(s.softwareDecoding, isFalse);
      expect(s.droppedFrames, 3);
      expect(s.decoderDroppedFrames, 0);
      expect(s.cacheAheadSecs, 14.25);
      expect(s.waitingForData, isFalse);
      expect(s.downloadBps, 3 * 1024 * 1024);
      expect(s.peersLive, 12);
      expect(s.peersSeen, 48);
      expect(s.downloadedFraction, 0.25);
    });

    test('empty, zero and garbage values are unknown, not 0 or a crash', () {
      final s = PlaybackStats.parse(const {
        'video-params/w': '0',
        'video-params/h': '',
        'estimated-vf-fps': 'nan',
        'container-fps': '0',
        'frame-drop-count': 'n/a',
        'demuxer-cache-duration': 'inf',
        'hwdec-current': '',
      }, null);
      expect(s.width, isNull);
      expect(s.height, isNull);
      expect(s.fps, isNull);
      expect(s.droppedFrames, isNull);
      expect(s.cacheAheadSecs, isNull);
      expect(s.hwdec, isNull);
      expect(s.softwareDecoding, isFalse);
      expect(s.downloadBps, isNull);
      expect(s.downloadedFraction, isNull);
    });

    test('hwdec-current=no means software decoding', () {
      final s = PlaybackStats.parse({..._playing, 'hwdec-current': 'no'}, null);
      expect(s.hwdec, isNull);
      expect(s.softwareDecoding, isTrue);
    });

    test('falls back to the file frame rate and the long codec name', () {
      final s = PlaybackStats.parse(
        {..._playing, 'estimated-vf-fps': '', 'video-format': ''},
        null,
      );
      expect(s.fps, 23.976);
      expect(s.codec, 'hevc');
    });

    test('paused for cache is waiting for data', () {
      final s = PlaybackStats.parse({..._playing, 'paused-for-cache': 'yes'}, null);
      expect(s.waitingForData, isTrue);
    });

    test('a file of unknown size has no downloaded share', () {
      final s = PlaybackStats.parse(_playing, _progress(size: 0));
      expect(s.downloadedFraction, isNull);
      expect(s.peersLive, 12);
    });
  });

  test('the sampler treats a property mpv refuses as unknown', () async {
    final asked = <String>[];
    final s = await PlaybackStatsSampler(
      readProperty: (p) async {
        asked.add(p);
        if (p == 'hwdec-current') throw StateError('property unavailable');
        return _playing[p] ?? '';
      },
      readProgress: () => throw StateError('stream gone'),
    ).sample();
    expect(asked, containsAll(playbackStatsProps));
    expect(s.width, 1920);
    expect(s.hwdec, isNull);
    expect(s.softwareDecoding, isFalse);
    expect(s.peersLive, isNull);
  });

  group('panel rows', () {
    final en = lookupAppLocalizations(const Locale('en'));

    test('show every reading in English', () {
      final rows = Map.fromEntries(
        playbackStatsRows(en, PlaybackStats.parse({..._playing, 'paused-for-cache': 'yes'}, _progress()))
            .map((r) => MapEntry(r.$1, r.$2)),
      );
      expect(rows[en.playbackStatsResolution], '1920 × 1080');
      expect(rows[en.playbackStatsFrameRate], '23.98 fps');
      expect(rows[en.playbackStatsVideo], 'hevc · yuv420p10');
      expect(rows[en.playbackStatsDecoder], 'd3d11va');
      expect(rows[en.playbackStatsDropped], '3');
      expect(rows[en.playbackStatsDecoderDropped], '0');
      expect(rows[en.playbackStatsBuffered], '14.3 s · waiting for data');
      expect(rows[en.playbackStatsDownload], '3.0 MB/s');
      expect(rows[en.playbackStatsPeers], '12 / 48');
      expect(rows[en.playbackStatsOnDisk], '25%');
    });

    test('unknown readings show a dash, software decoding says so', () {
      final rows = playbackStatsRows(en, const PlaybackStats(softwareDecoding: true));
      expect(rows, hasLength(10));
      final values = Map.fromEntries(rows.map((r) => MapEntry(r.$1, r.$2)));
      expect(values[en.playbackStatsDecoder], en.playbackStatsSoftwareDecoder);
      expect(values[en.playbackStatsResolution], '—');
      expect(values[en.playbackStatsPeers], '—');
    });

    test('numbers follow the language', () {
      final de = lookupAppLocalizations(const Locale('de'));
      final rows = Map.fromEntries(
        playbackStatsRows(de, PlaybackStats.parse(_playing, _progress())).map((r) => MapEntry(r.$1, r.$2)),
      );
      expect(rows[de.playbackStatsBuffered], '14,3 s');
      expect(rows[de.playbackStatsFrameRate], '23,98 fps');
      expect(rows[de.playbackStatsOnDisk], '25 %');
    });
  });

  testWidgets('the panel renders before the first reading', (tester) async {
    await tester.pumpWidget(MaterialApp(
      localizationsDelegates: AppLocalizations.localizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      home: const Scaffold(body: PlaybackStatsPanel(stats: null)),
    ));
    expect(find.text('Playback stats'), findsOneWidget);
    expect(find.text('—'), findsNWidgets(10));
  });
}
