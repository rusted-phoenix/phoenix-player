// The user leaves a page, or closes a dialog, while something it started is
// still running. What it did has to show up all the same.

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show PlatformInt64;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/accounts/application/accounts_providers.dart' show traktStatusProvider;
import 'package:phoenix/features/accounts/presentation/accounts_section.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/diagnostics/application/error_report.dart' show errorNotices;
import 'package:phoenix/features/diagnostics/presentation/error_notice_host.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/accounts.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/desktop_downloads_screen.dart';
import 'package:phoenix/ui/desktop/desktop_settings_screen.dart';
import 'package:phoenix/ui/desktop/details_common.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_settings_screen.dart';

const _favorite = StoredMediaItem(imdbId: 'tt9000001', isMovie: true, title: 'Sintel', numSeasons: 0, addedAt: 1);
const _addon = 'https://addon.example.test/manifest.json';

/// Rust with an answer the test gives when it wants to.
class _Api implements RustLibApi {
  bool connected = true, signedIn = true;
  int cacheBytes = 5000;
  final favorites = <StoredMediaItem>[];
  AppSettings settings = const AppSettings();
  late Completer<void> work;

  void reset() {
    connected = signedIn = true;
    checking = false;
    cacheBytes = 5000;
    favorites.clear();
    settings = const AppSettings();
    work = Completer();
  }

  @override
  Future<TraktStatusItem> crateApiAccountsTraktStatus() async => TraktStatusItem(
    configured: true,
    customKeys: false,
    hasBuildKeys: true,
    connected: connected,
    username: connected ? 'tester' : null,
  );

  @override
  Future<OpenSubtitlesStatusItem> crateApiAccountsOpensubtitlesStatus() async => OpenSubtitlesStatusItem(
    configured: true,
    customApiKey: true,
    hasBuildKey: false,
    signedIn: signedIn,
    username: signedIn ? 'tester' : null,
    vip: false,
    allowedDownloads: 20,
  );

  @override
  Future<TraktSyncReportItem> crateApiAccountsTraktSyncNow() async {
    await work.future;
    favorites.add(_favorite);
    return const TraktSyncReportItem(
      importedBookmarks: 1,
      importedWatched: 0,
      importedEpisodes: 0,
      importedShows: 0,
      pushedBookmarks: 0,
      pushedWatched: 0,
      pushedEpisodes: 0,
      pushedShows: 0,
      notFound: [],
      removedHere: 0,
      removedOnTrakt: 0,
    );
  }

  @override
  Future<void> crateApiAccountsTraktDisconnect() async {
    await work.future;
    connected = false;
  }

  @override
  Future<void> crateApiAccountsOpensubtitlesLogout() async {
    await work.future;
    signedIn = false;
  }

  @override
  List<StoredMediaItem> crateApiStoreListFavorites() => [...favorites];

  @override
  List<StoredMediaItem> crateApiStoreListWatched() => const [];

  @override
  List<String> crateApiStoreListWatchedEpisodes({String? showImdbId}) => const [];

  @override
  StoredSettingsItem crateApiStoreGetSettings() => settings.toStored();

  @override
  void crateApiStoreSaveSettings({required StoredSettingsItem settings}) => this.settings = AppSettings.fromStored(settings);

  @override
  Future<SourcesImportSummary> crateApiSourcesImportSourcesJson({required String input}) async {
    await work.future;
    settings = settings.copyWith(streamAddons: const [_addon]);
    return const SourcesImportSummary(streamAddonsAdded: 1, subtitleAddonsAdded: 0, catalogUpdated: false, message: '');
  }

  @override
  Future<String> crateApiStreamQueueDownload({
    required String magnet,
    String? fileHint,
    int? season,
    int? episode,
    int? fileIndex,
  }) async {
    await work.future;
    return 'Sintel';
  }

  @override
  Future<CacheStatsItem> crateApiStoreGetCacheStats() async => CacheStatsItem(path: 'cache', sizeBytes: cacheBytes);

  @override
  Future<PlatformInt64> crateApiStoreClearTorrentCache() async {
    await work.future;
    final freed = cacheBytes;
    cacheBytes = 0;
    return freed;
  }

  /// Files of the torrents the test has answered for.
  final listings = <String, Completer<TorrentListingItem>>{};

  @override
  Future<TorrentListingItem> crateApiStreamListTorrentFiles({required String magnetOrPath}) =>
      (listings[magnetOrPath] = Completer()).future;

  /// A torrent of the last run that is still being checked, once [work] is done.
  bool checking = false;

  @override
  Future<List<ManagedTorrentItem>> crateApiStreamListActiveTorrents() async {
    if (!checking) return const [];
    await work.future;
    return const [
      ManagedTorrentItem(
        torrentId: 1,
        name: 'Sintel',
        infoHash: 'a111111111111111111111111111111111111111',
        state: 'initializing',
        downloadedBytes: 0,
        totalBytes: 0,
        downloadBps: 0,
        uploadBps: 0,
        peersLive: 0,
        peersSeen: 0,
        files: [],
      ),
    ];
  }

  @override
  void crateApiDiagnosticsLogError({required String area, required String kind}) {}

  @override
  List<String> crateApiDiscoverHiddenRecommendations() => const [];

  @override
  dynamic noSuchMethod(Invocation invocation) => throw StateError('not mocked: ${invocation.memberName}');
}

void main() {
  final api = _Api();
  setUpAll(() => RustLib.initMock(api: api));

  /// Opens [page] from a start page; [ProviderContainer] of the app.
  Future<ProviderContainer> open(WidgetTester tester, Widget page) async {
    // Here, not in setUp: the answers have to come by the test's own clock.
    api.reset();
    addTearDown(() => errorNotices.value = null);
    tester.view.physicalSize = const Size(1440, 1800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          actions: isTvUi ? tvAppActions : null,
          builder: (_, child) => ErrorNoticeHost(child: child!),
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () => unawaited(
                  Navigator.of(context).push(MaterialPageRoute<void>(builder: (_) => Scaffold(body: page))),
                ),
                child: const Text('Open'),
              ),
            ),
          ),
        ),
      ),
    );
    final app = ProviderScope.containerOf(tester.element(find.text('Open')));
    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    return app;
  }

  /// Goes back to the start page, and only then lets the work end.
  Future<void> leaveThenFinish(WidgetTester tester) async {
    await tester.pump();
    tester.state<NavigatorState>(find.byType(Navigator).first).pop();
    await tester.pump(const Duration(seconds: 1));
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Open'), findsOneWidget);
    api.work.complete();
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  const accounts = SingleChildScrollView(child: AccountsSettingsSection());

  testWidgets('favorites from Trakt show up', (tester) async {
    final app = await open(tester, accounts);
    expect(app.read(libraryProvider).isFavorite(_favorite.imdbId), isFalse);
    await tester.tap(find.text('Sync now'));
    await leaveThenFinish(tester);
    expect(app.read(libraryProvider).isFavorite(_favorite.imdbId), isTrue);
  });

  testWidgets('accounts signed out of are shown as such', (tester) async {
    await open(tester, accounts);
    expect(find.text('Disconnect'), findsOneWidget);
    await tester.tap(find.text('Disconnect'));
    await tester.tap(find.text('Sign out'));
    await leaveThenFinish(tester);
    expect(api.connected, isFalse);
    expect(api.signedIn, isFalse);
    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    expect(find.text('Disconnect'), findsNothing);
    expect(find.text('Sign out'), findsNothing);
  });

  testWidgets('imported addons are there, and another setting does not delete them', (tester) async {
    final app = await open(tester, const SingleChildScrollView(child: SourcesSettingsSection()));
    app.read(settingsProvider);
    await tester.tap(find.textContaining('Import').first);
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField).last, 'https://bundle.example.test/sources.json');
    await tester.tap(find.widgetWithText(FilledButton, 'Import'));
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pump(const Duration(seconds: 1));
    await tester.pump(const Duration(seconds: 1));
    expect(find.widgetWithText(FilledButton, 'Import'), findsNothing);
    api.work.complete();
    await tester.pump(const Duration(milliseconds: 100));
    expect(app.read(settingsProvider).streamAddons, [_addon]);
    app.read(settingsProvider.notifier).setDefaultQuality(720);
    expect(api.settings.streamAddons, [_addon]);
  });

  testWidgets('a download that was queued is no error', (tester) async {
    await open(
      tester,
      Builder(
        builder: (context) => TextButton(
          onPressed: () => unawaited(
            queueTorrentDownload(
              context,
              source: const SourceItem(magnet: 'magnet:?a', quality: '1080p', height: 1080, seeds: 1, peers: 1),
            ),
          ),
          child: const Text('Download'),
        ),
      ),
    );
    await tester.tap(find.text('Download'));
    await leaveThenFinish(tester);
    expect(errorNotices.value?.message, isNull);
    await tester.pump(const Duration(seconds: 10));
  });

  testWidgets('a list of downloads that was asked for again looks no more by itself', (tester) async {
    api.reset();
    api.checking = true;
    final app = ProviderContainer();
    app.listen(cachedTorrentHashesProvider, (_, _) {});
    app.invalidate(cachedTorrentHashesProvider);
    app.read(cachedTorrentHashesProvider);
    api.work.complete();
    await tester.pump(const Duration(seconds: 1));
    // The timer of the first one failed here, long after it was replaced.
    await tester.pump(const Duration(seconds: 2));
    app.dispose();
  });

  testWidgets('the emptied cache is shown as empty', (tester) async {
    final app = await open(tester, const DesktopSettingsScreen());
    app.listen(cacheStatsProvider, (_, _) {});
    await tester.pump();
    expect(app.read(cacheStatsProvider).value?.sizeBytes, 5000);
    await tester.tap(find.text('Storage & cache'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Clear cache'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Clear cache').last);
    await tester.pump(const Duration(seconds: 1));
    await leaveThenFinish(tester);
    expect(app.read(cacheStatsProvider).value?.sizeBytes, 0);
  });

  group('TV', () {
    Future<void> press(WidgetTester tester, LogicalKeyboardKey key, {int times = 1}) async {
      for (var i = 0; i < times; i++) {
        await tester.sendKeyEvent(key);
        await tester.pump(const Duration(milliseconds: 300));
      }
    }

    /// OK on the button [name] of the question or panel on screen.
    Future<void> choose(WidgetTester tester, String name) async {
      Focus.of(tester.element(find.text(name).last)).requestFocus();
      await tester.pump(const Duration(milliseconds: 300));
      await press(tester, LogicalKeyboardKey.select);
      await tester.pump(const Duration(milliseconds: 500));
    }

    setUp(() => debugTvUiOverride = true);
    tearDown(() => debugTvUiOverride = null);

    testWidgets('the emptied cache is shown as empty', (tester) async {
      final app = await open(tester, const TvSettingsScreen());
      app.listen(cacheStatsProvider, (_, _) {});
      await press(tester, LogicalKeyboardKey.arrowDown, times: 7);
      expect(app.read(cacheStatsProvider).value?.sizeBytes, 5000);
      await choose(tester, 'Clear cache');
      await choose(tester, 'Clear cache');
      await leaveThenFinish(tester);
      expect(app.read(cacheStatsProvider).value?.sizeBytes, 0);
    });

    testWidgets('a disconnected account is shown as such', (tester) async {
      final app = await open(tester, const TvSettingsScreen());
      app.listen(traktStatusProvider, (_, _) {});
      while (find.text('Trakt').evaluate().isEmpty) {
        await press(tester, LogicalKeyboardKey.arrowDown);
      }
      expect(app.read(traktStatusProvider).value?.connected, isTrue);
      await choose(tester, 'Trakt');
      await choose(tester, 'Disconnect');
      await choose(tester, 'Disconnect');
      await leaveThenFinish(tester);
      expect(api.connected, isFalse);
      expect(app.read(traktStatusProvider).value?.connected, isFalse);
    });
  });

  testWidgets('Downloads: files of a torrent that answers late are not listed under the next one', (tester) async {
    TorrentListingItem files(String name) => TorrentListingItem(
      name: name,
      files: [TorrentFileItem(index: 0, path: '$name.mkv', size: 1000000)],
    );
    await open(tester, const DesktopDownloadsScreen());
    await tester.enterText(find.byType(TextField).first, 'magnet:?slow');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    await tester.enterText(find.byType(TextField).first, 'magnet:?quick');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
    api.listings['magnet:?quick']!.complete(files('quick'));
    await tester.pump();
    await tester.pump();
    expect(find.text('quick.mkv'), findsOneWidget);
    api.listings['magnet:?slow']!.complete(files('slow'));
    await tester.pump();
    await tester.pump();
    expect(find.text('quick.mkv'), findsOneWidget);
    expect(find.text('slow.mkv'), findsNothing);
  });
}
