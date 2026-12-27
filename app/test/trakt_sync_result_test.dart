// What a Trakt sync did, and why a title is not on Trakt, can be read in full
// wherever the app says it: Settings → Accounts on desktop and phones, Settings
// on TV and the TV's setup from a phone.

import 'dart:io';

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/accounts/application/accounts_providers.dart';
import 'package:phoenix/features/accounts/presentation/accounts_section.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/accounts.dart' as accounts_api;
import 'package:phoenix/src/rust/api/phone_setup.dart' as phone;
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_phone_setup.dart';
import 'package:phoenix/ui/tv/tv_settings_screen.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart' show TvPanelRow;

accounts_api.TraktSyncReportItem _report({int count = 0, int notFound = 0}) => accounts_api.TraktSyncReportItem(
  importedBookmarks: 12 * count,
  importedWatched: 55 * count,
  importedEpisodes: 529 * count,
  importedShows: 6 * count,
  pushedBookmarks: count,
  pushedWatched: 3 * count,
  pushedEpisodes: 56 * count,
  pushedShows: 7 * count,
  removedHere: 0,
  removedOnTrakt: 0,
  notFound: [
    for (var i = 1; i <= notFound; i++)
      accounts_api.TraktNotFoundItem(title: 'A Series With a Rather Long Name $i', episodes: 100 * i),
  ],
);

/// Nothing to do except for two titles Trakt doesn't have.
final _short = _report(notFound: 2);

/// As much as one sync can say.
final _long = _report(count: 10, notFound: 9);

class _Api implements RustLibApi {
  accounts_api.TraktSyncReportItem report = _short;
  Object? failWith;

  @override
  Future<accounts_api.TraktSyncReportItem> crateApiAccountsTraktSyncNow() async {
    if (failWith case final e?) throw e;
    return report;
  }

  @override
  Future<accounts_api.TraktStatusItem> crateApiAccountsTraktSaveClientId({required String clientId}) async =>
      const accounts_api.TraktStatusItem(configured: true, customKeys: true, hasBuildKeys: false, connected: false);

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

class _MemorySettings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings();
}

Widget _app(Widget home, Locale locale, {bool connected = true, bool Function()? isConnected}) => ProviderScope(
  retry: (_, _) => null,
  overrides: [
    settingsProvider.overrideWith(_MemorySettings.new),
    cacheStatsProvider.overrideWith((ref) async => const CacheStatsItem(path: '/cache', sizeBytes: 0)),
    traktStatusProvider.overrideWith(
      (ref) async => accounts_api.TraktStatusItem(
        configured: true,
        customKeys: true,
        hasBuildKeys: false,
        connected: isConnected?.call() ?? connected,
        username: 'sintel',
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
    locale: locale,
    localizationsDelegates: phoenixLocalizationsDelegates,
    supportedLocales: AppLocalizations.supportedLocales,
    theme: phoenixTheme(),
    actions: isTvUi ? tvAppActions : null,
    home: home,
  ),
);

/// Fails unless all of [text] is drawn, inside the screen and its lists.
void _expectWhole(WidgetTester tester, String text) {
  expect(tester.takeException(), isNull, reason: 'no overflow');
  final finder = find.text(text);
  expect(finder, findsOneWidget);
  final paragraph = tester.renderObject<RenderParagraph>(
    find.descendant(of: finder, matching: find.byType(RichText)),
  );
  expect(paragraph.didExceedMaxLines, isFalse, reason: 'cut off with "…"');
  final whole = paragraph.getMaxIntrinsicHeight(paragraph.size.width);
  expect(paragraph.size.height, greaterThanOrEqualTo(whole - 0.5), reason: 'cut off at the bottom');
  final drawn = MatrixUtils.transformRect(paragraph.getTransformTo(null), Offset.zero & paragraph.size);
  final screen = Offset.zero & tester.view.physicalSize / tester.view.devicePixelRatio;
  var visible = screen;
  RenderObject child = paragraph;
  for (var parent = child.parent; parent != null; parent = child.parent) {
    if (parent.describeApproximatePaintClip(child) case final clip?) {
      visible = visible.intersect(MatrixUtils.transformRect(parent.getTransformTo(null), clip));
    }
    child = parent;
  }
  expect(visible.inflate(0.5).contains(drawn.topLeft), isTrue, reason: '$drawn in $visible');
  expect(visible.inflate(0.5).contains(drawn.bottomRight), isTrue, reason: '$drawn in $visible');
}

void _screen(WidgetTester tester, Size size, double dpr) {
  tester.view
    ..physicalSize = size * dpr
    ..devicePixelRatio = dpr;
  addTearDown(tester.view.reset);
}

Future<void> _press(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyEvent(key);
  await tester.pumpAndSettle();
}

/// With the remote: Accounts, Trakt, Sync now. [before] runs just before that.
Future<void> _syncOnTv(WidgetTester tester, [VoidCallback? before]) async {
  FocusManager.instance.rootScope.descendants
      .firstWhere((n) => n.debugLabel == 'tv-settings-section-5' && n.context != null)
      .requestFocus();
  await tester.pumpAndSettle();
  await _press(tester, LogicalKeyboardKey.select); // into Accounts
  await _press(tester, LogicalKeyboardKey.arrowDown); // Trakt
  await _press(tester, LogicalKeyboardKey.select); // its panel
  before?.call();
  await _press(tester, LogicalKeyboardKey.select); // Sync now
}

void main() {
  final api = _Api();
  setUpAll(() async {
    RustLib.initMock(api: api);
    // Real letter widths: the default test font is about twice as wide.
    final fonts = Directory('${Platform.environment['FLUTTER_ROOT']}/bin/cache/artifacts/material_fonts');
    final loader = FontLoader('Roboto');
    for (final file in fonts.listSync().whereType<File>()) {
      if (!RegExp(r'roboto-(regular|medium|bold)\.ttf$', caseSensitive: false).hasMatch(file.path)) continue;
      loader.addFont(Future.value(ByteData.sublistView(file.readAsBytesSync())));
    }
    await loader.load();
  });
  tearDown(() {
    api.failWith = null;
    currentL10n = lookupAppLocalizations(const Locale('en'));
    debugTvUiOverride = null;
  });

  testWidgets('TV Settings says why a sync failed until Trakt is connected again', (tester) async {
    debugTvUiOverride = true;
    var connected = true;
    _screen(tester, const Size(960, 540), 2);
    await tester.pumpWidget(_app(const TvSettingsScreen(), const Locale('en'), isConnected: () => connected));
    await tester.pumpAndSettle();
    await _syncOnTv(tester, () {
      api.failWith = Exception('Trakt sign-in expired');
      connected = false;
    });
    final why = currentL10n.syncFailed(currentL10n.errorTraktSessionExpired);
    expect(find.text('Connected as sintel'), findsNothing);
    _expectWhole(tester, why);

    connected = true;
    ProviderScope.containerOf(tester.element(find.byType(TvSettingsScreen))).invalidate(traktStatusProvider);
    await tester.pumpAndSettle();
    expect(find.text('Connected as sintel'), findsOneWidget);
    expect(find.text(why), findsNothing);
  });

  for (final locale in AppLocalizations.supportedLocales) {
    final l = lookupAppLocalizations(locale);

    // A small phone, an ordinary one and the desktop's settings column.
    for (final width in const [320.0, 393.0, 820.0]) {
      for (final (name, report) in [('short', _short), ('long', _long)]) {
        testWidgets('Settings → Accounts shows a $name sync result whole ($locale, $width wide)', (tester) async {
          currentL10n = l;
          api.report = report;
          _screen(tester, Size(width, 1400), 1);
          await tester.pumpWidget(
            _app(const Scaffold(body: SingleChildScrollView(child: AccountsSettingsSection())), locale),
          );
          await tester.pumpAndSettle();
          await tester.tap(find.text(l.syncNow));
          await tester.pumpAndSettle();
          _expectWhole(tester, describeTraktSync(report));
        });
      }
    }

    testWidgets('a saved Client ID says so in full next to Connect Trakt ($locale)', (tester) async {
      currentL10n = l;
      _screen(tester, const Size(320, 1800), 1);
      await tester.pumpWidget(
        _app(
          const Scaffold(body: SingleChildScrollView(child: AccountsSettingsSection())),
          locale,
          connected: false,
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text(l.editClientId));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(EditableText).first, 'client-id');
      await tester.tap(find.text(l.saveClientId));
      await tester.pumpAndSettle();
      expect(find.text(l.connectTrakt), findsOneWidget);
      _expectWhole(tester, l.traktClientIdSaved(l.secretStoreKeychain));
    });

    for (final (name, report, text) in [('short', _short, 1.0), ('long', _long, 1.0), ('long', _long, 1.3)]) {
      testWidgets('TV Settings shows a $name sync result whole ($locale, text $text)', (tester) async {
        tester.platformDispatcher.textScaleFactorTestValue = text;
        addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
        debugTvUiOverride = true;
        currentL10n = l;
        api.report = report;
        _screen(tester, const Size(960, 540), 2);
        await tester.pumpWidget(_app(const TvSettingsScreen(), locale));
        await tester.pumpAndSettle();
        await _syncOnTv(tester);
        _expectWhole(tester, describeTraktSync(report));
        // The row still says whose account it is, and the remote goes on.
        expect(find.text(l.connectedAs('sintel')), findsOneWidget);
        await _press(tester, LogicalKeyboardKey.arrowDown);
        final focused = FocusManager.instance.primaryFocus?.context?.findAncestorWidgetOfExactType<TvPanelRow>();
        expect(focused?.title, 'OpenSubtitles.com');
      });
    }

    testWidgets('the TV setup from a phone shows a long sync result whole ($locale)', (tester) async {
      debugTvUiOverride = true;
      currentL10n = l;
      var synced = false;
      final result = describeTraktSync(_long);
      _screen(tester, const Size(960, 540), 2);
      await tester.pumpWidget(
        _app(
          TvPhoneSetupScreen(
            start: (_, _) async =>
                const phone.PhoneSetupInfoItem(url: 'http://192.0.2.7:50000/abc', qrSize: 1, qrDark: [true]),
            stop: () async {},
            status: () => phone.PhoneSetupStatusItem(
              running: true,
              phoneOpened: true,
              settingsRevision: 0,
              accountsRevision: synced ? 1 : 0,
              lastSet: synced ? phone.PhoneSetupCard.trakt : null,
            ),
            syncTrakt: (_) async => result,
          ),
          locale,
        ),
      );
      await tester.pump(const Duration(seconds: 1));
      synced = true;
      await tester.pump(const Duration(seconds: 2));
      await tester.pump(const Duration(seconds: 1));
      _expectWhole(tester, result);
      await tester.pumpWidget(const SizedBox());
    });
  }
}
