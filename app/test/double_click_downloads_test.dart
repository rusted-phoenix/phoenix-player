// The trash button of a download asks nothing. A double-click on it must not delete the
// next download too, which slides under the pointer.

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/double_click.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/desktop_downloads_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/clicks.dart';

class _Torrents implements RustLibApi {
  final deleted = <int>[];

  @override
  Future<List<ManagedTorrentItem>> crateApiStreamListActiveTorrents() async => [
    for (var id = 1; id <= 4; id++)
      if (!deleted.contains(id))
        ManagedTorrentItem(
          torrentId: id,
          infoHash: '$id' * 40,
          name: 'Open Film $id',
          state: 'live',
          downloadedBytes: 1,
          totalBytes: 2,
          downloadBps: 0,
          uploadBps: 0,
          peersLive: 0,
          peersSeen: 0,
          files: const [],
        ),
  ];

  @override
  Future<void> crateApiStreamRemoveTorrent({required int torrentId, required bool deleteFiles}) async =>
      deleted.add(torrentId);

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

void main() {
  final torrents = _Torrents();
  setUpAll(() => RustLib.initMock(api: torrents));

  for (final wide in [true, false]) {
    for (final gap in [120, 300, 450]) {
      testWidgets('${wide ? 'cards' : 'rows'}, $gap ms', (tester) async {
        torrents.deleted.clear();
        debugDoubleClickTime = const Duration(milliseconds: 500);
        addTearDown(() => debugDoubleClickTime = null);
        tester.view.physicalSize = Size(wide ? 1440 : 1000, 1600);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          ProviderScope(
            child: MaterialApp(
              localizationsDelegates: phoenixLocalizationsDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              theme: phoenixTheme(),
              home: const DesktopDownloadsScreen(),
            ),
          ),
        );
        await tester.pump(const Duration(milliseconds: 100));
        await clicksAt(tester, tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first), gap: gap);
        expect(torrents.deleted, [1]);
        await tester.pumpWidget(const SizedBox());
        await tester.pump(const Duration(seconds: 2));
      });
    }
  }
}
