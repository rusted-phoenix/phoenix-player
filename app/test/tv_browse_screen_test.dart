import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/app.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_poster_marks.dart';
import 'package:phoenix/ui/tv/tv_browse_screen.dart';
import 'package:phoenix/ui/tv/tv_movie_screen.dart';
import 'package:phoenix/ui/tv/tv_theme.dart';

MovieItem _movie(int i, {String prefix = 'Film'}) => MovieItem(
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

List<Object> _movies(int n, {String prefix = 'Film', int from = 0}) => [
  for (var i = from; i < from + n; i++) _movie(i, prefix: prefix),
];

typedef _Answer = FutureOr<BrowsePage> Function(BrowseQuery query);

class _FakeBrowse extends BrowseNotifier {
  _FakeBrowse(super.query, this.answer, this.more);

  final _Answer answer;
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
  _Library(this.watchedIds);

  final Set<String> watchedIds;

  @override
  LibraryState build() => LibraryState(
    watched: {
      for (final id in watchedIds)
        id: LibraryEntry.fromStored(
          StoredMediaItem(imdbId: id, isMovie: true, title: id, numSeasons: 0, addedAt: 0),
        ),
    },
  );
}

/// The whole TV app on a 1080p screen (960×540), opened at [path].
Future<GoRouter> _pump(
  WidgetTester tester, {
  required _Answer answer,
  BrowsePage Function(BrowsePage current)? more,
  String path = '/movies',
  bool tmdb = true,
  Locale locale = const Locale('en'),
  Set<String> watched = const {},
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
          (ref) async => HomeFeed(spotlight: [_movie(1, prefix: 'Home')], topTenMovies: const [], trendingShows: const []),
        ),
        newReleasesProvider.overrideWith((ref) async => const []),
        topRatedMoviesProvider.overrideWith((ref) async => const []),
        hiddenGemsProvider.overrideWith((ref) async => const []),
        newEpisodesProvider.overrideWith((ref) async => const []),
        hasTasteHistoryProvider.overrideWithValue(false),
        continueWatchingProvider.overrideWith(_NoProgress.new),
        libraryProvider.overrideWith(() => _Library(watched)),
        movieSourcesProvider.overrideWith((ref, id) async => emptySourceResults),
        similarMoviesProvider.overrideWith((ref, id) async => const []),
        cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
        usesTmdbProvider.overrideWithValue(tmdb),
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
        browseProvider.overrideWith2((q) => _FakeBrowse(q, answer, more)),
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
    await _settle(tester);
  }
  return router;
}

/// Lets the page build, take the focus and finish its short animations.
Future<void> _settle(WidgetTester tester) async {
  for (var i = 0; i < 8; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

Future<void> _press(WidgetTester tester, LogicalKeyboardKey key, [int times = 1]) async {
  for (var i = 0; i < times; i++) {
    await tester.sendKeyEvent(key);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
  }
}

/// The remote's Back button.
Future<void> _back(WidgetTester tester) async {
  await tester.binding.handlePopRoute();
  await _settle(tester);
}

Future<void> _finish(WidgetTester tester) async {
  await tester.pump(const Duration(seconds: 2));
  await tester.pumpWidget(const SizedBox());
  await tester.pump(const Duration(seconds: 1));
}

String? _focus() => FocusManager.instance.primaryFocus?.debugLabel;

const _left = LogicalKeyboardKey.arrowLeft;
const _right = LogicalKeyboardKey.arrowRight;
const _up = LogicalKeyboardKey.arrowUp;
const _down = LogicalKeyboardKey.arrowDown;
const _ok = LogicalKeyboardKey.select;

BrowsePage _page(List<Object> items, {int? next}) => BrowsePage(items: items, nextPage: next);

void main() {
  testWidgets('Movies opens on the first title and describes it', (tester) async {
    await _pump(tester, answer: (_) => _page(_movies(20)));
    expect(find.byType(TvBrowseScreen), findsOneWidget);
    expect(_focus(), 'tv-title-0');
    expect(find.text('Film 0'), findsWidgets);
    expect(find.text('Synopsis of Film 0.'), findsOneWidget);
    expect(find.text('2000'), findsOneWidget);
    expect(find.text('90 min'), findsOneWidget);
    expect(find.text('Animation, Fantasy'), findsOneWidget);
    expect(find.text('★ 7.5'), findsOneWidget);
    // What the list shows.
    expect(find.text('Movies'), findsOneWidget);
    expect(find.text('Popular'), findsOneWidget);
    await _finish(tester);
  });

  testWidgets('the first title gets the focus when the list arrives late', (tester) async {
    final list = Completer<BrowsePage>();
    await _pump(tester, answer: (_) => list.future);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    list.complete(_page(_movies(20)));
    await _settle(tester);
    expect(_focus(), 'tv-title-0');
    await _finish(tester);
  });

  group('opened from the side rail', () {
    Future<void> openMovies(WidgetTester tester) async {
      await _press(tester, _left);
      await _press(tester, _down);
      expect(_focus(), 'tv-rail-movies');
      await _press(tester, _ok);
      await _settle(tester);
    }

    testWidgets('a list that is there gets the focus on its first title', (tester) async {
      await _pump(tester, path: '/home', answer: (_) => _page(_movies(20)));
      await openMovies(tester);
      expect(_focus(), 'tv-title-0');
      await _finish(tester);
    });

    testWidgets('a list that takes a while too', (tester) async {
      final list = Completer<BrowsePage>();
      await _pump(tester, path: '/home', answer: (_) => list.future);
      await openMovies(tester);
      // Something to press while it loads.
      expect(_focus(), 'tv-filters');
      list.complete(_page(_movies(20)));
      await _settle(tester);
      expect(_focus(), 'tv-title-0');
      await _finish(tester);
    });

    testWidgets('a list that fails after a while gets the focus on Retry', (tester) async {
      final list = Completer<BrowsePage>();
      await _pump(tester, path: '/home', answer: (_) => list.future);
      await openMovies(tester);
      list.completeError(Exception('offline'));
      await _settle(tester);
      expect(_focus(), 'tv-retry');
      await _finish(tester);
    });

    testWidgets('filters opened while loading keep the focus when the list arrives', (tester) async {
      final list = Completer<BrowsePage>();
      await _pump(tester, path: '/home', answer: (_) => list.future);
      await openMovies(tester);
      await _press(tester, _ok);
      expect(find.text('Sort by'), findsOneWidget);
      list.complete(_page(_movies(20)));
      await _settle(tester);
      await _back(tester);
      expect(_focus(), 'tv-filters');
      await _finish(tester);
    });

    testWidgets('coming back to Movies returns to the title left there', (tester) async {
      await _pump(tester, path: '/home', answer: (_) => _page(_movies(60)));
      await openMovies(tester);
      await _press(tester, _down, 3);
      await _press(tester, _left);
      await _press(tester, _down); // Series
      await _press(tester, _ok);
      await _settle(tester);
      expect(_focus(), 'tv-title-0');
      await _press(tester, _left);
      await _press(tester, _up); // Movies
      await _press(tester, _ok);
      await _settle(tester);
      expect(_focus(), 'tv-title-18');
      expect(find.text('Synopsis of Film 18.'), findsOneWidget);
      await _finish(tester);
    });
  });

  testWidgets('a series shows its seasons and synopsis', (tester) async {
    await _pump(
      tester,
      path: '/shows',
      answer: (_) => _page(const [
        ShowItem(
          imdbId: 'tt8000001',
          title: 'Open Series',
          year: 2019,
          numSeasons: 2,
          rating: 8.1,
          synopsis: 'Friends make open films.',
        ),
      ]),
    );
    expect(find.text('Series'), findsOneWidget);
    expect(find.text('Friends make open films.'), findsOneWidget);
    expect(find.text('2 seasons'), findsOneWidget);
    await _finish(tester);
  });

  testWidgets('six titles a row; the remote moves along rows and keeps its column', (tester) async {
    await _pump(tester, answer: (_) => _page(_movies(15)));
    await _press(tester, _right, 5);
    expect(_focus(), 'tv-title-5');
    // The end of a row is the end: no jump to the next one.
    await _press(tester, _right);
    expect(_focus(), 'tv-title-5');
    await _press(tester, _down);
    expect(_focus(), 'tv-title-11');
    expect(find.text('Synopsis of Film 11.'), findsOneWidget);
    // The last row is shorter: its last title.
    await _press(tester, _down);
    expect(_focus(), 'tv-title-14');
    await _press(tester, _down);
    expect(_focus(), 'tv-title-14');
    await _press(tester, _left);
    expect(_focus(), 'tv-title-13');
    await _press(tester, _up);
    expect(_focus(), 'tv-title-7');
    await _finish(tester);
  });

  testWidgets('the focused title is always whole and inside the safe area', (tester) async {
    await _pump(tester, answer: (_) => _page(_movies(60)));
    final page = find.byType(TvBrowseScreen);
    Rect focused() => FocusManager.instance.primaryFocus!.rect;
    final top = focused().top;
    expect(focused().right, lessThan(960));
    for (var row = 1; row < 9; row++) {
      await _press(tester, _down);
      expect(_focus(), 'tv-title-${row * 6}');
      expect(focused().top, moreOrLessEquals(top, epsilon: 1), reason: 'row $row');
      expect(focused().bottom, lessThanOrEqualTo(540 - TvMetrics.safeBottom), reason: 'row $row');
    }
    await _press(tester, _right, 5);
    expect(focused().right, lessThanOrEqualTo(960 - TvMetrics.safeRight + 1));
    // The next row peeks in, so the list is seen to go on.
    await _press(tester, _up);
    final next = tester.getRect(find.descendant(of: page, matching: find.bySemanticsLabel('Film 48')));
    expect(next.top, lessThan(540 - TvMetrics.safeBottom));
    await _finish(tester);
  });

  testWidgets('a held Down key never loses the focus', (tester) async {
    await _pump(tester, answer: (_) => _page(_movies(300)));
    await tester.sendKeyDownEvent(_down);
    for (var i = 0; i < 30; i++) {
      await tester.pump(const Duration(milliseconds: 33));
      await tester.sendKeyRepeatEvent(_down);
    }
    await tester.sendKeyUpEvent(_down);
    await _settle(tester);
    expect(_focus(), 'tv-title-${31 * 6}');
    expect(find.text('Synopsis of Film ${31 * 6}.'), findsOneWidget);
    await _finish(tester);
  });

  testWidgets('Left in the first column opens the rail, Right comes back to the title', (tester) async {
    await _pump(tester, answer: (_) => _page(_movies(20)));
    await _press(tester, _down);
    await _press(tester, _left);
    expect(_focus(), 'tv-rail-movies');
    await _press(tester, _right);
    expect(_focus(), 'tv-title-6');
    await _finish(tester);
  });

  testWidgets('Up from the first row reaches Filters, Down returns to the title', (tester) async {
    await _pump(tester, answer: (_) => _page(_movies(20)));
    await _press(tester, _right, 4);
    await _press(tester, _up);
    expect(_focus(), 'tv-filters');
    // Nothing beside it: Right stays, it does not dive into the grid.
    await _press(tester, _right);
    expect(_focus(), 'tv-filters');
    await _press(tester, _down);
    expect(_focus(), 'tv-title-4');
    await _finish(tester);
  });

  testWidgets('Back further down returns to the first title, Back again goes Home', (tester) async {
    final router = await _pump(tester, answer: (_) => _page(_movies(120)));
    await _press(tester, _down, 12);
    await _press(tester, _right);
    expect(_focus(), 'tv-title-73');
    await _back(tester);
    expect(_focus(), 'tv-title-0');
    expect(router.routerDelegate.currentConfiguration.uri.path, '/movies');
    await _back(tester);
    expect(router.routerDelegate.currentConfiguration.uri.path, '/home');
    await _finish(tester);
  });

  testWidgets('Back closes the open rail before anything else', (tester) async {
    final router = await _pump(tester, answer: (_) => _page(_movies(60)));
    await _press(tester, _down, 4);
    await _press(tester, _left);
    expect(_focus(), 'tv-rail-movies');
    await _back(tester);
    expect(_focus(), 'tv-title-24');
    expect(router.routerDelegate.currentConfiguration.uri.path, '/movies');
    await _finish(tester);
  });

  testWidgets('OK opens the title; Back returns to it', (tester) async {
    await _pump(tester, answer: (_) => _page(_movies(60)));
    await _press(tester, _down, 3);
    await _press(tester, _ok);
    await _settle(tester);
    expect(find.byType(TvMovieScreen), findsOneWidget);
    await _back(tester);
    expect(find.byType(TvMovieScreen), findsNothing);
    expect(_focus(), 'tv-title-18');
    await _finish(tester);
  });

  testWidgets('holding OK opens the quick actions; Back closes them and stays there', (tester) async {
    await _pump(tester, answer: (_) => _page(_movies(60)));
    await _press(tester, _down, 3);
    await tester.sendKeyDownEvent(_ok);
    await tester.pump(const Duration(milliseconds: 600));
    await tester.sendKeyUpEvent(_ok);
    await _settle(tester);
    expect(find.text('Add to Favorites'), findsOneWidget);
    await _back(tester);
    expect(find.text('Add to Favorites'), findsNothing);
    expect(_focus(), 'tv-title-18');
    await _finish(tester);
  });

  testWidgets('watched titles carry the watched mark', (tester) async {
    await _pump(tester, answer: (_) => _page(_movies(6)), watched: {_movie(2).imdbId});
    expect(find.byType(PosterWatchedBadge), findsOneWidget);
    await _finish(tester);
  });

  testWidgets('more titles load before the end is reached', (tester) async {
    await _pump(
      tester,
      answer: (_) => _page(_movies(20), next: 2),
      more: (current) => _page(
        [...current.items, ..._movies(20, from: current.items.length)],
        next: current.items.length < 100 ? current.nextPage! + 1 : null,
      ),
    );
    await _press(tester, _down, 12);
    expect(_focus(), 'tv-title-72');
    await _finish(tester);
  });

  group('filters', () {
    testWidgets('a genre picked in the panel changes the list behind it', (tester) async {
      final asked = <BrowseQuery>[];
      await _pump(
        tester,
        answer: (q) {
          asked.add(q);
          return _page(_movies(40, prefix: q.genre ?? 'Film'));
        },
      );
      await _press(tester, _up);
      await _press(tester, _ok);
      for (final row in ['Sort by', 'Genre', 'Year', 'Studio', 'Reset']) {
        expect(find.text(row), findsOneWidget, reason: row);
      }
      await _press(tester, _down); // Genre
      await _press(tester, _ok);
      await _press(tester, _down, 2); // All, Drama, Horror
      await _press(tester, _ok);
      await _settle(tester);
      expect(asked.last.genre, 'Horror');
      // The panel stays open for the next filter; Back closes it.
      expect(find.text('Sort by'), findsOneWidget);
      await _back(tester);
      expect(find.text('Sort by'), findsNothing);
      expect(_focus(), 'tv-filters');
      expect(find.text('Horror · Popular'), findsOneWidget);
      await _press(tester, _down);
      expect(_focus(), 'tv-title-0');
      expect(find.text('Synopsis of Horror 0.'), findsOneWidget);
      await _finish(tester);
    });

    testWidgets('All undoes one filter, Reset undoes them all', (tester) async {
      await _pump(tester, answer: (q) => _page(_movies(40)));
      final container = ProviderScope.containerOf(tester.element(find.byType(TvBrowseScreen)));
      container.read(browseFilterProvider(BrowseKind.movies).notifier)
        ..setGenre('Drama')
        ..setYear('1980s')
        ..setStudio('marvel');
      await _settle(tester);
      expect(find.text('Marvel · Drama · Popular · 1980s'), findsOneWidget);
      if (_focus() != 'tv-filters') await _press(tester, _up);
      await _press(tester, _ok);
      await _press(tester, _down); // Genre
      await _press(tester, _ok);
      await _press(tester, _up); // from Drama to All
      await _press(tester, _ok);
      await _settle(tester);
      expect(container.read(browseFilterProvider(BrowseKind.movies)).genre, isNull);
      await _press(tester, _down, 3); // Year, Studio, Reset
      await _press(tester, _ok);
      await _settle(tester);
      await _back(tester);
      expect(find.text('Popular'), findsOneWidget);
      expect(_focus(), 'tv-filters');
      await _finish(tester);
    });

    testWidgets('Legacy: Newest takes a year instead of a genre, and there are no studios', (tester) async {
      final asked = <BrowseQuery>[];
      await _pump(
        tester,
        tmdb: false,
        answer: (q) {
          asked.add(q);
          return _page(_movies(40));
        },
      );
      expect(find.text('Popular'), findsOneWidget);
      await _press(tester, _up);
      await _press(tester, _ok);
      expect(find.text('Genre'), findsOneWidget);
      expect(find.text('Year'), findsNothing);
      expect(find.text('Studio'), findsNothing);
      await _press(tester, _ok); // Sort by
      expect(find.text('Oldest'), findsNothing);
      await _press(tester, _down, 2); // Popular, Featured, Newest
      await _press(tester, _ok);
      await _settle(tester);
      expect(asked.last.sort, SortBy.newest);
      expect(find.text('Genre'), findsNothing);
      expect(find.text('Year'), findsOneWidget);
      await _press(tester, _down); // Year
      await _press(tester, _ok);
      expect(find.text('All years'), findsNothing);
      await _press(tester, _down); // 2026, 2025
      await _press(tester, _ok);
      await _settle(tester);
      expect(asked.last.year, '2025');
      await _back(tester);
      expect(find.text('Newest · 2025'), findsOneWidget);
      await _finish(tester);
    });

    testWidgets('nothing found: says so and keeps Filters in reach', (tester) async {
      await _pump(tester, answer: (_) => _page(const []));
      expect(find.text('Nothing found'), findsOneWidget);
      expect(_focus(), 'tv-filters');
      await _press(tester, _ok);
      expect(find.text('Sort by'), findsOneWidget);
      await _finish(tester);
    });

    testWidgets('a list that failed to load can be tried again', (tester) async {
      var fail = true;
      await _pump(tester, answer: (_) => fail ? throw Exception('offline') : _page(_movies(20)));
      expect(find.text('Retry'), findsOneWidget);
      expect(_focus(), 'tv-retry');
      fail = false;
      await _press(tester, _ok);
      await _settle(tester);
      expect(find.text('Retry'), findsNothing);
      expect(_focus(), 'tv-title-0');
      await _finish(tester);
    });

    testWidgets('a search brought here can be cleared', (tester) async {
      final router = await _pump(tester, path: '/home', answer: (q) => _page(_movies(20, prefix: q.keywords.isEmpty ? 'Film' : 'Hit')));
      ProviderScope.containerOf(tester.element(find.byType(MaterialApp)))
          .read(browseFilterProvider(BrowseKind.movies).notifier)
          .setKeywords('open');
      router.go('/movies');
      await _settle(tester);
      expect(find.text('Search: "open"'), findsOneWidget);
      expect(find.text('Synopsis of Hit 0.'), findsOneWidget);
      // A search ignores the filters, so the button clears it instead.
      expect(find.text('Filters'), findsNothing);
      await _press(tester, _up);
      expect(find.text('Clear search'), findsOneWidget);
      await _press(tester, _ok);
      await _settle(tester);
      expect(find.text('Popular'), findsOneWidget);
      expect(find.text('Filters'), findsOneWidget);
      expect(_focus(), 'tv-filters');
      await _press(tester, _down);
      expect(find.text('Synopsis of Film 0.'), findsOneWidget);
      await _finish(tester);
    });
  });

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('long texts fit (${locale.languageCode})', (tester) async {
      final long = MovieItem(
        imdbId: 'tt8999999',
        title: 'The Remarkably Long and Winding Journey of the Open Film Makers, Part Two',
        year: 2024,
        synopsis: 'They set out to make a film that belongs to everyone. ' * 12,
        runtimeMinutes: 248,
        genres: const ['Science Fiction', 'Documentary'],
        rating: 8.8,
        directors: const [],
        cast: const [],
        sources: const [],
      );
      await _pump(tester, locale: locale, answer: (_) => _page([long, ..._movies(20)]));
      final hero = tester.getRect(find.byType(TvTitleBlock));
      expect(hero.bottom, lessThan(FocusManager.instance.primaryFocus!.rect.top));
      await _press(tester, _up);
      await _press(tester, _ok);
      expect(tester.takeException(), isNull);
      await _finish(tester);
    });
  }
}
