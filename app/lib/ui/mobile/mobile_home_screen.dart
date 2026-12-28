import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/close_own_route.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/release.dart';
import '../../features/details/application/show_route.dart';
import '../../features/browse/application/pick_activity.dart';
import '../../features/browse/presentation/visible_pick.dart';
import '../../features/player/presentation/player_screen.dart';
import '../../features/recommendations/presentation/library_progress.dart';
import '../../src/rust/api/types.dart';
import '../desktop/details_common.dart'
    show findResumedSource, mergeAndSortSources, safePickBestSource;
import '../desktop/desktop_browse_screen.dart' show openLibraryEntry;
import '../desktop/desktop_home_screen.dart' show resumeWatchProgress;
import '../desktop/desktop_wallpaper.dart' show SetShellWallpaper;
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_poster_marks.dart';
import '../theme/phoenix_text_measure.dart';
import '../theme/phoenix_theme.dart';
import 'mobile_glass_header.dart';
import 'mobile_shell.dart' show mobileDockClearance;
import 'mobile_widgets.dart';
import '../../l10n/l10n.dart';
import '../../features/browse/presentation/metadata_source_down.dart';
import '../../features/browse/application/metadata_source.dart';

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
    final maxH = ref.watch(settingsProvider.select((s) => s.defaultQualityHeight));

    // The top bar stays while the page scrolls (and while it loads or fails),
    // so Settings is always one tap away. Clear over the hero at the top, it
    // turns to frosted glass once the page scrolls, like the other tabs.
    return MobileGlassHeaderPage(
      header: const _MobileHomeTopBar(),
      body: (context, headerHeight) => feed.when(
        loading: () => Padding(
          padding: EdgeInsets.only(top: headerHeight),
          child: const Center(child: CircularProgressIndicator(color: PhoenixColors.accent)),
        ),
        error: (e, _) => MobilePageMessage(
          headerHeight: headerHeight,
          child: MetadataSourceDownView(error: e),
        ),
        data: (data) {
          final hero = data.spotlight.isNotEmpty ? data.spotlight.first : null;
          // No top padding: the hero runs full-bleed under the bar.
          return CustomScrollView(
            slivers: [
              // The Spotlight title's art becomes Home's blurred wallpaper.
              SliverToBoxAdapter(
                child: SetShellWallpaper(tab: '/home', url: hero?.fanart ?? hero?.poster),
              ),
              if (hero != null)
                SliverToBoxAdapter(
                  child: _MobileHeroBanner(movie: hero, maxQualityHeight: maxH),
                ),
              const SliverToBoxAdapter(child: _MobileContinueWatchingSection()),
              const SliverToBoxAdapter(child: _MobileNewEpisodesSection()),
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
              const SliverToBoxAdapter(child: _MobileForYouShowsSection()),
              const SliverToBoxAdapter(child: _MobileRediscoverSection()),
              const SliverToBoxAdapter(child: _MobileHiddenGemsSection()),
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
          );
        },
      ),
    );
  }
}

/// Home's top bar: the brand and the Settings button, both on frosted glass,
/// pinned over the page by [MobileGlassHeaderPage] (which adds the status bar
/// inset).
class _MobileHomeTopBar extends StatelessWidget {
  const _MobileHomeTopBar();

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      height: kMobileTopBarHeight,
      child: Padding(
        // Same margins and top gap as the Movies/Series/Library headers, so
        // the Settings button stays put when switching tabs.
        padding: const EdgeInsets.fromLTRB(kMobilePagePadding, 12, kMobilePagePadding, 4),
        child: Row(
          mainAxisAlignment: MainAxisAlignment.spaceBetween,
          children: [
            // Frosted like the Settings button (and the same 42 px), so the
            // brand stays readable over any artwork, bright posters included.
            // Flexible + scaleDown: large system font sizes shrink the
            // wordmark instead of pushing the Settings button off screen.
            Flexible(
              child: PhoenixGlass(
                tone: GlassTone.island,
                radius: PhoenixRadius.pill,
                blur: true,
                shadow: false,
                padding: const EdgeInsets.fromLTRB(7, 7, 16, 7),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Image.asset(
                      'assets/images/icon.png',
                      width: 28,
                      height: 28,
                      filterQuality: FilterQuality.high,
                      errorBuilder: (_, _, _) => const Icon(
                        Icons.local_movies_rounded,
                        size: 22,
                        color: PhoenixColors.accent,
                      ),
                    ),
                    const SizedBox(width: 9),
                    const Flexible(
                      child: FittedBox(
                        fit: BoxFit.scaleDown,
                        child: Text.rich(
                          TextSpan(
                            text: 'Phoenix ',
                            children: [
                              TextSpan(
                                text: 'Player',
                                style: TextStyle(color: PhoenixColors.accent),
                              ),
                            ],
                          ),
                          maxLines: 1,
                          style: TextStyle(
                            color: Colors.white,
                            fontSize: PhoenixType.title,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
            const SizedBox(width: 12),
            const MobileSettingsButton(),
          ],
        ),
      ),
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
  Widget? note,
}) {
  if (!value.hasValue) {
    if (!value.isLoading) return const SizedBox.shrink();
    return _MobileRailPlaceholder(title: title, height: hasSubtitles ? 224 : 206, note: note);
  }
  final data = value.requireValue;
  if (isEmpty(data)) return const SizedBox.shrink();
  return build(data);
}

class _MobileContinueWatchingSection extends ConsumerWidget {
  const _MobileContinueWatchingSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final items = continueWatchingCards(ref.watch(continueWatchingProvider));
    if (items.isEmpty) return const SizedBox.shrink();
    return _ContinueWatchingRail(
      items: items,
      onTap: (p) => unawaited(openLibraryEntry(context, LibraryEntry.fromStored(p.media))),
      onLongPress: (p) => unawaited(_showContinueWatchingActions(context, ref, p)),
    );
  }
}

/// Long press on a Continue Watching tile (phones have no hover buttons):
/// resume where it stopped, open the details, or drop it from the row.
Future<void> _showContinueWatchingActions(
  BuildContext context,
  WidgetRef ref,
  WatchProgressItem p,
) async {
  unawaited(HapticFeedback.mediumImpact());
  final l = context.l10n;
  final code = continueWatchingEpisodeCode(p);
  final action = await showModalBottomSheet<_CwAction>(
    context: context,
    // Root navigator: the floating dock would cover the bottom of the sheet.
    useRootNavigator: true,
    isScrollControlled: true,
    useSafeArea: true,
    backgroundColor: Colors.transparent,
    elevation: 0,
    builder: (sheetContext) {
      Widget row(_CwAction a, IconData icon, String label, {Color color = PhoenixColors.textPrimary}) =>
          ListTile(
            contentPadding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
            leading: Icon(icon, color: color),
            title: Text(label, style: TextStyle(color: color, fontWeight: FontWeight.w600)),
            onTap: () => closeOwnRoute(sheetContext, a),
          );
      return MobileGlassSheet(
        child: SafeArea(
          top: false,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(kMobilePagePadding, 20, kMobilePagePadding, 8),
                child: MobileSectionTitle(code == null ? p.media.title : '${p.media.title} · $code'),
              ),
              row(
                _CwAction.resume,
                Icons.play_arrow_rounded,
                p.positionSecs > 0 ? l.resumeTime(formatTimestamp(p.positionSecs)) : l.resume,
              ),
              row(_CwAction.details, Icons.info_outline_rounded, l.details),
              row(
                _CwAction.remove,
                Icons.close_rounded,
                l.removeFromContinueWatching,
                color: PhoenixColors.textSecondary,
              ),
              const SizedBox(height: 8),
            ],
          ),
        ),
      );
    },
  );
  if (!context.mounted) return;
  switch (action) {
    case _CwAction.resume:
      resumeWatchProgress(context, ref, p);
    case _CwAction.details:
      unawaited(openLibraryEntry(context, LibraryEntry.fromStored(p.media)));
    case _CwAction.remove:
      ref.read(continueWatchingProvider.notifier).removeCard(p);
    case null:
      break;
  }
}

enum _CwAction { resume, details, remove }

/// `S01E02` for an episode's progress, `null` for a movie.
String? continueWatchingEpisodeCode(WatchProgressItem p) => p.season != null && p.episode != null
    ? 'S${p.season.toString().padLeft(2, '0')}E${p.episode.toString().padLeft(2, '0')}'
    : null;

class _MobileForYouMoviesSection extends ConsumerWidget {
  const _MobileForYouMoviesSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (!ref.watch(hasTasteHistoryProvider)) return const SizedBox.shrink();
    final picks = ref.watch(shownMoviePicksProvider);
    const note = LibraryProgressLine(
      padding: EdgeInsets.fromLTRB(kMobilePagePadding, 6, kMobilePagePadding, 0),
    );
    return _mobileAsyncRailSlot(
      note: note,
      value: picks,
      title: context.l10n.homeTopPicks,
      hasSubtitles: true,
      isEmpty: (d) => d.isEmpty,
      build: (d) => _MobilePosterRail(
        title: context.l10n.homeTopPicks,
        note: note,
        items: [for (final r in d) r.movie],
        trackActivity: true,
        subtitles: [
          for (final r in d) pickReasonShort(context.l10n, r.reasonKind, r.reasonValues, r.reason),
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

class _MobileForYouShowsSection extends ConsumerWidget {
  const _MobileForYouShowsSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (!ref.watch(hasTasteHistoryProvider)) return const SizedBox.shrink();
    final picks = ref.watch(shownShowPicksProvider);
    return _mobileAsyncRailSlot(
      value: picks,
      title: context.l10n.homeSeriesForYou,
      hasSubtitles: true,
      isEmpty: (d) => d.isEmpty,
      build: (d) => _MobileShowRail(
        title: context.l10n.homeSeriesForYou,
        items: [for (final r in d) r.show_],
        trackActivity: true,
        subtitles: [
          for (final r in d) pickReasonShort(context.l10n, r.reasonKind, r.reasonValues, r.reason),
        ],
        onTap: (s) => context.push('/show', extra: s),
      ),
    );
  }
}

// TMDB-only Home rows (ADR 0055) appear once loaded: no placeholder, since
// they may well turn out empty, and nothing in Legacy mode.

class _MobileHiddenGemsSection extends ConsumerWidget {
  const _MobileHiddenGemsSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (!ref.watch(usesTmdbProvider)) return const SizedBox.shrink();
    final d = ref.watch(shownHiddenGemsProvider).value;
    if (d == null || d.isEmpty) return const SizedBox.shrink();
    final l = context.l10n;
    final hasPersonal = d.any((g) => g.reasonKind != null);
    return _MobilePosterRail(
      title: l.homeHiddenGems,
      items: [for (final g in d) g.movie],
      subtitles: hasPersonal
          ? [
              for (final g in d)
                g.reasonKind != null ? pickReasonShort(l, g.reasonKind!, g.reasonValues, g.reason) : '',
            ]
          : null,
      onTap: (m) => context.push('/movie', extra: m),
    );
  }
}

/// Height of a rail whose posters each have one of [facts] below the title: with large text a
/// fact that needs another line makes the rail higher instead of being cut.
double _factRailHeight(BuildContext context, List<String> facts) {
  double height(String text) => phoenixTextHeight(context, text, MobilePosterTile.subtitleStyle, _posterWidth);
  final line = height('0');
  return 224 + facts.map(height).fold(line, math.max) - line;
}

/// Width of a poster in the rails.
const _posterWidth = 126.0;

/// "Rediscover": old favorites never started, each saying when it was saved.
class _MobileRediscoverSection extends ConsumerWidget {
  const _MobileRediscoverSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final entries = ref.watch(rediscoverProvider);
    if (entries.isEmpty) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.only(top: 22),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
            child: MobileSectionTitle(context.l10n.homeRediscover),
          ),
          const SizedBox(height: 12),
          SizedBox(
            height: _factRailHeight(
              context,
              [for (final e in entries) rediscoverSavedLabel(context.l10n, e.stored.addedAt)],
            ),
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              padding: const EdgeInsets.symmetric(horizontal: 20),
              itemCount: entries.length,
              separatorBuilder: (_, _) => const SizedBox(width: 12),
              itemBuilder: (_, i) {
                final e = entries[i];
                return MobilePosterTile(
                  width: 126,
                  title: e.title,
                  subtitle: rediscoverSavedLabel(context.l10n, e.stored.addedAt),
                  wholeSubtitle: true,
                  poster: e.poster,
                  rating: e.rating,
                  release: e.stored.comesOut,
                  imdbId: e.id,
                  onTap: () => openLibraryEntry(context, e),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}

/// "New episodes": the next episode to watch of each followed show with a
/// newly aired one; a tile opens the show at that episode.
class _MobileNewEpisodesSection extends ConsumerWidget {
  const _MobileNewEpisodesSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final items = ref.watch(shownNewEpisodesProvider).value ?? const [];
    if (items.isEmpty) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.only(top: 22),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
            child: MobileSectionTitle(context.l10n.homeNewEpisodes),
          ),
          const SizedBox(height: 12),
          SizedBox(
            height: _factRailHeight(context, [for (final i in items) newEpisodeLabel(context.l10n, i)]),
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              padding: const EdgeInsets.symmetric(horizontal: 20),
              itemCount: items.length,
              separatorBuilder: (_, _) => const SizedBox(width: 12),
              itemBuilder: (_, i) {
                final item = items[i];
                final show = item.show_;
                return MobilePosterTile(
                  width: 126,
                  title: show.title,
                  subtitle: newEpisodeLabel(context.l10n, item),
                  wholeSubtitle: true,
                  poster: show.poster,
                  rating: show.rating,
                  imdbId: show.imdbId,
                  onTap: () => context.push(
                    '/show',
                    extra: item.premiere
                        ? ShowRoute(show)
                        : ShowRoute(show, season: item.season, episode: item.episode),
                  ),
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}

class _MobileTopRatedSection extends ConsumerWidget {
  const _MobileTopRatedSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final topRated = ref.watch(topRatedMoviesProvider);
    final title = topRatedTitle(context.l10n, tmdb: ref.watch(usesTmdbProvider));
    return _mobileAsyncRailSlot(
      value: topRated,
      title: title,
      isEmpty: (d) => d.isEmpty,
      build: (d) => _MobilePosterRail(
        title: title,
        items: d,
        onTap: (m) => context.push('/movie', extra: m),
      ),
    );
  }
}

class _MobileRailPlaceholder extends StatelessWidget {
  const _MobileRailPlaceholder({required this.title, required this.height, this.note});

  final String title;
  final Widget? note;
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
          ?note,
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
    final sources = mergeAndSortSources(movie.sources, extra.value?.sources ?? const []);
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
          // The art melts into the wallpaper instead of ending on black.
          if (art != null) MobileHeroArt(url: art, memCacheWidth: 960),
          // Bottom spotlight details + Liquid Glass CTAs
          Positioned(
            left: 20,
            right: 20,
            bottom: 20,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                UpcomingBadge(release: movie.comesOut, dated: true, padding: const EdgeInsets.only(bottom: 12)),
                // A caption, not a control: spaced capitals, no glass capsule.
                Text(
                  [
                    context.l10n.homeNumberOneTrending.toUpperCase(),
                    if (movie.rating != null) '★ ${movie.rating!.toStringAsFixed(1)}',
                  ].join('  ·  '),
                  style: const TextStyle(
                    color: PhoenixColors.accent,
                    fontSize: PhoenixType.caption,
                    fontWeight: FontWeight.w700,
                    letterSpacing: 1.4,
                    shadows: _heroTextShadow,
                  ),
                ),
                const SizedBox(height: 8),
                Text(
                  movie.title,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: PhoenixType.display,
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
                  style: const TextStyle(
                    color: PhoenixColors.textSecondary,
                    fontSize: PhoenixType.body,
                  ),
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
                        child: PhoenixGlass(
                          tone: GlassTone.island,
                          radius: PhoenixRadius.sm,
                          blur: true,
                          shadow: false,
                          // The narrowest phones need the room for the button beside it.
                          padding: EdgeInsets.symmetric(
                            horizontal: MediaQuery.sizeOf(context).width < 360 ? 14 : 20,
                          ),
                          child: Center(
                            child: Text(
                              context.l10n.details,
                              style: TextStyle(
                                color: Colors.white,
                                fontWeight: FontWeight.w600,
                                fontSize: PhoenixType.body,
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

/// Soft shadow under text drawn straight on hero art (no capsule behind it).
const _heroTextShadow = [Shadow(color: Color(0x99000000), blurRadius: 12)];

class _MobilePosterRail extends StatelessWidget {
  const _MobilePosterRail({
    required this.title,
    required this.items,
    required this.onTap,
    this.subtitles,
    this.note,
    this.trackActivity = false,
  });

  final String title;

  /// Small status under the title.
  final Widget? note;
  final List<MovieItem> items;
  final ValueChanged<MovieItem> onTap;
  final List<String>? subtitles;
  final bool trackActivity;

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
            child: MobileSectionTitle(title),
          ),
          ?note,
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
                final card = MobilePosterTile(
                  width: 126,
                  title: m.title,
                  subtitle: sub,
                  poster: m.poster,
                  rating: m.rating,
                  release: m.comesOut,
                  imdbId: m.imdbId,
                  onTap: () {
                    if (trackActivity) pickActivity.note(m.imdbId, opened: true);
                    onTap(m);
                  },
                );
                return trackActivity ? VisiblePick(id: m.imdbId, child: card) : card;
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
    this.trackActivity = false,
  });

  final String title;
  final List<ShowItem> items;
  final ValueChanged<ShowItem> onTap;
  final List<String>? subtitles;
  final bool trackActivity;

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
            child: MobileSectionTitle(title),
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
                final card = MobilePosterTile(
                  width: 126,
                  title: s.title,
                  subtitle: sub,
                  poster: s.poster,
                  rating: s.rating,
                  imdbId: s.imdbId,
                  onTap: () {
                    if (trackActivity) pickActivity.note(s.imdbId, opened: true);
                    onTap(s);
                  },
                );
                return trackActivity ? VisiblePick(id: s.imdbId, child: card) : card;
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
  const _ContinueWatchingRail({required this.items, required this.onTap, required this.onLongPress});

  final List<WatchProgressItem> items;
  final ValueChanged<WatchProgressItem> onTap;

  /// Opens the tile's actions (resume, details, remove).
  final ValueChanged<WatchProgressItem> onLongPress;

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
                final code = continueWatchingEpisodeCode(p);
                return MobilePosterTile(
                  width: 126,
                  title: code == null ? p.media.title : '${p.media.title} · $code',
                  poster: p.media.poster,
                  rating: null,
                  release: p.media.comesOut,
                  progress: fraction,
                  onTap: () => onTap(p),
                  onLongPress: () => onLongPress(p),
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
///
/// Given an [imdbId], watched and favorite titles carry the same marks as the
/// desktop and TV cards (`phoenix_poster_marks.dart`), as state only: tapping
/// anywhere opens the title.
class MobilePosterTile extends ConsumerWidget {
  const MobilePosterTile({
    super.key,
    required this.title,
    required this.poster,
    required this.rating,
    required this.onTap,
    this.width,
    this.progress,
    this.subtitle,
    this.wholeSubtitle = false,
    this.onLongPress,
    this.imdbId,
    this.release,
  });

  final String title;
  final String? poster;
  final double? rating;

  /// When a movie comes out: until then the poster says "Upcoming".
  final MovieRelease? release;
  final VoidCallback onTap;

  /// Optional long-press action (e.g. the Continue Watching actions sheet).
  final VoidCallback? onLongPress;
  final double? width;

  /// Watched fraction (0..1) drawn as a bar along the poster's bottom edge.
  final double? progress;

  /// Optional 1-line secondary label below the title (e.g. recommendation reason).
  final String? subtitle;

  /// [subtitle] is a short fact that must be read whole: it takes the lines it needs.
  final bool wholeSubtitle;

  static const subtitleStyle = TextStyle(
    color: PhoenixColors.textMuted,
    fontSize: PhoenixType.caption,
    fontWeight: FontWeight.w500,
  );

  /// The title's id; when set, the tile shows whether it is watched / a favorite.
  final String? imdbId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final id = imdbId;
    // Per-tile select: a library change rebuilds only tiles whose marks change.
    final (watched, favorite) = id == null
        ? (false, false)
        : ref.watch(libraryProvider.select((l) => (l.isWatched(id), l.isFavorite(id))));
    return GestureDetector(
      onTap: onTap,
      onLongPress: onLongPress,
      child: SizedBox(
        width: width,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Expanded(
              child: ClipRRect(
                borderRadius: BorderRadius.circular(PhoenixRadius.md),
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: PhoenixGlass.panelFill,
                    border: Border.all(color: PhoenixGlass.rim),
                    borderRadius: BorderRadius.circular(PhoenixRadius.md),
                  ),
                  child: Container(
                    foregroundDecoration: watched ? watchedPosterRim(PhoenixRadius.md) : null,
                    child: Stack(
                      fit: StackFit.expand,
                      children: [
                        if (poster != null)
                          PhoenixNetworkImage(
                            imageUrl: poster!,
                            memCacheWidth: 320,
                            color: watched ? kWatchedPosterDim : null,
                            colorBlendMode: watched ? BlendMode.darken : null,
                            errorWidget: (_, _, _) => const Center(
                              child: Icon(Icons.movie_outlined, color: Colors.white24),
                            ),
                          )
                        else
                          const Center(child: Icon(Icons.movie_outlined, color: Colors.white24)),
                        if (watched) const Positioned(top: 7, left: 7, child: PosterWatchedBadge()),
                        if (rating != null)
                          Positioned(top: 7, right: 7, child: RatingPill(rating: rating!)),
                        PosterBottomMarks(
                          inset: progress == null ? 7 : 10,
                          release: release,
                          marks: watched || favorite
                              ? PosterStateMarks(isWatched: watched, isFavorite: favorite)
                              : null,
                        ),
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
            ),
            const SizedBox(height: 6),
            Text(
              title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.small,
                fontWeight: FontWeight.w600,
              ),
            ),
            if (subtitle != null && subtitle!.isNotEmpty) ...[
              const SizedBox(height: 2),
              Text(
                subtitle!,
                maxLines: wholeSubtitle ? null : 1,
                overflow: wholeSubtitle ? null : TextOverflow.ellipsis,
                style: subtitleStyle,
              ),
            ],
          ],
        ),
      ),
    );
  }
}
