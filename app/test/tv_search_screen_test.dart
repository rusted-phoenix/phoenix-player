import 'dart:async';

import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart' show UiMode, uiModeProvider;
import 'package:phoenix/features/search/application/search_session.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_search_screen.dart';
import 'package:phoenix/ui/tv/tv_keyboard.dart';
import 'package:phoenix/ui/tv/tv_movie_screen.dart';
import 'package:phoenix/ui/tv/tv_theme.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart';

import 'support/search_backend.dart';
import 'support/tv_app.dart';

List<Object> _shows(int n) => [
  for (var i = 0; i < n; i++)
    ShowItem(
      imdbId: 'tt7${1000 + i}',
      title: 'Show $i',
      year: 2010,
      numSeasons: 2,
      synopsis: 'Synopsis of Show $i.',
    ),
];

/// Finds [movies] movies and [shows] series for any search.
BrowseAnswer _finds({int movies = 0, int shows = 0}) =>
    (q) => browsePage(q.kind == BrowseKind.movies ? tvMovies(movies) : _shows(shows), next: 2);

const _search = '/search?q=open';

List<Override> _searchWith(FakeSearchBackend backend) => [
  uiModeProvider.overrideWithValue(UiMode.tv),
  searchBackendProvider.overrideWithValue(backend),
  searchThemesProvider.overrideWithValue(const [timeTravel, heist, superhero]),
];

String _path(GoRouter router) => router.routerDelegate.currentConfiguration.uri.path;

String _described(WidgetTester tester) => tester.widget<TvTitleBlock>(find.byType(TvTitleBlock)).title;

void main() {
  testWidgets('movies and series show below the field, which keeps the focus', (tester) async {
    await pumpTvApp(tester, path: _search, answer: _finds(movies: 5, shows: 3));
    expect(find.byType(DesktopSearchScreen), findsNothing);
    expect(tvFocusLabel(), 'tv-search-box');
    expect(FocusManager.instance.primaryFocus!.rect.height, TvButton.height);
    expect(find.text('Movies'), findsOneWidget);
    expect(find.text('Series'), findsOneWidget);
    expect(_described(tester), 'Film 0');
    // From any place on the field, Down goes to the first title.
    await pressTv(tester, remoteDown);
    expect(tvFocusLabel(), 'tv-title-0');
    await pressTv(tester, remoteRight, 4);
    expect(_described(tester), 'Film 4');
    // Down to the series: that row is shorter.
    await pressTv(tester, remoteDown);
    expect(_described(tester), 'Show 2');
    expect(find.text('Synopsis of Show 2.'), findsOneWidget);
    await pressTv(tester, remoteUp, 2);
    expect(tvFocusLabel(), 'tv-search-box');
    await finishTv(tester);
  });

  testWidgets('the focused title and its heading are always whole and in the safe area', (tester) async {
    await pumpTvApp(tester, path: _search, answer: _finds(movies: 30, shows: 30));
    await pressTv(tester, remoteDown);
    for (var row = 0; row < 4; row++) {
      final focused = FocusManager.instance.primaryFocus!.rect;
      final details = tester.getRect(find.byType(TvTitleBlock));
      expect(focused.top, greaterThan(details.bottom), reason: 'row $row');
      expect(focused.bottom, lessThanOrEqualTo(540 - TvMetrics.safeBottom), reason: 'row $row');
      if (row == 0 || row == 2) {
        final heading = tester.getRect(find.text(row == 0 ? 'Movies' : 'Series'));
        expect(heading.top, greaterThan(details.bottom), reason: 'row $row');
        // A focused card grows by 8% and has its ring outside.
        expect(heading.bottom, lessThan(focused.top - 11), reason: 'row $row');
      }
      await pressTv(tester, remoteDown);
    }
    await finishTv(tester);
  });

  testWidgets('two rows each; Show all opens the rest in place', (tester) async {
    final router = await pumpTvApp(tester, path: _search, answer: _finds(movies: 13, shows: 12));
    // Twelve fit; thirteen don't.
    expect(find.text('Show all movies'), findsOneWidget);
    await pressTv(tester, remoteDown, 2);
    await pressTv(tester, remoteRight, 5);
    expect(tvFocusLabel(), 'tv-title-11');
    expect(_described(tester), 'Show all movies');
    // Holding OK has nothing to offer there.
    await tester.sendKeyDownEvent(remoteOk);
    await tester.pump(const Duration(milliseconds: 600));
    await tester.sendKeyUpEvent(remoteOk);
    await settleTv(tester);
    expect(find.text('Add to Favorites'), findsNothing);
    if (find.text('Show all movies').evaluate().isNotEmpty) {
      await pressTv(tester, remoteOk);
      await settleTv(tester);
    }
    expect(_path(router), '/search');
    expect(find.text('Show all movies'), findsNothing);
    // The remote stays where it was, on the title that took the tile's place.
    expect(tvFocusLabel(), 'tv-title-11');
    expect(_described(tester), 'Film 11');
    await pressTv(tester, remoteDown);
    expect(_described(tester), 'Film 12');
    await finishTv(tester);
  });

  testWidgets('Show all is left out when everything fits', (tester) async {
    await pumpTvApp(tester, path: _search, answer: _finds(movies: 12, shows: 12));
    expect(find.textContaining('Show all'), findsNothing);
    await pressTv(tester, remoteDown, 4);
    expect(tvFocusLabel(), 'tv-title-18');
    expect(find.textContaining('Show all'), findsNothing);
    await finishTv(tester);
  });

  testWidgets('Back further down returns to the first title, Back again goes Home', (tester) async {
    final router = await pumpTvApp(tester, path: _search, answer: _finds(movies: 30, shows: 30));
    await pressTv(tester, remoteDown, 4);
    expect(_described(tester), 'Show 6');
    await backTv(tester);
    expect(tvFocusLabel(), 'tv-title-0');
    expect(_path(router), '/search');
    await backTv(tester);
    expect(_path(router), '/home');
    await finishTv(tester);
  });

  testWidgets('from another page, the rail and Back go Home, not to the search before it', (tester) async {
    final router = await pumpTvApp(tester, path: _search, answer: _finds(movies: 5));
    Future<void> rail(String name) async {
      await pressTv(tester, remoteLeft, 2);
      while (tvFocusLabel() != 'tv-rail-$name') {
        await pressTv(tester, name == 'home' ? remoteUp : remoteDown);
      }
      await pressTv(tester, remoteOk);
      await settleTv(tester);
    }

    await rail('movies');
    expect(_path(router), '/movies');
    await rail('home');
    expect(_path(router), '/home');

    router.go(_search);
    await settleTv(tester);
    router.go('/movies');
    await settleTv(tester);
    await backTv(tester);
    expect(_path(router), '/home');
    await finishTv(tester);
  });

  testWidgets('OK opens a title; Back returns to it', (tester) async {
    await pumpTvApp(tester, path: _search, answer: _finds(movies: 5));
    await pressTv(tester, remoteDown);
    await pressTv(tester, remoteRight, 2);
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(find.byType(TvMovieScreen), findsOneWidget);
    await backTv(tester);
    expect(tvFocusLabel(), 'tv-title-2');
    await finishTv(tester);
  });

  group('while typing', () {
    late FakeSearchBackend backend;
    Future<GoRouter> open(WidgetTester tester, {int movies = 0, BrowseAnswer? answer}) {
      backend = FakeSearchBackend(
        device: (_) => foundHits(movies: [for (var i = 0; i < movies; i++) foundTitle('Found $i', tmdbId: i + 1)]),
        opened: (id) async => tvMovie(id - 1, prefix: 'Found'),
      );
      return pumpTvApp(tester, path: '/search', answer: answer, extra: _searchWith(backend));
    }

    Future<void> type(WidgetTester tester) async {
      expect(tvFocusLabel(), 'tv-search-box');
      await pressTv(tester, remoteOk);
      expect(find.byType(TvKeyboard), findsOneWidget);
      await pressTv(tester, remoteOk); // "q"
      await settleTv(tester);
    }

    testWidgets('the first posters show above the keyboard', (tester) async {
      await open(tester, movies: 6);
      await type(tester);
      expect(backend.deviceAsked, [('q', 6)]);
      final keyboard = tester.getRect(find.byType(TvKeyboard));
      final poster = tester.getRect(find.byWidgetPredicate((w) => w is TvPosterArt && w.title == 'Found 0'));
      expect(keyboard.top - poster.top, greaterThan(poster.height * 0.7));
      expect(poster.top, greaterThan(tester.getRect(find.text('Movies')).bottom - 1));
      expect(find.byType(TvTitleBlock), findsNothing);
      // The keyboard closes: the details are back.
      await backTv(tester);
      expect(find.byType(TvKeyboard), findsNothing);
      expect(tvFocusLabel(), 'tv-search-box');
      expect(_described(tester), 'Found 0');
      // The internet has not been asked: that is the last tile, or Search.
      expect(backend.onlineAsked, isEmpty);
      await finishTv(tester);
    });

    testWidgets('a title found here opens; Back returns to it and the letters', (tester) async {
      await open(tester, movies: 6);
      await type(tester);
      await backTv(tester);
      await pressTv(tester, remoteDown);
      await pressTv(tester, remoteRight);
      expect(_described(tester), 'Found 1');
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(find.byType(TvMovieScreen), findsOneWidget);
      await backTv(tester);
      expect(_described(tester), 'Found 1');
      expect(find.text('q'), findsOneWidget);
      await finishTv(tester);
    });

    testWidgets('a title that is still looked up does not open once the remote went elsewhere', (tester) async {
      final router = await open(tester, movies: 6);
      final answer = Completer<Object>();
      backend.opened = (_) => answer.future;
      await type(tester);
      await backTv(tester);
      await pressTv(tester, remoteDown);
      await pressTv(tester, remoteOk);
      router.go('/movies');
      await settleTv(tester);
      answer.complete(tvMovie(0, prefix: 'Found'));
      await settleTv(tester);
      expect(find.byType(TvMovieScreen), findsNothing);
      expect(_path(router), '/movies');
      await finishTv(tester);
    });

    testWidgets('nor do its actions, for OK held', (tester) async {
      final router = await open(tester, movies: 6);
      final answer = Completer<Object>();
      backend.opened = (_) => answer.future;
      await type(tester);
      await backTv(tester);
      await pressTv(tester, remoteDown);
      await tester.sendKeyDownEvent(remoteOk);
      await tester.pump(const Duration(milliseconds: 600));
      await tester.sendKeyUpEvent(remoteOk);
      await settleTv(tester);
      router.go('/movies');
      await settleTv(tester);
      answer.complete(tvMovie(0, prefix: 'Found'));
      await settleTv(tester);
      expect(find.text('Add to Favorites'), findsNothing);
      await finishTv(tester);
    });

    testWidgets('the last tile asks the internet', (tester) async {
      final router = await open(tester, movies: 2, answer: _finds(movies: 3));
      await type(tester);
      await backTv(tester);
      await pressTv(tester, remoteDown, 2);
      expect(_described(tester), 'Search for “q”');
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(router.routerDelegate.currentConfiguration.uri.toString(), '/search?q=q');
      await pressTv(tester, remoteDown);
      expect(_described(tester), 'Film 0');
      await finishTv(tester);
    });

    testWidgets('nothing on this device: the internet is asked, and the way to search stays', (tester) async {
      await open(tester);
      await type(tester);
      expect(backend.onlineAsked, ['q']);
      final keyboard = tester.getRect(find.byType(TvKeyboard));
      expect(tester.getRect(find.text('Search for “q”')).top, lessThan(keyboard.top));
      await finishTv(tester);
    });
  });

  group('before typing', () {
    testWidgets('themes are tiles; with both pages, one asks which', (tester) async {
      BrowseQuery? last;
      final router = await pumpTvApp(
        tester,
        path: '/search',
        answer: (q) {
          last = q;
          return browsePage(tvMovies(5));
        },
        extra: _searchWith(FakeSearchBackend()),
      );
      expect(tvFocusLabel(), 'tv-search-box');
      expect(find.text('Popular themes'), findsOneWidget);
      expect(find.text('Trending'), findsNothing, reason: 'Home has no trending titles here');
      await pressTv(tester, remoteDown);
      expect(_described(tester), 'Time travel');
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(_path(router), '/search');
      expect(find.text('Movies'), findsWidgets);
      // Series is the second choice.
      await pressTv(tester, remoteDown);
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(_path(router), '/shows');
      expect((last?.kind, last?.theme), (BrowseKind.shows, 'time-travel'));
      expect(find.textContaining('Time travel'), findsOneWidget);
      await finishTv(tester);
    });
  });

  testWidgets('the results start with the theme that was typed, also without a title', (tester) async {
    for (final movies in [5, 0]) {
      final router = await pumpTvApp(
        tester,
        path: '/search?q=time+travel',
        answer: _finds(movies: movies),
        extra: _searchWith(FakeSearchBackend()),
      );
      expect(_described(tester), 'Time travel', reason: '$movies movies');
      expect(find.text('Themes'), findsOneWidget);
      await pressTv(tester, remoteDown);
      expect(_described(tester), 'Time travel');
      if (movies > 0) {
        await pressTv(tester, remoteDown);
        expect(_described(tester), 'Film 0');
        await pressTv(tester, remoteUp);
      }
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      // Movies or Series? Series is the second choice.
      await pressTv(tester, remoteDown);
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(_path(router), '/shows');
      await finishTv(tester);
    }
  });

  testWidgets('without the internet: what this device knows, and a way to try again', (tester) async {
    await pumpTvApp(
      tester,
      path: _search,
      answer: (q) => throw Exception('offline'),
      extra: _searchWith(
        FakeSearchBackend(device: (_) => foundHits(movies: [foundTitle('Known', imdbId: 'tt9000201', tmdbId: 1)])),
      ),
    );
    expect(_described(tester), 'Known');
    expect(find.textContaining('may be missing'), findsOneWidget);
    await pressTv(tester, remoteDown);
    expect(_described(tester), 'Known');
    await pressTv(tester, remoteRight);
    expect(_described(tester), 'Retry');
    await finishTv(tester);
  });

  testWidgets('results that failed to load can be tried again', (tester) async {
    var fail = true;
    await pumpTvApp(
      tester,
      path: _search,
      answer: (q) => fail ? throw Exception('offline') : _finds(movies: 5)(q),
    );
    expect(find.text('Retry'), findsOneWidget);
    expect(find.text('Nothing found'), findsNothing);
    await pressTv(tester, remoteDown);
    expect(tvFocusLabel(), 'tv-retry');
    fail = false;
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(find.text('Retry'), findsNothing);
    expect(_described(tester), 'Film 0');
    await finishTv(tester);
  });

  testWidgets('when only the series fail, the movies stay and the series can be tried again', (tester) async {
    var fail = true;
    await pumpTvApp(
      tester,
      path: _search,
      answer: (q) => fail && q.kind == BrowseKind.shows ? throw Exception('offline') : _finds(movies: 5, shows: 5)(q),
    );
    expect(find.text('Series'), findsOneWidget);
    await pressTv(tester, remoteDown, 2);
    expect(_described(tester), 'Retry');
    fail = false;
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(find.text('Retry'), findsNothing);
    expect(find.text('Series'), findsOneWidget);
    expect(tvFocusLabel(), startsWith('tv-title-'));
    await finishTv(tester);
  });

  testWidgets('movies that arrive after the series do not move the focus to another title', (tester) async {
    final late = Completer<BrowsePage>();
    await pumpTvApp(
      tester,
      path: _search,
      answer: (q) => q.kind == BrowseKind.movies ? late.future : browsePage(_shows(5)),
    );
    await pressTv(tester, remoteDown);
    await pressTv(tester, remoteRight);
    expect(_described(tester), 'Show 1');
    late.complete(browsePage(tvMovies(8)));
    await settleTv(tester);
    expect(_described(tester), 'Show 1');
    expect(tvFocusLabel(), 'tv-title-9');
    await finishTv(tester);
  });

  testWidgets('movies that arrive after the series come first while the remote is on the field', (tester) async {
    final late = Completer<BrowsePage>();
    await pumpTvApp(
      tester,
      path: _search,
      answer: (q) => q.kind == BrowseKind.movies ? late.future : browsePage(_shows(20)),
    );
    expect(_described(tester), 'Show 0');
    late.complete(browsePage(tvMovies(20)));
    await settleTv(tester);
    expect(_described(tester), 'Film 0');
    expect(find.text('Movies'), findsOneWidget);
    await pressTv(tester, remoteDown);
    expect(tvFocusLabel(), 'tv-title-0');
    await finishTv(tester);
  });

  testWidgets('nothing is claimed missing while one half still loads', (tester) async {
    final late = Completer<BrowsePage>();
    await pumpTvApp(
      tester,
      path: _search,
      answer: (q) => q.kind == BrowseKind.movies ? late.future : browsePage(const []),
    );
    expect(find.text('Nothing found'), findsNothing);
    late.complete(browsePage(const []));
    await settleTv(tester);
    expect(find.text('Nothing found'), findsOneWidget);
    expect(tvFocusLabel(), 'tv-search-box');
    await finishTv(tester);
  });

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('texts fit (${locale.languageCode})', (tester) async {
      await pumpTvApp(tester, path: _search, locale: locale, answer: _finds(movies: 30, shows: 30));
      await pressTv(tester, remoteDown, 4);
      await pressTv(tester, remoteRight, 5);
      expect(tvFocusLabel(), 'tv-title-23');
      expect(tester.takeException(), isNull);
      await finishTv(tester);
    });
  }
}
