import 'dart:async';

import 'package:flutter/foundation.dart' show defaultTargetPlatform;
import 'package:flutter/gestures.dart' show kDoubleTapTimeout;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../features/browse/application/browse_providers.dart';
import '../features/diagnostics/application/error_report.dart';
import '../features/diagnostics/presentation/error_notice_host.dart';
import '../features/browse/application/library_providers.dart';
import '../features/browse/application/release.dart';
import '../features/downloads/application/drop_providers.dart';
import '../features/player/presentation/player_screen.dart';
import '../features/search/presentation/search_actions.dart' show kSearchRoute;
import '../features/update/presentation/update_notice_host.dart';
import '../l10n/l10n.dart';
import '../src/rust/api/catalog.dart' as catalog;
import '../features/details/application/show_route.dart';
import '../src/rust/api/types.dart';
import '../ui/desktop/desktop_browse_screen.dart';
import '../ui/desktop/desktop_downloads_screen.dart';
import '../ui/desktop/desktop_drop_host.dart';
import '../ui/desktop/desktop_home_screen.dart';
import '../ui/desktop/desktop_movie_details.dart';
import '../ui/desktop/desktop_search_screen.dart';
import '../ui/desktop/desktop_settings_screen.dart';
import '../ui/desktop/desktop_shell.dart';
import '../ui/desktop/desktop_show_details.dart';
import '../ui/desktop/mini_player_window.dart';
import '../ui/mobile/mobile_browse_screen.dart';
import '../ui/mobile/mobile_details_screens.dart';
import '../ui/mobile/mobile_home_screen.dart';
import '../ui/mobile/mobile_search_screen.dart';
import '../ui/mobile/mobile_shell.dart';
import '../ui/theme/phoenix_focus.dart';
import '../ui/theme/phoenix_frost_backdrop.dart';
import '../ui/theme/phoenix_redrawn_blur.dart' show PhoenixOpaquePage;
import '../ui/theme/phoenix_theme.dart';
import '../ui/tv/tv_browse_screen.dart';
import '../ui/tv/tv_home_screen.dart';
import '../ui/tv/tv_library_screen.dart';
import '../ui/tv/tv_movie_screen.dart';
import '../ui/tv/tv_search_screen.dart';
import '../ui/tv/tv_settings_screen.dart';
import '../ui/tv/tv_show_screen.dart';
import '../ui/tv/tv_shell.dart';
import '../ui/tv/tv_watch_next.dart';
import 'top_route.dart';

export '../ui/theme/phoenix_theme.dart' show phoenixTheme;

/// Builds a router bound to the active platform UI surface ([UiMode.desktop] /
/// [UiMode.tv] vs [UiMode.mobile]). Uses [StatefulShellRoute.indexedStack] so switching tabs
/// keeps every view, scroll position, and GPU poster cache alive for instant
/// zero-lag tab transitions.
GoRouter createPhoenixRouter(UiMode mode) {
  // Android TV has its own shell (side rail), Home, Movies, Series and search
  // (`ui/tv`) and uses the desktop screens for everything else.
  final isTv = mode == UiMode.tv;
  final isDesktop = mode.isBigScreen;
  Widget shell(BuildContext context, GoRouterState state, StatefulNavigationShell navigationShell) {
    if (isTv) {
      return TvShell(
        location: state.uri.path,
        onSelectBranch: (i) => navigationShell.goBranch(i, initialLocation: i == navigationShell.currentIndex),
        child: navigationShell,
      );
    }
    return isDesktop
        ? DesktopShell(
            location: state.uri.path,
            query: state.uri.queryParameters['q'],
            onSelectBranch: (i) => navigationShell.goBranch(i),
            child: navigationShell,
          )
        : MobileLiquidGlassShell(
            location: state.uri.path,
            child: navigationShell,
          );
  }

  // Title pages, Settings and Downloads. iPhone and iPad: the system's own slide,
  // with the drag from the left edge to go back. The player keeps the fade: an
  // edge drag there would close the video instead of seeking.
  final iosPages = mode == UiMode.mobile && defaultTargetPlatform == TargetPlatform.iOS;
  Page<void> subpage(LocalKey key, Widget child, {bool opaque = true}) => iosPages
      ? MaterialPage<void>(key: key, child: _OpeningPage(opaque: opaque, child: child))
      : _cinemaTransition(key, child, opaque: opaque);

  final branches = <StatefulShellBranch>[
    StatefulShellBranch(
      routes: [
        GoRoute(
          path: '/home',
          pageBuilder: (_, state) => NoTransitionPage(
            key: state.pageKey,
            child: isTv
                ? const TvHomeScreen()
                : isDesktop
                    ? const DesktopHomeScreen()
                    : const MobileHomeScreen(),
          ),
        ),
      ],
    ),
    StatefulShellBranch(
      routes: [
        GoRoute(
          path: '/movies',
          pageBuilder: (_, state) => NoTransitionPage(
            key: state.pageKey,
            child: isTv
                ? const TvBrowseScreen(kind: BrowseKind.movies)
                : isDesktop
                ? const DesktopBrowseScreen(
                    key: ValueKey('desktop-movies'),
                    kind: BrowseKind.movies,
                  )
                : const MobileBrowseScreen(
                    key: ValueKey('mobile-movies'),
                    kind: BrowseKind.movies,
                  ),
          ),
        ),
      ],
    ),
    StatefulShellBranch(
      routes: [
        GoRoute(
          path: '/shows',
          pageBuilder: (_, state) => NoTransitionPage(
            key: state.pageKey,
            child: isTv
                ? const TvBrowseScreen(kind: BrowseKind.shows)
                : isDesktop
                ? const DesktopBrowseScreen(
                    key: ValueKey('desktop-shows'),
                    kind: BrowseKind.shows,
                  )
                : const MobileBrowseScreen(
                    key: ValueKey('mobile-shows'),
                    kind: BrowseKind.shows,
                  ),
          ),
        ),
      ],
    ),
    // Phones: the Search tab, and the page with what it found.
    if (!isDesktop)
      StatefulShellBranch(
        routes: [
          GoRoute(
            path: kSearchRoute,
            pageBuilder: (_, state) => NoTransitionPage(key: state.pageKey, child: const MobileSearchScreen()),
            routes: [
              GoRoute(
                path: 'results',
                pageBuilder: (_, state) => subpage(
                  state.pageKey,
                  MobileSearchResultsScreen(query: state.uri.queryParameters['q'] ?? ''),
                  opaque: false, // The shell's wallpaper is its background.
                ),
              ),
            ],
          ),
        ],
      ),
    StatefulShellBranch(
      routes: [
        GoRoute(
          path: '/favorites',
          pageBuilder: (_, state) => NoTransitionPage(
            key: state.pageKey,
            child: isTv
                ? const TvLibraryScreen(watched: false)
                : isDesktop
                ? const DesktopLibraryScreen(watched: false)
                : const MobileLibraryScreen(),
          ),
        ),
      ],
    ),
    StatefulShellBranch(
      routes: [
        GoRoute(
          path: '/watched',
          pageBuilder: (_, state) => NoTransitionPage(
            key: state.pageKey,
            child: isTv
                ? const TvLibraryScreen(watched: true)
                : isDesktop
                ? const DesktopLibraryScreen(watched: true)
                : const MobileLibraryScreen(initialWatched: true),
          ),
        ),
      ],
    ),
    // The search page of desktop and TV: movies and series together. Not below
    // Home, which would then open on the last search. Last, as the header and
    // the rail count the pages before it.
    if (isDesktop)
      StatefulShellBranch(
        routes: [
          GoRoute(
            path: kSearchRoute,
            pageBuilder: (_, state) => NoTransitionPage(
              key: state.pageKey,
              child: isTv
                  ? TvSearchScreen(query: state.uri.queryParameters['q'] ?? '')
                  : DesktopSearchScreen(query: state.uri.queryParameters['q'] ?? ''),
            ),
          ),
        ],
      ),
  ];
  return GoRouter(
    initialLocation: '/home',
    routes: [
      if (isTv)
        StatefulShellRoute(
          builder: shell,
          navigatorContainerBuilder: tvBranchContainer,
          branches: branches,
        )
      else
        StatefulShellRoute.indexedStack(builder: shell, branches: branches),
      GoRoute(
        path: '/movie',
        pageBuilder: (_, state) {
          final movie = state.extra! as MovieItem;
          return subpage(
            state.pageKey,
            isTv
                ? TvMovieScreen(movie: movie)
                : isDesktop
                ? DesktopMovieDetailsScreen(movie: movie)
                : MobileMovieDetailsScreen(movie: movie),
          );
        },
      ),
      GoRoute(
        path: '/show',
        pageBuilder: (_, state) {
          final extra = state.extra!;
          final route = extra is ShowRoute ? extra : ShowRoute(extra as ShowItem);
          final show = route.show;
          final requested = route.requested;
          return subpage(
            state.pageKey,
            isTv
                ? TvShowScreen(show: show, requested: requested)
                : isDesktop
                ? DesktopShowDetailsScreen(show: show, requested: requested)
                : MobileShowDetailsScreen(show: show, requested: requested),
          );
        },
      ),
      GoRoute(
        path: '/downloads',
        pageBuilder: (_, state) => subpage(state.pageKey, const DesktopDownloadsScreen()),
      ),
      GoRoute(
        path: '/settings',
        pageBuilder: (_, state) {
          // `/settings?section=sources` opens on Sources & addons.
          final sources = state.uri.queryParameters['section'] == 'sources';
          return subpage(
            state.pageKey,
            isTv ? TvSettingsScreen(openSources: sources) : DesktopSettingsScreen(openSources: sources),
          );
        },
      ),
      GoRoute(
        path: '/player',
        pageBuilder: (_, state) => _cinemaTransition(
          state.pageKey,
          PlayerScreen(request: state.extra! as PlayRequest),
        ),
      ),
    ],
  );
}

/// A page that takes no clicks for a moment after it opened. The second one of a
/// double-click on a poster would press what is there on the new page, such as
/// Mark watched.
class _OpeningPage extends StatefulWidget {
  const _OpeningPage({required this.opaque, required this.child});

  /// Whether it has a background, so the page below doesn't show through.
  final bool opaque;
  final Widget child;

  @override
  State<_OpeningPage> createState() => _OpeningPageState();
}

class _OpeningPageState extends State<_OpeningPage> with SingleTickerProviderStateMixin {
  late final AnimationController _opening = AnimationController(
    vsync: this,
    duration: kDoubleTapTimeout,
    // As long with the system's animations turned off.
    animationBehavior: AnimationBehavior.preserve,
  );

  @override
  void initState() {
    super.initState();
    _opening
      ..addStatusListener((_) => setState(() {}))
      ..forward();
  }

  @override
  void dispose() {
    _opening.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final page = AbsorbPointer(absorbing: !_opening.isCompleted, child: widget.child);
    return widget.opaque ? PhoenixOpaquePage(child: page) : page;
  }
}

/// Crisp, restrained fade + subtle 14px glide (no heavy full-screen scale).
CustomTransitionPage<void> _cinemaTransition(LocalKey key, Widget child, {bool opaque = true}) {
  return CustomTransitionPage<void>(
    key: key,
    transitionDuration: const Duration(milliseconds: 220),
    reverseTransitionDuration: const Duration(milliseconds: 160),
    child: _OpeningPage(opaque: opaque, child: child),
    transitionsBuilder: (_, animation, _, child) {
      final fade = CurvedAnimation(parent: animation, curve: Curves.easeOutCubic);
      final slide = Tween<Offset>(
        begin: const Offset(0, 0.016),
        end: Offset.zero,
      ).animate(CurvedAnimation(parent: animation, curve: Curves.easeOutQuart));
      return FadeTransition(
        opacity: fade,
        child: SlideTransition(position: slide, child: child),
      );
    },
  );
}

/// Playback requested on the command line
/// (`--play <magnet> [--title <name>] [--imdb <ttID>]`; `--imdb` enables
/// OpenSubtitles and progress saving like a catalog Watch Now),
/// consumed once after the first frame. Lets testers open the real
/// [PlayerScreen] route (pushed over `/home`, like a normal Watch Now) without
/// clicking through the UI.
PlayRequest? launchPlayRequest;

/// Movie details requested on the command line (`--open-movie <imdbId>`),
/// opened once after the first frame (same test hook idea as `--play`).
String? launchMovieImdbId;

/// Show details requested on the command line (`--open-show <imdbId>`).
String? launchShowImdbId;

/// Parses `--open-movie <imdbId>` (or another [flag] such as `--open-show`);
/// null when absent or not an IMDb id.
String? parseLaunchMovieId(List<String> args, {String flag = '--open-movie'}) {
  final i = args.indexOf(flag);
  if (i < 0 || i + 1 >= args.length) return null;
  final id = args[i + 1].trim();
  return RegExp(r'^tt\d+$').hasMatch(id) ? id : null;
}

/// Parses `--play <magnet>` / `--title <name>` from the process arguments.
/// Returns null when `--play` is absent or not followed by a value.
PlayRequest? parseLaunchPlayRequest(List<String> args) {
  String? valueOf(String flag) {
    final i = args.indexOf(flag);
    if (i < 0 || i + 1 >= args.length) return null;
    final v = args[i + 1].trim();
    return v.isEmpty ? null : v;
  }

  final magnet = valueOf('--play');
  if (magnet == null) return null;
  final season = int.tryParse(valueOf('--season') ?? '');
  final episode = int.tryParse(valueOf('--episode') ?? '');
  final series = season != null && season >= 0 && episode != null && episode > 0;
  final imdbId = parseLaunchMovieId(['--open-movie', valueOf('--imdb') ?? '']);
  final title = valueOf('--title') ?? currentL10n.commandLineStream;
  return PlayRequest(
    season: series ? season : null,
    episode: series ? episode : null,
    title: title,
    source: SourceItem(magnet: magnet, quality: 'auto', height: 0, seeds: 0, peers: 0),
    imdbId: imdbId,
    mediaSnapshot: imdbId == null ? null : StoredMediaItem(
      imdbId: imdbId,
      isMovie: !series,
      title: title,
      numSeasons: 0,
      addedAt: 0,
    ),
  );
}

/// Opens what a start of the app asked for: a film to [play], or the page of a movie or
/// show.
Future<void> _openRequested(
  GoRouter router, {
  PlayRequest? play,
  String? movieId,
  String? showId,
}) async {
  if (play != null) {
    // One film at a time: a start may ask for one while another plays.
    unawaited(
      topRoutePath(router) == '/player'
          ? router.pushReplacement<void>('/player', extra: play)
          : router.push<void>('/player', extra: play),
    );
  }
  try {
    if (movieId != null) {
      final movie = await catalog.movieDetail(imdbId: movieId);
      unawaited(router.push('/movie', extra: movie));
    }
    if (showId != null) {
      final detail = await catalog.showDetail(imdbId: showId);
      unawaited(router.push('/show', extra: detail.show_));
    }
  } catch (_) {
    debugPrint('A requested page failed to load');
  }
}

/// The same for a later start of the app, which Windows hands over to this one.
void _openArguments(GoRouter router, List<String> arguments) {
  final play = parseLaunchPlayRequest(arguments);
  final movieId = parseLaunchMovieId(arguments);
  final showId = parseLaunchMovieId(arguments, flag: '--open-show');
  if (play == null && movieId == null && showId == null) return;
  MiniPlayerWindow.leaveForPage();
  unawaited(_openRequested(router, play: play, movieId: movieId, showId: showId));
}

final _routerProvider = Provider<GoRouter>((ref) {
  final mode = ref.watch(uiModeProvider);
  final router = createPhoenixRouter(mode);
  ref.onDispose(router.dispose);
  final play = launchPlayRequest;
  final movieId = launchMovieImdbId;
  final showId = launchShowImdbId;
  launchPlayRequest = null;
  launchMovieImdbId = null;
  launchShowImdbId = null;
  WidgetsBinding.instance.addPostFrameCallback((_) {
    unawaited(_openRequested(router, play: play, movieId: movieId, showId: showId));
  });
  final torrentPath = launchTorrentPath;
  if (torrentPath != null) {
    launchTorrentPath = null;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      ref.read(droppedTorrentProvider.notifier).submit(torrentPath);
      unawaited(router.push('/downloads'));
    });
  }
  return router;
});

/// The app-wide [ScaffoldMessenger] (snack bars that are not tied to one screen).
final GlobalKey<ScaffoldMessengerState> appMessengerKey = GlobalKey<ScaffoldMessengerState>();

/// Root widget.
class PhoenixApp extends ConsumerWidget {
  const PhoenixApp({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    ref.listen(libraryWriteFailureProvider, (_, _) {
      showErrorNotice(currentL10n.libraryWriteFailed);
    });
    ref.watch(todayOnResumeProvider);
    final router = ref.watch(_routerProvider);
    final uiLanguage = ref.watch(settingsProvider.select((s) => s.uiLanguage));
    final locale = resolveUiLocale(
      uiLanguage,
      WidgetsBinding.instance.platformDispatcher.locales,
    );
    // Code without a BuildContext (providers, OSD text) reads currentL10n; set it
    // before the tree below rebuilds with the new locale.
    currentL10n = lookupAppLocalizations(locale);
    return MaterialApp.router(
      title: 'Phoenix Player',
      debugShowCheckedModeBanner: false,
      theme: phoenixTheme(),
      locale: locale,
      supportedLocales: AppLocalizations.supportedLocales,
      localizationsDelegates: phoenixLocalizationsDelegates,
      routerConfig: router,
      // TV: the D-pad moves to the nearest control across the top bar and the page.
      actions: isTvUi ? tvAppActions : null,
      scaffoldMessengerKey: appMessengerKey,
      // The screen frosted popups snapshot under Impeller (PhoenixFrostBackdrop).
      builder: (_, child) => PhoenixBackdropRoot(
        // The app-wide error notice (features/diagnostics), above every screen.
        child: ErrorNoticeHost(
          child: UpdateNoticeHost(
          messengerKey: appMessengerKey,
          router: router,
          child: DesktopDropHost(
            router: router,
            open: (arguments) => _openArguments(router, arguments),
            // Android TV: the home screen's Watch Next row follows Continue Watching.
            child: isTvUi
                ? TvWatchNextHost(router: router, child: child ?? const SizedBox.shrink())
                : child ?? const SizedBox.shrink(),
            ),
          ),
        ),
      ),
    );
  }
}
