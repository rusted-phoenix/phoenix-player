import 'dart:async';

import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/player/presentation/player_screen.dart';
import '../../src/rust/api/discover.dart' show BecauseYouWatchedRail;
import '../../src/rust/api/types.dart';
import '../desktop/details_common.dart'
    show findResumedSource, mergeAndSortSources, safePickBestSource;
import '../desktop/desktop_browse_screen.dart' show openLibraryEntry;
import '../theme/phoenix_theme.dart';
import 'mobile_shell.dart' show mobileDockClearance;
import 'mobile_widgets.dart';
import '../../l10n/l10n.dart';

/// iOS-first Liquid Glass Home screen: full-bleed Spotlight hero banner with
/// Continue Watching, on-device personal picks ("Top Picks for You", "Because
/// you watched …", "Series Picked for You"), Top 10, New Releases, Top Rated
/// on IMDb, and Trending Series.
///
/// Each async rail lives in its own [ConsumerWidget] so progress saves or one
/// rail arriving never rebuild the hero or unrelated rails.
class MobileHomeScreen extends ConsumerWidget {
  const MobileHomeScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final feed = ref.watch(homeFeedProvider);
    final maxH = ref.watch(settingsProvider).defaultQualityHeight;

    return feed.when(
      loading: () => const Center(child: CircularProgressIndicator(color: PhoenixColors.accent)),
      error: (e, _) => SafeArea(
        child: MobileLoadError(error: e, onRetry: () => ref.invalidate(homeFeedProvider)),
      ),
      data: (data) {
        final hero = data.spotlight.isNotEmpty ? data.spotlight.first : null;
        return MobileStatusBarScrim(
          // Hero is 470 px tall: fade in as its bottom reaches the status bar.
          revealAfter: 400,
          child: CustomScrollView(
            slivers: [
              if (hero != null)
                SliverToBoxAdapter(
                  child: _MobileHeroBanner(movie: hero, maxQualityHeight: maxH),
                ),
              const SliverToBoxAdapter(child: _MobileContinueWatchingSection()),
              const SliverToBoxAdapter(child: _MobileForYouMoviesSection()),
              if (data.topTenMovies.isNotEmpty)
                SliverToBoxAdapter(
                  child: _MobilePosterRail(
                    title: context.l10n.homeTopTen,
                    items: data.topTenMovies,
                    onTap: (m) => context.push('/movie', extra: m),
                  ),
                ),
              const SliverToBoxAdapter(child: _MobileNewReleasesSection()),
              const SliverToBoxAdapter(child: _MobileBecauseYouWatchedSection()),
              const SliverToBoxAdapter(child: _MobileForYouShowsSection()),
              const SliverToBoxAdapter(child: _MobileTopRatedSection()),
              if (data.trendingShows.isNotEmpty)
                SliverToBoxAdapter(
                  child: _MobileShowRail(
                    title: context.l10n.homeTrendingSeries,
                    items: data.trendingShows,
                    onTap: (s) => context.push('/show', extra: s),
                  ),
                ),
              SliverToBoxAdapter(child: SizedBox(height: mobileDockClearance(context))),
            ],
          ),
        );
      },
    );
  }
}

/// Renders an async mobile Home rail in isolation: placeholder on first load,
/// hidden when empty, and keeps old picks visible while re-learning.
Widget _mobileAsyncRailSlot<T>({
  required AsyncValue<T> value,
  required String title,
  required bool Function(T data) isEmpty,
  required Widget Function(T data) build,
  bool hasSubtitles = false,
}) {
  if (!value.hasValue) {
    if (!value.isLoading) return const SizedBox.shrink();
    return _MobileRailPlaceholder(title: title, height: hasSubtitles ? 224 : 206);
  }
  final data = value.requireValue;
  if (isEmpty(data)) return const SizedBox.shrink();
  return build(data);
}

class _MobileContinueWatchingSection extends ConsumerWidget {
  const _MobileContinueWatchingSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final items = ref.watch(continueWatchingProvider);
    if (items.isEmpty) return const SizedBox.shrink();
    return _ContinueWatchingRail(
      items: items,
      onTap: (p) => unawaited(openLibraryEntry(context, LibraryEntry.fromStored(p.media))),
    );
  }
}

class _MobileForYouMoviesSection extends ConsumerWidget {
  const _MobileForYouMoviesSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (!ref.watch(hasTasteHistoryProvider)) return const SizedBox.shrink();
    final picks = ref.watch(recommendedMoviesProvider);
    return _mobileAsyncRailSlot(
      value: picks,
      title: context.l10n.homeTopPicks,
      hasSubtitles: true,
      isEmpty: (d) => d.isEmpty,
      build: (d) => _MobilePosterRail(
        title: context.l10n.homeTopPicks,
        items: [for (final r in d) r.movie],
        subtitles: [
          for (final r in d) pickReasonLabel(context.l10n, r.reasonKind, r.reasonValues, r.reason),
        ],
        onTap: (m) => context.push('/movie', extra: m),
      ),
    );
  }
}

class _MobileNewReleasesSection extends ConsumerWidget {
  const _MobileNewReleasesSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final releases = ref.watch(newReleasesProvider);
    return _mobileAsyncRailSlot(
      value: releases,
      title: context.l10n.homeNewReleases,
      isEmpty: (d) => d.isEmpty,
      build: (d) => _MobilePosterRail(
        title: context.l10n.homeNewReleases,
        items: d,
        onTap: (m) => context.push('/movie', extra: m),
      ),
    );
  }
}

class _MobileBecauseYouWatchedSection extends ConsumerWidget {
  const _MobileBecauseYouWatchedSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (!ref.watch(hasTasteHistoryProvider)) return const SizedBox.shrink();
    final because = ref.watch(becauseYouWatchedProvider);
    return _mobileAsyncRailSlot<BecauseYouWatchedRail?>(
      value: because,
      title: context.l10n.homeBecauseYouWatchedPlaceholder,
      isEmpty: (d) => d == null || (d.movies.isEmpty && d.shows.isEmpty),
      build: (d) => d!.movies.isNotEmpty
          ? _MobilePosterRail(
              title: context.l10n.becauseYouWatched(d.anchorTitle),
              titleMaxLines: 2,
              items: d.movies,
              onTap: (m) => context.push('/movie', extra: m),
            )
          : _MobileShowRail(
              title: context.l10n.becauseYouWatched(d.anchorTitle),
              titleMaxLines: 2,
              items: d.shows,
              onTap: (s) => context.push('/show', extra: s),
            ),
    );
  }
}

class _MobileForYouShowsSection extends ConsumerWidget {
  const _MobileForYouShowsSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (!ref.watch(hasTasteHistoryProvider)) return const SizedBox.shrink();
    final picks = ref.watch(recommendedShowsProvider);
    return _mobileAsyncRailSlot(
      value: picks,
      title: context.l10n.homeSeriesForYou,
      hasSubtitles: true,
      isEmpty: (d) => d.isEmpty,
      build: (d) => _MobileShowRail(
        title: context.l10n.homeSeriesForYou,
        items: [for (final r in d) r.show_],
        subtitles: [
          for (final r in d) pickReasonLabel(context.l10n, r.reasonKind, r.reasonValues, r.reason),
        ],
        onTap: (s) => context.push('/show', extra: s),
      ),
    );
  }
}

class _MobileTopRatedSection extends ConsumerWidget {
  const _MobileTopRatedSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final topRated = ref.watch(topRatedMoviesProvider);
    return _mobileAsyncRailSlot(
      value: topRated,
      title: context.l10n.homeTopRated,
      isEmpty: (d) => d.isEmpty,
      build: (d) => _MobilePosterRail(
        title: context.l10n.homeTopRated,
        items: d,
        onTap: (m) => context.push('/movie', extra: m),
      ),
    );
  }
}

class _MobileRailPlaceholder extends StatelessWidget {
  const _MobileRailPlaceholder({required this.title, required this.height});

  final String title;
  final double height;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(top: 22),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
            child: MobileSectionTitle(title),
          ),
          const SizedBox(height: 12),
          SizedBox(
            height: height,
            child: const Center(
              child: SizedBox(
                width: 20,
                height: 20,
                child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textMuted),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _MobileHeroBanner extends ConsumerWidget {
  const _MobileHeroBanner({required this.movie, required this.maxQualityHeight});

  final MovieItem movie;
  final int maxQualityHeight;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final art = movie.poster ?? movie.fanart;
    // Live multi-provider sources (the catalog entry rarely carries torrents).
    final extra = ref.watch(movieSourcesProvider(movie.imdbId));
    final sources = mergeAndSortSources(movie.sources, extra.value ?? const []);
    // Same resume rule as the details screen: the torrent the user was
    // watching wins, and playback continues where they stopped.
    ref.watch(continueWatchingProvider);
    final cw = ref.read(continueWatchingProvider.notifier);
    final progressByHash = cw.byHashForScope(imdbId: movie.imdbId);
    final best =
        findResumedSource(sources, cw.latestForScope(imdbId: movie.imdbId)) ??
        safePickBestSource(sources, maxQualityHeight);
    final bestHash = best != null ? extractInfoHash(best.magnet) : null;
    final resumeSecs = bestHash != null ? progressByHash[bestHash]?.positionSecs : null;
    final canResume = resumeSecs != null && resumeSecs >= kMinResumeSecs;
    final searching = extra.isLoading && sources.isEmpty;
    return SizedBox(
      height: 470 + MediaQuery.viewPaddingOf(context).top,
      child: Stack(
        fit: StackFit.expand,
        children: [
          if (art != null)
            CachedNetworkImage(
              imageUrl: art,
              fit: BoxFit.cover,
              memCacheWidth: 960,
              errorWidget: (_, _, _) => const ColoredBox(color: PhoenixColors.bgElevated),
            )
          else
            const ColoredBox(color: PhoenixColors.bgElevated),
          const DecoratedBox(
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                stops: [0.0, 0.45, 0.85, 1.0],
                colors: [Color(0x66090A0D), Color(0x22090A0D), Color(0xE8090A0D), PhoenixColors.bg],
              ),
            ),
          ),
          // Top brand + settings pill
          Positioned(
            top: 0,
            left: 16,
            right: 16,
            child: SafeArea(
              bottom: false,
              child: Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Row(
                  children: [
                    GlassSurface(
                      borderRadius: 999,
                      blur: 20,
                      color: const Color(0x4712141C),
                      borderColor: const Color(0x33FFFFFF),
                      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 7),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Image.asset(
                            'assets/images/icon.png',
                            width: 20,
                            height: 20,
                            filterQuality: FilterQuality.high,
                            errorBuilder: (_, _, _) => const Icon(
                              Icons.local_movies_rounded,
                              size: 16,
                              color: PhoenixColors.accent,
                            ),
                          ),
                          const SizedBox(width: 7),
                          const Text(
                            'Phoenix',
                            style: TextStyle(
                              color: Colors.white,
                              fontSize: 13,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                          const SizedBox(width: 4),
                          const Text(
                            'Player',
                            style: TextStyle(
                              color: PhoenixColors.accent,
                              fontSize: 13,
                              fontWeight: FontWeight.w700,
                            ),
                          ),
                        ],
                      ),
                    ),
                    const Spacer(),
                    MobileRoundButton(
                      icon: Icons.settings_rounded,
                      tooltip: context.l10n.settings,
                      onTap: () => context.push('/settings'),
                    ),
                  ],
                ),
              ),
            ),
          ),
          // Bottom spotlight details + Liquid Glass CTAs
          Positioned(
            left: 20,
            right: 20,
            bottom: 20,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                GlassSurface(
                  borderRadius: 999,
                  blur: 16,
                  padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                  child: Text(
                    [
                      context.l10n.homeNumberOneTrending.toUpperCase(),
                      if (movie.rating != null) '★ ${movie.rating!.toStringAsFixed(1)}',
                    ].join('  ·  '),
                    style: const TextStyle(
                      color: PhoenixColors.accent,
                      fontSize: 11,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ),
                const SizedBox(height: 10),
                Text(
                  movie.title,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 30,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.6,
                    height: 1.08,
                  ),
                ),
                const SizedBox(height: 6),
                Text(
                  [
                    if (movie.year != null) '${movie.year}',
                    ...movie.genres.take(2).map((g) => genreLabel(context.l10n, g)),
                  ].join('  ·  '),
                  style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: 13),
                ),
                const SizedBox(height: 16),
                Row(
                  children: [
                    Expanded(
                      child: PhoenixGoldButton(
                        height: 44,
                        label: searching
                            ? context.l10n.findingStreams
                            : canResume
                            ? context.l10n.resume
                            : context.l10n.watchNow,
                        icon: Icons.play_arrow_rounded,
                        onPressed: best == null
                            ? null
                            : () => context.push(
                                '/player',
                                extra: PlayRequest(
                                  title: movie.title,
                                  source: best,
                                  imdbId: movie.imdbId,
                                  mediaSnapshot: LibraryEntry.movie(movie).stored,
                                  fallbackDurationSecs: (movie.runtimeMinutes ?? 0) > 0
                                      ? movie.runtimeMinutes! * 60
                                      : null,
                                  resumePositionSecs: canResume ? resumeSecs : null,
                                  fileIndex: best.fileIndex,
                                  alternatives: movie.sources,
                                ),
                              ),
                      ),
                    ),
                    const SizedBox(width: 10),
                    GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onTap: () => context.push('/movie', extra: movie),
                      child: SizedBox(
                        height: 44,
                        child: GlassSurface(
                          borderRadius: 9,
                          blur: 22,
                          color: Color(0x4D12141C),
                          borderColor: Color(0x36FFFFFF),
                          padding: EdgeInsets.symmetric(horizontal: 20),
                          child: Center(
                            child: Text(
                              context.l10n.details,
                              style: TextStyle(
                                color: Colors.white,
                                fontWeight: FontWeight.w600,
                                fontSize: 13.5,
                                letterSpacing: -0.1,
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _MobilePosterRail extends StatelessWidget {
  const _MobilePosterRail({
    required this.title,
    required this.items,
    required this.onTap,
    this.subtitles,
    this.titleMaxLines = 1,
  });

  final String title;
  final List<MovieItem> items;
  final ValueChanged<MovieItem> onTap;
  final List<String>? subtitles;
  final int titleMaxLines;

  @override
  Widget build(BuildContext context) {
    final hasSubtitles = subtitles != null;
    return Padding(
      padding: const EdgeInsets.only(top: 22),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
            child: MobileSectionTitle(title, maxLines: titleMaxLines),
          ),
          const SizedBox(height: 12),
          SizedBox(
            height: hasSubtitles ? 224 : 206,
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              padding: const EdgeInsets.symmetric(horizontal: 20),
              itemCount: items.length,
              separatorBuilder: (_, _) => const SizedBox(width: 12),
              itemBuilder: (_, i) {
                final m = items[i];
                final sub = subtitles != null && i < subtitles!.length ? subtitles![i] : null;
                return MobilePosterTile(
                  width: 126,
                  title: m.title,
                  subtitle: sub,
                  poster: m.poster,
                  rating: m.rating,
                  onTap: () => onTap(m),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}

class _MobileShowRail extends StatelessWidget {
  const _MobileShowRail({
    required this.title,
    required this.items,
    required this.onTap,
    this.subtitles,
    this.titleMaxLines = 1,
  });

  final String title;
  final List<ShowItem> items;
  final ValueChanged<ShowItem> onTap;
  final List<String>? subtitles;
  final int titleMaxLines;

  @override
  Widget build(BuildContext context) {
    final hasSubtitles = subtitles != null;
    return Padding(
      padding: const EdgeInsets.only(top: 22),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
            child: MobileSectionTitle(title, maxLines: titleMaxLines),
          ),
          const SizedBox(height: 12),
          SizedBox(
            height: hasSubtitles ? 224 : 206,
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              padding: const EdgeInsets.symmetric(horizontal: 20),
              itemCount: items.length,
              separatorBuilder: (_, _) => const SizedBox(width: 12),
              itemBuilder: (_, i) {
                final s = items[i];
                final sub = subtitles != null && i < subtitles!.length ? subtitles![i] : null;
                return MobilePosterTile(
                  width: 126,
                  title: s.title,
                  subtitle: sub,
                  poster: s.poster,
                  rating: s.rating,
                  onTap: () => onTap(s),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}

/// "Continue Watching": what the user started, newest first, with progress.
/// Tapping opens the title's details, whose main button resumes playback.
class _ContinueWatchingRail extends StatelessWidget {
  const _ContinueWatchingRail({required this.items, required this.onTap});

  final List<WatchProgressItem> items;
  final ValueChanged<WatchProgressItem> onTap;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(top: 22),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: EdgeInsets.symmetric(horizontal: kMobilePagePadding),
            child: MobileSectionTitle(context.l10n.homeContinueWatching),
          ),
          const SizedBox(height: 12),
          SizedBox(
            height: 206,
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
              itemCount: items.length,
              separatorBuilder: (_, _) => const SizedBox(width: 12),
              itemBuilder: (_, i) {
                final p = items[i];
                final fraction = p.durationSecs > 0
                    ? (p.positionSecs / p.durationSecs).clamp(0.0, 1.0)
                    : 0.0;
                final code = p.season != null && p.episode != null
                    ? 'S${p.season.toString().padLeft(2, '0')}'
                          'E${p.episode.toString().padLeft(2, '0')}'
                    : null;
                return MobilePosterTile(
                  width: 126,
                  title: code == null ? p.media.title : '${p.media.title} · $code',
                  poster: p.media.poster,
                  rating: null,
                  progress: fraction,
                  onTap: () => onTap(p),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}

/// Sleek iOS-style rounded poster tile with Liquid Glass rating badge.
class MobilePosterTile extends StatelessWidget {
  const MobilePosterTile({
    super.key,
    required this.title,
    required this.poster,
    required this.rating,
    required this.onTap,
    this.width,
    this.progress,
    this.subtitle,
  });

  final String title;
  final String? poster;
  final double? rating;
  final VoidCallback onTap;
  final double? width;

  /// Watched fraction (0..1) drawn as a bar along the poster's bottom edge.
  final double? progress;

  /// Optional 1-line secondary label below the title (e.g. recommendation reason).
  final String? subtitle;

  @override
  Widget build(BuildContext context) {
    return GestureDetector(
      onTap: onTap,
      child: SizedBox(
        width: width,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Expanded(
              child: ClipRRect(
                borderRadius: BorderRadius.circular(14),
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: PhoenixColors.bgElevated,
                    border: Border.all(color: PhoenixColors.borderSubtle),
                    borderRadius: BorderRadius.circular(14),
                  ),
                  child: Stack(
                    fit: StackFit.expand,
                    children: [
                      if (poster != null)
                        CachedNetworkImage(
                          imageUrl: poster!,
                          fit: BoxFit.cover,
                          memCacheWidth: 320,
                          errorWidget: (_, _, _) => const Center(
                            child: Icon(Icons.movie_outlined, color: Colors.white24),
                          ),
                        )
                      else
                        const Center(child: Icon(Icons.movie_outlined, color: Colors.white24)),
                      if (rating != null)
                        Positioned(top: 7, right: 7, child: RatingPill(rating: rating!)),
                      if (progress != null)
                        Positioned(
                          left: 0,
                          right: 0,
                          bottom: 0,
                          child: LinearProgressIndicator(
                            value: progress!.clamp(0.0, 1.0),
                            minHeight: 4,
                            color: PhoenixColors.accent,
                            backgroundColor: const Color(0x66000000),
                          ),
                        ),
                    ],
                  ),
                ),
              ),
            ),
            const SizedBox(height: 6),
            Text(
              title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: 12.5,
                fontWeight: FontWeight.w600,
              ),
            ),
            if (subtitle != null && subtitle!.isNotEmpty) ...[
              const SizedBox(height: 2),
              Text(
                subtitle!,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: const TextStyle(
                  color: PhoenixColors.textMuted,
                  fontSize: 11,
                  fontWeight: FontWeight.w500,
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
