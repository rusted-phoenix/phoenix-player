import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../src/rust/api/catalog.dart' as catalog;
import '../../src/rust/api/types.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_theme.dart';
import 'desktop_media_card.dart';
import 'details_common.dart' show FilterPill;
import '../../l10n/l10n.dart';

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
      if (context.mounted) {
        ScaffoldMessenger.of(context).showSnackBar(
          SnackBar(content: Text(context.l10n.couldNotLoadTitle(entry.title, '$e'))),
        );
      }
    }
  }
}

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
    final query = ref.read(browseFilterProvider(kind)).toQuery(kind);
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
    final query = filter.toQuery(kind);
    final page = ref.watch(browseProvider(query));

    final l = context.l10n;
    final kicker = (kind == BrowseKind.movies ? l.navMovies : l.navSeries).toUpperCase();
    final heading = filter.keywords.isNotEmpty
        ? l.searchHeading(filter.keywords)
        : filter.genre != null
            ? '${genreLabel(l, filter.genre!)} · ${sortLabel(l, filter.sort)}'
            : sortLabel(l, filter.sort);

    bool onScroll(ScrollNotification n) {
      // Fetch the next page ~1.5 screens ahead so fast wheel scrolling on a
      // tall window doesn't reach the end before it arrives.
      final m = n.metrics;
      if (m.extentAfter < math.max(900.0, m.viewportDimension * 1.5)) {
        ref.read(browseProvider(query).notifier).loadMore();
      }
      return false;
    }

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
              child: Text(
                '$e',
                textAlign: TextAlign.center,
                style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
              ),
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
          : NotificationListener<ScrollNotification>(
              onNotification: onScroll,
              child: CustomScrollView(
                scrollCacheExtent: const ScrollCacheExtent.pixels(800),
                slivers: [
                  SliverPadding(
                    padding: const EdgeInsets.fromLTRB(32, 24, 32, 18),
                    sliver: SliverToBoxAdapter(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            kicker,
                            style: const TextStyle(
                              color: PhoenixColors.accent,
                              fontSize: PhoenixType.micro,
                              fontWeight: FontWeight.w600,
                              letterSpacing: 1.4,
                            ),
                          ),
                          const SizedBox(height: 3),
                          Text(
                            heading,
                            style: const TextStyle(
                              color: PhoenixColors.textPrimary,
                              fontSize: PhoenixType.title,
                              fontWeight: FontWeight.w600,
                              letterSpacing: -0.4,
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                  SliverPadding(
                    padding: const EdgeInsets.fromLTRB(32, 2, 32, 48),
                    sliver: SliverGrid.builder(
                      gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
                        maxCrossAxisExtent: 192,
                        childAspectRatio: 166 / 292,
                        crossAxisSpacing: 18,
                        mainAxisSpacing: 26,
                      ),
                      itemCount: p.items.length,
                      itemBuilder: (context, i) => _buildCard(context, p.items[i]),
                    ),
                  ),
                ],
              ),
            ),
    );
  }

  Widget _buildCard(BuildContext context, Object item) {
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
            context.l10n.seasonCount(s.numSeasons),
          ].join(' · '),
          poster: s.poster,
          rating: s.rating,
          onTap: () => context.push('/show', extra: s),
          entryBuilder: () => LibraryEntry.show(s),
        ),
      _ => const SizedBox.shrink(),
    };
  }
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
      return Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(
              widget.watched ? Icons.visibility_outlined : Icons.favorite_border_rounded,
              size: 32,
              color: PhoenixColors.textDim,
            ),
            const SizedBox(height: 12),
            Text(
              widget.watched ? l.libraryEmptyWatched : l.libraryEmptyFavorites,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.lead,
                fontWeight: FontWeight.w500,
              ),
            ),
            const SizedBox(height: 5),
            Text(
              widget.watched ? l.libraryEmptyWatchedHint : l.libraryEmptyFavoritesHint,
              style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.body),
            ),
          ],
        ),
      );
    }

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
        entries.sort((a, b) => b.stored.addedAt.compareTo(a.stored.addedAt));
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
          padding: const EdgeInsets.fromLTRB(32, 24, 32, 18),
          sliver: SliverToBoxAdapter(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      l.library.toUpperCase(),
                      style: const TextStyle(
                        color: PhoenixColors.accent,
                        fontSize: PhoenixType.micro,
                        fontWeight: FontWeight.w600,
                        letterSpacing: 1.4,
                      ),
                    ),
                    const SizedBox(height: 3),
                    Text(
                      '$title (${entries.length})',
                      style: const TextStyle(
                        color: PhoenixColors.textPrimary,
                        fontSize: PhoenixType.title,
                        fontWeight: FontWeight.w600,
                        letterSpacing: -0.4,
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
                    PopupMenuButton<_LibrarySort>(
                      tooltip: l.sortLibrary,
                      initialValue: _sort,
                      onSelected: (s) => setState(() => _sort = s),
                      itemBuilder: (_) => [
                        for (final s in _LibrarySort.values)
                          PopupMenuItem(
                            value: s,
                            height: 34,
                            child: Text(
                              _sortLabel(l, s),
                              style: TextStyle(
                                fontSize: PhoenixType.small,
                                color: _sort == s
                                    ? PhoenixColors.accent
                                    : PhoenixColors.textPrimary,
                                fontWeight: _sort == s ? FontWeight.w600 : FontWeight.w400,
                              ),
                            ),
                          ),
                      ],
                      child: Container(
                        height: 28,
                        padding: const EdgeInsets.symmetric(horizontal: 10),
                        decoration: BoxDecoration(
                          color: PhoenixColors.surfaceControl,
                          borderRadius: BorderRadius.circular(PhoenixRadius.sm),
                          border: Border.all(color: PhoenixColors.borderSubtle),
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
            padding: const EdgeInsets.fromLTRB(32, 2, 32, 48),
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
