import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/details_common.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

/// A season pack without a file named for the wanted episode: the engine asks
/// for a file choice until one is given.
class _PackApi implements RustLibApi {
  final queued = <int?>[];

  @override
  Future<String> crateApiStreamQueueDownload({
    required String magnet,
    String? fileHint,
    int? season,
    int? episode,
    int? fileIndex,
  }) async {
    queued.add(fileIndex);
    if (fileIndex == null) throw AnyhowException('episode_file_required');
    return 'Demo Pack';
  }

  @override
  Future<TorrentListingItem> crateApiStreamListTorrentFiles({
    required String magnetOrPath,
  }) async => TorrentListingItem(
    name: 'Demo Pack',
    files: [
      TorrentFileItem(index: 0, path: 'Demo Pack/notes.nfo', size: 10),
      TorrentFileItem(index: 1, path: 'Demo Pack/Demo.Special.mkv', size: 3000),
    ],
  );

  @override
  dynamic noSuchMethod(Invocation invocation) =>
      throw UnsupportedError('not mocked');
}

void main() {
  final api = _PackApi();
  setUpAll(() => RustLib.initMock(api: api));

  testWidgets('downloading an episode missing from a pack asks for its file', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1280, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: Scaffold(
            body: Consumer(
              builder: (context, ref, _) => TextButton(
                onPressed: () => queueTorrentDownload(
                  context,
                  ref,
                  source: const SourceItem(
                    magnet: 'magnet:?xt=urn:btih:a111111111111111111111111111111111111111',
                    quality: '1080p',
                    height: 1080,
                    seeds: 1,
                    peers: 1,
                  ),
                  season: 1,
                  episode: 2,
                ),
                child: const Text('download'),
              ),
            ),
          ),
        ),
      ),
    );

    await tester.tap(find.text('download'));
    await tester.pumpAndSettle();

    // Only video files are offered, never the raw error code.
    expect(find.text('Demo Pack/Demo.Special.mkv'), findsOneWidget);
    expect(find.text('Demo Pack/notes.nfo'), findsNothing);
    expect(find.textContaining('episode_file_required'), findsNothing);

    await tester.tap(find.text('Demo Pack/Demo.Special.mkv'));
    await tester.pumpAndSettle();

    expect(api.queued, [null, 1]);
    expect(find.textContaining('Demo Pack'), findsOneWidget);
  });
}
