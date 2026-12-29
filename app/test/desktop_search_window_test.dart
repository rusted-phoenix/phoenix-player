import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/search/application/search_session.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/features/search/presentation/search_actions.dart';
import 'package:phoenix/features/search/presentation/search_row_view.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_home_screen.dart';
import 'package:phoenix/ui/desktop/desktop_movie_details.dart';
import 'package:phoenix/ui/desktop/desktop_search_screen.dart';
import 'package:phoenix/ui/desktop/desktop_search_window.dart';
import 'package:phoenix/ui/desktop/desktop_shell.dart';
import 'package:phoenix/ui/theme/phoenix_controls.dart';

import 'support/search_backend.dart';
import 'support/title_app.dart';
import 'support/tv_app.dart' show browsePage, tvMovies;

class _Browse extends BrowseNotifier {
  _Browse(super.query, this.asked, this.movies, this.failing);
  final List<BrowseQuery> asked;
  final List<Object> movies;
  final BrowseKind? failing;

  @override
  Future<BrowsePage> build() async {
    asked.add(query);
    if (query.kind == failing) throw StateError('offline');
    return browsePage(query.kind == BrowseKind.movies ? movies : titleShows);
  }
}

String _path(GoRouter router) => router.routerDelegate.currentConfiguration.uri.toString();

void main() {
  setUpAll(loadRealFont);

  late FakeSearchBackend backend;
  late List<BrowseQuery> asked;
  late List<Object> movies;
  BrowseKind? failing;

  setUp(() {
    asked = [];
    failing = null;
    movies = titleMovies;
    backend = FakeSearchBackend(
      device: (text) => text.startsWith('s')
          ? foundHits(
              movies: [foundTitle('Sintel', tmdbId: 1, year: 2010), foundTitle('Sinking', tmdbId: 2)],
              shows: [foundTitle('Mini Series', isMovie: false, tmdbId: 3)],
            )
          : foundHits(),
      opened: (id) async => titleMovies.first,
    );
  });

  Future<GoRouter> app(WidgetTester tester, {Size size = const Size(1280, 800)}) async {
    final router = await pumpTitleApp(
      tester,
      UiMode.desktop,
      extra: <Override>[
        uiModeProvider.overrideWithValue(UiMode.desktop),
        usesTmdbProvider.overrideWithValue(true),
        searchBackendProvider.overrideWithValue(backend),
        searchThemesProvider.overrideWithValue(const [timeTravel, heist, superhero, silentFilm]),
        genresProvider.overrideWith((ref, kind) async => const []),
        studiosProvider.overrideWith((ref, kind) async => const [StudioItem(key: 'marvel', name: 'Marvel Studios')]),
        yearsProvider.overrideWith((ref, kind) async => const ['2026', '1980s']),
        browseProvider.overrideWith2((q) => _Browse(q, asked, movies, failing)),
      ],
    );
    tester.view.physicalSize = size;
    await tester.pumpAndSettle();
    return router;
  }

  Future<void> open(WidgetTester tester) async {
    await tester.tap(find.byIcon(Icons.search_rounded));
    await tester.pumpAndSettle();
    expect(isDesktopSearchOpen, isTrue);
  }

  Future<void> type(WidgetTester tester, String text) async {
    await tester.enterText(find.byType(TextField), text);
    await tester.pumpAndSettle();
  }

  Future<void> press(WidgetTester tester, LogicalKeyboardKey key) async {
    await tester.sendKeyEvent(key);
    await tester.pumpAndSettle();
  }

  String? picked(WidgetTester tester) =>
      tester.widgetList<SearchRowView>(find.byType(SearchRowView)).where((r) => r.selected).firstOrNull?.row.id;

  testWidgets('the header reacts to the first click at once', (tester) async {
    await app(tester);
    await tester.tap(find.byIcon(Icons.search_rounded));
    // No waiting for a double click (which maximizes the window).
    await tester.pump();
    expect(isDesktopSearchOpen, isTrue);
    await tester.pumpAndSettle();
  });

  testWidgets('opens ready to type, over the page, with suggestions', (tester) async {
    final router = await app(tester);
    await open(tester);
    expect(tester.testTextInput.isVisible, isTrue);
    expect(find.text('Popular themes'), findsOneWidget);
    expect(find.text('Time travel'), findsOneWidget);
    expect(picked(tester), isNull);
    expect(_path(router), '/home');
    await press(tester, LogicalKeyboardKey.escape);
    expect(isDesktopSearchOpen, isFalse);
    expect(_path(router), '/home');
  });

  testWidgets('Enter opens the search page unless a row was picked', (tester) async {
    final router = await app(tester);
    await open(tester);
    await type(tester, 'sin');
    expect(find.text('Sintel  2010', findRichText: true), findsOneWidget);
    expect(find.text('Search for “sin”'), findsOneWidget);
    await press(tester, LogicalKeyboardKey.enter);
    expect(_path(router), '/search?q=sin');
    expect(find.byType(DesktopSearchScreen), findsOneWidget);
    expect(isDesktopSearchOpen, isFalse);
    // The other requests warm up Movies and Series.
    expect({for (final q in asked) if (q.keywords.isNotEmpty) (q.kind, q.keywords)}, {
      (BrowseKind.movies, 'sin'),
      (BrowseKind.shows, 'sin'),
    });

    await open(tester);
    await type(tester, 'sint');
    await press(tester, LogicalKeyboardKey.arrowDown);
    expect(picked(tester), 'movie:1');
    await press(tester, LogicalKeyboardKey.enter);
    expect(find.byType(DesktopMovieDetailsScreen), findsOneWidget);
    expect(isDesktopSearchOpen, isFalse);
  });

  testWidgets('the arrows go to the last row and back out of the list; typing drops the pick', (tester) async {
    await app(tester);
    await open(tester);
    await type(tester, 'sin');
    for (final id in ['movie:1', 'movie:2', 'show:3', 'page', 'page']) {
      await press(tester, LogicalKeyboardKey.arrowDown);
      expect(picked(tester), id);
    }
    for (final id in ['show:3', 'movie:2', 'movie:1', null, null]) {
      await press(tester, LogicalKeyboardKey.arrowUp);
      expect(picked(tester), id);
    }
    await press(tester, LogicalKeyboardKey.arrowDown);
    await type(tester, 'sint');
    expect(picked(tester), isNull);
  });

  testWidgets('a theme opens on Movies, or on Series after Tab or Right', (tester) async {
    final router = await app(tester);
    for (final (key, path) in [
      (null, '/movies'),
      (LogicalKeyboardKey.tab, '/shows'),
      (LogicalKeyboardKey.arrowRight, '/shows'),
    ]) {
      router.go('/home');
      await tester.pumpAndSettle();
      await open(tester);
      await type(tester, 'time tr');
      await press(tester, LogicalKeyboardKey.arrowDown);
      if (key != null) await press(tester, key);
      await press(tester, LogicalKeyboardKey.enter);
      expect(_path(router), path, reason: '$key');
      expect(asked.last.theme, 'time-travel');
      expect(asked.last.kind, path == '/movies' ? BrowseKind.movies : BrowseKind.shows);
    }
    // The page says so, and a click takes it away.
    expect(find.byType(BrowseThemeChip), findsOneWidget);
    await tester.tap(find.byTooltip('Remove theme'));
    await tester.pumpAndSettle();
    expect(find.byType(BrowseThemeChip), findsNothing);
    expect(asked.last.theme, isNull);
  });

  testWidgets('Shift+Enter and Ctrl+Enter open a theme on Series, whatever its button says', (tester) async {
    final router = await app(tester);
    for (final (modifier, tab) in [
      (LogicalKeyboardKey.shiftLeft, false),
      (LogicalKeyboardKey.controlLeft, false),
      (LogicalKeyboardKey.metaLeft, false),
      (LogicalKeyboardKey.shiftLeft, true),
    ]) {
      router.go('/home');
      await tester.pumpAndSettle();
      await open(tester);
      await type(tester, 'time tr');
      expect(find.text('Shift+Enter'), findsNothing);
      await press(tester, LogicalKeyboardKey.arrowDown);
      expect(find.text('Shift+Enter'), findsOneWidget);
      if (tab) await press(tester, LogicalKeyboardKey.tab);
      expect(find.text('Shift+Enter'), tab ? findsNothing : findsOneWidget, reason: 'Enter does it then');
      await tester.sendKeyDownEvent(modifier);
      await press(tester, LogicalKeyboardKey.enter);
      await tester.sendKeyUpEvent(modifier);
      expect(_path(router), '/shows', reason: '$modifier');
      expect((asked.last.kind, asked.last.theme), (BrowseKind.shows, 'time-travel'));
    }
  });

  testWidgets('Shift+Enter does what Enter does where there is no choice', (tester) async {
    final router = await app(tester);
    Future<void> shiftEnter() async {
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await press(tester, LogicalKeyboardKey.enter);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
    }

    // A theme with movies only.
    await open(tester);
    await type(tester, 'silent');
    await press(tester, LogicalKeyboardKey.arrowDown);
    expect(find.text('Shift+Enter'), findsNothing);
    await shiftEnter();
    expect(_path(router), '/movies');
    // Nothing picked: the search page.
    await open(tester);
    await type(tester, 'sin');
    await shiftEnter();
    expect(_path(router), '/search?q=sin');
  });

  testWidgets('its buttons open either page with the mouse', (tester) async {
    final router = await app(tester);
    await open(tester);
    await type(tester, 'time tr');
    await tester.tap(find.descendant(of: find.byType(SearchRowView), matching: find.text('Series')));
    await tester.pumpAndSettle();
    expect(_path(router), '/shows');
  });

  testWidgets('rows that appear under a resting mouse are not picked, a moved mouse picks', (tester) async {
    await app(tester);
    await open(tester);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    addTearDown(mouse.removePointer);
    await mouse.addPointer(location: tester.getCenter(find.text('Time travel')));
    await type(tester, 'sin');
    expect(picked(tester), isNull);
    await mouse.moveTo(tester.getCenter(find.text('Sinking')));
    await tester.pumpAndSettle();
    expect(picked(tester), 'movie:2');
    await mouse.moveTo(const Offset(5, 5));
    await tester.pumpAndSettle();
    expect(picked(tester), isNull);
  });

  testWidgets('a title that has to be looked up keeps the window until it is there, or says why not', (tester) async {
    final answer = Completer<Object>();
    backend.opened = (_) => answer.future;
    await app(tester);
    await open(tester);
    await type(tester, 'sin');
    await tester.tap(find.text('Sintel  2010', findRichText: true));
    await tester.pump(const Duration(milliseconds: 100));
    expect(isDesktopSearchOpen, isTrue);
    expect(find.descendant(of: find.byType(SearchRowView), matching: find.byType(CircularProgressIndicator)), findsOneWidget);
    answer.completeError(StateError('offline'));
    await tester.pumpAndSettle();
    expect(isDesktopSearchOpen, isTrue);
    expect(find.byType(DesktopMovieDetailsScreen), findsNothing);
    expect(find.byType(CircularProgressIndicator), findsNothing);
  });

  testWidgets('typing on gives up a title that is still looked up', (tester) async {
    final answers = [Completer<Object>(), Completer<Object>()];
    var lookups = 0;
    backend.opened = (_) => answers[lookups++].future;
    final router = await app(tester);
    await open(tester);
    await type(tester, 'sin');
    await tester.tap(find.text('Sintel  2010', findRichText: true));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.enterText(find.byType(TextField), 'sink');
    await tester.pumpAndSettle();
    answers.first.complete(titleMovies.first);
    await tester.pumpAndSettle();
    expect(find.byType(DesktopMovieDetailsScreen), findsNothing, reason: 'nobody waits for it any more');
    expect(isDesktopSearchOpen, isTrue);
    // Enter works meanwhile, too.
    await tester.tap(find.text('Sintel  2010', findRichText: true));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.enterText(find.byType(TextField), 'sinki');
    await tester.pumpAndSettle();
    await press(tester, LogicalKeyboardKey.enter);
    expect(_path(router), '/search?q=sinki');
    answers.last.complete(titleMovies.first);
    await tester.pumpAndSettle();
    expect(find.byType(DesktopMovieDetailsScreen), findsNothing);
  });

  testWidgets('another choice takes the place of a title that is still looked up', (tester) async {
    final slow = Completer<Object>();
    final lookups = <int>[];
    backend.opened = (id) {
      lookups.add(id);
      return id == 1 ? slow.future : Future.value(titleMovies[1]);
    };
    final router = await app(tester);
    await open(tester);
    await type(tester, 'sin');
    // The same row twice is still one choice.
    for (var i = 0; i < 2; i++) {
      await tester.tap(find.text('Sintel  2010', findRichText: true));
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(lookups, [1]);
    await tester.tap(find.text('Sinking', findRichText: true));
    await tester.pumpAndSettle();
    expect(lookups, [1, 2]);
    MovieItem shown() => tester.widget<DesktopMovieDetailsScreen>(find.byType(DesktopMovieDetailsScreen)).movie;
    expect(shown().title, titleMovies[1].title);
    slow.complete(titleMovies.first);
    await tester.pumpAndSettle();
    expect(shown().title, titleMovies[1].title);
    router.pop();
    await tester.pumpAndSettle();
    expect(_path(router), '/home');
  });

  testWidgets('a search page without an answer offers the known titles; the last one chosen opens', (tester) async {
    failing = BrowseKind.movies;
    final slow = Completer<Object>();
    backend.opened = (id) => id == 1 ? slow.future : Future.value(titleMovies[1]);
    final router = await app(tester);
    router.go('/search?q=sin');
    await tester.pumpAndSettle();
    expect(find.textContaining('may be missing'), findsOneWidget);
    await tester.tap(find.text('Sintel  2010', findRichText: true));
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.text('Sinking', findRichText: true));
    await tester.pumpAndSettle();
    MovieItem shown() => tester.widget<DesktopMovieDetailsScreen>(find.byType(DesktopMovieDetailsScreen)).movie;
    expect(shown().title, titleMovies[1].title);
    slow.complete(titleMovies.first);
    await tester.pumpAndSettle();
    expect(shown().title, titleMovies[1].title);
  });

  testWidgets('a title found twice breaks nothing', (tester) async {
    final twin = foundTitle('Rare Film', imdbId: 'tt9000109');
    backend.internet = (_) => foundHits(movies: [twin, twin]);
    await app(tester);
    await open(tester);
    await type(tester, 'xyz');
    expect(tester.takeException(), isNull);
  });

  testWidgets('closing it twice never closes the page below', (tester) async {
    final router = await app(tester);
    unawaited(router.push('/movie', extra: titleMovies.first));
    await tester.pumpAndSettle();
    unawaited(showDesktopSearch(tester.element(find.byType(DesktopMovieDetailsScreen))));
    await tester.pumpAndSettle();
    closeDesktopSearch();
    await tester.pump(const Duration(milliseconds: 40));
    expect(isDesktopSearchOpen, isFalse);
    closeDesktopSearch();
    await tester.pumpAndSettle();
    expect(find.byType(DesktopMovieDetailsScreen), findsOneWidget);
  });

  testWidgets('nothing on this device: asks the internet, the last row says so', (tester) async {
    final answer = Completer<void>();
    backend.internet = (_) async {
      await answer.future;
      return foundHits(movies: [foundTitle('Rare Film', tmdbId: 9)]);
    };
    await app(tester);
    await open(tester);
    await tester.enterText(find.byType(TextField), 'xyz');
    await tester.pump(const Duration(milliseconds: 400));
    expect(backend.onlineAsked, ['xyz']);
    expect(find.descendant(of: find.byType(SearchRowView), matching: find.byType(CircularProgressIndicator)), findsOneWidget);
    answer.complete();
    await tester.pumpAndSettle();
    expect(find.text('Rare Film'), findsOneWidget);
  });

  testWidgets('a low window scrolls to the picked row', (tester) async {
    await app(tester, size: const Size(980, 420));
    await open(tester);
    await type(tester, 'sin');
    for (var i = 0; i < 4; i++) {
      await press(tester, LogicalKeyboardKey.arrowDown);
    }
    expect(picked(tester), 'page');
    final row = tester.getRect(find.byWidgetPredicate((w) => w is SearchRowView && w.selected));
    expect(row.bottom, lessThan(tester.getRect(find.text('Esc')).top));
    expect(tester.takeException(), isNull);
  });

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('header and filters fit the smallest window (${locale.languageCode})', (tester) async {
      tester.platformDispatcher.localesTestValue = [locale];
      addTearDown(tester.platformDispatcher.clearLocalesTestValue);
      final router = await app(tester, size: const Size(980, 640));
      ProviderScope.containerOf(tester.element(find.byType(MaterialApp)))
          .read(browseFilterProvider(BrowseKind.movies).notifier)
          .showOnly(theme: 'time-travel');
      router.go('/movies');
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      final chip = tester.getRect(find.byType(BrowseThemeChip));
      expect(chip.left, greaterThanOrEqualTo(0));
      expect(chip.right, lessThanOrEqualTo(980));
      await open(tester);
      await type(tester, 'sin');
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('Home leads home from the search page, also with another page in between', (tester) async {
    final router = await app(tester);
    Future<void> tab(String name) async {
      await tester.tap(find.descendant(of: find.byType(PhoenixTextButton), matching: find.text(name)).first);
      await tester.pumpAndSettle();
    }

    for (final pages in [
      ['Home'],
      ['Movies', 'Home'],
    ]) {
      router.go(searchPageLocation(UiMode.desktop, 'sin'));
      await tester.pumpAndSettle();
      expect(find.byType(DesktopSearchScreen), findsOneWidget);
      for (final page in pages) {
        await tab(page);
      }
      expect(_path(router), '/home', reason: '$pages');
      expect(find.byType(DesktopHomeScreen), findsOneWidget);
      expect(find.byType(DesktopSearchScreen), findsNothing);
    }
  });

  testWidgets('the search page offers the theme that was typed, above the titles', (tester) async {
    movies = tvMovies(5);
    final router = await app(tester);
    await open(tester);
    await type(tester, 'time travel');
    await press(tester, LogicalKeyboardKey.enter);
    expect(_path(router), '/search?q=time+travel');
    expect(find.text('Themes'), findsOneWidget);
    final theme = find.widgetWithText(SearchRowView, 'Time travel');
    expect(tester.getBottomLeft(theme).dy, lessThan(tester.getTopLeft(find.text('Film 0')).dy));
    await tester.tap(find.descendant(of: theme, matching: find.text('Series')));
    await tester.pumpAndSettle();
    expect(_path(router), '/shows');
    expect((asked.last.kind, asked.last.theme), (BrowseKind.shows, 'time-travel'));
    router.go('/search?q=sin');
    await tester.pumpAndSettle();
    expect(find.text('Themes'), findsNothing);
  });

  testWidgets('"Show all" opens the rest on the search page itself', (tester) async {
    movies = tvMovies(30);
    final router = await app(tester, size: const Size(980, 2600));
    router.go('/search?q=x');
    await tester.pumpAndSettle();
    final cards = find.byWidgetPredicate((w) => w is Text && (w.data ?? '').startsWith('Film '));
    expect(cards.evaluate().length, lessThan(30));
    expect(find.text('Show all series'), findsNothing, reason: 'all three fit');
    await tester.tap(find.text('Show all movies'));
    await tester.pumpAndSettle();
    expect(cards, findsNWidgets(30));
    expect(find.text('Show all movies'), findsNothing);
    expect(_path(router), '/search?q=x');
    // Another search starts with two rows again.
    router.go('/search?q=y');
    await tester.pumpAndSettle();
    expect(find.text('Show all movies'), findsOneWidget);
  });
}
