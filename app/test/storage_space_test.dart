import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart' show AppSettings;
import 'package:phoenix/features/player/application/storage_space.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart' show friendlySourceError;
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/details_common.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/tv/tv_sources_panel.dart';

const _gb = 1024 * 1024 * 1024;
const _mb = 1024 * 1024;

SourceItem _src(String quality, int height, {int? size, int seeds = 50, String hash = 'a1'}) => SourceItem(
  magnet: 'magnet:?xt=urn:btih:${hash.padRight(40, '0')}',
  quality: quality,
  height: height,
  seeds: seeds,
  peers: 5,
  sizeBytes: size,
);

void main() {
  group('parseNotEnoughSpace', () {
    test('reads the engine refusal, also inside an error wrapper', () {
      final short = parseNotEnoughSpace(
        'AnyhowException(not enough space: needed 4000 bytes, available 1000 bytes\n\nStack backtrace: x)',
      );
      expect(short, (needed: 4000, available: 1000));
    });

    test('other errors are not a space problem', () {
      expect(parseNotEnoughSpace('timed out waiting for torrent metadata (no peers?)'), isNull);
    });

    test('the message is translated for every place that shows errors', () {
      final msg = friendlySourceError('AnyhowException(not enough space: needed 4294967296 bytes, available 1073741824 bytes)');
      expect(msg, startsWith('Not enough storage'));
      expect(msg, contains('4.0 GB'));
    });
  });

  group('sourceFitsStorage', () {
    const room = StorageRoom(freeBytes: 3 * _gb, reclaimableBytes: 2 * _gb, reserveBytes: 300 * _mb);

    test('a file fits when it leaves the reserve free', () {
      expect(sourceFitsStorage(_src('1080p', 1080, size: 2 * _gb), room, canReclaim: false), isTrue);
      expect(sourceFitsStorage(_src('1080p', 1080, size: 3 * _gb - _mb), room, canReclaim: false), isFalse);
    });

    test('earlier streams count only when they may be deleted', () {
      final big = _src('2160p', 2160, size: 4 * _gb);
      expect(sourceFitsStorage(big, room, canReclaim: false), isFalse);
      expect(sourceFitsStorage(big, room, canReclaim: true), isTrue);
    });

    test('unknown size, unknown room and cached torrents always fit', () {
      final huge = _src('2160p', 2160, size: 60 * _gb);
      expect(sourceFitsStorage(_src('1080p', 1080), room, canReclaim: false), isTrue);
      expect(sourceFitsStorage(huge, null, canReclaim: false), isTrue);
      expect(sourceFitsStorage(huge, room, canReclaim: false, cached: true), isTrue);
    });
  });

  group('resolveSourceSelection with fits', () {
    final big = _src('2160p', 2160, size: 40 * _gb, seeds: 900, hash: 'b2');
    final small = _src('1080p', 1080, size: 2 * _gb, seeds: 40, hash: 'c3');
    bool fits(SourceItem s) => (s.sizeBytes ?? 0) < 10 * _gb;

    SourceSelection pick({SourceItem? manual, List<SourceItem>? all}) => resolveSourceSelection(
      allSources: all ?? [big, small],
      progressByHash: const {},
      resumedSource: null,
      manualSelection: manual,
      filterTouched: true,
      qualityFilter: null,
      maxHeight: 2160,
      fits: fits,
    );

    test('never picks a source that does not fit', () {
      expect(pick().selected, small);
      expect(pick(manual: big).selected, small);
    });

    test('nothing is selected when no source fits', () {
      expect(pick(all: [big]).selected, isNull);
    });
  });

  testWidgets('desktop source list greys out a source that does not fit; it can not be picked', (tester) async {
    final big = _src('2160p', 2160, size: 40 * _gb, hash: 'b2');
    final small = _src('1080p', 1080, size: 2 * _gb, hash: 'c3');
    final picked = <SourceItem>[];
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: Material(
          child: TorrentSourcesList(
            sources: [big, small],
            loading: false,
            selected: small,
            progressByHash: const {},
            cachedHashes: const {},
            onSelect: picked.add,
            onDoubleTapPlay: picked.add,
            fits: (s) => s != big,
          ),
        ),
      ),
    );
    expect(find.text("Won't fit"), findsOneWidget);
    await tester.tap(find.text('2160p').first);
    await tester.pump(const Duration(milliseconds: 400));
    expect(picked, isEmpty);
    await tester.tap(find.text('1080p').first);
    await tester.pump(const Duration(milliseconds: 400));
    expect(picked, [small]);
  });

  test('downloaded files are never kept on TV, whatever the stored setting says', () {
    const keep = AppSettings(keepCacheAfterPlayback: true);
    addTearDown(() => debugTvUiOverride = null);
    debugTvUiOverride = false;
    expect(keepsDownloadedFiles(keep), isTrue);
    expect(keepsDownloadedFiles(const AppSettings()), isFalse);
    debugTvUiOverride = true;
    expect(keepsDownloadedFiles(keep), isFalse);
  });

  testWidgets('desktop source list: no download button on a source that does not fit as a download', (tester) async {
    final big = _src('2160p', 2160, size: 40 * _gb, hash: 'b2');
    final small = _src('1080p', 1080, size: 2 * _gb, hash: 'c3');
    final downloaded = <SourceItem>[];
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: Material(
          child: TorrentSourcesList(
            sources: [big, small],
            loading: false,
            selected: small,
            progressByHash: const {},
            cachedHashes: const {},
            onSelect: (_) {},
            onDoubleTapPlay: (_) {},
            onDownload: downloaded.add,
            // Fits to play (earlier videos would be deleted) but not as a download.
            fits: (_) => true,
            downloadFits: (s) => s != big,
          ),
        ),
      ),
    );
    expect(find.text("Won't fit"), findsNothing);
    expect(find.byIcon(Icons.download_rounded), findsOneWidget);
    await tester.tap(find.byIcon(Icons.download_rounded));
    await tester.pump(const Duration(milliseconds: 400));
    expect(downloaded, [small]);
  });

  testWidgets('TV sources panel: a source that does not fit is greyed out and skipped by the focus', (tester) async {
    debugTvUiOverride = true;
    addTearDown(() => debugTvUiOverride = null);
    tester.view.physicalSize = const Size(1920, 1080);
    tester.view.devicePixelRatio = 2;
    addTearDown(tester.view.reset);
    final big = _src('2160p', 2160, size: 40 * _gb, seeds: 900, hash: 'b2');
    final small = _src('1080p', 1080, size: 2 * _gb, hash: 'c3');
    final played = <SourceItem>[];
    final data = ValueNotifier(
      TvSourcesData(title: 'Sintel', sources: [big, small], progressByHash: const {}, cachedHashes: const {}, loading: false),
    );
    addTearDown(data.dispose);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [sourceFitsProvider.overrideWith((ref) => (s) => s != big)],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          actions: tvAppActions,
          home: Builder(
            builder: (context) => Center(
              child: TextButton(
                onPressed: () => showTvSourcesPanel(context, data: data, onPlay: played.add),
                child: const Text('open'),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('open'));
    await tester.pumpAndSettle();
    expect(find.textContaining("Won't fit"), findsOneWidget);
    // Focus starts on the first source that fits; OK plays it.
    await tester.sendKeyEvent(LogicalKeyboardKey.select);
    await tester.pumpAndSettle();
    expect(played, [small]);
  });
}
