import 'dart:async';

import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/search/application/search_session.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/features/search/presentation/search_row_view.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/mobile/mobile_details_screens.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart' show MobilePosterTile;
import 'package:phoenix/ui/mobile/mobile_search_screen.dart';
import 'package:phoenix/ui/mobile/mobile_widgets.dart';

import 'support/search_backend.dart';
import 'support/title_app.dart';
import 'support/tv_app.dart' show browsePage, tvMovies;

class _Browse extends BrowseNotifier {
  _Browse(super.query, this.asked);
  final List<BrowseQuery> asked;

  @override
  Future<BrowsePage> build() async {
    asked.add(query);
    return browsePage(query.kind == BrowseKind.movies ? tvMovies(9) : titleShows);
  }
}

String _path(GoRouter router) => router.routerDelegate.currentConfiguration.uri.toString();

void main() {
  setUpAll(loadRealFont);

  late FakeSearchBackend backend;
  late List<BrowseQuery> asked;

  Future<GoRouter> app(WidgetTester tester, {Size size = const Size(393, 852)}) async {
    asked = [];
    backend = FakeSearchBackend(
      device: (text) => foundHits(movies: [foundTitle('Sintel', tmdbId: 1, year: 2010)]),
      opened: (id) async => titleMovies.first,
    );
    final router = await pumpTitleApp(
      tester,
      UiMode.mobile,
      extra: <Override>[
        uiModeProvider.overrideWithValue(UiMode.mobile),
        usesTmdbProvider.overrideWithValue(true),
        searchBackendProvider.overrideWithValue(backend),
        searchThemesProvider.overrideWithValue(const [timeTravel, heist, superhero]),
        genresProvider.overrideWith((ref, kind) async => const []),
        studiosProvider.overrideWith((ref, kind) async => const []),
        yearsProvider.overrideWith((ref, kind) async => const ['2026', '1980s']),
        browseProvider.overrideWith2((q) => _Browse(q, asked)),
      ],
    );
    tester.view.physicalSize = size;
    await settleTitles(tester);
    return router;
  }

  Finder tab(String label) => find.bySemanticsLabel(label);
  Finder dockIcon() => find.byIcon(Icons.search_rounded).last;

  Future<void> openTab(WidgetTester tester) async {
    await tester.tap(dockIcon());
    await settleTitles(tester);
    expect(find.byType(MobileSearchScreen), findsOneWidget);
  }

  Future<void> type(WidgetTester tester, String text) async {
    await tester.enterText(find.byType(TextField), text);
    await settleTitles(tester);
  }

  testWidgets('the tab shows suggestions without the keyboard; Movies and Series have no field of their own', (tester) async {
    final semantics = tester.ensureSemantics();
    final router = await app(tester);
    for (final label in ['Home', 'Movies', 'Series', 'Search', 'Library']) {
      expect(tab(label), findsWidgets, reason: label);
    }
    await openTab(tester);
    expect(_path(router), '/search');
    expect(find.text('Popular themes'), findsOneWidget);
    expect(tester.testTextInput.isVisible, isFalse);
    for (final path in ['/movies', '/shows']) {
      router.go(path);
      await settleTitles(tester);
      expect(find.byType(TextField), findsNothing);
    }
    semantics.dispose();
    await finishTitles(tester);
  });

  testWidgets('a title opens, Back keeps the text and what it found', (tester) async {
    final router = await app(tester);
    await openTab(tester);
    await type(tester, 'sin');
    await tester.tap(find.byType(SearchRowView).first);
    await settleTitles(tester);
    expect(find.byType(MobileMovieDetailsScreen), findsOneWidget);
    router.pop();
    await settleTitles(tester);
    expect(find.text('sin'), findsOneWidget);
    expect(find.text('Sintel  2010', findRichText: true), findsOneWidget);
    // Another row can be opened again.
    await tester.tap(find.byType(SearchRowView).first);
    await settleTitles(tester);
    expect(find.byType(MobileMovieDetailsScreen), findsOneWidget);
    await finishTitles(tester);
  });

  testWidgets('a title that is still looked up opens over no other text or tab', (tester) async {
    final router = await app(tester);
    await openTab(tester);
    var answer = Completer<Object>();
    backend.opened = (_) => answer.future;
    await type(tester, 'sin');
    await tester.tap(find.byType(SearchRowView).first);
    await settleTitles(tester);
    await type(tester, 'sinx');
    answer.complete(titleMovies.first);
    await settleTitles(tester);
    expect(find.byType(MobileMovieDetailsScreen), findsNothing);

    answer = Completer<Object>();
    await tester.tap(find.byType(SearchRowView).first);
    await settleTitles(tester);
    router.go('/movies');
    await settleTitles(tester);
    answer.complete(titleMovies.first);
    await settleTitles(tester);
    expect(find.byType(MobileMovieDetailsScreen), findsNothing);
    expect(_path(router), '/movies');
    await finishTitles(tester);
  });

  testWidgets("the keyboard's Search key works while a title is still looked up", (tester) async {
    final router = await app(tester);
    await openTab(tester);
    final answer = Completer<Object>();
    backend.opened = (_) => answer.future;
    await type(tester, 'sin');
    await tester.tap(find.byType(SearchRowView).first);
    await settleTitles(tester);
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await settleTitles(tester);
    expect(_path(router), '/search/results?q=sin');
    answer.complete(titleMovies.first);
    await settleTitles(tester);
    expect(find.byType(MobileMovieDetailsScreen), findsNothing);
    await finishTitles(tester);
  });

  testWidgets("the keyboard's Search key opens the page with posters; Back returns to the text", (tester) async {
    final router = await app(tester);
    await openTab(tester);
    await type(tester, 'sin');
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await settleTitles(tester);
    expect(_path(router), '/search/results?q=sin');
    expect(tester.testTextInput.isVisible, isFalse);
    // Two rows of movies, then the series.
    expect(find.byType(MobilePosterTile), findsNWidgets(9));
    await tester.tap(find.text('Show more'));
    await settleTitles(tester);
    expect(find.text('Show more'), findsNothing);
    expect(find.text('Film 8'), findsOneWidget);
    await tester.binding.handlePopRoute();
    await settleTitles(tester);
    expect(find.byType(MobileSearchResultsScreen), findsNothing);
    expect(find.byType(MobileSearchScreen), findsOneWidget);
    expect(find.text('sin'), findsOneWidget);
    await finishTitles(tester);
  });

  testWidgets('the results offer the theme that was typed, above the titles', (tester) async {
    final router = await app(tester);
    await openTab(tester);
    await type(tester, 'time travel');
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await settleTitles(tester);
    expect(_path(router), '/search/results?q=time+travel');
    final theme = find.widgetWithText(SearchRowView, 'Time travel');
    expect(tester.getBottomLeft(theme).dy, lessThan(tester.getTopLeft(find.text('Film 0')).dy));
    await tester.tap(find.descendant(of: theme, matching: find.text('Movies')));
    await settleTitles(tester);
    expect(_path(router), '/movies');
    expect((asked.last.kind, asked.last.theme), (BrowseKind.movies, 'time-travel'));
    await finishTitles(tester);
  });

  testWidgets('a second tap on the tab starts a new search', (tester) async {
    await app(tester);
    await openTab(tester);
    await type(tester, 'sin');
    await tester.tap(dockIcon());
    await settleTitles(tester);
    expect(find.text('sin'), findsNothing);
    expect(find.text('Popular themes'), findsOneWidget);
    expect(tester.testTextInput.isVisible, isTrue);
    await finishTitles(tester);
  });

  testWidgets('a theme opens Movies or Series with a chip that removes it', (tester) async {
    final router = await app(tester);
    await openTab(tester);
    await tester.tap(find.descendant(of: find.byType(SearchRowView).first, matching: find.text('Series')));
    await settleTitles(tester);
    expect(_path(router), '/shows');
    expect(asked.last.theme, 'time-travel');
    final chip = find.widgetWithText(MobileChip, 'Time travel');
    expect(chip, findsOneWidget);
    await tester.tap(chip);
    await settleTitles(tester);
    expect(chip, findsNothing);
    expect(asked.last.theme, isNull);
    await finishTitles(tester);
  });

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('everything fits the narrowest phone (${locale.languageCode})', (tester) async {
      tester.platformDispatcher.localesTestValue = [locale];
      addTearDown(tester.platformDispatcher.clearLocalesTestValue);
      await app(tester, size: const Size(320, 568));
      await openTab(tester);
      expect(tester.takeException(), isNull);
      await type(tester, 'time travel sin');
      await tester.testTextInput.receiveAction(TextInputAction.search);
      await settleTitles(tester);
      expect(find.byType(MobileSearchResultsScreen), findsOneWidget);
      expect(tester.takeException(), isNull);
      await finishTitles(tester);
    });
  }
}
