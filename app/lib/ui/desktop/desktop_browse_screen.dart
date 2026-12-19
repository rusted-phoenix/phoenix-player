import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../src/rust/api/catalog.dart' as catalog;
import '../../src/rust/api/types.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_menu.dart';
import '../theme/phoenix_theme.dart';
import 'desktop_media_card.dart';
import 'details_common.dart' show FilterPill;
import 'desktop_shell.dart' show BrowseSortMenu, BrowseStudioMenu, BrowseYearMenu;
import 'desktop_wallpaper.dart';
import '../../l10n/l10n.dart';
import '../../features/diagnostics/application/error_report.dart';
import '../../features/diagnostics/presentation/phoenix_error_text.dart';

/// Opens a persisted [LibraryEntry], fetching full live movie torrents when
/// loaded from disk after an app restart.
Future<void> openLibraryEntry(BuildContext context, LibraryEntry entry) async {
  if (entry.movie != null) {
    await context.push('/movie', extra: entry.movie!);
    return;
  }
  if (entry.show != null) {
    await context.push('/show', extra: entry.show!);
    return;
  }
  if (entry.isMovie) {
    try {
      final full = await catalog.movieDetail(imdbId: entry.id);
      if (context.mounted) {
        await context.push('/movie', extra: full);
      }
    } catch (e) {
      reportError('browse', e, describe: (reason) => currentL10n.couldNotLoadTitle(entry.title, reason));
    }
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
            PhoenixNetworkImage.provider(url, kPosterDecodeWidth),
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
    final page = ref.watch(browseProvider(query));

    final l = context.l10n;
    final kicker = kind == BrowseKind.movies ? l.navMovies : l.navSeries;
    final genres = ref.watch(genresProvider(kind)).value ?? const <GenreItem>[];
    final years = ref.watch(yearsProvider(kind)).value ?? const <String>[];
    final sort = filter.sortFor(tmdb: tmdb);
    final sortName = sortLabel(l, sort, tmdb: tmdb);
    final showsYear = filter.showsYear(tmdb: tmdb);
    final showsGenres = filter.showsGenres(tmdb: tmdb);
    // TMDB: null is All years. Legacy's Newest shows one year: the picked
    // one, else the newest the catalog has.
    final year = tmdb ? query.year : query.year ?? years.firstOrNull;
    final genre = showsGenres ? filter.genre : null;
    final studios = tmdb ? ref.watch(studiosProvider(kind)).value ?? const <StudioItem>[] : const <StudioItem>[];
    final studioName = studioNameOf(query.studio, studios, fallback: filter.studioName);
    final heading = filter.keywords.isNotEmpty
        ? l.searchHeading(filter.keywords)
        : [
            ?studioName,
            if (genre != null) genreLabel(l, genre),
            sortName,
            if (showsYear && year != null) yearLabel(l, year),
          ].join(' · ');
    final filterNotifier = ref.read(browseFilterProvider(kind).notifier);
    final tab = kind == BrowseKind.movies ? '/movies' : '/shows';
    final first = page.value?.items.firstOrNull;

    return page.when(
      loading: () => const Center(
        child: SizedBox(
          width: 22,
          height: 22,
          child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textSecondary),
        ),
      ),
      error: (e, _) => Center(
        child: Column(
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
      ),
      data: (p) => p.items.isEmpty
          ? Center(
              child: Text(
                l.nothingFound,
                style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.bodyLarge),
              ),
            )
          : BrowseEndListener(
              // Fetch the next page ~1.5 screens ahead so fast wheel scrolling
              // on a tall window doesn't reach the end before it arrives.
              ahead: (m) => math.max(900.0, m.viewportDimension * 1.5),
              onNearEnd: () => ref.read(browseProvider(query).notifier).loadMore(),
              child: CustomScrollView(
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
                          Row(
                            crossAxisAlignment: CrossAxisAlignment.end,
                            children: [
                              Expanded(
                                child: Column(
                                  crossAxisAlignment: CrossAxisAlignment.start,
                                  children: [
                                    PhoenixEyebrow(kicker),
                                    const SizedBox(height: 4),
                                    Text(
                                      heading,
                                      maxLines: 1,
                                      overflow: TextOverflow.ellipsis,
                                      style: const TextStyle(
                                        color: PhoenixColors.textPrimary,
                                        fontSize: PhoenixType.display,
                                        fontWeight: FontWeight.w800,
                                        letterSpacing: -0.8,
                                      ),
                                    ),
                                  ],
                                ),
                              ),
                              if (studios.isNotEmpty) ...[
                                BrowseStudioMenu(
                                  studios: studios,
                                  selected: query.studio,
                                  selectedName: filter.studioName,
                                  onSelected: filterNotifier.setStudio,
                                ),
                                const SizedBox(width: 8),
                              ],
                              if (showsYear && (tmdb || year != null)) ...[
                                BrowseYearMenu(
                                  years: [if (tmdb) null, ...years],
                                  selected: year,
                                  onSelected: filterNotifier.setYear,
                                ),
                                const SizedBox(width: 8),
                              ],
                              BrowseSortMenu(selected: sort, tmdb: tmdb, onSelected: filterNotifier.setSort),
                            ],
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
                  SliverPadding(
                    padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 2, PhoenixMetrics.pageGutter, 48),
                    sliver: SliverGrid.builder(
                      gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
                        maxCrossAxisExtent: 192,
                        childAspectRatio: 166 / 292,
                        crossAxisSpacing: 18,
                        mainAxisSpacing: 26,
                      ),
                      itemCount: p.items.length,
                      itemBuilder: (context, i) => buildBrowseCard(context, p.items[i]),
                    ),
                  ),
                ],
              ),
            ),
    );
  }

}

/// Poster card for a browse/search item (`MovieItem` or `ShowItem`).
Widget buildBrowseCard(BuildContext context, Object item) {
    return switch (item) {
      MovieItem m => _LibraryAwareMediaCard(
          imdbId: m.imdbId,
          title: m.title,
          subtitle: m.year?.toString() ?? '',
          poster: m.poster,
          rating: m.rating,
          onTap: () => context.push('/movie', extra: m),
          entryBuilder: () => LibraryEntry.movie(m),
        ),
      ShowItem s => _LibraryAwareMediaCard(
          imdbId: s.imdbId,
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
    required this.title,
    required this.subtitle,
    required this.poster,
    required this.rating,
    required this.onTap,
    required this.entryBuilder,
  });

  final String imdbId;
  final String title;
  final String subtitle;
  final String? poster;
  final double? rating;
  final VoidCallback onTap;
  final LibraryEntry Function() entryBuilder;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final (isFavorite, isWatched) = ref.watch(
      libraryProvider.select((l) => (l.isFavorite(imdbId), l.isWatched(imdbId))),
    );
    return DesktopMediaCard(
      title: title,
      subtitle: subtitle,
      poster: poster,
      rating: rating,
      isFavorite: isFavorite,
      isWatched: isWatched,
      onTap: onTap,
      onToggleFavorite: () => ref.read(libraryProvider.notifier).toggleFavorite(entryBuilder()),
      onToggleWatched: () => ref.read(libraryProvider.notifier).toggleWatched(entryBuilder()),
    );
  }
}

enum _LibraryKindFilter { all, movies, series }

enum _LibrarySort { recent, title, rating, year }

/// Favorites or Watched collection screen on Desktop with Movies / Series filter and sort.
class DesktopLibraryScreen extends ConsumerStatefulWidget {
  const DesktopLibraryScreen({super.key, required this.watched});

  final bool watched;

  @override
  ConsumerState<DesktopLibraryScreen> createState() => _DesktopLibraryScreenState();
}

class _DesktopLibraryScreenState extends ConsumerState<DesktopLibraryScreen> {
  _LibraryKindFilter _filter = _LibraryKindFilter.all;
  _LibrarySort _sort = _LibrarySort.recent;

  String _sortLabel(AppLocalizations l, _LibrarySort s) => switch (s) {
        _LibrarySort.recent => l.librarySortRecent,
        _LibrarySort.title => l.librarySortTitle,
        _LibrarySort.rating => l.librarySortRating,
        _LibrarySort.year => l.sortYear,
      };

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
    final movieCount = all.where((e) => e.isMovie).length;
    final showCount = all.length - movieCount;
    final entries = all.where((e) {
      return switch (_filter) {
        _LibraryKindFilter.all => true,
        _LibraryKindFilter.movies => e.isMovie,
        _LibraryKindFilter.series => !e.isMovie,
      };
    }).toList();
    switch (_sort) {
      case _LibrarySort.recent:
        entries.sort(compareRecentlyAdded);
      case _LibrarySort.title:
        entries.sort((a, b) => a.title.toLowerCase().compareTo(b.title.toLowerCase()));
      case _LibrarySort.rating:
        entries.sort((a, b) => (b.rating ?? -1).compareTo(a.rating ?? -1));
      case _LibrarySort.year:
        entries.sort((a, b) => (b.year ?? 0).compareTo(a.year ?? 0));
    }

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
                const Spacer(),
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    FilterPill(
                      label: l.filterAllCount(all.length),
                      active: _filter == _LibraryKindFilter.all,
                      onTap: () => setState(() => _filter = _LibraryKindFilter.all),
                    ),
                    FilterPill(
                      label: l.filterMoviesCount(movieCount),
                      active: _filter == _LibraryKindFilter.movies,
                      onTap: () => setState(() => _filter = _LibraryKindFilter.movies),
                    ),
                    FilterPill(
                      label: l.filterSeriesCount(showCount),
                      active: _filter == _LibraryKindFilter.series,
                      onTap: () => setState(() => _filter = _LibraryKindFilter.series),
                    ),
                    const SizedBox(width: 6),
                    PhoenixMenuButton<_LibrarySort>(
                      tooltip: l.sortLibrary,
                      selected: _sort,
                      onSelected: (s) => setState(() => _sort = s),
                      items: [for (final s in _LibrarySort.values) PhoenixMenuItem(value: s, label: _sortLabel(l, s))],
                      child: Container(
                        height: 34,
                        padding: const EdgeInsets.only(left: 14, right: 10),
                        decoration: BoxDecoration(
                          color: PhoenixColors.glassIsland,
                          borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                          border: Border.all(color: const Color(0x1FFFFFFF)),
                        ),
                        child: Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Text(
                              l.sortValue(_sortLabel(l, _sort)),
                              style: const TextStyle(
                                color: PhoenixColors.textSecondary,
                                fontSize: PhoenixType.small,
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
              ],
            ),
          ),
        ),
        if (entries.isEmpty)
          SliverFillRemaining(
            hasScrollBody: false,
            child: Center(
              child: Text(
                _filter == _LibraryKindFilter.movies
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
                        l.seasonCount(e.numSeasons),
                      ].join(' · ');
                return _LibraryAwareMediaCard(
                  imdbId: e.id,
                  title: e.title,
                  subtitle: subtitle,
                  poster: e.poster,
                  rating: e.rating,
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

/// Search results for the header search on Home, Favorites and Watched:
/// movies and series together, two rows each, with "Show all" into the tab.
class DesktopSearchScreen extends ConsumerWidget {
  const DesktopSearchScreen({super.key, required this.query});

  final String query;

  /// Rows of posters shown per kind before "Show all".
  static const _rows = 2;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final q = query.trim();
    final movies = ref.watch(browseProvider(_searchQuery(BrowseKind.movies, q)));
    final shows = ref.watch(browseProvider(_searchQuery(BrowseKind.shows, q)));
    final bothEmpty = (movies.value?.items.isEmpty ?? false) && (shows.value?.items.isEmpty ?? false);

    return CustomScrollView(
      slivers: [
        SliverPadding(
          padding: EdgeInsets.fromLTRB(
            PhoenixMetrics.pageGutter,
            ShellPageInset.of(context),
            PhoenixMetrics.pageGutter,
            6,
          ),
          sliver: SliverToBoxAdapter(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SetShellWallpaper(
                  tab: '/home/search',
                  url: () {
                    final first = movies.value?.items.firstOrNull ?? shows.value?.items.firstOrNull;
                    return first == null ? null : browseFanartOf(first) ?? browsePosterOf(first);
                  }(),
                ),
                PhoenixEyebrow(l.searchEyebrow),
                const SizedBox(height: 4),
                Text(
                  l.searchHeading(q),
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.display,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.8,
                  ),
                ),
              ],
            ),
          ),
        ),
        if (bothEmpty)
          SliverFillRemaining(
            hasScrollBody: false,
            child: DesktopEmptyState(
              icon: Icons.search_off_rounded,
              title: l.nothingFound,
              hint: l.searchNoResultsHint,
            ),
          )
        else ...[
          _section(context, ref, BrowseKind.movies, movies, q),
          _section(context, ref, BrowseKind.shows, shows, q),
          const SliverToBoxAdapter(child: SizedBox(height: 40)),
        ],
      ],
    );
  }

  static BrowseQuery _searchQuery(BrowseKind kind, String q) =>
      (kind: kind, keywords: q, sort: SortBy.popular, genre: null, year: null, studio: null);

  Widget _section(
    BuildContext context,
    WidgetRef ref,
    BrowseKind kind,
    AsyncValue<BrowsePage> page,
    String q,
  ) {
    final l = context.l10n;
    final title = kind == BrowseKind.movies ? l.navMovies : l.navSeries;
    final items = page.value?.items ?? const <Object>[];
    if (page.hasValue && items.isEmpty) return const SliverToBoxAdapter(child: SizedBox.shrink());

    return SliverPadding(
      padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 22, PhoenixMetrics.pageGutter, 0),
      sliver: SliverLayoutBuilder(
        builder: (context, constraints) {
          // Same column count as the browse grid's delegate below.
          final columns = math.max(1, (constraints.crossAxisExtent / (192 + 18)).ceil());
          final shown = items.take(columns * _rows).toList();
          // Only when results overflow the rows shown: the catalog's `hasMore`
          // is true for any non-empty page, even a page of two.
          final more = items.length > shown.length;
          return SliverMainAxisGroup(
            slivers: [
              SliverToBoxAdapter(
                child: Padding(
                  padding: const EdgeInsets.only(bottom: 14),
                  child: Row(
                    children: [
                      Text(
                        title,
                        style: const TextStyle(
                          color: PhoenixColors.textPrimary,
                          fontSize: PhoenixType.lead,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      const Spacer(),
                      if (more)
                        TextButton.icon(
                          onPressed: () {
                            ref.read(browseFilterProvider(kind).notifier).setKeywords(q);
                            context.go(kind == BrowseKind.movies ? '/movies' : '/shows');
                          },
                          style: phoenixTextButtonStyle(),
                          iconAlignment: IconAlignment.end,
                          icon: const Icon(Icons.chevron_right_rounded, size: 16),
                          label: Text(
                            kind == BrowseKind.movies ? l.searchShowAllMovies : l.searchShowAllSeries,
                          ),
                        ),
                    ],
                  ),
                ),
              ),
              if (page.isLoading && items.isEmpty)
                const SliverToBoxAdapter(
                  child: SizedBox(
                    height: 120,
                    child: Center(
                      child: SizedBox(
                        width: 20,
                        height: 20,
                        child: CircularProgressIndicator(
                          strokeWidth: 2,
                          color: PhoenixColors.textSecondary,
                        ),
                      ),
                    ),
                  ),
                )
              else if (page.hasError && items.isEmpty)
                SliverToBoxAdapter(
                  child: Text(
                    '${page.error}',
                    style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                  ),
                )
              else
                SliverGrid.builder(
                  gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
                    maxCrossAxisExtent: 192,
                    childAspectRatio: 166 / 292,
                    crossAxisSpacing: 18,
                    mainAxisSpacing: 26,
                  ),
                  itemCount: shown.length,
                  itemBuilder: (context, i) => buildBrowseCard(context, shown[i]),
                ),
            ],
          );
        },
      ),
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
/// window resize). So a list that doesn't fill the screen yet, like a sparse
/// genre on a tall window, keeps loading until it does or the catalog ends;
/// scroll events alone never come for a list that can't scroll.
class BrowseEndListener extends StatelessWidget {
  /// Wraps [child], the browse scroll view.
  const BrowseEndListener({super.key, required this.ahead, required this.onNearEnd, required this.child});

  /// How far before the end to ask for more, from the current metrics.
  final double Function(ScrollMetrics metrics) ahead;

  /// Loads the next page; must ignore calls while a load is running.
  final VoidCallback onNearEnd;

  /// The scroll view.
  final Widget child;

  bool _check(ScrollMetrics m, int depth) {
    if (depth == 0 && m.axis == Axis.vertical && m.extentAfter < ahead(m)) onNearEnd();
    return false;
  }

  @override
  Widget build(BuildContext context) => NotificationListener<ScrollMetricsNotification>(
        onNotification: (n) => _check(n.metrics, n.depth),
        child: NotificationListener<ScrollNotification>(
          onNotification: (n) => _check(n.metrics, n.depth),
          child: child,
        ),
      );
}
