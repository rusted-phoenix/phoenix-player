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
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart';
import 'package:phoenix/ui/desktop/desktop_home_screen.dart';
import 'package:phoenix/ui/desktop/desktop_shell.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/mobile/mobile_shell.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/tv/tv_home_screen.dart';
import 'package:phoenix/ui/tv/tv_movie_screen.dart';
import 'package:phoenix/ui/tv/tv_shell.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart' show TvCardFrame;

MovieItem _movie(int i, String title) => MovieItem(
  imdbId: 'tt900000$i',
  title: title,
  year: 2010 + i,
  synopsis: 'Synopsis of $title.',
  runtimeMinutes: 10 + i,
  genres: const ['Animation'],
  rating: 7,
  directors: const [],
  cast: const [],
  sources: const [
    SourceItem(
      magnet: 'magnet:?xt=urn:btih:2222222222222222222222222222222222222222',
      quality: '1080p',
      height: 1080,
      seeds: 50,
      peers: 10,
    ),
  ],
);

final _sintel = _movie(1, 'Sintel');
final _tears = _movie(2, 'Tears of Steel');
final _bunny = _movie(3, 'Big Buck Bunny');

class _NoProgress extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

class _EmptyBrowse extends BrowseNotifier {
  _EmptyBrowse(super.query);

  @override
  Future<BrowsePage> build() async => const BrowsePage(items: [], nextPage: null);
}

List<Override> get _overrides => [
  homeFeedProvider.overrideWith(
    (ref) async => HomeFeed(spotlight: [_sintel, _tears], topTenMovies: [_bunny, _sintel], trendingShows: const []),
  ),
  newReleasesProvider.overrideWith((ref) async => const []),
  topRatedMoviesProvider.overrideWith((ref) async => const []),
  hasTasteHistoryProvider.overrideWithValue(false),
  continueWatchingProvider.overrideWith(_NoProgress.new),
  browseProvider.overrideWith2(_EmptyBrowse.new),
  genresProvider.overrideWith((ref, kind) async => const []),
  movieSourcesProvider.overrideWith((ref, id) async => const []),
  similarMoviesProvider.overrideWith((ref, id) async => [_bunny, _tears]),
  cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
];

Future<GoRouter> _pumpApp(WidgetTester tester, UiMode mode) async {
  // A 1080p TV (960×540 logical), a desktop window, a phone.
  tester.view.physicalSize = switch (mode) {
    UiMode.tv || UiMode.desktop => const Size(1920, 1080),
    UiMode.mobile => const Size(393, 852),
  };
  tester.view.devicePixelRatio = switch (mode) {
    UiMode.tv => 2,
    UiMode.desktop => 1,
    UiMode.mobile => 1,
  };
  addTearDown(tester.view.reset);
  final router = createPhoenixRouter(mode);
  await tester.pumpWidget(
    ProviderScope(
      overrides: _overrides,
      child: MaterialApp.router(
        routerConfig: router,
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        actions: mode == UiMode.tv ? tvAppActions : null,
      ),
    ),
  );
  await tester.pumpAndSettle();
  return router;
}

/// Lets the shells' delayed poster warm-up run, then removes the app.
Future<void> _finish(WidgetTester tester) async {
  await tester.pump(const Duration(seconds: 2));
  await tester.pumpWidget(const SizedBox());
  await tester.pump(const Duration(seconds: 1));
}

Future<void> _press(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyEvent(key);
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

void main() {
  tearDown(() => debugTvUiOverride = null);

  testWidgets('desktop keeps the desktop shell and Home', (tester) async {
    await _pumpApp(tester, UiMode.desktop);
    expect(find.byType(DesktopShell), findsOneWidget);
    expect(find.byType(DesktopHomeScreen), findsOneWidget);
    expect(find.byType(TvShell), findsNothing);
    expect(find.byType(TvHomeScreen), findsNothing);
    await _finish(tester);
  });

  testWidgets('phones keep the mobile shell and Home', (tester) async {
    await _pumpApp(tester, UiMode.mobile);
    expect(find.byType(MobileLiquidGlassShell), findsOneWidget);
    expect(find.byType(MobileHomeScreen), findsOneWidget);
    expect(find.byType(TvShell), findsNothing);
    expect(find.byType(TvHomeScreen), findsNothing);
    await _finish(tester);
  });

  testWidgets('TV gets its own shell and Home, and the desktop screens elsewhere', (tester) async {
    final router = await _pumpApp(tester, UiMode.tv);
    expect(find.byType(TvShell), findsOneWidget);
    expect(find.byType(TvHomeScreen), findsOneWidget);
    expect(find.byType(DesktopShell), findsNothing);
    expect(find.byType(DesktopHomeScreen), findsNothing);

    router.go('/movies');
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.byType(TvShell), findsOneWidget);
    expect(find.byType(DesktopBrowseScreen), findsOneWidget);
    await _finish(tester);
  });

  testWidgets('TV Home: the remote moves along a row, the hero follows, Left opens the rail', (tester) async {
    debugTvUiOverride = true;
    await _pumpApp(tester, UiMode.tv);
    await tester.pump(const Duration(milliseconds: 300));

    // The first card has the focus and the hero describes it.
    expect(find.text('Synopsis of Sintel.'), findsOneWidget);
    expect(find.text('Downloads'), findsNothing); // rail closed

    await _press(tester, LogicalKeyboardKey.arrowRight);
    expect(find.text('Synopsis of Tears of Steel.'), findsOneWidget);

    // Down: the next row (Top 10) starts at its first card.
    await _press(tester, LogicalKeyboardKey.arrowDown);
    expect(find.text('Synopsis of Big Buck Bunny.'), findsOneWidget);

    // Left on a row's first card opens the rail on Home.
    await _press(tester, LogicalKeyboardKey.arrowLeft);
    expect(find.text('Downloads'), findsOneWidget);
    final primary = FocusManager.instance.primaryFocus;
    expect(primary?.debugLabel, 'tv-rail-home');

    // Right closes it and the focus goes back to the card.
    await _press(tester, LogicalKeyboardKey.arrowRight);
    expect(find.text('Downloads'), findsNothing);
    expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-card');
    expect(find.text('Synopsis of Big Buck Bunny.'), findsOneWidget);

    // Up returns to the first row where it was.
    await _press(tester, LogicalKeyboardKey.arrowUp);
    expect(find.text('Synopsis of Tears of Steel.'), findsOneWidget);
    await _finish(tester);
  });

  testWidgets('TV rail opens a tab and puts the focus on its page', (tester) async {
    debugTvUiOverride = true;
    final router = await _pumpApp(tester, UiMode.tv);
    await tester.pump(const Duration(milliseconds: 300));

    await _press(tester, LogicalKeyboardKey.arrowLeft);
    await _press(tester, LogicalKeyboardKey.arrowDown); // Movies
    expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-rail-movies');
    await _press(tester, LogicalKeyboardKey.select);
    await tester.pump(const Duration(milliseconds: 300));

    expect(router.routerDelegate.currentConfiguration.uri.path, '/movies');
    expect(find.text('Downloads'), findsNothing);
    final primary = FocusManager.instance.primaryFocus;
    expect(primary, isNotNull);
    expect(primary!.debugLabel, isNot(startsWith('tv-rail')));
    await _finish(tester);
  });

  testWidgets('TV movie page: Play has the focus, Sources opens the side panel, Back closes it', (tester) async {
    debugTvUiOverride = true;
    final router = await _pumpApp(tester, UiMode.tv);
    unawaited(router.push('/movie', extra: _sintel));
    await tester.pumpAndSettle();
    expect(find.byType(TvMovieScreen), findsOneWidget);
    expect(find.text('More like this'), findsOneWidget);
    expect(find.text('Play'), findsOneWidget);
    expect(find.text('Plays: 1080p · 50 seeds'), findsOneWidget);

    // Play starts with the focus; Right goes to Sources, OK opens the panel.
    await _press(tester, LogicalKeyboardKey.arrowRight);
    expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-sources-button');
    await _press(tester, LogicalKeyboardKey.select);
    await tester.pumpAndSettle();
    expect(find.text('Choose a source'), findsOneWidget);
    expect(find.text('50 seeds'), findsOneWidget);

    // Back closes the panel and returns to the movie page.
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Choose a source'), findsNothing);
    expect(find.byType(TvMovieScreen), findsOneWidget);
    await _finish(tester);
  });

  testWidgets('TV movie page: entering More like this lands on its first card', (tester) async {
    debugTvUiOverride = true;
    final router = await _pumpApp(tester, UiMode.tv);
    unawaited(router.push('/movie', extra: _sintel));
    await tester.pumpAndSettle();

    // From the last button (far right), Down still enters the row at its first card.
    for (var i = 0; i < 4; i++) {
      await _press(tester, LogicalKeyboardKey.arrowRight);
    }
    await _press(tester, LogicalKeyboardKey.arrowDown);
    await tester.pumpAndSettle();
    final primary = FocusManager.instance.primaryFocus;
    expect(primary?.debugLabel, 'tv-row-card');
    final firstCard = tester.getRect(find.byType(TvCardFrame).first);
    expect(primary!.rect.center.dx, closeTo(firstCard.center.dx, 30));

    // Right moves along the row (it does not bounce back to the first card).
    await _press(tester, LogicalKeyboardKey.arrowRight);
    await tester.pumpAndSettle();
    final next = FocusManager.instance.primaryFocus!;
    expect(next, isNot(same(primary)));
    expect(next.debugLabel, 'tv-row-card');
    await _finish(tester);
  });
}
