import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart';
import 'package:phoenix/ui/tv/tv_keyboard.dart';
import 'package:phoenix/ui/tv/tv_movie_screen.dart';
import 'package:phoenix/ui/tv/tv_theme.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart';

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

const _search = '/home/search?q=open';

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

  testWidgets('two rows each; the rest is behind Show all, which opens the tab with the search', (tester) async {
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
    if (_path(router) != '/movies') {
      await pressTv(tester, remoteOk);
      await settleTv(tester);
    }
    expect(_path(router), '/movies');
    expect(find.text('Search: "open"'), findsOneWidget);
    expect(tvFocusLabel(), 'tv-title-0');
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
    expect(_path(router), '/home/search');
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
    Future<void> type(WidgetTester tester) async {
      expect(tvFocusLabel(), 'tv-search-box');
      await pressTv(tester, remoteOk);
      expect(find.byType(TvKeyboard), findsOneWidget);
      await pressTv(tester, remoteOk); // "q"
      await settleTv(tester);
    }

    testWidgets('the first posters show above the keyboard', (tester) async {
      await pumpTvApp(tester, path: '/home/search', answer: _finds(movies: 20, shows: 20));
      await type(tester);
      final keyboard = tester.getRect(find.byType(TvKeyboard));
      final poster = tester.getRect(find.byWidgetPredicate((w) => w is TvPosterArt && w.title == 'Film 0'));
      expect(keyboard.top - poster.top, greaterThan(poster.height * 0.7));
      expect(poster.top, greaterThan(tester.getRect(find.text('Movies')).bottom - 1));
      expect(find.byType(TvTitleBlock), findsNothing);
      // The keyboard closes: the details are back.
      await backTv(tester);
      expect(find.byType(TvKeyboard), findsNothing);
      expect(tvFocusLabel(), 'tv-search-box');
      expect(_described(tester), 'Film 0');
      await finishTv(tester);
    });

    testWidgets('nothing found shows above the keyboard too', (tester) async {
      await pumpTvApp(tester, path: '/home/search', answer: _finds());
      await type(tester);
      final keyboard = tester.getRect(find.byType(TvKeyboard));
      expect(
        tester.getRect(find.text('Check the spelling or try the original title.')).bottom,
        lessThan(keyboard.top),
      );
      await finishTv(tester);
    });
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
