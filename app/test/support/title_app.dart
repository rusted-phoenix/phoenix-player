// The app with a few titles that lead to each other through More Like This, a
// collection or both, for tests of going from title to title and back.

import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/app.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/details/presentation/show_details_screen.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/discover.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_home_screen.dart';
import 'package:phoenix/ui/desktop/desktop_movie_details.dart';
import 'package:phoenix/ui/desktop/desktop_show_details.dart';
import 'package:phoenix/ui/mobile/mobile_details_screens.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/tv/tv_home_screen.dart';
import 'package:phoenix/ui/tv/tv_movie_screen.dart';
import 'package:phoenix/ui/tv/tv_show_screen.dart';

/// Real letter widths, also under the names of the Windows and iOS fonts: the default test
/// font is about twice as wide and overflows the phone buttons.
Future<void> loadRealFont() async {
  final fonts = Directory('${Platform.environment['FLUTTER_ROOT']}/bin/cache/artifacts/material_fonts');
  final files = [
    for (final file in fonts.listSync().whereType<File>())
      if (RegExp(r'roboto-(regular|medium|bold)\.ttf$', caseSensitive: false).hasMatch(file.path))
        ByteData.sublistView(file.readAsBytesSync()),
  ];
  for (final family in ['Roboto', 'Segoe UI', 'CupertinoSystemText', 'CupertinoSystemDisplay']) {
    final loader = FontLoader(family);
    for (final file in files) {
      loader.addFont(Future.value(file));
    }
    await loader.load();
  }
}

MovieItem _movie(int i, String title) => MovieItem(
  imdbId: 'tt900000$i',
  title: title,
  year: 2010 + i,
  synopsis: 'Synopsis of $title.',
  genres: const ['Animation'],
  directors: const [],
  cast: const [],
  sources: const [],
);

final titleMovies = [_movie(1, 'Sintel'), _movie(2, 'Tears of Steel'), _movie(3, 'Big Buck Bunny')];

const titleShows = [
  ShowItem(imdbId: 'tt9000011', title: 'Mini Series', numSeasons: 1),
  ShowItem(imdbId: 'tt9000012', title: 'Sister Series', numSeasons: 1),
  ShowItem(imdbId: 'tt9000013', title: 'Distant Series', numSeasons: 1),
];

class _NoProgress extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

/// Opens Home on a tall screen, so every row of a title page is visible.
/// [rows] fill New releases, Top rated, Hidden gems and Top picks. While [detailError] has one, the
/// page of a series can't load.
Future<GoRouter> pumpTitleApp(
  WidgetTester tester,
  UiMode mode, {
  bool collection = false,
  HomeFeed? feed,
  Object? feedError,
  List<MovieItem>? collectionMovies,
  List<MovieItem> rows = const [],
  ContinueWatchingNotifier Function() watching = _NoProgress.new,
  List<NewEpisodeItem> newEpisodes = const [],
  FutureOr<SourceResultsItem> sources = emptySourceResults,
  List<EpisodeItem> episodes = const [EpisodeItem(season: 1, episode: 1, title: 'Pilot', overview: '', sources: [])],
  List<String> showGenres = const ['Drama'],
  Object? Function()? detailError,
  List<Override> extra = const [],
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = switch (mode) {
    UiMode.tv => const Size(960, 540),
    UiMode.desktop => const Size(1440, 2600),
    UiMode.mobile => const Size(393, 2600),
  };
  addTearDown(tester.view.reset);
  if (mode == UiMode.tv) {
    debugTvUiOverride = true;
    addTearDown(() => debugTvUiOverride = null);
  }
  final router = createPhoenixRouter(mode);
  await tester.pumpWidget(
    ProviderScope(
      retry: (_, _) => null,
      overrides: [
        homeFeedProvider.overrideWith(
          (ref) async => feedError != null
              ? throw feedError
              : feed ??
              HomeFeed(spotlight: [titleMovies.first], topTenMovies: const [], trendingShows: const []),
        ),
        newReleasesProvider.overrideWith((ref) async => rows),
        topRatedMoviesProvider.overrideWith((ref) async => rows),
        hiddenGemsProvider.overrideWith(
          (ref) async => [for (final m in rows) HiddenGemItem(movie: m, reason: '', reasonValues: const [])],
        ),
        recommendedMoviesProvider.overrideWith(
          (ref) async => [
            for (final m in rows) RecommendedMovie(movie: m, reason: '', reasonKind: '', reasonValues: const []),
          ],
        ),
        recommendedShowsProvider.overrideWith((ref) async => const []),
        newEpisodesProvider.overrideWith((ref) async => newEpisodes),
        hasTasteHistoryProvider.overrideWithValue(rows.isNotEmpty),
        continueWatchingProvider.overrideWith(watching),
        movieSourcesProvider.overrideWith((ref, id) async => sources),
        episodeSourcesProvider.overrideWith((ref, q) async => sources),
        cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
        movieCollectionProvider.overrideWith(
          (ref, id) async => collection || collectionMovies != null
              ? MovieCollectionItem(name: 'Open Movies', movies: collectionMovies ?? titleMovies)
              : null,
        ),
        similarMoviesProvider.overrideWith(
          (ref, id) async => collection || collectionMovies != null ? const [] : [for (final m in titleMovies) if (m.imdbId != id) m],
        ),
        similarShowsProvider.overrideWith((ref, id) async => [for (final s in titleShows) if (s.imdbId != id) s]),
        showDetailProvider.overrideWith(
          (ref, id) async {
            final error = detailError?.call();
            if (error != null) throw error;
            return ShowDetail(
              show_: titleShows.firstWhere((s) => s.imdbId == id),
              synopsis: 'A compact test series.',
              genres: showGenres,
              creators: const [],
              cast: const [],
              episodes: episodes,
            );
          },
        ),
        ...extra,
      ],
      child: MaterialApp.router(
        routerConfig: router,
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        actions: mode == UiMode.tv ? tvAppActions : null,
      ),
    ),
  );
  await settleTitles(tester);
  return router;
}

Future<void> settleTitles(WidgetTester tester) async {
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

/// Lets the shells' delayed poster warm-up run, then removes the app.
Future<void> finishTitles(WidgetTester tester) async {
  await tester.pump(const Duration(seconds: 2));
  await tester.pumpWidget(const SizedBox());
  await tester.pump(const Duration(seconds: 1));
}

/// Name of the title page the user sees, or 'Home'.
String titleOnScreen(WidgetTester tester) {
  final names = <String>[
    for (final w in tester.widgetList(find.byWidgetPredicate((_) => true)))
      ?switch (w) {
        MobileMovieDetailsScreen(:final movie) => movie.title,
        DesktopMovieDetailsScreen(:final movie) => movie.title,
        TvMovieScreen(:final movie) => movie.title,
        MobileShowDetailsScreen(:final show) => show.title,
        DesktopShowDetailsScreen(:final show) => show.title,
        TvShowScreen(:final show) => show.title,
        MobileHomeScreen() || DesktopHomeScreen() || TvHomeScreen() => 'Home',
        _ => null,
      },
  ];
  return names.single;
}
