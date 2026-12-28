// Regression tests for interaction defects found in the related-bug audit:
// - Shrinking details action buttons sliding the adjacent button under the pointer
// - Removable browse theme chip sliding the next filter menu under the pointer
// - Duplicate /player pushes and stale post-frame playback callbacks
// - Pending async title lookups completing over an opened dialog/search or while search closes
// - Mobile episode sources sheet double-tap popping the show page behind it
// - Downloads screen firing duplicate remove/pause calls while disk I/O is in flight
// - Settings Clear Cache stacking duplicate confirmation dialogs

import 'dart:async';

import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/double_click.dart';
import 'package:phoenix/app/stray_clicks.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/details/presentation/show_details_screen.dart'
    show showDetailProvider;
import 'package:phoenix/features/player/presentation/player_screen.dart' show PlayRequest;
import 'package:phoenix/features/search/application/search_session.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/search.dart' as search_api;
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart';
import 'package:phoenix/ui/desktop/desktop_downloads_screen.dart';
import 'package:phoenix/ui/desktop/desktop_movie_details.dart';
import 'package:phoenix/ui/desktop/desktop_search_window.dart';
import 'package:phoenix/ui/desktop/desktop_settings_screen.dart';
import 'package:phoenix/ui/mobile/mobile_details_screens.dart';
import 'package:phoenix/ui/theme/phoenix_glass.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/clicks.dart';

const _movie = MovieItem(
  imdbId: 'tt8800001',
  title: 'Open Film',
  year: 2024,
  synopsis: 'Synopsis',
  genres: ['Drama'],
  directors: [],
  cast: [],
  sources: [],
);

const _show = ShowItem(imdbId: 'tt8800002', title: 'Open Show', numSeasons: 1);

const _source1 = SourceItem(
  magnet: 'magnet:?xt=urn:btih:1111111111111111111111111111111111111111',
  quality: '1080p',
  height: 1080,
  language: 'en',
  seeds: 80,
  peers: 10,
  title: 'Open.Film.1080p',
);

class _MemLibrary extends LibraryNotifier {
  @override
  LibraryState build() => const LibraryState();
}

class _NoProgress extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

class _MemFeedback extends RecommendationFeedback {
  @override
  Set<String> build() => const {};

  @override
  Future<void> toggle(String id) async {
    final next = {...state};
    if (!next.remove(id)) next.add(id);
    state = next;
  }
}

class _SlowDownloadsApi implements RustLibApi {
  final removeCalls = <int>[];
  final pauseCalls = <int>[];
  Completer<void>? removeCompleter;
  Completer<void>? pauseCompleter;
  var _removed = <int>{};

  void reset() {
    removeCalls.clear();
    pauseCalls.clear();
    removeCompleter = null;
    pauseCompleter = null;
    _removed = <int>{};
  }

  @override
  Future<List<ManagedTorrentItem>> crateApiStreamListActiveTorrents() async => [
    for (var id = 1; id <= 2; id++)
      if (!_removed.contains(id))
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
  Future<void> crateApiStreamRemoveTorrent({
    required int torrentId,
    required bool deleteFiles,
  }) async {
    removeCalls.add(torrentId);
    final c = removeCompleter;
    if (c != null) await c.future;
    _removed.add(torrentId);
  }

  @override
  Future<void> crateApiStreamPauseTorrent({required int torrentId}) async {
    pauseCalls.add(torrentId);
    final c = pauseCompleter;
    if (c != null) await c.future;
  }

  @override
  int crateApiStoreHistoryRevision() => 0;

  @override
  bool crateApiDiscoverHasRecommendationHistory() => false;

  @override
  List<String> crateApiDiscoverNewEpisodesHidden() => const [];

  @override
  void crateApiStoreSetFavorite({required StoredMediaItem item, required bool favorite}) {}

  @override
  void crateApiStoreSetWatched({required StoredMediaItem item, required bool watched}) {}

  @override
  Future<MovieItem> crateApiCatalogMovieDetail({required String imdbId}) =>
      (movieDetailCompleter ??= Completer<MovieItem>()).future;

  Completer<MovieItem>? movieDetailCompleter;

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

class _SlowSearchBackend extends SearchBackend {
  Completer<MovieItem>? movieCompleter;

  @override
  Future<search_api.SearchHits> onDevice(String text, {required int each}) async =>
      search_api.SearchHits(
        yours: const [],
        movies: [
          search_api.SearchTitleItem(
            isMovie: true,
            tmdbId: 42,
            title: 'Slow Lookup Movie',
            year: 2024,
          ),
        ],
        shows: const [],
        showsFirst: false,
      );

  @override
  Future<search_api.SearchHits> online(String text) async =>
      const search_api.SearchHits(yours: [], movies: [], shows: [], showsFirst: false);

  @override
  Future<List<String>> watchedThemes() async => const [];

  @override
  Future<MovieItem> movie(int tmdbId) => (movieCompleter = Completer<MovieItem>()).future;
}

void main() {
  final api = _SlowDownloadsApi();
  setUpAll(() => RustLib.initMock(api: api));
  setUp(() {
    api.reset();
    api.movieDetailCompleter = null;
    debugDoubleClickTime = const Duration(milliseconds: 500);
  });
  tearDown(() => debugDoubleClickTime = null);

  testWidgets('double-clicking right edge of Mark watched does not trigger Not interested', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(2400, 1000)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final router = GoRouter(
      observers: [StrayClicks.instance.observer()],
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => const DesktopMovieDetailsScreen(movie: _movie),
        ),
      ],
    );
    StrayClicks.instance.watch(router);
    addTearDown(router.dispose);

    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: [
          libraryProvider.overrideWith(_MemLibrary.new),
          continueWatchingProvider.overrideWith(_NoProgress.new),
          recommendationFeedbackProvider.overrideWith(_MemFeedback.new),
          cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
          similarMoviesProvider.overrideWith((ref, id) async => const []),
          movieCollectionProvider.overrideWith((ref, id) async => null),
          movieSourcesProvider.overrideWith(
            (ref, id) async => const SourceResultsItem(
              sources: [_source1],
              coolingDownHosts: [],
              webOnlyAddons: [],
            ),
          ),
        ],
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
        ),
      ),
    );
    await tester.pumpAndSettle();

    final app = ProviderScope.containerOf(tester.element(find.byType(Navigator).first));
    // Click near the right edge of the "Mark watched" button: when it shrinks to
    // "Watched", "Not interested" slides left directly underneath this point.
    final markWatchedBtn = find.ancestor(
      of: find.text('Mark watched'),
      matching: find.byType(GestureDetector),
    ).first;
    final markWatchedRect = tester.getRect(markWatchedBtn);
    final rightEdge = Offset(markWatchedRect.right - 3, markWatchedRect.center.dy);
    await clicksAt(tester, rightEdge, gap: 250);
    await tester.pumpAndSettle();

    expect(app.read(libraryProvider).isWatched(_movie.imdbId), isTrue);
    expect(
      app.read(recommendationFeedbackProvider),
      isEmpty,
      reason: 'sliding Not interested under the pointer must not activate it on a double-click',
    );
  });

  testWidgets('Watch Now cannot push duplicate /player routes on back-to-back triggers', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(2400, 1000)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final playerPushes = <PlayRequest>[];
    final router = GoRouter(
      observers: [StrayClicks.instance.observer()],
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => const DesktopMovieDetailsScreen(movie: _movie),
        ),
        GoRoute(
          path: '/player',
          builder: (_, state) {
            playerPushes.add(state.extra! as PlayRequest);
            return const Scaffold(body: Text('video'));
          },
        ),
      ],
    );
    StrayClicks.instance.watch(router);
    addTearDown(router.dispose);

    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: [
          libraryProvider.overrideWith(_MemLibrary.new),
          continueWatchingProvider.overrideWith(_NoProgress.new),
          recommendationFeedbackProvider.overrideWith(_MemFeedback.new),
          cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
          similarMoviesProvider.overrideWith((ref, id) async => const []),
          movieCollectionProvider.overrideWith((ref, id) async => null),
          movieSourcesProvider.overrideWith(
            (ref, id) async => const SourceResultsItem(
              sources: [_source1],
              coolingDownHosts: [],
              webOnlyAddons: [],
            ),
          ),
        ],
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
        ),
      ),
    );
    await tester.pumpAndSettle();

    final l = lookupAppLocalizations(const Locale('en'));
    // Trigger Watch Now twice synchronously before the route transition finishes
    // (e.g. rapid keyboard activation or simultaneous Watch Now + Start Over).
    final watchNow = find.text(l.watchNow);
    final gesture = tester.widget<GestureDetector>(
      find.ancestor(of: watchNow, matching: find.byType(GestureDetector)).first,
    );
    gesture.onTap!();
    gesture.onTap!();
    await tester.pumpAndSettle();

    expect(playerPushes, hasLength(1));
  });

  testWidgets('pending openLibraryEntry is cancelled if a dialog opens over the page', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1280, 900)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final pushedMovies = <String>[];
    late BuildContext pageCtx;
    final router = GoRouter(
      observers: [StrayClicks.instance.observer()],
      routes: [
        GoRoute(
          path: '/',
          builder: (ctx, _) {
            pageCtx = ctx;
            return const Scaffold(body: Text('Favorites'));
          },
        ),
        GoRoute(
          path: '/movie',
          builder: (_, state) {
            pushedMovies.add((state.extra! as MovieItem).imdbId);
            return const Scaffold(body: Text('Movie page'));
          },
        ),
      ],
    );
    StrayClicks.instance.watch(router);
    addTearDown(router.dispose);

    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
        ),
      ),
    );
    await tester.pumpAndSettle();

    final stored = LibraryEntry.fromStored(
      const StoredMediaItem(
        imdbId: 'tt8800099',
        isMovie: true,
        title: 'Slow Movie',
        numSeasons: 0,
        addedAt: 1,
      ),
    );
    unawaited(openLibraryEntry(pageCtx, stored));
    await tester.pump();
    // User opens a dialog (such as Spotlight search) while the movie is loading.
    unawaited(
      showDialog<void>(
        context: pageCtx,
        builder: (_) => const AlertDialog(content: Text('Search overlay')),
      ),
    );
    await tester.pumpAndSettle();

    api.movieDetailCompleter!.complete(_movie);
    await tester.pumpAndSettle();

    expect(pushedMovies, isEmpty, reason: 'must not push /movie while an overlay dialog is open');
    expect(find.text('Search overlay'), findsOneWidget);
  });

  testWidgets('Spotlight search lookup finishing during close fade-out does not open title', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1280, 900)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final backend = _SlowSearchBackend();
    final pushedMovies = <String>[];
    late BuildContext homeCtx;
    final router = GoRouter(
      observers: [StrayClicks.instance.observer()],
      routes: [
        GoRoute(
          path: '/',
          builder: (ctx, _) {
            homeCtx = ctx;
            return const Scaffold(body: Text('Home'));
          },
        ),
        GoRoute(
          path: '/movie',
          builder: (_, state) {
            pushedMovies.add((state.extra! as MovieItem).imdbId);
            return const Scaffold(body: Text('Movie page'));
          },
        ),
      ],
    );
    StrayClicks.instance.watch(router);
    addTearDown(router.dispose);

    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: <Override>[
          libraryProvider.overrideWith(_MemLibrary.new),
          continueWatchingProvider.overrideWith(_NoProgress.new),
          searchBackendProvider.overrideWithValue(backend),
          searchThemesProvider.overrideWithValue(const []),
          genresProvider.overrideWith((ref, kind) async => const []),
          studiosProvider.overrideWith((ref, kind) async => const []),
          usesTmdbProvider.overrideWithValue(true),
        ],
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
        ),
      ),
    );
    await tester.pumpAndSettle();

    unawaited(showDesktopSearch(homeCtx));
    await tester.pumpAndSettle();
    await tester.pump(const Duration(milliseconds: 600));

    await tester.enterText(find.byType(TextField), 'slow');
    await tester.pumpAndSettle();
    final rowFinder = find.text('Slow Lookup Movie  2024', findRichText: true);
    expect(rowFinder, findsOneWidget);

    // Click the row -> starts slow TMDB lookup.
    await tester.tap(rowFinder);
    await tester.pump();
    expect(backend.movieCompleter, isNotNull);

    // User closes Spotlight Search; mid-way through its 120 ms fade-out animation,
    // the lookup completes.
    closeDesktopSearch();
    await tester.pump(const Duration(milliseconds: 40));
    backend.movieCompleter!.complete(_movie);
    await tester.pumpAndSettle();

    expect(
      pushedMovies,
      isEmpty,
      reason: 'must not navigate after the user already closed the search window',
    );
  });

  testWidgets('mobile episode sources sheet double-tap Play does not pop Show Details behind it', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(393, 1400)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final playerPushes = <PlayRequest>[];
    final router = GoRouter(
      observers: [StrayClicks.instance.observer()],
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => const Scaffold(body: Text('HomeRoot')),
        ),
        GoRoute(
          path: '/show',
          builder: (_, _) => const MobileShowDetailsScreen(show: _show),
        ),
        GoRoute(
          path: '/player',
          builder: (_, state) {
            playerPushes.add(state.extra! as PlayRequest);
            return const Scaffold(body: Text('PlayerView'));
          },
        ),
      ],
    );
    StrayClicks.instance.watch(router);
    addTearDown(router.dispose);

    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: [
          libraryProvider.overrideWith(_MemLibrary.new),
          continueWatchingProvider.overrideWith(_NoProgress.new),
          recommendationFeedbackProvider.overrideWith(_MemFeedback.new),
          newEpisodesHiddenProvider.overrideWith(NewEpisodesHidden.new),
          cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
          similarShowsProvider.overrideWith((ref, id) async => const []),
          episodeSourcesProvider.overrideWith(
            (ref, q) async => const SourceResultsItem(
              sources: [_source1],
              coolingDownHosts: [],
              webOnlyAddons: [],
            ),
          ),
          showDetailProvider.overrideWith(
            (ref, id) async => const ShowDetail(
              show_: _show,
              synopsis: '',
              genres: [],
              creators: [],
              cast: [],
              episodes: [
                EpisodeItem(season: 1, episode: 1, title: 'Pilot', overview: '', sources: []),
              ],
            ),
          ),
        ],
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
        ),
      ),
    );
    await tester.pumpAndSettle();
    unawaited(router.push('/show'));
    await tester.pumpAndSettle();

    // Open episode 1 bottom sheet.
    await tester.pump(const Duration(milliseconds: 600));
    await tester.tap(find.text('S01E01 · Pilot'));
    await tester.pumpAndSettle();

    // Trigger the Play button twice in the same frame before the sheet finishes popping.
    final playBtn = find.byType(PhoenixGoldButton).last;
    final widget = tester.widget<PhoenixGoldButton>(playBtn);
    widget.onPressed!();
    widget.onPressed!();
    await tester.pumpAndSettle();

    expect(playerPushes, hasLength(1));
    // Popping /player must land back on /show, NOT HomeRoot!
    router.pop();
    await tester.pumpAndSettle();
    expect(find.byType(MobileShowDetailsScreen), findsOneWidget);
  });

  testWidgets('Downloads screen ignores duplicate delete/pause clicks while disk I/O is in flight', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1440, 1200)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    api.removeCompleter = Completer<void>();
    api.pauseCompleter = Completer<void>();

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

    // Double-click pause on torrent 1 while first pause is still in flight.
    final pauseSpot = tester.getCenter(find.byIcon(Icons.pause_rounded).first);
    await clickAt(tester, pauseSpot);
    await tester.pump(const Duration(milliseconds: 600));
    await clickAt(tester, pauseSpot);
    expect(api.pauseCalls, [1]);
    api.pauseCompleter!.complete();
    await tester.pump();

    // Click delete twice on torrent 1 while first delete is still deleting files on disk.
    final deleteSpot = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    await clickAt(tester, deleteSpot);
    await tester.pump(const Duration(milliseconds: 600));
    await clickAt(tester, deleteSpot);
    expect(api.removeCalls, [1]);
    api.removeCompleter!.complete();
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 2));
  });

  testWidgets('Settings Clear Cache does not stack duplicate confirmation dialogs', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1280, 1000)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    var cleared = 0;
    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: [
          cacheStatsProvider.overrideWith(
            (ref) async => const CacheStatsItem(path: '/tmp/cache', sizeBytes: 1024 * 1024),
          ),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: DesktopSettingsScreen(
            clearCacheAction: () async {
              cleared++;
              return 1024 * 1024;
            },
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    final l = lookupAppLocalizations(const Locale('en'));
    // Switch to Storage & cache section on desktop two-pane Settings.
    await tester.tap(find.text(l.settingsStorage));
    await tester.pumpAndSettle();

    final clearBtn = find.widgetWithText(OutlinedButton, l.clearCache);
    final btn = tester.widget<OutlinedButton>(clearBtn);
    // Simulate rapid double trigger before the modal barrier appears.
    btn.onPressed!();
    btn.onPressed!();
    await tester.pumpAndSettle();

    // Only one confirmation dialog should be open.
    expect(find.byType(PhoenixGlassAlert), findsOneWidget);
    // Programmatic dialog open (no preceding click) waits out StrayClicks' guard.
    await tester.pump(const Duration(milliseconds: 600));
    await tester.tap(find.text(l.cancel));
    await tester.pumpAndSettle();
    expect(find.byType(PhoenixGlassAlert), findsNothing);
    expect(cleared, 0);
  });

  testWidgets('removing BrowseThemeChip on double-click does not open sliding Studio menu', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1440, 1000)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final router = GoRouter(
      observers: [StrayClicks.instance.observer()],
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => const Scaffold(body: DesktopBrowseScreen(kind: BrowseKind.movies)),
        ),
      ],
    );
    StrayClicks.instance.watch(router);
    addTearDown(router.dispose);

    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: <Override>[
          libraryProvider.overrideWith(_MemLibrary.new),
          continueWatchingProvider.overrideWith(_NoProgress.new),
          usesTmdbProvider.overrideWithValue(true),
          genresProvider.overrideWith((ref, kind) async => const []),
          yearsProvider.overrideWith((ref, kind) async => const ['2024']),
          studiosProvider.overrideWith(
            (ref, kind) async => const [StudioItem(key: 'a24', name: 'A24')],
          ),
          browseProvider.overrideWith2(_EmptyBrowse.new),
        ],
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
        ),
      ),
    );
    final app = ProviderScope.containerOf(tester.element(find.byType(Navigator).first));
    app.read(browseFilterProvider(BrowseKind.movies).notifier).setTheme('heist');
    await tester.pumpAndSettle();

    // Double-click the theme chip to remove it; "All studios" slides into its spot.
    final chipSpot = tester.getCenter(find.byIcon(Icons.close_rounded).first);
    await clicksAt(tester, chipSpot, gap: 250);
    await tester.pumpAndSettle();

    expect(app.read(browseFilterProvider(BrowseKind.movies)).theme, isNull);
    expect(find.text('A24'), findsNothing, reason: 'sliding Studio menu must not open on second click');
  });

  testWidgets('SourcesSettingsSection Import JSON does not stack duplicate dialogs', (
    tester,
  ) async {
    tester.view
      ..physicalSize = const Size(1440, 1200)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: const Scaffold(body: SingleChildScrollView(child: SourcesSettingsSection())),
        ),
      ),
    );
    await tester.pump();
    final l = tester.element(find.byType(SourcesSettingsSection)).l10n;
    final importBtn = tester.widget<OutlinedButton>(
      find.ancestor(of: find.text(l.importJsonUrl), matching: find.byType(OutlinedButton)),
    );
    importBtn.onPressed!();
    importBtn.onPressed!();
    await tester.pump();

    expect(find.byType(PhoenixGlassAlert), findsOneWidget);
  });
}

class _EmptyBrowse extends BrowseNotifier {
  _EmptyBrowse(super.query);

  @override
  Future<BrowsePage> build() async => const BrowsePage(items: [_movie], nextPage: null);
}
