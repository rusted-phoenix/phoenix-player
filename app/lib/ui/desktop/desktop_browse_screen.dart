import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/stray_clicks.dart';
import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/library_view.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../features/browse/application/release.dart';
import '../../src/rust/api/catalog.dart' as catalog;
import '../../src/rust/api/types.dart';
import '../theme/phoenix_beside_or_below.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_menu.dart';
import '../theme/phoenix_theme.dart';
import 'desktop_media_card.dart';
import 'details_common.dart' show FilterPill;
import 'desktop_shell.dart' show BrowseSortMenu, BrowseStudioMenu, BrowseThemeChip, BrowseYearMenu;
import 'desktop_wallpaper.dart';
import '../../l10n/l10n.dart';
import '../../features/diagnostics/application/error_report.dart';
import '../../features/diagnostics/presentation/phoenix_error_text.dart';

/// Counts the titles chosen to be opened: only the last one still may.
int _chosen = 0;

/// Tells, once a title is looked up, whether the user still waits for it: on
/// the same active route and with nothing else chosen since.
bool Function() whileWaitingFor(BuildContext context) {
  final chosen = ++_chosen;
  final router = GoRouter.of(context).routerDelegate;
  final page = router.currentConfiguration;
  final route = ModalRoute.of(context);
  return () =>
      context.mounted &&
      chosen == _chosen &&
      router.currentConfiguration == page &&
      (route == null || route.isCurrent);
}

/// Opens a persisted [LibraryEntry], fetching full live movie torrents when
/// loaded from disk after an app restart. Such a movie is given up when the
/// user goes on with something else meanwhile.
Future<void> openLibraryEntry(BuildContext context, LibraryEntry entry) async {
  final waiting = whileWaitingFor(context);
  if (entry.movie != null) {
    await context.push('/movie', extra: entry.movie!);
    return;
  }
  if (entry.show != null) {
    await context.push('/show', extra: entry.show!);
    return;
  }
  if (entry.isMovie) {
    final full = await loadStoredMovie(ProviderScope.containerOf(context, listen: false), entry.stored);
    if (full != null && waiting() && context.mounted) await context.push('/movie', extra: full);
  }
}

/// The full movie behind a saved one; `null` after telling the user that it
/// couldn't be loaded.
Future<MovieItem?> loadStoredMovie(ProviderContainer container, StoredMediaItem stored) async {
  try {
    final full = await catalog.movieDetail(imdbId: stored.imdbId);
    container.read(freshReleasesProvider.notifier).note(full, listed: stored.release);
    return full;
  } catch (e) {
    reportError('browse', e, describe: (reason) => currentL10n.couldNotLoadTitle(stored.title, reason));
    return null;
  }
}

/// Backdrop URL of a browse item (`MovieItem` or `ShowItem`).
String? browseFanartOf(Object item) => switch (item) {
      MovieItem m => m.fanart,
      ShowItem s => s.fanart,
      _ => null,
    };

/// Poster URL of a browse item (`MovieItem` or `ShowItem`).
String? browsePosterOf(Object item) => switch (item) {
      MovieItem m => m.poster,
      ShowItem s => s.poster,
      _ => null,
    };

/// Decodes the first [perKind] posters of the Movies and Series grids (current
/// filters) into the in-memory image cache, a few at a time, so opening either
/// tab shows posters at once instead of loading them in. Page 1 is usually a
/// cache hit: Home fetched the same listings.
Future<void> warmUpBrowsePosters(
  BuildContext context,
  WidgetRef ref, {
  int perKind = 30,
  int decodeWidth = kPosterDecodeWidth,
}) async {
  for (final kind in BrowseKind.values) {
    if (!context.mounted) return;
    final query = ref.read(browseFilterProvider(kind)).toQuery(kind, tmdb: ref.read(usesTmdbProvider));
    final BrowsePage page;
    try {
      page = await ref.read(browseProvider(query).future);
    } catch (_) {
      continue;
    }
    final urls = [for (final item in page.items.take(perKind)) ?browsePosterOf(item)];
    for (var i = 0; i < urls.length; i += 6) {
      if (!context.mounted) return;
      await Future.wait([
        for (final url in urls.skip(i).take(6))
          precacheImage(
            PhoenixNetworkImage.provider(url, decodeWidth),
            context,
            onError: (_, _) {},
          ),
      ]);
    }
  }
}

/// Widescreen Cinema Noir browse grid with crisp typography and endless scroll.
class DesktopBrowseScreen extends ConsumerWidget {
  const DesktopBrowseScreen({super.key, required this.kind});

  final BrowseKind kind;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final filter = ref.watch(browseFilterProvider(kind));
    final tmdb = ref.watch(usesTmdbProvider);
    final query = filter.toQuery(kind, tmdb: tmdb);
    final config = watchBrowseConfig(ref, query);
    final page = resolveBrowsePage(ref.watch(browseProvider(query)), config);
    final activePage = page.whenOrNull(data: (p) => p);

    final l = context.l10n;
    final kicker = kind == BrowseKind.movies ? l.navMovies : l.navSeries;
    final genres = ref.watch(genresProvider(kind)).value ?? const <GenreItem>[];
    final years = ref.watch(yearsProvider(kind)).value ?? const <String>[];
    final sort = filter.sortFor(tmdb: tmdb);
    final showsYear = filter.showsYear(tmdb: tmdb);
    final showsGenres = filter.showsGenres(tmdb: tmdb);
    // TMDB: null is All years. Legacy's Newest shows one year: the picked
    // one, else the newest the catalog has.
    final year = tmdb ? query.year : query.year ?? years.firstOrNull;
    final studios = tmdb ? ref.watch(studiosProvider(kind)).value ?? const <StudioItem>[] : const <StudioItem>[];
    final studioName = studioNameOf(query.studio, studios);
    final heading = browseHeading(l, filter, tmdb: tmdb, year: year, studioName: studioName);
    final filterNotifier = ref.read(browseFilterProvider(kind).notifier);
    final tab = kind == BrowseKind.movies ? '/movies' : '/shows';
    final first = activePage?.items.firstOrNull;

    // The heading, menus and genre chips stay whatever the list shows, so an
    // empty result (a studio with no film in a genre) or an error never leaves
    // the page without a way to change the filters.
    final Widget? state = page.when(
      loading: () => const SizedBox(
        width: 22,
        height: 22,
        child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textSecondary),
      ),
      error: (e, _) => Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Icon(Icons.cloud_off_rounded, size: 36, color: PhoenixColors.textMuted),
          const SizedBox(height: 12),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 32),
            child: PhoenixErrorText.error(e, source: 'browse', center: true),
          ),
          const SizedBox(height: 16),
          PhoenixGoldButton(
            label: l.retry,
            icon: Icons.refresh_rounded,
            onPressed: () => ref.invalidate(browseProvider(query)),
          ),
        ],
      ),
      data: (p) => p.items.isEmpty
          ? Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  l.nothingFound,
                  style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.bodyLarge),
                ),
                const SizedBox(height: 6),
                Text(
                  l.nothingFoundHint,
                  style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.body),
                ),
                if (p.needsManualLoadMore) ...[
                  const SizedBox(height: 16),
                  PhoenixGoldButton(
                    label: p.loadMoreFailed ? l.retry : l.browseLoadMore,
                    icon: p.loadMoreFailed ? Icons.refresh_rounded : Icons.expand_more_rounded,
                    onPressed: () => ref.read(browseProvider(query).notifier).loadMoreManually(),
                  ),
                ],
              ],
            )
          : null,
    );
    final items = activePage?.items ?? const <Object>[];
    final showLoadMoreFooter = activePage != null && items.isNotEmpty && activePage.needsManualLoadMore;
    final loadMoreFailed = activePage?.loadMoreFailed ?? false;

    final scroll = CustomScrollView(
      scrollCacheExtent: const ScrollCacheExtent.pixels(800),
      slivers: [
        SliverPadding(
          padding: EdgeInsets.fromLTRB(
            PhoenixMetrics.pageGutter,
            ShellPageInset.of(context),
            PhoenixMetrics.pageGutter,
            22,
          ),
          sliver: SliverToBoxAdapter(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                // The first title's art is this tab's blurred wallpaper.
                SetShellWallpaper(
                  tab: tab,
                  url: first == null ? null : browseFanartOf(first) ?? browsePosterOf(first),
                ),
                // The menus go below the heading where large text leaves it no room beside them.
                PhoenixBesideOrBelow(
                  lines: 1,
                  gap: 16,
                  gapBelow: 14,
                  atBottom: true,
                  name: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      PhoenixEyebrow(kicker),
                      const SizedBox(height: 4),
                      Text(
                        heading,
                        style: const TextStyle(
                          color: PhoenixColors.textPrimary,
                          fontSize: PhoenixType.display,
                          fontWeight: FontWeight.w800,
                          letterSpacing: -0.8,
                        ),
                      ),
                    ],
                  ),
                  actions: Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      if (query.theme case final theme?)
                        ClickTarget(
                          'browse-theme-chip',
                          child: BrowseThemeChip(
                            label: themeLabel(l, theme) ?? theme,
                            onRemove: () => filterNotifier.setTheme(null),
                          ),
                        ),
                      if (studios.isNotEmpty)
                        BrowseStudioMenu(
                          studios: studios,
                          selected: query.studio,
                          onSelected: filterNotifier.setStudio,
                        ),
                      if (showsYear && (tmdb || year != null))
                        BrowseYearMenu(
                          years: [if (tmdb) null, ...years],
                          selected: year,
                          onSelected: filterNotifier.setYear,
                        ),
                      BrowseSortMenu(selected: sort, tmdb: tmdb, onSelected: filterNotifier.setSort),
                    ],
                  ),
                ),
                // Legacy's Newest can't be filtered by genre (the catalog takes a year there).
                if (genres.isNotEmpty && showsGenres) ...[
                  const SizedBox(height: 18),
                  // Genres as one row of glass chips (ember = active).
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      FilterPill(
                        label: l.filterAll,
                        active: filter.genre == null,
                        onTap: () => filterNotifier.setGenre(null),
                      ),
                      for (final g in genres)
                        FilterPill(
                          label: genreLabel(l, g.title),
                          active: filter.genre == g.key,
                          onTap: () => filterNotifier.setGenre(g.key),
                        ),
                    ],
                  ),
                ],
              ],
            ),
          ),
        ),
        if (state != null)
          SliverFillRemaining(
            hasScrollBody: false,
            child: Padding(
              padding: const EdgeInsets.only(bottom: 96),
              child: Center(child: state),
            ),
          )
        else ...[
          SliverPadding(
            padding: EdgeInsets.fromLTRB(
              PhoenixMetrics.pageGutter,
              2,
              PhoenixMetrics.pageGutter,
              showLoadMoreFooter ? 24 : 48,
            ),
            sliver: SliverGrid.builder(
              gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
                maxCrossAxisExtent: 192,
                childAspectRatio: 166 / 292,
                crossAxisSpacing: 18,
                mainAxisSpacing: 26,
              ),
              itemCount: items.length,
              itemBuilder: (context, i) => buildBrowseCard(context, items[i]),
            ),
          ),
          if (showLoadMoreFooter)
            SliverToBoxAdapter(
              child: Padding(
                padding: const EdgeInsets.only(bottom: 48),
                child: Center(
                  child: PhoenixGoldButton(
                    label: loadMoreFailed ? l.retry : l.browseLoadMore,
                    icon: loadMoreFailed ? Icons.refresh_rounded : Icons.expand_more_rounded,
                    onPressed: () => ref.read(browseProvider(query).notifier).loadMoreManually(),
                  ),
                ),
              ),
            ),
        ],
      ],
    );
    if (state != null) return scroll;
    return BrowseEndListener(
      // Fetch the next page ~1.5 screens ahead so fast wheel scrolling
      // on a tall window doesn't reach the end before it arrives.
      ahead: (m) => math.max(900.0, m.viewportDimension * 1.5),
      recheckKey: page,
      onNearEnd: () => ref.read(browseProvider(query).notifier).loadMore(),
      child: scroll,
    );
  }
}

/// Poster card for a browse/search item (`MovieItem` or `ShowItem`).
Widget buildBrowseCard(BuildContext context, Object item) {
    return switch (item) {
      MovieItem m => _LibraryAwareMediaCard(
          imdbId: m.imdbId,
          isMovie: true,
          title: m.title,
          subtitle: m.year?.toString() ?? '',
          poster: m.poster,
          rating: m.rating,
          release: m.comesOut,
          onTap: () => context.push('/movie', extra: m),
          entryBuilder: () => LibraryEntry.movie(m),
        ),
      ShowItem s => _LibraryAwareMediaCard(
          imdbId: s.imdbId,
          isMovie: false,
          title: s.title,
          subtitle: [
            if (s.year != null) '${s.year}',
            // Search hits don't carry a season count (0): show nothing then.
            if (s.numSeasons > 0) context.l10n.seasonCount(s.numSeasons),
          ].join(' · '),
          poster: s.poster,
          rating: s.rating,
          onTap: () => context.push('/show', extra: s),
          entryBuilder: () => LibraryEntry.show(s),
        ),
      _ => const SizedBox.shrink(),
    };
}

/// Scopes `libraryProvider` rebuilds to a single poster card via `.select(...)`
/// so toggling favorite/watched or saving Continue Watching progress never
/// rebuilds the entire Browse/Library grid.
class _LibraryAwareMediaCard extends ConsumerWidget {
  const _LibraryAwareMediaCard({
    required this.imdbId,
    required this.isMovie,
    required this.title,
    required this.subtitle,
    required this.poster,
    required this.rating,
    required this.onTap,
    required this.entryBuilder,
    this.release,
  });

  final String imdbId;
  final bool isMovie;
  final String title;
  final String subtitle;
  final String? poster;
  final double? rating;
  final MovieRelease? release;
  final VoidCallback onTap;
  final LibraryEntry Function() entryBuilder;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final (isFavorite, isWatched) = ref.watch(
      libraryProvider.select((l) => (l.isFavorite(imdbId), l.isWatched(imdbId))),
    );
    return DesktopMediaCard(
      id: (isMovie ? 'movie' : 'show', imdbId),
      title: title,
      subtitle: subtitle,
      poster: poster,
      rating: rating,
      release: release,
      isFavorite: isFavorite,
      isWatched: isWatched,
      onTap: onTap,
      onToggleFavorite: () => ref.read(libraryProvider.notifier).toggleFavorite(entryBuilder()),
      onToggleWatched: () => ref.read(libraryProvider.notifier).toggleWatched(entryBuilder()),
    );
  }
}

/// Favorites or Watched collection screen on Desktop with Movies / Series filter and sort.
class DesktopLibraryScreen extends ConsumerStatefulWidget {
  const DesktopLibraryScreen({super.key, required this.watched});

  final bool watched;

  @override
  ConsumerState<DesktopLibraryScreen> createState() => _DesktopLibraryScreenState();
}

class _DesktopLibraryScreenState extends ConsumerState<DesktopLibraryScreen> {
  LibraryKind _filter = LibraryKind.all;
  LibrarySort _sort = LibrarySort.recent;

  @override
  Widget build(BuildContext context) {
    final collection = ref.watch(
      libraryProvider.select((l) => widget.watched ? l.watched : l.favorites),
    );
    final all = collection.values.toList();
    final l = context.l10n;
    final title = widget.watched ? l.navWatched : l.navFavorites;

    if (all.isEmpty) {
      // Not a dead end: offer the way to something worth saving.
      return DesktopEmptyState(
        icon: widget.watched ? Icons.visibility_outlined : Icons.favorite_border_rounded,
        title: widget.watched ? l.libraryEmptyWatched : l.libraryEmptyFavorites,
        hint: widget.watched ? l.libraryEmptyWatchedHint : l.libraryEmptyFavoritesHint,
        actionLabel: l.libraryBrowseMovies,
        actionIcon: Icons.movie_outlined,
        onAction: () => context.go('/movies'),
      );
    }

    // The store lists newest first, titles added since then come last: compare.
    final newest = all.reduce((a, b) => b.stored.addedAt > a.stored.addedAt ? b : a);
    final entries = libraryEntries(all, (kind: _filter, sort: _sort));

    return CustomScrollView(
      scrollCacheExtent: const ScrollCacheExtent.pixels(800),
      slivers: [
        SliverPadding(
          padding: EdgeInsets.fromLTRB(
            PhoenixMetrics.pageGutter,
            ShellPageInset.of(context),
            PhoenixMetrics.pageGutter,
            18,
          ),
          sliver: SliverToBoxAdapter(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    // Wallpaper: the most recently added title's art.
                    SetShellWallpaper(
                      tab: widget.watched ? '/watched' : '/favorites',
                      url: newest.stored.fanart ?? newest.stored.poster,
                    ),
                    PhoenixEyebrow(l.library),
                    const SizedBox(height: 4),
                    Text(
                      '$title (${entries.length})',
                      style: const TextStyle(
                        color: PhoenixColors.textPrimary,
                        fontSize: PhoenixType.display,
                        fontWeight: FontWeight.w800,
                        letterSpacing: -0.8,
                      ),
                    ),
                  ],
                ),
                const SizedBox(width: 24),
                Expanded(
                  child: Wrap(
                    alignment: WrapAlignment.end,
                    spacing: 6,
                    runSpacing: 6,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      for (final kind in LibraryKind.values)
                        FilterPill(
                          label: libraryKindLabel(l, kind, all),
                          active: _filter == kind,
                          onTap: () => setState(() => _filter = kind),
                        ),
                      const SizedBox(width: 6),
                      PhoenixMenuButton<LibrarySort>(
                        tooltip: l.sortLibrary,
                        selected: _sort,
                        onSelected: (s) => setState(() => _sort = s),
                        items: [for (final s in LibrarySort.values) PhoenixMenuItem(value: s, label: librarySortLabel(l, s))],
                        child: Container(
                          constraints: const BoxConstraints(minHeight: 34),
                          padding: const EdgeInsets.fromLTRB(14, 2, 10, 2),
                          decoration: BoxDecoration(
                            color: PhoenixColors.glassIsland,
                            borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                            border: Border.all(color: const Color(0x1FFFFFFF)),
                          ),
                          child: Row(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Flexible(
                                child: Text(
                                  l.sortValue(librarySortLabel(l, _sort)),
                                  style: const TextStyle(
                                    color: PhoenixColors.textSecondary,
                                    fontSize: PhoenixType.small,
                                  ),
                                ),
                              ),
                              const SizedBox(width: 3),
                              const Icon(
                                Icons.keyboard_arrow_down_rounded,
                                size: 14,
                                color: PhoenixColors.textMuted,
                              ),
                            ],
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
        if (entries.isEmpty)
          SliverFillRemaining(
            hasScrollBody: false,
            child: Center(
              child: Text(
                _filter == LibraryKind.movies
                    ? l.libraryNoMoviesIn(title)
                    : l.libraryNoSeriesIn(title),
                style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.body),
              ),
            ),
          )
        else
          SliverPadding(
            padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 2, PhoenixMetrics.pageGutter, 48),
            sliver: SliverGrid.builder(
              gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
                maxCrossAxisExtent: 192,
                childAspectRatio: 166 / 292,
                crossAxisSpacing: 18,
                mainAxisSpacing: 26,
              ),
              itemCount: entries.length,
              itemBuilder: (context, i) {
                final e = entries[i];
                final subtitle = e.isMovie
                    ? (e.year?.toString() ?? '')
                    : [
                        if (e.year != null) '${e.year}',
                        // Trakt doesn't say how many.
                        if (e.numSeasons > 0) l.seasonCount(e.numSeasons),
                      ].join(' · ');
                return _LibraryAwareMediaCard(
                  imdbId: e.id,
                  isMovie: e.isMovie,
                  title: e.title,
                  subtitle: subtitle,
                  poster: e.poster,
                  rating: e.rating,
                  release: e.stored.comesOut,
                  onTap: () => openLibraryEntry(context, e),
                  entryBuilder: () => e,
                );
              },
            ),
          ),
      ],
    );
  }
}

/// Centered empty state: icon, title, hint and an optional action button.
class DesktopEmptyState extends StatelessWidget {
  const DesktopEmptyState({
    super.key,
    required this.icon,
    required this.title,
    required this.hint,
    this.actionLabel,
    this.actionIcon,
    this.onAction,
  });

  final IconData icon;
  final String title;
  final String hint;
  final String? actionLabel;
  final IconData? actionIcon;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Padding(
        padding: const EdgeInsets.all(32),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(icon, size: 30, color: PhoenixColors.textMuted),
            const SizedBox(height: 12),
            Text(
              title,
              textAlign: TextAlign.center,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.bodyLarge,
                fontWeight: FontWeight.w600,
              ),
            ),
            const SizedBox(height: 6),
            Text(
              hint,
              textAlign: TextAlign.center,
              style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
            ),
            if (actionLabel != null && onAction != null) ...[
              const SizedBox(height: 18),
              FilledButton.icon(
                onPressed: onAction,
                style: phoenixAccentButtonStyle(),
                icon: Icon(actionIcon ?? Icons.arrow_forward_rounded, size: 16),
                label: Text(actionLabel!),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// Calls [onNearEnd] while the browse list's end is less than [ahead] away:
/// when the user scrolls, and also after layout (first build, more titles, a
/// window resize, or when [recheckKey] changes without altering scroll extent).
/// So a list that doesn't fill the screen yet, like a sparse genre or a short
/// reloaded grid, keeps loading until it does or the catalog ends.
class BrowseEndListener extends StatefulWidget {
  /// Wraps [child], the browse scroll view.
  const BrowseEndListener({
    super.key,
    required this.ahead,
    required this.onNearEnd,
    this.recheckKey,
    required this.child,
  });

  /// How far before the end to ask for more, from the current metrics.
  final double Function(ScrollMetrics metrics) ahead;

  /// Loads the next page; must ignore calls while a load is running.
  final VoidCallback onNearEnd;

  /// When this changes (for example, a new [AsyncValue<BrowsePage>] after
  /// toggling Hide anime or appending items), re-checks the last known scroll
  /// metrics after the frame so short grids with unchanged scroll extent still
  /// resume pagination.
  final Object? recheckKey;

  /// The scroll view.
  final Widget child;

  @override
  State<BrowseEndListener> createState() => _BrowseEndListenerState();
}

class _BrowseEndListenerState extends State<BrowseEndListener> {
  ScrollMetrics? _lastMetrics;
  bool _recheckScheduled = false;

  bool _check(ScrollMetrics m, int depth) {
    if (depth == 0 && m.axis == Axis.vertical) {
      _lastMetrics = m;
      if (m.extentAfter < widget.ahead(m)) widget.onNearEnd();
    }
    return false;
  }

  void _scheduleRecheck() {
    if (_recheckScheduled) return;
    _recheckScheduled = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _recheckScheduled = false;
      if (!mounted) return;
      final m = _lastMetrics;
      if (m != null && m.extentAfter < widget.ahead(m)) {
        widget.onNearEnd();
      }
    });
  }

  @override
  void didUpdateWidget(covariant BrowseEndListener oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.recheckKey != oldWidget.recheckKey) {
      _scheduleRecheck();
    }
  }

  @override
  Widget build(BuildContext context) => NotificationListener<ScrollMetricsNotification>(
        onNotification: (n) => _check(n.metrics, n.depth),
        child: NotificationListener<ScrollNotification>(
          onNotification: (n) => _check(n.metrics, n.depth),
          child: widget.child,
        ),
      );
}
