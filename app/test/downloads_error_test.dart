import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/diagnostics/presentation/error_notice_host.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/desktop_downloads_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

/// Reading the torrent fails the way Rust reports it: message, then a backtrace.
class _BadTorrentApi implements RustLibApi {
  final entries = <(String, String)>[];

  @override
  void crateApiDiagnosticsLogError({required String area, required String kind}) => entries.add((area, kind));

  @override
  Future<TorrentListingItem> crateApiStreamListTorrentFiles({required String magnetOrPath}) async {
    throw AnyhowException(
      "couldn't add torrent: error decoding torrent: missing field `info`\n\n"
      'Stack backtrace:\n   0: <unknown>\n   1: <unknown>',
    );
  }

  /// Explorer can't be started (this used to fail without a word).
  @override
  void crateApiAppOpenCacheDir() => throw AnyhowException('failed to open Explorer\n\nCaused by:\n    not found');

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

void main() {
  final api = _BadTorrentApi();
  setUpAll(() => RustLib.initMock(api: api));
  setUp(api.entries.clear);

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
    expect(api.entries, [('downloads.inspect', 'torrent_metadata_invalid')]);
    expect(find.textContaining('Stack backtrace'), findsNothing);
    expect(find.textContaining('AnyhowException'), findsNothing);
  });

  testWidgets('a cache folder that cannot be opened shows the error notice', (tester) async {
    tester.view.physicalSize = const Size(1440, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: const ErrorNoticeHost(child: DesktopDownloadsScreen()),
        ),
      ),
    );
    await tester.pump();
    await tester.tap(find.text('Open cache folder').first);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));

    expect(find.text('Could not open folder: failed to open Explorer'), findsOneWidget);
    expect(api.entries, [('downloads.folder', 'not_found')]);
    await tester.pump(errorNoticeDuration);
  });
}
