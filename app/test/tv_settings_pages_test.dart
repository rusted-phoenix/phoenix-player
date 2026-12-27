import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/update/application/update_providers.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/catalog.dart' show TmdbTokenCheck;
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/api/update.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_menu.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_settings_screen.dart';

import 'support/focused_row.dart';

const _addonUrl = 'https://addon.example.test/manifest.json';

class _Api implements RustLibApi {
  int errors = 0;
  int warnings = 0;
  bool addonFails = false;

  /// Holds the answer about an addon back.
  Completer<void>? addonWait;
  String? token;

  void reset() {
    errors = 0;
    warnings = 0;
    addonFails = false;
    addonWait = null;
    token = null;
  }

  @override
  bool crateApiCatalogTmdbBuiltIn() => true;

  @override
  bool crateApiCatalogHasTmdbOwnToken() => token != null;

  @override
  Future<TmdbTokenCheck> crateApiCatalogSaveTmdbOwnToken({required String token}) async {
    this.token = token;
    return TmdbTokenCheck.accepted;
  }

  @override
  Future<StremioAddonInfoItem> crateApiSourcesInspectStremioAddon({required String url}) async {
    await addonWait?.future;
    if (addonFails) throw Exception('404 Not Found');
    return StremioAddonInfoItem(name: 'Open films', baseUrl: url, hasStream: true, hasSubtitles: false, hasCatalog: false);
  }

  @override
  void crateApiDiagnosticsLogError({required String area, required String kind}) => errors++;

  @override
  ErrorLogStatusItem crateApiDiagnosticsErrorLogStatus() =>
      ErrorLogStatusItem(entries: errors + warnings, errors: errors);

  @override
  void crateApiDiagnosticsClearErrorLog() => errors = warnings = 0;

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

/// Settings kept in memory, starting with [addons].
class _MemorySettings extends SettingsNotifier {
  _MemorySettings(this.addons);

  final List<String> addons;

  @override
  AppSettings build() => AppSettings(streamAddons: addons);

  @override
  void addStreamAddon(String url) => state = state.copyWith(streamAddons: [...state.streamAddons, url]);

  @override
  void removeStreamAddon(String url) =>
      state = state.copyWith(streamAddons: [...state.streamAddons]..remove(url));

  @override
  void setMetadataSource(MetadataSourceChoice source) => state = state.copyWith(metadataSource: source);

  @override
  void ownTmdbTokenChanged() {}
}

final _en = AppLocalizationsEn();

String? get _focusLabel => FocusManager.instance.primaryFocus?.debugLabel;

/// The title of the row the remote is on.
String? _focusedTitle() {
  final context = FocusManager.instance.primaryFocus?.context;
  String? title;
  void visit(Element e) {
    if (title != null) return;
    final w = e.widget;
    if (w is Text) {
      title = w.data;
      return;
    }
    e.visitChildren(visit);
  }

  context?.visitChildElements(visit);
  return title;
}

Future<void> _press(WidgetTester tester, LogicalKeyboardKey key, [int times = 1]) async {
  for (var i = 0; i < times; i++) {
    await tester.sendKeyEvent(key);
    await tester.pumpAndSettle();
  }
}

Future<ProviderContainer> _open(
  WidgetTester tester, {
  List<String> addons = const [],
  bool sources = false,
  UpdateChecker? checker,
}) async {
  debugTvUiOverride = true;
  tester.view.physicalSize = const Size(1920, 1080);
  tester.view.devicePixelRatio = 2;
  addTearDown(tester.view.reset);
  addTearDown(() => debugTvUiOverride = null);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        settingsProvider.overrideWith(() => _MemorySettings(addons)),
        cacheStatsProvider.overrideWith((ref) async => const CacheStatsItem(path: '/cache', sizeBytes: 0)),
        appVersionProvider.overrideWith((ref) async => '2.0.0'),
        if (checker != null) updateCheckerProvider.overrideWithValue(checker),
      ],
      child: MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        actions: tvAppActions,
        home: TvSettingsScreen(openSources: sources),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return ProviderScope.containerOf(tester.element(find.byType(TvSettingsScreen)));
}

/// Presses Down until the remote is on the row [title].
Future<void> _downTo(WidgetTester tester, String title) async {
  for (var i = 0; i < 8 && _focusedTitle() != title; i++) {
    await _press(tester, LogicalKeyboardKey.arrowDown);
  }
  expect(_focusedTitle(), title);
}

/// Puts the remote on section [i] of the list.
Future<void> _section(WidgetTester tester, int i) async {
  final node = FocusManager.instance.rootScope.descendants.firstWhere(
    (n) => n.debugLabel == 'tv-settings-section-$i' && n.context != null,
  );
  node.requestFocus();
  await tester.pumpAndSettle();
}

/// From the section list into the section's first row.
Future<void> _enter(WidgetTester tester) => _press(tester, LogicalKeyboardKey.arrowRight);

void main() {
  final api = _Api();
  setUpAll(() => RustLib.initMock(api: api));
  setUp(api.reset);

  group('Sources & addons', () {
    testWidgets('is rows only: no text field, menu or small button to aim at', (tester) async {
      await _open(tester, sources: true, addons: const [_addonUrl]);
      expect(find.text(_en.tvAddAddon), findsOneWidget);
      expect(find.text('addon.example.test'), findsOneWidget);
      expect(find.byType(EditableText), findsNothing);
      expect(find.byType(PhoenixMenuButton<MetadataSourceChoice>), findsNothing);
      expect(find.byType(OutlinedButton), findsNothing);
      expect(find.byType(FilledButton), findsNothing);
      expect(find.byType(IconButton), findsNothing);
    });

    testWidgets('an answer that comes while the panel is closing leaves Settings open', (tester) async {
      api.addonWait = Completer();
      final container = await _open(tester, sources: true);
      await _enter(tester);
      await _press(tester, LogicalKeyboardKey.arrowDown);
      await _press(tester, LogicalKeyboardKey.select);
      tester.widget<PhoenixTextField>(find.byType(PhoenixTextField)).controller.text = _addonUrl;
      await _downTo(tester, _en.add);
      await _press(tester, LogicalKeyboardKey.select);
      unawaited(tester.state<NavigatorState>(find.byType(Navigator).first).maybePop());
      await tester.pump(const Duration(milliseconds: 40));
      expect(find.text(_en.tvAddAddon), findsWidgets);
      api.addonWait!.complete();
      await tester.pump();
      await tester.pumpAndSettle();
      expect(container.read(settingsProvider).streamAddons, [_addonUrl]);
      expect(find.byType(PhoenixTextField), findsNothing);
      expect(find.text(_en.tvAddAddon), findsOneWidget);
    });

    testWidgets('an address typed in the panel is added, and the row says so', (tester) async {
      final container = await _open(tester, sources: true);
      await _enter(tester);
      await _press(tester, LogicalKeyboardKey.arrowDown);
      expect(_focusLabel, 'tv-add-addon');
      await _press(tester, LogicalKeyboardKey.select);
      tester.widget<PhoenixTextField>(find.byType(PhoenixTextField)).controller.text = _addonUrl;
      await _downTo(tester, _en.add);
      await _press(tester, LogicalKeyboardKey.select);

      expect(container.read(settingsProvider).streamAddons, [_addonUrl]);
      expect(find.byType(PhoenixTextField), findsNothing, reason: 'the panel closed');
      expect(find.text(_en.addedAddon('Open films', _en.addonRoleStream)), findsOneWidget);
      expect(_focusLabel, 'tv-add-addon');
    });

    testWidgets('an address without a manifest keeps the panel open and says why', (tester) async {
      api.addonFails = true;
      final container = await _open(tester, sources: true);
      await _enter(tester);
      await _press(tester, LogicalKeyboardKey.arrowDown);
      await _press(tester, LogicalKeyboardKey.select);
      tester.widget<PhoenixTextField>(find.byType(PhoenixTextField)).controller.text = _addonUrl;
      await _downTo(tester, _en.add);
      await _press(tester, LogicalKeyboardKey.select);
      expect(find.text(_en.errorNoManifest), findsOneWidget);
      expect(_focusedTitle(), _en.add);
      expect(container.read(settingsProvider).streamAddons, isEmpty);
    });

    testWidgets('OK on an addon asks before removing it, with Cancel focused', (tester) async {
      final container = await _open(tester, sources: true, addons: const [_addonUrl]);
      await _enter(tester);
      await _press(tester, LogicalKeyboardKey.arrowDown, 2);
      expect(_focusedTitle(), 'addon.example.test');
      expectFocusedRowNotCut(tester);
      await _press(tester, LogicalKeyboardKey.select);
      expect(find.text(_en.tvRemoveAddonTitle), findsOneWidget);
      expectFocusedRowNotCut(tester);
      expect(_focusedTitle(), _en.cancel);
      await _press(tester, LogicalKeyboardKey.select);
      expect(container.read(settingsProvider).streamAddons, [_addonUrl]);

      await _press(tester, LogicalKeyboardKey.select);
      await _press(tester, LogicalKeyboardKey.arrowDown);
      await _press(tester, LogicalKeyboardKey.select);
      expect(container.read(settingsProvider).streamAddons, isEmpty);
      expect(_focusLabel, 'tv-add-addon', reason: 'the focused row is gone');
    });

    testWidgets('TMDB with the own token adds a row that takes the token', (tester) async {
      final container = await _open(tester, sources: true);
      container.read(settingsProvider.notifier).setMetadataSource(MetadataSourceChoice.tmdbOwnToken);
      await tester.pumpAndSettle();
      await _enter(tester);
      await _downTo(tester, _en.tvOwnTokenType);
      await _press(tester, LogicalKeyboardKey.select);
      tester.widget<PhoenixTextField>(find.byType(PhoenixTextField)).controller.text = 'test-token';
      expect(_focusedTitle(), _en.save);
      await _press(tester, LogicalKeyboardKey.select);
      expect(api.token, 'test-token');
      expect(find.text(_en.tmdbOwnTokenAccepted), findsOneWidget);
    });
  });

  testWidgets('Updates: one row checks with OK and keeps the focus while it does', (tester) async {
    final answer = Completer<UpdateCheckItem>();
    await _open(tester, checker: (_) => answer.future);
    await _section(tester, 8);
    expect(find.text('Version 2.0.0  ·  ${_en.updateNotChecked}'), findsOneWidget);
    expect(find.byType(OutlinedButton), findsNothing);
    await _enter(tester);
    await _press(tester, LogicalKeyboardKey.arrowDown);
    expect(_focusedTitle(), _en.checkNow);
    await _press(tester, LogicalKeyboardKey.select);
    expect(find.text('Version 2.0.0  ·  ${_en.checkingForUpdates}'), findsOneWidget);
    expect(_focusedTitle(), _en.checkNow);

    answer.complete(
      const UpdateCheckItem(
        updateAvailable: true,
        latestVersion: '2.1.0',
        releaseUrl: 'https://app.example.test/2.1.0',
        installMethod: UpdateInstallMethod.androidPackage,
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Version 2.0.0  ·  ${_en.updateAvailable('2.1.0')}'), findsOneWidget);
    expect(_focusedTitle(), _en.updateNow);
  });

  group('About', () {
    Future<void> openAbout(WidgetTester tester) async {
      await _open(tester);
      await _section(tester, 9);
      await _enter(tester);
    }

    testWidgets('Down reads on to the credits and Up comes back', (tester) async {
      await openAbout(tester);
      expect(_focusedTitle(), _en.errorLogTitle);
      expect(find.byType(OutlinedButton), findsNothing);
      final notice = find.text(_en.aboutCopyright('2026'));
      final screen = Offset.zero & const Size(960, 540);
      expect(screen.contains(tester.getCenter(notice)), isFalse);

      await _press(tester, LogicalKeyboardKey.arrowDown);
      expect(_focusedTitle(), _en.aboutLicenses);
      await _press(tester, LogicalKeyboardKey.arrowDown, 4);
      expect(screen.contains(tester.getCenter(notice)), isTrue);
      expect(find.text(_en.aboutTmdbNotice), findsOneWidget);

      await _press(tester, LogicalKeyboardKey.arrowUp, 6);
      expect(_focusedTitle(), _en.errorLogTitle);
      expect(screen.contains(tester.getCenter(find.text(_en.aboutTagline))), isTrue);
    });

    testWidgets('the error log opens in a panel and can be cleared', (tester) async {
      api
        ..errors = 2
        ..warnings = 1;
      await openAbout(tester);
      expect(find.text(_en.errorLogCount(2)), findsOneWidget);
      await _press(tester, LogicalKeyboardKey.select);
      expect(_focusedTitle(), _en.close);
      await _press(tester, LogicalKeyboardKey.arrowDown);
      await _press(tester, LogicalKeyboardKey.select);
      expect(api.errors + api.warnings, 0);
      expect(find.text(_en.errorLogCleared), findsOneWidget);
    });

    testWidgets('a license opens from the list and scrolls with the remote', (tester) async {
      LicenseRegistry.addLicense(
        () => Stream.value(
          LicenseEntryWithLineBreaks(const ['0-open-film'], List.generate(80, (i) => 'Paragraph $i').join('\n\n')),
        ),
      );
      await openAbout(tester);
      await _press(tester, LogicalKeyboardKey.arrowDown);
      // Reads the bundled licenses in the background.
      await tester.runAsync(() async {
        await tester.sendKeyEvent(LogicalKeyboardKey.select);
        await tester.pump();
        await Future<void>.delayed(const Duration(milliseconds: 500));
      });
      await tester.pumpAndSettle();
      expect(_focusedTitle(), '0-open-film');
      expectFocusedRowNotCut(tester);
      await _press(tester, LogicalKeyboardKey.select);
      expect(find.text('Paragraph 0'), findsOneWidget);
      await _press(tester, LogicalKeyboardKey.arrowDown, 4);
      expect(find.text('Paragraph 0'), findsNothing);
      await _press(tester, LogicalKeyboardKey.arrowUp, 4);
      expect(find.text('Paragraph 0'), findsOneWidget);
    });
  });
}
