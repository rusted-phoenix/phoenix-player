import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/desktop_downloads_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

/// Reading the torrent fails the way Rust reports it: message, then a backtrace.
class _BadTorrentApi implements RustLibApi {
  @override
  Future<TorrentListingItem> crateApiStreamListTorrentFiles({required String magnetOrPath}) async {
    throw AnyhowException(
      "couldn't add torrent: error decoding torrent: missing field `info`\n\n"
      'Stack backtrace:\n   0: <unknown>\n   1: <unknown>',
    );
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

void main() {
  setUpAll(() => RustLib.initMock(api: _BadTorrentApi()));

  testWidgets('a torrent that fails to open shows the message without the backtrace', (tester) async {
    tester.view.physicalSize = const Size(1440, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: DesktopDownloadsScreen(pickTorrentFile: () async => r'C:\Downloads\broken.torrent'),
        ),
      ),
    );
    await tester.pump();
    await tester.tap(find.text('Browse .torrent'));
    await tester.pump();
    await tester.pump();

    expect(
      find.text("couldn't add torrent: error decoding torrent: missing field `info`"),
      findsOneWidget,
    );
    expect(find.textContaining('Stack backtrace'), findsNothing);
    expect(find.textContaining('AnyhowException'), findsNothing);
  });
}
