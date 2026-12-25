import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/title_details.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart';
import 'package:phoenix/ui/tv/tv_movie_screen.dart';
import 'package:phoenix/ui/tv/tv_theme.dart';

import 'support/tv_app.dart';

/// A title as the library stores it: no synopsis, runtime or genres.
LibraryEntry _saved(String title, {bool movie = true, int added = 0, int? year, double? rating}) =>
    LibraryEntry.fromStored(
      StoredMediaItem(
        imdbId: 'tt-$title',
        isMovie: movie,
        title: title,
        year: year,
        numSeasons: movie ? 0 : 3,
        rating: rating,
        addedAt: added,
      ),
    );

/// [n] movies, `Film 0` added last (so it comes first).
List<LibraryEntry> _films(int n) => [
  for (var i = 0; i < n; i++) LibraryEntry.movie(tvMovie(i)).addedAt(1000 - i),
];

LibraryNotifier _library(WidgetTester tester) =>
    ProviderScope.containerOf(tester.element(find.byType(MaterialApp))).read(libraryProvider.notifier);

Future<void> _holdOk(WidgetTester tester) async {
  await tester.sendKeyDownEvent(remoteOk);
  await tester.pump(const Duration(milliseconds: 600));
  await tester.sendKeyUpEvent(remoteOk);
  await settleTv(tester);
}

/// Holds OK on the focused favorite and picks Remove from Favorites.
Future<void> _removeFocused(WidgetTester tester) async {
  await _holdOk(tester);
  await pressTv(tester, remoteDown); // Details, Remove from Favorites
  await pressTv(tester, remoteOk);
  await settleTv(tester);
}

void main() {
  for (final (path, name) in [('/favorites', 'Favorites'), ('/watched', 'Watched')]) {
    testWidgets('$name opens on the title added last', (tester) async {
      final titles = [_saved('Older', added: 1), _saved('Newest', added: 9, year: 2019), _saved('Show', movie: false)];
      await pumpTvApp(
        tester,
        path: path,
        library: path == '/favorites' ? libraryOf(favorites: titles) : libraryOf(watched: titles),
      );
      expect(find.byType(DesktopLibraryScreen), findsNothing);
      expect(tvFocusLabel(), 'tv-title-0');
      expect(find.text(name), findsOneWidget);
      expect(find.text('All (3) · Recently added'), findsOneWidget);
      expect(tester.widget<TvTitleBlock>(find.byType(TvTitleBlock)).title, 'Newest');
      expect(find.text('2019'), findsOneWidget);
      await finishTv(tester);
    });
  }

  testWidgets('the details of a saved title are looked up once the focus rests on it', (tester) async {
    final asked = <TitleKey>[];
    await pumpTvApp(
      tester,
      path: '/favorites',
      library: libraryOf(favorites: [for (var i = 0; i < 40; i++) _saved('Saved $i', added: 100 - i)]),
      details: (key) async {
        asked.add(key);
        final i = int.parse(key.id.split(' ').last);
        return tvMovie(i, prefix: 'Saved');
      },
    );
    expect(asked, [(id: 'tt-Saved 0', isMovie: true)]);
    expect(find.text('Synopsis of Saved 0.'), findsOneWidget);
    expect(find.text('90 min'), findsOneWidget);
    asked.clear();
    // Moving on quickly asks for nothing on the way.
    for (var i = 0; i < 4; i++) {
      await tester.sendKeyEvent(remoteDown);
      await tester.pump(const Duration(milliseconds: 60));
    }
    await settleTv(tester);
    expect(asked, [(id: 'tt-Saved 24', isMovie: true)]);
    expect(find.text('Synopsis of Saved 24.'), findsOneWidget);
    await finishTv(tester);
  });

  testWidgets('a title renamed since it was saved keeps its saved name, by which the list is sorted', (tester) async {
    await pumpTvApp(
      tester,
      path: '/watched',
      library: libraryOf(watched: [_saved('Working Title')]),
      details: (key) async => tvMovie(3, prefix: 'Released'),
    );
    expect(find.text('Synopsis of Released 3.'), findsOneWidget);
    expect(tester.widget<TvTitleBlock>(find.byType(TvTitleBlock)).title, 'Working Title');
    await finishTv(tester);
  });

  testWidgets('a saved title keeps its own facts when nothing more can be loaded', (tester) async {
    await pumpTvApp(
      tester,
      path: '/watched',
      library: libraryOf(watched: [_saved('Show', movie: false, year: 2015, rating: 8.2)]),
    );
    expect(find.text('2015'), findsOneWidget);
    expect(find.text('3 seasons'), findsOneWidget);
    expect(find.text('★ 8.2'), findsOneWidget);
    expect(tester.takeException(), isNull);
    await finishTv(tester);
  });

  testWidgets('Filters shows only movies or series and sorts; Reset undoes it', (tester) async {
    await pumpTvApp(
      tester,
      path: '/favorites',
      library: libraryOf(
        favorites: [
          _saved('Beta', added: 3),
          _saved('Alpha', added: 2),
          _saved('Gamma', movie: false, added: 1),
        ],
      ),
    );
    String first() => tester.widget<TvTitleBlock>(find.byType(TvTitleBlock)).title;
    expect(first(), 'Beta');
    await pressTv(tester, remoteUp);
    expect(tvFocusLabel(), 'tv-filters');
    await pressTv(tester, remoteOk);
    for (final row in ['Type', 'Sort by', 'Reset']) {
      expect(find.text(row), findsOneWidget, reason: row);
    }
    await pressTv(tester, remoteOk); // Type
    expect(find.text('Movies (2)'), findsOneWidget);
    await pressTv(tester, remoteDown, 2); // All, Movies, Series
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    await backTv(tester);
    expect(find.text('Series (1) · Recently added'), findsOneWidget);
    expect(first(), 'Gamma');
    expect(tvFocusLabel(), 'tv-filters');

    await pressTv(tester, remoteOk);
    await pressTv(tester, remoteDown, 2); // Type, Sort by, Reset
    await pressTv(tester, remoteOk);
    await pressTv(tester, remoteUp); // Sort by
    await pressTv(tester, remoteOk);
    await pressTv(tester, remoteDown); // Recently added, Title A–Z
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    await backTv(tester);
    expect(find.text('All (3) · Title A–Z'), findsOneWidget);
    expect(first(), 'Alpha');
    await finishTv(tester);
  });

  testWidgets('a type with no titles says so and keeps Filters in reach', (tester) async {
    await pumpTvApp(tester, path: '/favorites', library: libraryOf(favorites: _films(3)));
    await pressTv(tester, remoteUp);
    await pressTv(tester, remoteOk);
    await pressTv(tester, remoteOk);
    await pressTv(tester, remoteDown, 2);
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    await backTv(tester);
    expect(find.text('No series in Favorites yet.'), findsOneWidget);
    expect(tvFocusLabel(), 'tv-filters');
    await finishTv(tester);
  });

  group('a title taken out of the list', () {
    testWidgets('gives the focus to the next one', (tester) async {
      await pumpTvApp(tester, path: '/favorites', library: libraryOf(favorites: _films(20)));
      await pressTv(tester, remoteRight, 2);
      await _removeFocused(tester);
      expect(find.text('All (19) · Recently added'), findsOneWidget);
      expect(tvFocusLabel(), 'tv-title-2');
      expect(find.text('Synopsis of Film 3.'), findsOneWidget);
      await finishTv(tester);
    });

    testWidgets('gives it to the new last one when it was the last', (tester) async {
      await pumpTvApp(tester, path: '/favorites', library: libraryOf(favorites: _films(13)));
      await pressTv(tester, remoteDown, 2);
      expect(tvFocusLabel(), 'tv-title-12');
      await _removeFocused(tester);
      expect(tvFocusLabel(), 'tv-title-11');
      expect(find.text('Synopsis of Film 11.'), findsOneWidget);
      // The remote goes on from there.
      await pressTv(tester, remoteUp);
      expect(tvFocusLabel(), 'tv-title-5');
      await finishTv(tester);
    });

    testWidgets('leaves Browse movies when it was the only one', (tester) async {
      final router = await pumpTvApp(tester, path: '/favorites', library: libraryOf(favorites: _films(1)));
      await _removeFocused(tester);
      expect(find.text('No favorites yet'), findsOneWidget);
      expect(find.text('Filters'), findsNothing);
      expect(tvFocusLabel(), 'tv-browse-movies');
      await backTv(tester);
      expect(router.routerDelegate.currentConfiguration.uri.path, '/home');
      await finishTv(tester);
    });

    testWidgets('on its own page: Back finds a title to stand on', (tester) async {
      await pumpTvApp(tester, path: '/favorites', library: libraryOf(favorites: _films(13)));
      await pressTv(tester, remoteDown, 2);
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(find.byType(TvMovieScreen), findsOneWidget);
      _library(tester).toggleFavorite(LibraryEntry.movie(tvMovie(12)));
      await settleTv(tester);
      expect(find.byType(TvMovieScreen), findsOneWidget);
      await backTv(tester);
      expect(tvFocusLabel(), 'tv-title-11');
      await finishTv(tester);
    });
  });

  testWidgets('a title added elsewhere does not move the focus to another title', (tester) async {
    await pumpTvApp(tester, path: '/favorites', library: libraryOf(favorites: _films(20)));
    await pressTv(tester, remoteDown);
    expect(find.text('Synopsis of Film 6.'), findsOneWidget);
    _library(tester).toggleFavorite(LibraryEntry.movie(tvMovie(0, prefix: 'Synced')).addedAt(5000));
    await settleTv(tester);
    expect(find.text('All (21) · Recently added'), findsOneWidget);
    expect(find.text('Synopsis of Film 6.'), findsOneWidget);
    expect(tvFocusLabel(), 'tv-title-7');
    await finishTv(tester);
  });

  testWidgets('an empty library leads to Movies, with a title in focus there', (tester) async {
    final router = await pumpTvApp(tester);
    expect(tvFocusLabel(), 'tv-title-0');
    router.go('/watched');
    await settleTv(tester);
    expect(find.text('No watched titles yet'), findsOneWidget);
    expect(tvFocusLabel(), 'tv-browse-movies');
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(router.routerDelegate.currentConfiguration.uri.path, '/movies');
    expect(tvFocusLabel(), 'tv-title-0');
    await finishTv(tester);
  });

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('texts fit (${locale.languageCode})', (tester) async {
      final router = await pumpTvApp(
        tester,
        path: '/favorites',
        locale: locale,
        library: libraryOf(favorites: _films(1200)),
      );
      expect(tester.takeException(), isNull);
      await pressTv(tester, remoteUp);
      await pressTv(tester, remoteOk);
      await pressTv(tester, remoteOk);
      expect(tester.takeException(), isNull);
      await backTv(tester);
      await backTv(tester);
      router.go('/watched');
      await settleTv(tester);
      expect(tester.takeException(), isNull);
      expect(FocusManager.instance.primaryFocus!.rect.bottom, lessThan(540 - TvMetrics.safeBottom));
      await finishTv(tester);
    });
  }
}
