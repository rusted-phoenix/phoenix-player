import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/recommendations/application/recommendation_editor.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/theme/phoenix_poster_marks.dart';
import 'package:phoenix/ui/tv/tv_browse_screen.dart';
import 'package:phoenix/ui/tv/tv_movie_screen.dart';
import 'package:phoenix/ui/tv/tv_theme.dart';

import 'support/tv_app.dart';

void main() {
  testWidgets('Movies opens on the first title and describes it', (tester) async {
    await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(20)));
    expect(find.byType(TvBrowseScreen), findsOneWidget);
    expect(tvFocusLabel(), 'tv-title-0');
    expect(find.text('Film 0'), findsWidgets);
    expect(find.text('Synopsis of Film 0.'), findsOneWidget);
    expect(find.text('2000'), findsOneWidget);
    expect(find.text('90 min'), findsOneWidget);
    expect(find.text('Animation, Fantasy'), findsOneWidget);
    expect(find.text('★ 7.5'), findsOneWidget);
    // What the list shows.
    expect(find.text('Movies'), findsOneWidget);
    expect(find.text('Popular'), findsOneWidget);
    await finishTv(tester);
  });

  testWidgets('the first title gets the focus when the list arrives late', (tester) async {
    final list = Completer<BrowsePage>();
    await pumpTvApp(tester, answer: (_) => list.future);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);
    list.complete(browsePage(tvMovies(20)));
    await settleTv(tester);
    expect(tvFocusLabel(), 'tv-title-0');
    await finishTv(tester);
  });

  group('opened from the side rail', () {
    Future<void> openMovies(WidgetTester tester) async {
      await pressTv(tester, remoteLeft);
      await pressTv(tester, remoteDown);
      expect(tvFocusLabel(), 'tv-rail-movies');
      await pressTv(tester, remoteOk);
      await settleTv(tester);
    }

    testWidgets('a list that is there gets the focus on its first title', (tester) async {
      await pumpTvApp(tester, path: '/home', answer: (_) => browsePage(tvMovies(20)));
      await openMovies(tester);
      expect(tvFocusLabel(), 'tv-title-0');
      await finishTv(tester);
    });

    testWidgets('a list that takes a while too', (tester) async {
      final list = Completer<BrowsePage>();
      await pumpTvApp(tester, path: '/home', answer: (_) => list.future);
      await openMovies(tester);
      // Something to press while it loads.
      expect(tvFocusLabel(), 'tv-filters');
      list.complete(browsePage(tvMovies(20)));
      await settleTv(tester);
      expect(tvFocusLabel(), 'tv-title-0');
      await finishTv(tester);
    });

    testWidgets('a list that fails after a while gets the focus on Retry', (tester) async {
      final list = Completer<BrowsePage>();
      await pumpTvApp(tester, path: '/home', answer: (_) => list.future);
      await openMovies(tester);
      list.completeError(Exception('offline'));
      await settleTv(tester);
      expect(tvFocusLabel(), 'tv-retry');
      await finishTv(tester);
    });

    testWidgets('filters opened while loading keep the focus when the list arrives', (tester) async {
      final list = Completer<BrowsePage>();
      await pumpTvApp(tester, path: '/home', answer: (_) => list.future);
      await openMovies(tester);
      await pressTv(tester, remoteOk);
      expect(find.text('Sort by'), findsOneWidget);
      list.complete(browsePage(tvMovies(20)));
      await settleTv(tester);
      await backTv(tester);
      expect(tvFocusLabel(), 'tv-filters');
      await finishTv(tester);
    });

    testWidgets('coming back to Movies returns to the title left there', (tester) async {
      await pumpTvApp(tester, path: '/home', answer: (_) => browsePage(tvMovies(60)));
      await openMovies(tester);
      await pressTv(tester, remoteDown, 3);
      await pressTv(tester, remoteLeft);
      await pressTv(tester, remoteDown); // Series
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(tvFocusLabel(), 'tv-title-0');
      await pressTv(tester, remoteLeft);
      await pressTv(tester, remoteUp); // Movies
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(tvFocusLabel(), 'tv-title-18');
      expect(find.text('Synopsis of Film 18.'), findsOneWidget);
      await finishTv(tester);
    });
  });

  testWidgets('a series shows its seasons and synopsis', (tester) async {
    await pumpTvApp(
      tester,
      path: '/shows',
      answer: (_) => browsePage(const [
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
    await finishTv(tester);
  });

  testWidgets('six titles a row; the remote moves along rows and keeps its column', (tester) async {
    await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(15)));
    await pressTv(tester, remoteRight, 5);
    expect(tvFocusLabel(), 'tv-title-5');
    // The end of a row is the end: no jump to the next one.
    await pressTv(tester, remoteRight);
    expect(tvFocusLabel(), 'tv-title-5');
    await pressTv(tester, remoteDown);
    expect(tvFocusLabel(), 'tv-title-11');
    expect(find.text('Synopsis of Film 11.'), findsOneWidget);
    // The last row is shorter: its last title.
    await pressTv(tester, remoteDown);
    expect(tvFocusLabel(), 'tv-title-14');
    await pressTv(tester, remoteDown);
    expect(tvFocusLabel(), 'tv-title-14');
    await pressTv(tester, remoteLeft);
    expect(tvFocusLabel(), 'tv-title-13');
    await pressTv(tester, remoteUp);
    expect(tvFocusLabel(), 'tv-title-7');
    await finishTv(tester);
  });

  testWidgets('the focused title is always whole and inside the safe area', (tester) async {
    await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(60)));
    final page = find.byType(TvBrowseScreen);
    Rect focused() => FocusManager.instance.primaryFocus!.rect;
    final top = focused().top;
    expect(focused().right, lessThan(960));
    for (var row = 1; row < 9; row++) {
      await pressTv(tester, remoteDown);
      expect(tvFocusLabel(), 'tv-title-${row * 6}');
      expect(focused().top, moreOrLessEquals(top, epsilon: 1), reason: 'row $row');
      expect(focused().bottom, lessThanOrEqualTo(540 - TvMetrics.safeBottom), reason: 'row $row');
    }
    await pressTv(tester, remoteRight, 5);
    expect(focused().right, lessThanOrEqualTo(960 - TvMetrics.safeRight + 1));
    // The next row peeks in, so the list is seen to go on.
    await pressTv(tester, remoteUp);
    final next = tester.getRect(find.descendant(of: page, matching: find.bySemanticsLabel('Film 48')));
    expect(next.top, lessThan(540 - TvMetrics.safeBottom));
    await finishTv(tester);
  });

  testWidgets('a held Down key never loses the focus', (tester) async {
    await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(300)));
    await tester.sendKeyDownEvent(remoteDown);
    for (var i = 0; i < 30; i++) {
      await tester.pump(const Duration(milliseconds: 33));
      await tester.sendKeyRepeatEvent(remoteDown);
    }
    await tester.sendKeyUpEvent(remoteDown);
    await settleTv(tester);
    expect(tvFocusLabel(), 'tv-title-${31 * 6}');
    expect(find.text('Synopsis of Film ${31 * 6}.'), findsOneWidget);
    await finishTv(tester);
  });

  testWidgets('Left in the first column opens the rail, Right comes back to the title', (tester) async {
    await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(20)));
    await pressTv(tester, remoteDown);
    await pressTv(tester, remoteLeft);
    expect(tvFocusLabel(), 'tv-rail-movies');
    await pressTv(tester, remoteRight);
    expect(tvFocusLabel(), 'tv-title-6');
    await finishTv(tester);
  });

  testWidgets('Up from the first row reaches Filters, Down returns to the title', (tester) async {
    await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(20)));
    await pressTv(tester, remoteRight, 4);
    await pressTv(tester, remoteUp);
    expect(tvFocusLabel(), 'tv-filters');
    // Nothing beside it: Right stays, it does not dive into the grid.
    await pressTv(tester, remoteRight);
    expect(tvFocusLabel(), 'tv-filters');
    await pressTv(tester, remoteDown);
    expect(tvFocusLabel(), 'tv-title-4');
    await finishTv(tester);
  });

  testWidgets('Back further down returns to the first title, Back again goes Home', (tester) async {
    final router = await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(120)));
    await pressTv(tester, remoteDown, 12);
    await pressTv(tester, remoteRight);
    expect(tvFocusLabel(), 'tv-title-73');
    await backTv(tester);
    expect(tvFocusLabel(), 'tv-title-0');
    expect(router.routerDelegate.currentConfiguration.uri.path, '/movies');
    await backTv(tester);
    expect(router.routerDelegate.currentConfiguration.uri.path, '/home');
    await finishTv(tester);
  });

  testWidgets('Back closes the open rail before anything else', (tester) async {
    final router = await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(60)));
    await pressTv(tester, remoteDown, 4);
    await pressTv(tester, remoteLeft);
    expect(tvFocusLabel(), 'tv-rail-movies');
    await backTv(tester);
    expect(tvFocusLabel(), 'tv-title-24');
    expect(router.routerDelegate.currentConfiguration.uri.path, '/movies');
    await finishTv(tester);
  });

  testWidgets('OK opens the title; Back returns to it', (tester) async {
    await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(60)));
    await pressTv(tester, remoteDown, 3);
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(find.byType(TvMovieScreen), findsOneWidget);
    await backTv(tester);
    expect(find.byType(TvMovieScreen), findsNothing);
    expect(tvFocusLabel(), 'tv-title-18');
    await finishTv(tester);
  });

  testWidgets('holding OK opens the quick actions; Back closes them and stays there', (tester) async {
    await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(60)));
    await pressTv(tester, remoteDown, 3);
    await tester.sendKeyDownEvent(remoteOk);
    await tester.pump(const Duration(milliseconds: 600));
    await tester.sendKeyUpEvent(remoteOk);
    await settleTv(tester);
    expect(find.text('Add to Favorites'), findsOneWidget);
    await backTv(tester);
    expect(find.text('Add to Favorites'), findsNothing);
    expect(tvFocusLabel(), 'tv-title-18');
    await finishTv(tester);
  });

  testWidgets('watched titles carry the watched mark', (tester) async {
    await pumpTvApp(tester, answer: (_) => browsePage(tvMovies(6)), library: libraryOf(watched: [LibraryEntry.movie(tvMovie(2))]));
    expect(find.byType(PosterWatchedBadge), findsOneWidget);
    await finishTv(tester);
  });

  testWidgets('more titles load before the end is reached', (tester) async {
    await pumpTvApp(
      tester,
      answer: (_) => browsePage(tvMovies(20), next: 2),
      more: (current) => browsePage(
        [...current.items, ...tvMovies(20, from: current.items.length)],
        next: current.items.length < 100 ? current.nextPage! + 1 : null,
      ),
    );
    await pressTv(tester, remoteDown, 12);
    expect(tvFocusLabel(), 'tv-title-72');
    await finishTv(tester);
  });

  group('filters', () {
    testWidgets('a genre picked in the panel changes the list behind it', (tester) async {
      final asked = <BrowseQuery>[];
      await pumpTvApp(
        tester,
        answer: (q) {
          asked.add(q);
          return browsePage(tvMovies(40, prefix: q.genre ?? 'Film'));
        },
      );
      await pressTv(tester, remoteUp);
      await pressTv(tester, remoteOk);
      for (final row in ['Sort by', 'Genre', 'Year', 'Studio', 'Reset']) {
        expect(find.text(row), findsOneWidget, reason: row);
      }
      await pressTv(tester, remoteDown); // Genre
      await pressTv(tester, remoteOk);
      await pressTv(tester, remoteDown, 2); // All, Drama, Horror
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(asked.last.genre, 'Horror');
      // The panel stays open for the next filter; Back closes it.
      expect(find.text('Sort by'), findsOneWidget);
      await backTv(tester);
      expect(find.text('Sort by'), findsNothing);
      expect(tvFocusLabel(), 'tv-filters');
      expect(find.text('Horror · Popular'), findsOneWidget);
      await pressTv(tester, remoteDown);
      expect(tvFocusLabel(), 'tv-title-0');
      expect(find.text('Synopsis of Horror 0.'), findsOneWidget);
      await finishTv(tester);
    });

    testWidgets('All undoes one filter, Reset undoes them all', (tester) async {
      await pumpTvApp(tester, answer: (q) => browsePage(tvMovies(40)));
      final container = ProviderScope.containerOf(tester.element(find.byType(TvBrowseScreen)));
      container.read(browseFilterProvider(BrowseKind.movies).notifier)
        ..setGenre('Drama')
        ..setYear('1980s')
        ..setStudio('marvel');
      await settleTv(tester);
      expect(find.text('Marvel · Drama · Popular · 1980s'), findsOneWidget);
      if (tvFocusLabel() != 'tv-filters') await pressTv(tester, remoteUp);
      await pressTv(tester, remoteOk);
      await pressTv(tester, remoteDown); // Genre
      await pressTv(tester, remoteOk);
      await pressTv(tester, remoteUp); // from Drama to All
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(container.read(browseFilterProvider(BrowseKind.movies)).genre, isNull);
      await pressTv(tester, remoteDown, 3); // Year, Studio, Reset
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      await backTv(tester);
      expect(find.text('Popular'), findsOneWidget);
      expect(tvFocusLabel(), 'tv-filters');
      await finishTv(tester);
    });

    testWidgets('Legacy: Newest takes a year instead of a genre, and there are no studios', (tester) async {
      final asked = <BrowseQuery>[];
      await pumpTvApp(
        tester,
        tmdb: false,
        answer: (q) {
          asked.add(q);
          return browsePage(tvMovies(40));
        },
      );
      expect(find.text('Popular'), findsOneWidget);
      await pressTv(tester, remoteUp);
      await pressTv(tester, remoteOk);
      expect(find.text('Genre'), findsOneWidget);
      expect(find.text('Year'), findsNothing);
      expect(find.text('Studio'), findsNothing);
      await pressTv(tester, remoteOk); // Sort by
      expect(find.text('Oldest'), findsNothing);
      await pressTv(tester, remoteDown, 2); // Popular, Featured, Newest
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(asked.last.sort, SortBy.newest);
      expect(find.text('Genre'), findsNothing);
      expect(find.text('Year'), findsOneWidget);
      await pressTv(tester, remoteDown); // Year
      await pressTv(tester, remoteOk);
      expect(find.text('All years'), findsNothing);
      await pressTv(tester, remoteDown); // 2026, 2025
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(asked.last.year, '2025');
      await backTv(tester);
      expect(find.text('Newest · 2025'), findsOneWidget);
      await finishTv(tester);
    });

    testWidgets('nothing found: says so and keeps Filters in reach', (tester) async {
      await pumpTvApp(tester, answer: (_) => browsePage(const []));
      expect(find.text('Nothing found'), findsOneWidget);
      expect(tvFocusLabel(), 'tv-filters');
      await pressTv(tester, remoteOk);
      expect(find.text('Sort by'), findsOneWidget);
      await finishTv(tester);
    });

    testWidgets('a list that failed to load can be tried again', (tester) async {
      var fail = true;
      await pumpTvApp(tester, answer: (_) => fail ? throw Exception('offline') : browsePage(tvMovies(20)));
      expect(find.text('Retry'), findsOneWidget);
      expect(tvFocusLabel(), 'tv-retry');
      fail = false;
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(find.text('Retry'), findsNothing);
      expect(tvFocusLabel(), 'tv-title-0');
      await finishTv(tester);
    });

    testWidgets('a theme picked in the search shows and can be removed', (tester) async {
      final router = await pumpTvApp(tester, path: '/home', answer: (q) => browsePage(tvMovies(20, prefix: q.theme == null ? 'Film' : 'Loop')));
      ProviderScope.containerOf(tester.element(find.byType(MaterialApp)))
          .read(browseFilterProvider(BrowseKind.movies).notifier)
          .showOnly(theme: 'time-travel');
      router.go('/movies');
      await settleTv(tester);
      expect(find.text('Synopsis of Loop 0.'), findsOneWidget);
      expect(find.textContaining('Time travel'), findsOneWidget);
      await pressTv(tester, remoteUp);
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(find.text('Remove theme: Time travel'), findsOneWidget);
      await pressTv(tester, remoteDown, 4);
      await pressTv(tester, remoteOk);
      await settleTv(tester);
      expect(find.text('Remove theme: Time travel'), findsNothing);
      // The remote is still in the panel.
      expect(FocusManager.instance.primaryFocus?.context, isNotNull);
      await backTv(tester);
      expect(find.textContaining('Time travel'), findsNothing);
      await pressTv(tester, remoteDown);
      expect(find.text('Synopsis of Film 0.'), findsOneWidget);
      await finishTv(tester);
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
      await pumpTvApp(tester, locale: locale, answer: (_) => browsePage([long, ...tvMovies(20)]));
      final hero = tester.getRect(find.byType(TvTitleBlock));
      expect(hero.bottom, lessThan(FocusManager.instance.primaryFocus!.rect.top));
      await pressTv(tester, remoteUp);
      await pressTv(tester, remoteOk);
      expect(tester.takeException(), isNull);
      await finishTv(tester);
    });
  }

  testWidgets('short series grid resumes pagination after Hide anime toggle during loadMore', (tester) async {
    final gate = Completer<BrowseFetchResult>();
    var hide = false;
    await pumpTvApp(
      tester,
      useRealBrowse: true,
      path: '/shows',
      extra: [
        browseFetchProvider.overrideWithValue((query, page) async {
          if (page == 1) {
            return (
              items: [ShowItem(imdbId: hide ? 'tt2' : 'tt1', title: hide ? 'Show 2' : 'Show 1', synopsis: '', numSeasons: 1)],
              nextPage: 2,
              filteredOut: 0,
              scannedPages: 1,
            );
          }
          if (!hide) return gate.future;
          return (
            items: [const ShowItem(imdbId: 'tt3', title: 'Show 3', synopsis: '', numSeasons: 1)],
            nextPage: null,
            filteredOut: 0,
            scannedPages: 1,
          );
        }),
      ],
    );
    final container = ProviderScope.containerOf(tester.element(find.byType(TvBrowseScreen)), listen: false);
    hide = true;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    await settleTv(tester);
    gate.complete((
      items: [const ShowItem(imdbId: 'tt4', title: 'Stale 4', synopsis: '', numSeasons: 1)],
      nextPage: null,
      filteredOut: 0,
      scannedPages: 1,
    ));
    await settleTv(tester);
    await pressTv(tester, remoteRight);
    final focus = tvFocusLabel();
    await finishTv(tester);
    expect(focus, 'tv-title-1');
  });

  testWidgets('failed first-page refresh after enabling Hide anime shows Retry instead of stale anime and recovers', (
    tester,
  ) async {
    var hide = false;
    var fail = false;
    await pumpTvApp(
      tester,
      useRealBrowse: true,
      path: '/shows',
      extra: [
        browseChunkFetchProvider.overrideWithValue((q, page, maxScanPages) async {
          if (fail) throw Exception('offline');
          if (!hide) {
            return (
              items: [const ShowItem(imdbId: 'tt_anime', title: 'OldAnime', synopsis: '', numSeasons: 1)],
              nextPage: null,
              filteredOut: 0,
              scannedPages: 1,
              rawIds: const ['tt_anime'],
            );
          }
          if (page == 1) {
            return (
              items: [const ShowItem(imdbId: 'tt_live_1', title: 'LiveShow 1', synopsis: '', numSeasons: 1)],
              nextPage: 2,
              filteredOut: 1,
              scannedPages: 1,
              rawIds: const ['tt_anime', 'tt_live_1'],
            );
          }
          return (
            items: [const ShowItem(imdbId: 'tt_live_2', title: 'LiveShow 2', synopsis: '', numSeasons: 1)],
            nextPage: null,
            filteredOut: 0,
            scannedPages: 1,
            rawIds: const ['tt_live_2'],
          );
        }),
      ],
    );

    expect(find.text('OldAnime'), findsWidgets);
    expect(tvFocusLabel(), 'tv-title-0');

    final container = ProviderScope.containerOf(tester.element(find.byType(TvBrowseScreen)), listen: false);
    hide = true;
    fail = true;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    await settleTv(tester);

    expect(find.text('OldAnime'), findsNothing);
    expect(find.text('Retry'), findsOneWidget);
    expect(tvFocusLabel(), 'tv-retry');

    // Remote focus moves cleanly between Retry and Filters.
    await pressTv(tester, remoteUp);
    expect(tvFocusLabel(), 'tv-filters');
    await pressTv(tester, remoteDown);
    expect(tvFocusLabel(), 'tv-retry');

    // Network recovers: Retry loads the latest filtered results and resumes pagination.
    fail = false;
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(find.text('Retry'), findsNothing);
    expect(find.text('OldAnime'), findsNothing);
    expect(find.text('LiveShow 1'), findsWidgets);
    expect(tvFocusLabel(), 'tv-title-0');

    await pressTv(tester, remoteRight);
    expect(tvFocusLabel(), 'tv-title-1');
    expect(find.text('LiveShow 2'), findsWidgets);
    await finishTv(tester);
  });

  testWidgets('failed refresh after disabling Hide anime or switching provider shows Retry and recovers', (tester) async {
    final tmdbBox = _TvMutableBool(true);
    var hide = true;
    var fail = false;
    await pumpTvApp(
      tester,
      useRealBrowse: true,
      path: '/shows',
      tmdbOverride: usesTmdbProvider.overrideWith((ref) => ref.watch(_tvTmdbProvider(tmdbBox))),
      extra: [
        browseChunkFetchProvider.overrideWithValue((q, page, maxScanPages) async {
          if (fail) throw Exception('offline');
          final prefix = tmdbBox.value ? (hide ? 'TmdbFiltered' : 'TmdbAll') : 'LegacyAll';
          return (
            items: [ShowItem(imdbId: 'tt_$prefix', title: prefix, synopsis: '', numSeasons: 1)],
            nextPage: null,
            filteredOut: 0,
            scannedPages: 1,
            rawIds: ['tt_$prefix'],
          );
        }),
      ],
    );

    expect(find.text('TmdbFiltered'), findsWidgets);
    final container = ProviderScope.containerOf(tester.element(find.byType(TvBrowseScreen)), listen: false);

    // Disable Hide anime while offline.
    hide = false;
    fail = true;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    await settleTv(tester);
    expect(find.text('TmdbFiltered'), findsNothing);
    expect(find.text('Retry'), findsOneWidget);
    expect(tvFocusLabel(), 'tv-retry');

    fail = false;
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(find.text('TmdbAll'), findsWidgets);
    expect(tvFocusLabel(), 'tv-title-0');

    // Switch metadata provider TMDB -> Legacy while offline.
    fail = true;
    tmdbBox.set(container, false);
    await settleTv(tester);
    expect(find.text('TmdbAll'), findsNothing);
    expect(find.text('Retry'), findsOneWidget);
    expect(tvFocusLabel(), 'tv-retry');

    fail = false;
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(find.text('LegacyAll'), findsWidgets);
    expect(tvFocusLabel(), 'tv-title-0');
    await finishTv(tester);
  });

  testWidgets('short TV series grid recovers from transient and repeated pagination failures without retry storm', (
    tester,
  ) async {
    var page2Attempts = 0;
    var failPage2Count = 2;
    await pumpTvApp(
      tester,
      useRealBrowse: true,
      path: '/shows',
      extra: [
        browseChunkFetchProvider.overrideWithValue((q, page, maxScanPages) async {
          if (page == 1) {
            return (
              items: [const ShowItem(imdbId: 'tt1', title: 'Show 1', synopsis: '', numSeasons: 1)],
              nextPage: 2,
              filteredOut: 1,
              scannedPages: 1,
              rawIds: const ['tt1', 'tt_anime'],
            );
          }
          if (page == 2) {
            page2Attempts++;
            if (failPage2Count > 0) {
              failPage2Count--;
              throw StateError('transient');
            }
            return (
              items: [const ShowItem(imdbId: 'tt2', title: 'Show 2', synopsis: '', numSeasons: 1)],
              nextPage: 3,
              filteredOut: 0,
              scannedPages: 1,
              rawIds: const ['tt2'],
            );
          }
          return (
            items: [const ShowItem(imdbId: 'tt3', title: 'Show 3', synopsis: '', numSeasons: 1)],
            nextPage: null,
            filteredOut: 0,
            scannedPages: 1,
            rawIds: const ['tt3'],
          );
        }),
      ],
    );

    // Automatic page-2 failed once; no retry storm over simulated elapsed time.
    await tester.pump(const Duration(seconds: 60));
    await settleTv(tester);
    expect(page2Attempts, 1);
    expect(find.text('Show 1'), findsWidgets);
    expect(find.text('Retry'), findsOneWidget);
    expect(tvFocusLabel(), 'tv-title-0');

    // Navigate to Retry tile and activate: second failure stays recoverable.
    await pressTv(tester, remoteRight);
    expect(tvFocusLabel(), 'tv-title-1');
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(page2Attempts, 2);
    expect(find.text('Retry'), findsWidgets);
    expect(tvFocusLabel(), 'tv-title-1');

    // Third attempt succeeds, appends Show 2 without duplicates, and auto-resumes page 3 (Show 3).
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(page2Attempts, 3);
    expect(find.text('Retry'), findsNothing);
    expect(tvFocusLabel(), 'tv-title-1');
    expect(find.text('Show 2'), findsWidgets);
    await pressTv(tester, remoteRight);
    expect(tvFocusLabel(), 'tv-title-2');
    expect(find.text('Show 3'), findsWidgets);
    await finishTv(tester);
  });

  testWidgets('scrollable TV series grid recovers from pagination failure when Hide anime is disabled', (tester) async {
    var page2Attempts = 0;
    var failPage2 = true;
    await pumpTvApp(
      tester,
      useRealBrowse: true,
      path: '/shows',
      extra: [
        browseChunkFetchProvider.overrideWithValue((q, page, maxScanPages) async {
          if (page == 1) {
            return (
              items: [
                for (var i = 0; i < 18; i++) ShowItem(imdbId: 'tt_p1_$i', title: 'Series $i', synopsis: '', numSeasons: 1),
              ],
              nextPage: 2,
              filteredOut: 0,
              scannedPages: 1,
              rawIds: [for (var i = 0; i < 18; i++) 'tt_p1_$i'],
            );
          }
          page2Attempts++;
          if (failPage2) throw StateError('offline');
          return (
            items: [
              for (var i = 18; i < 24; i++) ShowItem(imdbId: 'tt_p2_$i', title: 'Series $i', synopsis: '', numSeasons: 1),
            ],
            nextPage: null,
            filteredOut: 0,
            scannedPages: 1,
            rawIds: [for (var i = 18; i < 24; i++) 'tt_p2_$i'],
          );
        }),
      ],
    );

    // Move down to the last row (index 18 is the Retry tile after 18 items).
    await pressTv(tester, remoteDown, 3);
    await settleTv(tester);
    expect(page2Attempts, 1);
    expect(tvFocusLabel(), 'tv-title-18');
    expect(find.text('Retry'), findsWidgets);

    // Network recovers: activating Retry loads Series 18..23 without losing Series 0..17.
    failPage2 = false;
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    expect(page2Attempts, 2);
    expect(find.text('Retry'), findsNothing);
    expect(tvFocusLabel(), 'tv-title-18');
    expect(find.text('Series 18'), findsWidgets);
    await finishTv(tester);
  });
}

class _TvMutableBool {
  _TvMutableBool(this.value);
  bool value;
  void set(ProviderContainer container, bool next) {
    value = next;
    container.invalidate(_tvTmdbProvider(this));
  }
}

final _tvTmdbProvider = Provider.family<bool, _TvMutableBool>((ref, box) => box.value);
