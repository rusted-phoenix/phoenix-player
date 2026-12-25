import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/app.dart';
import 'package:phoenix/features/accounts/application/accounts_providers.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/accounts.dart' as accounts_api;
import 'package:phoenix/src/rust/api/discover.dart' show NewEpisodeItem;
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart';
import 'package:phoenix/ui/desktop/desktop_home_screen.dart';
import 'package:phoenix/ui/desktop/desktop_media_card.dart';
import 'package:phoenix/ui/desktop/desktop_settings_screen.dart' show settingsSectionIcons;
import 'package:phoenix/ui/desktop/desktop_shell.dart';
import 'package:phoenix/ui/desktop/desktop_show_details.dart' show DesktopShowDetailsScreen;
import 'package:phoenix/ui/desktop/desktop_wallpaper.dart';
import 'package:phoenix/ui/desktop/window_chrome.dart' show debugDesktopHostOverride;
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/mobile/mobile_shell.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_glass.dart';
import 'package:phoenix/ui/tv/tv_browse_screen.dart';
import 'package:phoenix/ui/tv/tv_home_screen.dart';
import 'package:phoenix/ui/tv/tv_keyboard.dart';
import 'package:phoenix/ui/tv/tv_movie_screen.dart';
import 'package:phoenix/ui/tv/tv_search_screen.dart';
import 'package:phoenix/ui/tv/tv_settings_rows.dart' show TvPanelBody;
import 'package:phoenix/ui/tv/tv_settings_screen.dart';
import 'package:phoenix/ui/tv/tv_shell.dart';
import 'package:phoenix/ui/tv/tv_title_page.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart' show TvCardFrame, TvPanelRow, showTvSidePanel;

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
  movieSourcesProvider.overrideWith((ref, id) async => emptySourceResults),
  similarMoviesProvider.overrideWith((ref, id) async => [_bunny, _tears]),
  cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
];

/// Settings with fixed starting values, without touching the Rust store.
class _MemorySettings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings();
}

Future<GoRouter> _pumpApp(WidgetTester tester, UiMode mode, {List<Override> extra = const []}) async {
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
      overrides: [..._overrides, ...extra],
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

  testWidgets('TV gets its own shell, Home and lists', (tester) async {
    final router = await _pumpApp(tester, UiMode.tv);
    expect(find.byType(TvShell), findsOneWidget);
    expect(find.byType(TvHomeScreen), findsOneWidget);
    expect(find.byType(DesktopShell), findsNothing);
    expect(find.byType(DesktopHomeScreen), findsNothing);

    router.go('/movies');
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.byType(TvShell), findsOneWidget);
    expect(find.byType(TvBrowseScreen), findsOneWidget);
    expect(find.byType(DesktopBrowseScreen), findsNothing);

    // The browse grid asks for a blurred artwork wallpaper; TV keeps the plain one.
    ProviderScope.containerOf(tester.element(find.byType(TvShell)))
        .read(shellWallpaperProvider('/movies').notifier)
        .show('https://img.example.test/sintel-fanart.jpg');
    await tester.pump();
    expect(tester.widget<PhoenixWallpaper>(find.byType(PhoenixWallpaper)).imageUrl, isNull);
    await _finish(tester);
  });

  for (final mode in UiMode.values) {
    testWidgets('${mode.name} Home shows Rediscover with the month each title was saved', (tester) async {
      // 2025-03-15: old favorites, one movie and one series.
      LibraryEntry saved(StoredMediaItem item) => LibraryEntry.fromStored(item);
      final entries = [
        saved(const StoredMediaItem(imdbId: 'tt9000011', isMovie: true, title: 'Cosmos Laundromat', year: 2015, numSeasons: 0, addedAt: 1742040000)),
        saved(const StoredMediaItem(imdbId: 'tt9000012', isMovie: false, title: 'Open Series', year: 2019, numSeasons: 2, addedAt: 1742040000)),
      ];
      if (mode == UiMode.tv) debugTvUiOverride = true;
      await _pumpApp(tester, mode, extra: [rediscoverProvider.overrideWithValue(entries)]);
      await tester.pump(const Duration(milliseconds: 300));
      final title = find.text('Rediscover');
      if (mode == UiMode.tv) {
        // Move down until a Rediscover card has the focus: the hero then shows
        // its kicker, in capitals.
        for (var i = 0; i < 8 && find.text('SAVED MAR 2025').evaluate().isEmpty; i++) {
          await _press(tester, LogicalKeyboardKey.arrowDown);
        }
      } else {
        await tester.dragUntilVisible(
          title,
          find.byType(mode == UiMode.desktop ? DesktopHomeScreen : MobileHomeScreen),
          const Offset(0, -300),
        );
      }
      expect(title, findsOneWidget);
      expect(find.text('Cosmos Laundromat'), findsWidgets);
      if (mode == UiMode.tv) {
        expect(find.text('SAVED MAR 2025'), findsOneWidget);
      } else {
        expect(find.text('Open Series'), findsOneWidget);
        expect(find.text('Saved Mar 2025'), findsNWidgets(2));
      }
      await _finish(tester);
    });
  }

  const newEpisode = NewEpisodeItem(
    show_: ShowItem(imdbId: 'tt9000021', title: 'Open Series', numSeasons: 2),
    season: 2,
    episode: 5,
    episodeTitle: 'The Open Road',
    moreCount: 2,
    premiere: false,
  );

  for (final mode in UiMode.values) {
    testWidgets('${mode.name} Home shows New episodes first, with the episode to watch', (tester) async {
      if (mode == UiMode.tv) debugTvUiOverride = true;
      await _pumpApp(
        tester,
        mode,
        extra: [newEpisodesProvider.overrideWith((ref) async => const [newEpisode])],
      );
      await tester.pump(const Duration(milliseconds: 300));
      if (mode == UiMode.tv) {
        // The row arrives after the first focus landed on Spotlight; it sits
        // above it (first, as Continue Watching is empty). Its focused card
        // puts its kicker in the hero, in capitals.
        for (var i = 0; i < 4 && find.text('S02E05 · +2 MORE').evaluate().isEmpty; i++) {
          await _press(tester, LogicalKeyboardKey.arrowUp);
        }
        expect(find.text('S02E05 · +2 MORE'), findsOneWidget);
      } else {
        expect(find.text('New episodes'), findsOneWidget);
        expect(find.text('Open Series'), findsOneWidget);
        expect(find.text('S02E05 · +2 more'), findsOneWidget);
        // Before the other rows: above New Releases.
        final releases = find.text('New Releases');
        if (releases.evaluate().isNotEmpty) {
          expect(
            tester.getTopLeft(find.text('New episodes')).dy,
            lessThan(tester.getTopLeft(releases.first).dy),
          );
        }
      }
      await _finish(tester);
    });

    testWidgets('${mode.name} Home has no New episodes row when there is nothing new', (tester) async {
      if (mode == UiMode.tv) debugTvUiOverride = true;
      await _pumpApp(tester, mode, extra: [newEpisodesProvider.overrideWith((ref) async => const [])]);
      expect(find.text('New episodes'), findsNothing);
      expect(find.textContaining('S02E05'), findsNothing);
      await _finish(tester);
    });
  }

  testWidgets('desktop Home: New episodes stays away while loading, other rows show', (tester) async {
    final never = Completer<List<NewEpisodeItem>>();
    final entries = [
      LibraryEntry.fromStored(const StoredMediaItem(imdbId: 'tt9000011', isMovie: true, title: 'Cosmos Laundromat', numSeasons: 0, addedAt: 1742040000)),
    ];
    await _pumpApp(
      tester,
      UiMode.desktop,
      extra: [
        newEpisodesProvider.overrideWith((ref) => never.future),
        rediscoverProvider.overrideWithValue(entries),
      ],
    );
    expect(find.text('New episodes'), findsNothing);
    await tester.dragUntilVisible(find.text('Rediscover'), find.byType(DesktopHomeScreen), const Offset(0, -300));
    expect(find.text('Rediscover'), findsOneWidget);
    await _finish(tester);
  });

  testWidgets('desktop: a New episodes card opens the show at its episode', (tester) async {
    await _pumpApp(
      tester,
      UiMode.desktop,
      extra: [newEpisodesProvider.overrideWith((ref) async => const [newEpisode])],
    );
    // The poster is the tap target (the title sits under it).
    final card = find.ancestor(of: find.text('Open Series'), matching: find.byType(DesktopMediaCard));
    await tester.tapAt(tester.getTopLeft(card) + const Offset(60, 60));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 600));
    final screen = tester.widget<DesktopShowDetailsScreen>(find.byType(DesktopShowDetailsScreen));
    expect(screen.show.imdbId, 'tt9000021');
    expect(screen.requested, (season: 2, episode: 5));
    await _finish(tester);
  });

  testWidgets('TV Home: the remote moves along a row, the hero follows, Left opens the rail', (tester) async {
    debugTvUiOverride = true;
    await _pumpApp(tester, UiMode.tv);
    await tester.pump(const Duration(milliseconds: 300));

    // The first card has the focus and the hero describes it.
    expect(find.text('Synopsis of Sintel.'), findsOneWidget);
    expect(find.text('Settings'), findsNothing); // rail closed

    await _press(tester, LogicalKeyboardKey.arrowRight);
    expect(find.text('Synopsis of Tears of Steel.'), findsOneWidget);

    // Down: the next row (Top 10) starts at its first card.
    await _press(tester, LogicalKeyboardKey.arrowDown);
    expect(find.text('Synopsis of Big Buck Bunny.'), findsOneWidget);

    // Left on a row's first card opens the rail on Home.
    await _press(tester, LogicalKeyboardKey.arrowLeft);
    expect(find.text('Settings'), findsOneWidget);
    // Like phones, the TV has no Downloads page.
    expect(find.text('Downloads'), findsNothing);
    final primary = FocusManager.instance.primaryFocus;
    expect(primary?.debugLabel, 'tv-rail-home');

    // Right closes it and the focus goes back to the card.
    await _press(tester, LogicalKeyboardKey.arrowRight);
    expect(find.text('Settings'), findsNothing);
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
    expect(find.text('Settings'), findsNothing);
    final primary = FocusManager.instance.primaryFocus;
    expect(primary, isNotNull);
    expect(primary!.debugLabel, isNot(startsWith('tv-rail')));
    await _finish(tester);
  });

  testWidgets('TV search: OK opens the app keyboard, results follow the typing, Back keeps the search', (tester) async {
    debugTvUiOverride = true;
    final router = await _pumpApp(tester, UiMode.tv);
    router.go('/home/search');
    await tester.pumpAndSettle();
    expect(find.byType(TvSearchScreen), findsOneWidget);
    FocusManager.instance.rootScope.descendants.firstWhere((n) => n.debugLabel == 'tv-search-box').requestFocus();
    await tester.pump();

    await _press(tester, LogicalKeyboardKey.select);
    await tester.pumpAndSettle();
    expect(find.byType(TvKeyboard), findsOneWidget);
    expect(find.text('Search'), findsWidgets); // The Done key reads Search.
    expect(tester.testTextInput.isVisible, isFalse);

    // The remote types "qws": OK on "q", Right + OK, Down + OK.
    for (final key in [
      LogicalKeyboardKey.select,
      LogicalKeyboardKey.arrowRight,
      LogicalKeyboardKey.select,
      LogicalKeyboardKey.arrowDown,
      LogicalKeyboardKey.select,
    ]) {
      await tester.sendKeyEvent(key);
      await tester.pump();
    }
    expect(find.text('qws'), findsOneWidget); // In the field above the keyboard.
    String searchedFor() => tester.widget<TvTitlePage>(find.byType(TvTitlePage)).list as String;
    expect(searchedFor(), isEmpty);
    // Results show up once typing pauses, under the open keyboard.
    await tester.pump(const Duration(milliseconds: 700));
    expect(searchedFor(), 'qws');

    // Back closes the keyboard and keeps the search (in the address too).
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.byType(TvKeyboard), findsNothing);
    expect(router.routerDelegate.currentConfiguration.uri.toString(), '/home/search?q=qws');
    expect(searchedFor(), 'qws');
    expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-search-box');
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

  group('TV Settings', () {
    List<Override> settingsOverrides() => [
      settingsProvider.overrideWith(_MemorySettings.new),
      cacheStatsProvider.overrideWith((ref) async => const CacheStatsItem(path: '/cache', sizeBytes: 2048)),
    ];

    Future<void> openSettings(WidgetTester tester) async {
      debugTvUiOverride = true;
      final router = await _pumpApp(tester, UiMode.tv, extra: settingsOverrides());
      unawaited(router.push('/settings'));
      await tester.pumpAndSettle();
      expect(find.byType(TvSettingsScreen), findsOneWidget);
    }

    testWidgets('the rail has no Downloads and opens the TV Settings page', (tester) async {
      debugTvUiOverride = true;
      await _pumpApp(tester, UiMode.tv, extra: settingsOverrides());
      await tester.pump(const Duration(milliseconds: 300));
      await _press(tester, LogicalKeyboardKey.arrowLeft);
      expect(find.text('Downloads'), findsNothing);
      for (var i = 0; i < 5; i++) {
        await _press(tester, LogicalKeyboardKey.arrowDown);
      }
      expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-rail-settings');
      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      expect(find.byType(TvSettingsScreen), findsOneWidget);
      expect(find.byType(TvSettingsScreen), findsOneWidget);
      await _finish(tester);
    });

    for (final mode in [UiMode.tv, UiMode.desktop]) {
      testWidgets('/settings?section=sources opens on Sources & addons ($mode)', (tester) async {
        debugTvUiOverride = mode == UiMode.tv;
        final router = await _pumpApp(tester, mode, extra: settingsOverrides());
        unawaited(router.push('/settings?section=sources'));
        await tester.pumpAndSettle();
        // Listed on the left and shown as the open section's heading.
        expect(find.text('Sources & addons'), findsNWidgets(2));
        expect(find.text('Playback'), findsOneWidget);
        if (mode == UiMode.tv) {
          // The open section has focus, so moving on starts from there.
          expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-settings-section-3');
        }
        await _finish(tester);
      });
    }

    testWidgets('/settings?section=sources unfolds Sources & addons on phones', (tester) async {
      debugDesktopHostOverride = false;
      addTearDown(() => debugDesktopHostOverride = null);
      final router = await _pumpApp(tester, UiMode.mobile, extra: settingsOverrides());
      unawaited(router.push('/settings?section=sources'));
      await tester.pumpAndSettle();
      expect(find.byType(SourcesSettingsSection), findsOneWidget);
      await _finish(tester);
    });

    for (final mode in [UiMode.tv, UiMode.desktop]) {
      testWidgets('every Settings section has its own icon ($mode)', (tester) async {
        debugTvUiOverride = mode == UiMode.tv;
        final router = await _pumpApp(tester, mode, extra: settingsOverrides());
        unawaited(router.push('/settings'));
        await tester.pumpAndSettle();
        // Listed in the same row as the section's name.
        IconData? iconOf(String title) {
          final row = find.ancestor(of: find.text(title).first, matching: find.byType(Row)).first;
          return tester.widget<Icon>(find.descendant(of: row, matching: find.byType(Icon)).first).icon;
        }

        expect(iconOf('Sources & addons'), Icons.extension_outlined);
        expect(iconOf('Accounts'), Icons.person_outline_rounded);
        expect(iconOf('About'), Icons.info_outline_rounded);
        expect(settingsSectionIcons.toSet(), hasLength(10));
        await _finish(tester);
      });
    }

    testWidgets('moving down the sections shows each; OK on a switch flips it', (tester) async {
      await openSettings(tester);
      expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-settings-section-0');
      expect(find.text('Audio passthrough (HDMI / optical)'), findsOneWidget);

      await _press(tester, LogicalKeyboardKey.arrowDown);
      expect(find.text('Subtitle size'), findsOneWidget);
      expect(find.text('Audio passthrough (HDMI / optical)'), findsNothing);
      await _press(tester, LogicalKeyboardKey.arrowUp);

      // Right goes into the section's rows; Down to the switch, OK flips it.
      await _press(tester, LogicalKeyboardKey.arrowRight);
      expect(FocusManager.instance.primaryFocus?.debugLabel, isNot(startsWith('tv-settings-section')));
      final element = tester.element(find.byType(TvSettingsScreen));
      final container = ProviderScope.containerOf(element);
      expect(container.read(settingsProvider).audioPassthrough, isFalse);
      await _press(tester, LogicalKeyboardKey.arrowDown);
      await _press(tester, LogicalKeyboardKey.select);
      expect(container.read(settingsProvider).audioPassthrough, isTrue);
      // No switches on TV for options that need kept downloads.
      expect(find.text('Download next episode in advance'), findsNothing);

      // Down past the last row stays in Playback (it used to land on a section
      // in the list and switch to it).
      for (var i = 0; i < 5; i++) {
        await _press(tester, LogicalKeyboardKey.arrowDown);
      }
      expect(FocusManager.instance.primaryFocus?.debugLabel, isNot(startsWith('tv-settings-section')));
      expect(find.text('Audio passthrough (HDMI / optical)'), findsOneWidget);
      for (var i = 0; i < 2; i++) {
        await _press(tester, LogicalKeyboardKey.arrowUp);
      }

      // Left goes back to the section shown, not the one beside the row.
      await _press(tester, LogicalKeyboardKey.arrowLeft);
      expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-settings-section-0');
      expect(find.byType(TvSettingsScreen), findsOneWidget);
      await _finish(tester);
    });

    testWidgets('Accounts on TV: phone setup and two status rows, no key fields', (tester) async {
      debugTvUiOverride = true;
      final router = await _pumpApp(
        tester,
        UiMode.tv,
        extra: [
          ...settingsOverrides(),
          traktStatusProvider.overrideWith(
            (ref) async => const accounts_api.TraktStatusItem(
              configured: true,
              customKeys: true,
              hasBuildKeys: false,
              connected: true,
              username: 'sintel',
            ),
          ),
          openSubtitlesStatusProvider.overrideWith(
            (ref) async => const accounts_api.OpenSubtitlesStatusItem(
              configured: false,
              customApiKey: false,
              hasBuildKey: false,
              signedIn: false,
              vip: false,
              allowedDownloads: 0,
            ),
          ),
        ],
      );
      unawaited(router.push('/settings'));
      await tester.pumpAndSettle();
      for (var i = 0; i < 5; i++) {
        await _press(tester, LogicalKeyboardKey.arrowDown);
      }
      await tester.pumpAndSettle();
      expect(find.text('Set up from your phone'), findsOneWidget);
      expect(find.widgetWithText(TvPanelRow, 'Trakt'), findsOneWidget);
      expect(find.text('Connected as sintel'), findsOneWidget);
      expect(find.widgetWithText(TvPanelRow, 'OpenSubtitles.com'), findsOneWidget);
      expect(find.text('Not set up'), findsOneWidget);
      // The desktop cards (Client ID / API key fields) are not on TV.
      expect(find.byType(TextField), findsNothing);

      // OK on the connected Trakt row offers Sync now (focused) and Disconnect.
      await _press(tester, LogicalKeyboardKey.select); // into the rows
      await _press(tester, LogicalKeyboardKey.arrowDown); // Trakt
      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      expect(find.widgetWithText(TvPanelRow, 'Sync now'), findsOneWidget);
      final focused = FocusManager.instance.primaryFocus?.context?.findAncestorWidgetOfExactType<TvPanelRow>();
      expect(focused?.title, 'Sync now');

      // Disconnect asks first.
      await _press(tester, LogicalKeyboardKey.arrowDown);
      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      expect(find.text('Disconnect Trakt?'), findsOneWidget);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.text('Disconnect Trakt?'), findsNothing);

      // Sync now runs and its result shows on the Trakt row (no Rust here: it fails).
      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      await _press(tester, LogicalKeyboardKey.select); // Sync now
      await tester.pumpAndSettle();
      expect(find.textContaining('Sync failed'), findsOneWidget);

      // The row has room for one line; its panel shows the whole result.
      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      expect(
        find.descendant(of: find.byType(TvPanelBody), matching: find.textContaining('Sync failed')),
        findsOneWidget,
      );
      await _finish(tester);
    });

    for (final locale in AppLocalizations.supportedLocales) {
      testWidgets('the longest Trakt sync result fits the panel ($locale)', (tester) async {
        final l = lookupAppLocalizations(locale);
        currentL10n = l;
        addTearDown(() => currentL10n = lookupAppLocalizations(const Locale('en')));
        final result = describeTraktSync(
          accounts_api.TraktSyncReportItem(
            importedBookmarks: 120,
            importedWatched: 555,
            importedEpisodes: 5299,
            importedShows: 67,
            pushedBookmarks: 12,
            pushedWatched: 34,
            pushedEpisodes: 560,
            pushedShows: 7,
            removedHere: 0,
            removedOnTrakt: 0,
            notFound: [
              for (var i = 1; i <= 9; i++)
                accounts_api.TraktNotFoundItem(title: 'A Series With a Rather Long Name $i', episodes: 100 * i),
            ],
          ),
        );
        tester.view
          ..physicalSize = const Size(1920, 1080)
          ..devicePixelRatio = 2;
        addTearDown(tester.view.reset);
        await tester.pumpWidget(
          MaterialApp(
            locale: locale,
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: Builder(
              builder: (context) => TextButton(
                onPressed: () => showTvSidePanel<void>(
                  context,
                  width: 400,
                  builder: (_) => TvPanelBody(
                    title: 'Trakt',
                    body: '${l.connectedAs('sintel')}\n\n$result',
                    rows: [
                      TvPanelRow(title: l.syncNow, autofocus: true, onPressed: () {}),
                      TvPanelRow(title: l.disconnect, onPressed: () {}),
                      TvPanelRow(title: l.cancel, onPressed: () {}),
                    ],
                  ),
                ),
                child: const Text('open'),
              ),
            ),
          ),
        );
        await tester.tap(find.text('open'));
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull, reason: 'no overflow');
        expect(tester.getRect(find.widgetWithText(TvPanelRow, l.cancel)).bottom, lessThanOrEqualTo(540));
      });
    }

    testWidgets('a choice opens a side panel on the current value; Back goes rows, sections, out', (tester) async {
      await openSettings(tester);
      await _press(tester, LogicalKeyboardKey.arrowDown); // Subtitles
      await _press(tester, LogicalKeyboardKey.select); // into its rows
      await _press(tester, LogicalKeyboardKey.arrowDown); // Subtitle size
      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();

      // The panel lists the sizes with the current one focused.
      expect(find.text('Large (125%)'), findsOneWidget);
      final focusedRow = FocusManager.instance.primaryFocus?.context?.findAncestorWidgetOfExactType<TvPanelRow>();
      expect(focusedRow?.title, 'Medium (100%)');
      await _press(tester, LogicalKeyboardKey.arrowDown);
      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      final container = ProviderScope.containerOf(tester.element(find.byType(TvSettingsScreen)));
      expect(container.read(settingsProvider).subtitleScalePct, 125);
      expect(find.text('Large (125%)'), findsOneWidget); // the row's value

      // Back: rows -> section list -> out of Settings.
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-settings-section-1');
      expect(find.byType(TvSettingsScreen), findsOneWidget);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.byType(TvSettingsScreen), findsNothing);
      await _finish(tester);
    });

    testWidgets('clearing the cache asks first, with Cancel focused', (tester) async {
      debugTvUiOverride = true;
      var cleared = 0;
      tester.view.physicalSize = const Size(1920, 1080);
      tester.view.devicePixelRatio = 2;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        ProviderScope(
          overrides: [..._overrides, ...settingsOverrides()],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            actions: tvAppActions,
            home: TvSettingsScreen(
              clearCacheAction: () async {
                cleared++;
                return 2048;
              },
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      for (var i = 0; i < 7; i++) {
        await _press(tester, LogicalKeyboardKey.arrowDown); // Storage & cache
      }
      expect(find.text('Clear cache'), findsOneWidget);
      // No "Keep downloaded files" on TV: videos are always deleted after playback.
      expect(find.text('Keep downloaded files after playback'), findsNothing);
      await _press(tester, LogicalKeyboardKey.arrowRight); // Clear cache
      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      expect(find.text('Cancel'), findsOneWidget);

      // OK on the focused Cancel keeps the cache.
      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      expect(cleared, 0);

      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      await _press(tester, LogicalKeyboardKey.arrowDown);
      await _press(tester, LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      expect(cleared, 1);
      await tester.pumpWidget(const SizedBox());
    });
  });
}
