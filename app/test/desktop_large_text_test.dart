import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/browse/application/library_view.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart';
import 'package:phoenix/ui/desktop/desktop_shell.dart';
import 'package:phoenix/ui/desktop/details_common.dart';
import 'package:phoenix/ui/theme/phoenix_controls.dart';
import 'package:phoenix/ui/theme/phoenix_menu.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/text_check.dart';
import 'support/title_app.dart';

class _Browse extends BrowseNotifier {
  _Browse(super.query);

  @override
  Future<BrowsePage> build() async => const BrowsePage(items: [], nextPage: null);
}

class _Library extends LibraryNotifier {
  @override
  LibraryState build() {
    final film = LibraryEntry.movie(
      const MovieItem(
        imdbId: 'tt9200001',
        title: 'Sintel',
        year: 2010,
        synopsis: '',
        runtimeMinutes: 15,
        genres: [],
        directors: [],
        cast: [],
        sources: [],
      ),
    );
    return LibraryState(favorites: {film.id: film});
  }
}

void main() {
  /// [child] in the smallest window, 980 px wide.
  Future<void> pump(WidgetTester tester, Widget child, double text, [List<Override> extra = const []]) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(980, 640);
    addTearDown(tester.view.reset);
    tester.platformDispatcher.textScaleFactorTestValue = text;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [libraryProvider.overrideWith(_Library.new), ...extra],
        child: MaterialApp(
          theme: phoenixTheme(),
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: Scaffold(body: child),
        ),
      ),
    );
    await tester.pump();
  }

  Widget hero(int buttons) => SingleChildScrollView(
    child: DetailsHeroStage(
      heroArt: null,
      poster: null,
      title: 'A Title That Is Long Enough for Two Lines',
      eyebrow: 'DRAMA',
      meta: const Text('2010 · 15 min'),
      synopsis: 'A plot of three lines. ' * 12,
      credits: const Text('Directed by Somebody'),
      actions: [for (var i = 0; i < buttons; i++) SizedBox(key: ValueKey('b$i'), width: 300, height: 36)],
    ),
  );

  testWidgets('the top of a title page grows when its text and buttons need more room', (tester) async {
    await pump(tester, hero(2), 1);
    expect(tester.takeException(), isNull);
    expect(tester.getSize(find.byType(DetailsHeroStage)).height, 492);

    await pump(tester, hero(5), 1.5);
    expect(tester.takeException(), isNull);
    final stage = tester.getRect(find.byType(DetailsHeroStage));
    expect(stage.height, greaterThan(492));
    // The same edges as at the normal size: 26 px below the last button, 80 above the first line.
    expect(tester.getRect(find.byKey(const ValueKey('b4'))).bottom, stage.bottom - 26);
    expect(tester.getRect(find.text('DRAMA')).top, stage.top + 80);
  });

  testWidgets('the filters of Favorites wrap rather than leave the page', (tester) async {
    // The test font is about twice as wide as the app's: like large text.
    await pump(tester, const DesktopLibraryScreen(watched: false), 1);
    expect(tester.takeException(), isNull);
    expect(tester.getRect(find.byType(PhoenixMenuButton<LibrarySort>)).right, 980 - PhoenixMetrics.pageGutter);
    expect(tester.getRect(find.byType(FilterPill).first).left, greaterThan(tester.getRect(find.text('Favorites (1)')).right));
  });

  testWidgets('the menus of Movies go below the heading when large text leaves it no room', (tester) async {
    final extra = [
      usesTmdbProvider.overrideWithValue(true),
      browseProvider.overrideWith2(_Browse.new),
      genresProvider.overrideWith((ref, kind) async => const <GenreItem>[]),
      yearsProvider.overrideWith((ref, kind) async => const ['2026', '1980s']),
      studiosProvider.overrideWith((ref, kind) async => const <StudioItem>[]),
    ];
    for (final (text, below) in [(1.0, false), (2.0, true)]) {
      await pump(tester, const DesktopBrowseScreen(kind: BrowseKind.movies), text, extra);
      await tester.pump();
      while (tester.takeException() != null) {} // The menus alone are too wide in the test font at 2.0.
      final heading = tester.getRect(find.text('Popular').first);
      final menu = tester.getRect(find.byType(BrowseYearMenu));
      expect(menu.top > heading.bottom, below, reason: 'text size $text');
      expect(heading.width, greaterThan(200));
    }
  });

  testWidgets('the bar of the window keeps to one line that fits, whatever the text size', (tester) async {
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await pumpTitleApp(tester, UiMode.desktop);
    while (tester.takeException() != null) {} // The page's own.
    final tab = find.descendant(of: find.byType(PhoenixTextButton), matching: find.text('Home')).first;
    expect(MediaQuery.textScalerOf(tester.element(tab)).scale(10), 15);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
  });

  testWidgets('the filters of Movies and Favorites keep their letters inside at 200 %', (tester) async {
    await tester.runAsync(loadRealFont);
    final extra = [
      usesTmdbProvider.overrideWithValue(true),
      browseProvider.overrideWith2(_Browse.new),
      genresProvider.overrideWith((ref, kind) async => const [GenreItem(key: 'Animation', title: 'Animation', count: 9)]),
      yearsProvider.overrideWith((ref, kind) async => const ['2026', '1980s']),
      studiosProvider.overrideWith((ref, kind) async => const [StudioItem(key: 'd', name: 'Walt Disney Pictures')]),
    ];
    for (final page in const [DesktopBrowseScreen(kind: BrowseKind.movies), DesktopLibraryScreen(watched: false)]) {
      await pump(tester, page, 2, extra);
      await tester.pump(const Duration(seconds: 1));
      expect(tester.takeException(), isNull);
      expect(find.byType(FilterPill), findsAtLeast(2));
      expect(textProblems(tester), isEmpty);
    }
  });
}
