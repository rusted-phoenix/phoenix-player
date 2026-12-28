import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/app.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/browse/application/title_details.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';

MovieItem tvMovie(int i, {String prefix = 'Film'}) => MovieItem(
  imdbId: 'tt8${prefix.hashCode.abs() % 1000}${1000 + i}',
  title: '$prefix $i',
  year: 2000 + i % 25,
  synopsis: 'Synopsis of $prefix $i.',
  runtimeMinutes: 90,
  genres: const ['Animation', 'Fantasy'],
  rating: 7.5,
  directors: const [],
  cast: const [],
  sources: const [],
);

List<Object> tvMovies(int n, {String prefix = 'Film', int from = 0}) => [
  for (var i = from; i < from + n; i++) tvMovie(i, prefix: prefix),
];

typedef BrowseAnswer = FutureOr<BrowsePage> Function(BrowseQuery query);

class _FakeBrowse extends BrowseNotifier {
  _FakeBrowse(super.query, this.answer, this.more);

  final BrowseAnswer answer;
  final BrowsePage Function(BrowsePage current)? more;

  @override
  Future<BrowsePage> build() async => answer(query);

  @override
  Future<void> loadMore() async {
    final current = state.value;
    if (more == null || current == null || !current.hasMore) return;
    state = AsyncData(more!(current));
  }
}

class _NoProgress extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

class _Library extends LibraryNotifier {
  _Library(this.initial);

  final LibraryState initial;

  @override
  LibraryState build() => initial;
}

/// A library with these titles.
LibraryState libraryOf({List<LibraryEntry> favorites = const [], List<LibraryEntry> watched = const []}) => LibraryState(
  favorites: {for (final e in favorites) e.id: e},
  watched: {for (final e in watched) e.id: e},
);

/// The whole TV app on a 1080p screen (960×540), opened at [path].
Future<GoRouter> pumpTvApp(
  WidgetTester tester, {
  BrowseAnswer? answer,
  BrowsePage Function(BrowsePage current)? more,
  bool useRealBrowse = false,
  String path = '/movies',
  bool tmdb = true,
  Override? tmdbOverride,
  Locale locale = const Locale('en'),
  LibraryState library = const LibraryState(),
  Future<Object> Function(TitleKey key)? details,
  List<Override> extra = const [],
}) async {
  debugTvUiOverride = true;
  addTearDown(() => debugTvUiOverride = null);
  tester.view.physicalSize = const Size(1920, 1080);
  tester.view.devicePixelRatio = 2;
  addTearDown(tester.view.reset);
  final router = createPhoenixRouter(UiMode.tv);
  await tester.pumpWidget(
    ProviderScope(
      retry: (_, _) => null,
      overrides: [
        homeFeedProvider.overrideWith(
          (ref) async => HomeFeed(spotlight: [tvMovie(1, prefix: 'Home')], topTenMovies: const [], trendingShows: const []),
        ),
        newReleasesProvider.overrideWith((ref) async => const []),
        topRatedMoviesProvider.overrideWith((ref) async => const []),
        hiddenGemsProvider.overrideWith((ref) async => const []),
        newEpisodesProvider.overrideWith((ref) async => const []),
        hasTasteHistoryProvider.overrideWithValue(false),
        continueWatchingProvider.overrideWith(_NoProgress.new),
        libraryProvider.overrideWith(() => _Library(library)),
        titleDetailsProvider.overrideWith(
          (ref, key) => details?.call(key) ?? Future.error(StateError('no details for ${key.id}')),
        ),
        movieSourcesProvider.overrideWith((ref, id) async => emptySourceResults),
        similarMoviesProvider.overrideWith((ref, id) async => const []),
        cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
        tmdbOverride ?? usesTmdbProvider.overrideWithValue(tmdb),
        yearsProvider.overrideWith(
          (ref, kind) async => tmdb ? const ['2026', '2025', '1980s'] : const ['2026', '2025'],
        ),
        genresProvider.overrideWith(
          (ref, kind) async => const [
            GenreItem(key: 'Drama', title: 'Drama', count: 0),
            GenreItem(key: 'Horror', title: 'Horror', count: 0),
          ],
        ),
        studiosProvider.overrideWith(
          (ref, kind) async => tmdb ? const [StudioItem(key: 'marvel', name: 'Marvel')] : const <StudioItem>[],
        ),
        if (!useRealBrowse)
          browseProvider.overrideWith2((q) => _FakeBrowse(q, answer ?? (_) => browsePage(tvMovies(20)), more)),
        ...extra,
      ],
      child: MaterialApp.router(
        routerConfig: router,
        locale: locale,
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        actions: tvAppActions,
      ),
    ),
  );
  await tester.pumpAndSettle();
  if (path != '/home') {
    router.go(path);
    await settleTv(tester);
  }
  return router;
}

/// Lets the page build, take the focus and finish its short animations.
Future<void> settleTv(WidgetTester tester) async {
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

Future<void> pressTv(WidgetTester tester, LogicalKeyboardKey key, [int times = 1]) async {
  for (var i = 0; i < times; i++) {
    await tester.sendKeyEvent(key);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
  }
}

/// The remote's Back button.
Future<void> backTv(WidgetTester tester) async {
  await tester.binding.handlePopRoute();
  await settleTv(tester);
}

Future<void> finishTv(WidgetTester tester) async {
  await tester.pump(const Duration(seconds: 2));
  await tester.pumpWidget(const SizedBox());
  await tester.pump(const Duration(seconds: 1));
}

String? tvFocusLabel() => FocusManager.instance.primaryFocus?.debugLabel;

const remoteLeft = LogicalKeyboardKey.arrowLeft;
const remoteRight = LogicalKeyboardKey.arrowRight;
const remoteUp = LogicalKeyboardKey.arrowUp;
const remoteDown = LogicalKeyboardKey.arrowDown;
const remoteOk = LogicalKeyboardKey.select;

BrowsePage browsePage(List<Object> items, {int? next}) => BrowsePage(items: items, nextPage: next);
