import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/diagnostics/application/error_report.dart';
import 'package:phoenix/features/diagnostics/presentation/error_log_panel.dart';
import 'package:phoenix/features/diagnostics/presentation/error_notice_host.dart';
import 'package:phoenix/features/diagnostics/presentation/phoenix_error_text.dart';
import 'package:phoenix/features/sources/application/addons.dart' show addonErrorText;
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart' show debugTvUiOverride;
import 'package:phoenix/ui/theme/phoenix_theme.dart';

typedef _Entry = ({String area, String kind});

/// The error log as the bridge would keep it, in memory.
class _LogApi implements RustLibApi {
  final entries = <_Entry>[];

  @override
  void crateApiDiagnosticsLogError({required String area, required String kind}) {
    entries.add((area: area, kind: kind));
  }

  @override
  String crateApiDiagnosticsErrorLogText() => entries.map((e) => 'ERROR ${e.area} ${e.kind}\n').join();

  @override
  ErrorLogStatusItem crateApiDiagnosticsErrorLogStatus() =>
      ErrorLogStatusItem(entries: entries.length, errors: entries.length);

  @override
  void crateApiDiagnosticsClearErrorLog() => entries.clear();

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

/// What Rust sends for a failed call: message, cause chain, backtrace.
AnyhowException _rustError() => AnyhowException(
      'could not open the cache folder\n\nCaused by:\n    access denied (os error 5)\n\n'
      'Stack backtrace:\n   0: <unknown>\n   1: <unknown>',
    );

Widget _app(Widget child) => ProviderScope(
      child: MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: ErrorNoticeHost(child: Scaffold(body: child)),
      ),
    );

void main() {
  final api = _LogApi();
  setUpAll(() => RustLib.initMock(api: api));
  setUp(() {
    api.entries.clear();
    errorNotices.value = null;
  });

  test('friendlyError keeps the first line of a Rust error', () {
    expect(friendlyError(_rustError()), 'could not open the cache folder');
    expect(friendlyError('AnyhowException(no peers)'), 'no peers');
    expect(friendlyError(Exception('disk full')), 'disk full');
  });

  test('friendlyError keeps parentheses that belong to the message', () {
    expect(friendlyError(AnyhowException('Access is denied. (os error 5)')), 'Access is denied. (os error 5)');
    expect(friendlyError('AnyhowException(Access is denied. (os error 5))'), 'Access is denied. (os error 5)');
    expect(
      friendlyError(const FileSystemLikeError('Cannot open file (OS Error: Access is denied, errno = 5)')),
      'Cannot open file (OS Error: Access is denied, errno = 5)',
    );
  });

  test('friendlyError never shows an address, which can hold an addon key', () {
    const url = 'https://addon.example.test/privateKey42/catalog/movie/top/search=alien (1979).json';
    for (final raw in [
      'http client: HTTP status server error (502 Bad Gateway) for url ($url)',
      'sources network error: HTTP status server error (502 Bad Gateway) for url ($url)',
    ]) {
      expect(friendlyError(AnyhowException(raw)), endsWith('HTTP status server error (502 Bad Gateway)'));
      expect(friendlyError('AnyhowException($raw)'), endsWith('HTTP status server error (502 Bad Gateway)'));
    }
    // Nobody could be reached.
    for (final raw in [
      'http client: error sending request for url ($url)',
      'http client: error sending request for url ($url)\n\nCaused by:\n    dns error',
      'sources network error: error sending request for url ($url)',
      'subtitle network error: error sending request for url ($url)',
      'Trakt network error: error sending request for url ($url)',
      'update check request failed: error sending request for url ($url)',
    ]) {
      expect(friendlyError(AnyhowException(raw)), 'Check your internet connection and try again.');
    }
  });

  test('a 404 means "no manifest" only for addon addresses', () {
    final err = AnyhowException('catalog request failed: HTTP 404 Not Found');
    expect(friendlyError(err), 'catalog request failed: HTTP 404 Not Found');
    expect(addonErrorText(friendlyError(err)), contains('manifest.json'));
  });

  test('an addon that cannot be reached may also have a wrong address', () {
    final err = AnyhowException(
      'sources network error: error sending request for url (https://adon.example.test/manifest.json)',
    );
    expect(addonErrorText(friendlyError(err)), 'Nothing answers at this address. Check the address and your internet connection.');
  });

  test('a string error shown again is not logged again', () {
    logError('home', 'catalog offline');
    logError('home', 'catalog offline');
    expect(api.entries, hasLength(1));
    logError('home', 'something else');
    expect(api.entries, hasLength(2));
  });

  test('reportError logs only a category once and returns the short text', () {
    final err = _rustError();
    final shown = reportError('settings', err, describe: (r) => 'Could not open folder: $r', notify: false);

    expect(shown, 'Could not open folder: could not open the cache folder');
    expect(api.entries, hasLength(1));
    final entry = api.entries.single;
    expect(entry, (area: 'settings', kind: 'permission'));
    expect(errorNotices.value, isNull);

    // The same error shown again (a rebuild) is not logged twice.
    reportError('settings', err, notify: false);
    expect(api.entries, hasLength(1));
  });

  test('untrusted area, multiline details and very long messages cannot reach the bridge', () {
    final long = 'x' * 300000;
    logError('addon.example.test/privateKey42', AnyhowException('Big Buck Bunny.mkv\n$long'));
    logError('accounts', AnyhowException('{"password":"demoOnly"}'));
    expect(api.entries, [(area: 'app', kind: 'failed'), (area: 'accounts', kind: 'failed')]);
  });

  test('operation and cause survive while status lookalikes in private details are ignored', () {
    const cases = [
      ('sources.manifest', 'sources network error: HTTP status client error (404 Not Found) for url (https://addon.example.test/private/429)', 'http_404'),
      ('sources.manifest', 'sources parse error: missing field privateValue42', 'invalid_json'),
      ('sources.manifest', 'invalid source query: invalid addon URL: timeout 404 Not Found', 'invalid_url'),
      ('sources.import', 'Invalid sources JSON: privateValue42', 'invalid_json'),
      ('sources.manifest', 'invalid source query: addon response exceeds size limit', 'response_too_large'),
      ('sources.import', 'invalid source query: bundle response is not valid UTF-8', 'invalid_encoding'),
      ('sources.manifest', 'sources network error: HTTP status server error (502 Bad Gateway)', 'http_5xx'),
      ('sources.manifest', 'sources network error: HTTP status client error (429 Too Many Requests)', 'http_429'),
      ('sources.manifest', 'sources network error: error sending request for url (https://addon.example.test/timeout)', 'network'),
      ('accounts.sync', 'Trakt returned HTTP 401: privateValue42 HTTP 404', 'http_401'),
      ('accounts.sign_in', 'Trakt sign-in was denied: privateValue42', 'authentication_rejected'),
      ('accounts.sign_in', 'OpenSubtitles.com HTTP 403: privateValue42', 'http_403'),
      ('downloads.inspect', 'torrent file exceeds 16 MiB limit', 'input_too_large'),
      ('downloads.inspect', 'not a valid magnet/URL or readable file: privateValue42', 'input_unreadable'),
      ('player.stream', "couldn't add torrent: invalid magnet link: privateValue42", 'invalid_input'),
      ('player.stream', "couldn't add torrent: invalid torrent URL: privateValue42", 'invalid_url'),
      ('downloads.folder', 'failed to open Finder\n\nCaused by:\n    Permission denied', 'permission'),
      ('sources.manifest', 'privateValue42\n\nCaused by:\n    Permission denied', 'failed'),
      ('downloads.queue', 'not enough space: needed 239 bytes, available 1 bytes', 'storage_full'),
      ('player.stream', 'timed out waiting for torrent metadata (no peers?)', 'metadata_timeout'),
      ('player.stream', 'torrent has no video file', 'no_video'),
      ('player.open', 'unknown stream privateValue42', 'stream_missing'),
      ('player.stream', 'Big Buck Bunny.mkv\nERROR sources.manifest http_404', 'failed'),
      ('sources.manifest.privateValue42', 'https://addon.example.test/permission denied', 'failed'),
    ];
    for (final (operation, message, kind) in cases) {
      logError(operation, AnyhowException(message));
      expect(api.entries.last, (area: operation.endsWith('privateValue42') ? 'app' : operation, kind: kind));
    }
    expect(api.entries, hasLength(cases.length));
  });

  test('typed video and verification failures need no message and count distinct occurrences', () {
    logError('player.video', DiagnosticFailure.videoOutput);
    logError('player.video', DiagnosticFailure.videoOutput);
    logError('player.video', DiagnosticFailure.videoChain);
    logError('update.download', DiagnosticFailure.verification);
    expect(api.entries, [
      (area: 'player.video', kind: 'video_output_failed'),
      (area: 'player.video', kind: 'video_output_failed'),
      (area: 'player.video', kind: 'video_chain_failed'),
      (area: 'update.download', kind: 'verification_failed'),
    ]);
  });

  testWidgets('Copy contains only validated codes, without device headers or exception text', (tester) async {
    String? copied;
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') {
        copied = (call.arguments as Map<Object?, Object?>)['text'] as String?;
      }
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(SystemChannels.platform, null));
    logError('sources', AnyhowException('404 Not Found https://addon.example.test/config(test)/accountKey42'));
    await tester.pumpWidget(_app(const ErrorLogPanel()));
    await tester.tap(find.text('Copy log'));
    await tester.pump();
    expect(copied, 'ERROR sources not_found\n');
  });

  testWidgets('the error notice shows the short text, then goes away', (tester) async {
    await tester.pumpWidget(_app(const SizedBox.expand()));
    reportError('downloads', _rustError());
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));

    expect(find.text('could not open the cache folder'), findsOneWidget);
    expect(find.textContaining('Stack backtrace'), findsNothing);
    expect(api.entries, hasLength(1));

    await tester.pump(errorNoticeDuration);
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.text('could not open the cache folder'), findsNothing);
  });

  testWidgets('a tap dismisses the error notice', (tester) async {
    await tester.pumpWidget(_app(const SizedBox.expand()));
    showErrorNotice('Something failed');
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    await tester.tap(find.text('Something failed'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.text('Something failed'), findsNothing);
  });

  testWidgets('PhoenixErrorText.error shows the short text and logs it once', (tester) async {
    final err = _rustError();
    await tester.pumpWidget(_app(PhoenixErrorText.error(err, source: 'home')));
    await tester.pumpWidget(_app(PhoenixErrorText.error(err, source: 'home', center: true)));

    expect(find.text('could not open the cache folder'), findsOneWidget);
    expect(api.entries, hasLength(1));
    expect(api.entries.single.area, 'home');
  });

  testWidgets('an error logged while another widget builds updates the panel after the frame', (tester) async {
    final err = _rustError();
    await tester.pumpWidget(_app(const ErrorLogPanel()));
    expect(find.text('No errors logged'), findsOneWidget);
    // The panel and an inline error on screen together (phone tabs stay alive).
    await tester.pumpWidget(
      _app(Column(children: [const ErrorLogPanel(), PhoenixErrorText.error(err, source: 'home')])),
    );
    expect(tester.takeException(), isNull);
    await tester.pump();
    expect(find.text('1 error logged'), findsOneWidget);
  });

  testWidgets('a burst of errors shows only the newest, for the full time', (tester) async {
    await tester.pumpWidget(_app(const SizedBox.expand()));
    for (var i = 0; i < 20; i++) {
      reportError('downloads', Exception('failure $i'));
      await tester.pump(const Duration(seconds: 1));
    }
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.text('failure 19'), findsOneWidget);
    expect(find.textContaining('failure 1'), findsOneWidget); // only "failure 19"
    expect(api.entries, hasLength(20));
    // The newest one still gets its whole time on screen.
    await tester.pump(errorNoticeDuration - const Duration(seconds: 2));
    expect(find.text('failure 19'), findsOneWidget);
    await tester.pump(const Duration(seconds: 3));
    await tester.pump(const Duration(milliseconds: 300));
    expect(find.text('failure 19'), findsNothing);
  });

  testWidgets('a very long error fits a phone screen', (tester) async {
    tester.view.physicalSize = const Size(360, 740);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      // Laid out like the Home and Browse load-error views.
      _app(
        Center(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Icon(Icons.cloud_off_rounded, size: 36),
              const SizedBox(height: 12),
              PhoenixErrorText.error(Exception('<html> ${'x ' * 4000}'), source: 'home', center: true),
              const SizedBox(height: 16),
              const Text('Retry'),
            ],
          ),
        ),
      ),
    );
    showErrorNotice('word ' * 400);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    expect(tester.takeException(), isNull);
    await tester.pump(errorNoticeDuration);
  });

  testWidgets('on TV the panel has no Copy or Open folder, and the notice takes no focus', (tester) async {
    debugTvUiOverride = true;
    addTearDown(() => debugTvUiOverride = null);
    logError('player', Exception('tv failure'));
    await tester.pumpWidget(_app(const ErrorLogPanel()));
    expect(find.text('1 error logged'), findsOneWidget);
    expect(find.text('Copy log'), findsNothing);
    expect(find.text('Open folder'), findsNothing);
    expect(find.text('Clear log'), findsOneWidget);

    showErrorNotice('tv notice');
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 300));
    expect(
      find.ancestor(of: find.text('tv notice'), matching: find.byType(IgnorePointer)),
      findsWidgets,
    );
    expect(find.ancestor(of: find.text('tv notice'), matching: find.byType(GestureDetector)), findsNothing);
    await tester.pump(errorNoticeDuration);
  });

  testWidgets('the error log panel counts entries and clears them', (tester) async {
    logError('player', Exception('first'));
    logError('player', Exception('second'));
    await tester.pumpWidget(_app(const ErrorLogPanel()));
    expect(find.text('2 errors logged'), findsOneWidget);

    // A new error while Settings is open is counted right away.
    logError('player', Exception('third'));
    await tester.pump();
    expect(find.text('3 errors logged'), findsOneWidget);

    await tester.tap(find.text('Clear log'));
    await tester.pump();
    expect(find.text('No errors logged'), findsOneWidget);
    expect(find.text('Error log cleared.'), findsOneWidget);
  });
}

/// A Dart error whose text ends in a parenthesis, like `FileSystemException`.
class FileSystemLikeError implements Exception {
  const FileSystemLikeError(this.message);

  final String message;

  @override
  String toString() => message;
}
