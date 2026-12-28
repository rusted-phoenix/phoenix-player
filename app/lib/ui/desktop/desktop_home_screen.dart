import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/stray_clicks.dart';
import '../../app/top_route.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/release.dart';
import '../../features/details/application/show_route.dart';
import '../../features/browse/application/pick_activity.dart';
import '../../features/browse/presentation/visible_pick.dart';
import '../../features/player/presentation/player_screen.dart';
import '../../features/recommendations/presentation/library_progress.dart';
import '../../src/rust/api/types.dart';
import '../theme/phoenix_baked_blur.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_controls.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_poster_marks.dart';
import '../theme/phoenix_theme.dart';
import 'desktop_wallpaper.dart';
import 'desktop_browse_screen.dart' show openLibraryEntry;
import 'desktop_media_card.dart';
import '../../l10n/l10n.dart';
import '../../features/browse/presentation/metadata_source_down.dart';
import '../../features/browse/application/metadata_source.dart';

/// Editorial Cinema Noir Home Discovery screen: asymmetric Spotlight showcase,
/// Continue Watching, personal "Top Picks for You" (movies & series, learned
/// on-device from the user's own activity), Top 10 Right Now, New Releases,
/// "Because you watched ...", Top Rated on IMDb and Trending Series.
///
/// Each async rail lives inside its own [Consumer] so progress ticks (every 5s
/// during playback) or a single rail completing never rebuild Spotlight, Top 10,
/// or unrelated rails.
class DesktopHomeScreen extends ConsumerWidget {
  const DesktopHomeScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final feed = ref.watch(homeFeedProvider);

    return feed.when(
      loading: () => const Center(
        child: SizedBox(
          width: 22,
          height: 22,
          child: CircularProgressIndicator(
            strokeWidth: 2,
            color: PhoenixColors.textSecondary,
          ),
        ),
      ),
      error: (e, _) => MetadataSourceDownView(error: e),
      data: (data) => ListView(
        padding: const EdgeInsets.fromLTRB(
          PhoenixMetrics.pageGutter,
          PhoenixMetrics.shellBarExtent + 30,
          PhoenixMetrics.pageGutter,
          56,
        ),
        children: [
          // The featured title's art becomes Home's blurred wallpaper.
          SetShellWallpaper(
            tab: '/home',
            url: data.spotlight.isEmpty
                ? null
                : data.spotlight.first.fanart ?? data.spotlight.first.poster,
          ),
          if (data.spotlight.isNotEmpty) ...[
            _EditorialSectionHeader(
              kicker: context.l10n.homeKickerFeatured,
              title: context.l10n.homeSpotlight,
              trailing: PhoenixGlass(
                radius: PhoenixRadius.pill,
                shadow: false,
                padding: const EdgeInsets.symmetric(
                  horizontal: 14,
                  vertical: 8,
                ),
                child: Text(
                  context.l10n.homeSpotlightCount(data.spotlight.length),
                  style: const TextStyle(
                    color: PhoenixColors.textSecondary,
                    fontSize: PhoenixType.caption,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ),
            const SizedBox(height: 14),
            _SpotlightGrid(items: data.spotlight),
            const SizedBox(height: 40),
          ],
          const _HomeContinueWatchingSection(),
          const _HomeNewEpisodesSection(),
          const _HomeForYouMoviesSection(),
          if (data.topTenMovies.isNotEmpty) ...[
            Consumer(
              builder: (_, ref, _) => _TopTenRow(
                movies: data.topTenMovies,
                library: ref.watch(libraryProvider),
                ref: ref,
              ),
            ),
            const SizedBox(height: 40),
          ],
          const _HomeNewReleasesSection(),
          const _HomeForYouShowsSection(),
          const _HomeRediscoverSection(),
          const _HomeHiddenGemsSection(),
          const _HomeTopRatedSection(),
          if (data.trendingShows.isNotEmpty)
            Consumer(
              builder: (_, ref, _) => _HorizontalShowRow(
                kicker: context.l10n.homeKickerOnAir,
                title: context.l10n.homeTrendingSeries,
                shows: data.trendingShows,
                library: ref.watch(libraryProvider),
                ref: ref,
              ),
            ),
        ],
      ),
    );
  }
}

/// Renders an async Home rail in isolation: placeholder on first load, hidden
/// when empty, and keeps old picks visible while reloading.
Widget _asyncRailSlot<T>({
  required AsyncValue<T> value,
  required String kicker,
  required String title,
  required bool Function(T data) isEmpty,
  required Widget Function(T data) build,
  Widget? note,
  bool show = true,
}) {
  if (!show) return const SizedBox.shrink();
  if (!value.hasValue) {
    if (!value.isLoading) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.only(bottom: 40),
      child: _RailPlaceholder(kicker: kicker, title: title, note: note),
    );
  }
  final data = value.requireValue;
  if (isEmpty(data)) return const SizedBox.shrink();
  return Padding(
    padding: const EdgeInsets.only(bottom: 40),
    child: build(data),
  );
}

/// Resumes a Continue Watching card where it stopped (same torrent and file),
/// or opens its details page when the card has no torrent to resume from.
/// Shared by the desktop and TV Home screens.
void resumeWatchProgress(
  BuildContext context,
  WidgetRef ref,
  WatchProgressItem p,
) {
  final magnet = p.magnet;
  if (magnet != null && magnet.isNotEmpty) {
    final epCode = p.season != null && p.episode != null
        ? ' · S${p.season!.toString().padLeft(2, '0')}E${p.episode!.toString().padLeft(2, '0')}'
        : '';
    final quality = (p.sourceLabel ?? '').split(' · ').first;
    openPlayer(
      GoRouter.of(context),
      PlayRequest(
        title: '${p.media.title}$epCode',
        source: SourceItem(
          magnet: magnet,
          quality: quality.isEmpty ? '1080p' : quality,
          height: quality.contains('2160')
              ? 2160
              : quality.contains('720')
              ? 720
              : 1080,
          seeds: 0,
          peers: 0,
          fileIndex: p.fileIndex,
        ),
        season: p.season,
        episode: p.episode,
        imdbId: p.media.imdbId,
        mediaSnapshot: p.media,
        resumePositionSecs: p.positionSecs,
        fileIndex: p.fileIndex,
        initialCastDevice: ref.read(selectedExternalPlayerProvider),
      ),
    );
  } else {
    openLibraryEntry(context, LibraryEntry.fromStored(p.media));
  }
}

class _HomeContinueWatchingSection extends ConsumerWidget {
  const _HomeContinueWatchingSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final continueWatching = continueWatchingCards(
      ref.watch(continueWatchingProvider),
    );
    if (continueWatching.isEmpty) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.only(bottom: 40),
      child: _ContinueWatchingRow(
        items: continueWatching,
        onResume: (p) => resumeWatchProgress(context, ref, p),
        onOpenDetails: (p) =>
            openLibraryEntry(context, LibraryEntry.fromStored(p.media)),
        onDismiss: (p) =>
            ref.read(continueWatchingProvider.notifier).removeCard(p),
      ),
    );
  }
}

class _HomeForYouMoviesSection extends ConsumerWidget {
  const _HomeForYouMoviesSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final hasHistory = ref.watch(hasTasteHistoryProvider);
    if (!hasHistory) return const SizedBox.shrink();
    final forYouMovies = ref.watch(shownMoviePicksProvider);
    final library = ref.watch(libraryProvider);
    return _asyncRailSlot(
      value: forYouMovies,
      kicker: context.l10n.homeKickerForYou,
      title: context.l10n.homeTopPicks,
      note: const LibraryProgressLine(),
      isEmpty: (d) => d.isEmpty,
      build: (d) => _HorizontalMovieRow(
        kicker: context.l10n.homeKickerForYou,
        title: context.l10n.homeTopPicks,
        note: const LibraryProgressLine(),
        movies: [for (final r in d) r.movie],
        trackActivity: true,
        subtitles: [
          for (final r in d)
            pickReasonShort(
              context.l10n,
              r.reasonKind,
              r.reasonValues,
              r.reason,
            ),
        ],
        subtitleTooltips: [
          for (final r in d)
            pickReasonLabel(
              context.l10n,
              r.reasonKind,
              r.reasonValues,
              r.reason,
            ),
        ],
        library: library,
        posterOnly: false,
        ref: ref,
      ),
    );
  }
}

class _HomeNewReleasesSection extends ConsumerWidget {
  const _HomeNewReleasesSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final newReleases = ref.watch(newReleasesProvider);
    final library = ref.watch(libraryProvider);
    return _asyncRailSlot(
      value: newReleases,
      kicker: context.l10n.homeKickerJustReleased,
      title: context.l10n.homeNewReleases,
      isEmpty: (d) => d.isEmpty,
      build: (d) => _HorizontalMovieRow(
        kicker: context.l10n.homeKickerJustReleased,
        title: context.l10n.homeNewReleases,
        movies: d,
        library: library,
        posterOnly: false,
        ref: ref,
      ),
    );
  }
}

class _HomeForYouShowsSection extends ConsumerWidget {
  const _HomeForYouShowsSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final hasHistory = ref.watch(hasTasteHistoryProvider);
    if (!hasHistory) return const SizedBox.shrink();
    final forYouShows = ref.watch(shownShowPicksProvider);
    final library = ref.watch(libraryProvider);
    return _asyncRailSlot(
      value: forYouShows,
      kicker: context.l10n.homeKickerForYou,
      title: context.l10n.homeSeriesForYou,
      isEmpty: (d) => d.isEmpty,
      build: (d) => _HorizontalShowRow(
        kicker: context.l10n.homeKickerForYou,
        title: context.l10n.homeSeriesForYou,
        shows: [for (final r in d) r.show_],
        trackActivity: true,
        subtitles: [
          for (final r in d)
            pickReasonShort(
              context.l10n,
              r.reasonKind,
              r.reasonValues,
              r.reason,
            ),
        ],
        subtitleTooltips: [
          for (final r in d)
            pickReasonLabel(
              context.l10n,
              r.reasonKind,
              r.reasonValues,
              r.reason,
            ),
        ],
        library: library,
        ref: ref,
      ),
    );
  }
}

// TMDB-only Home rows (ADR 0055) appear once loaded: no placeholder, since
// they may well turn out empty, and nothing in Legacy mode.

class _HomeHiddenGemsSection extends ConsumerWidget {
  const _HomeHiddenGemsSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (!ref.watch(usesTmdbProvider)) return const SizedBox.shrink();
    final d = ref.watch(shownHiddenGemsProvider).value;
    if (d == null || d.isEmpty) return const SizedBox.shrink();
    final l = context.l10n;
    final hasPersonal = d.any((g) => g.reasonKind != null);
    return Padding(
      padding: const EdgeInsets.only(bottom: 40),
      child: _HorizontalMovieRow(
        kicker: l.homeKickerHiddenGems,
        title: l.homeHiddenGems,
        movies: [for (final g in d) g.movie],
        subtitles: hasPersonal
            ? [
                for (final g in d)
                  g.reasonKind != null ? pickReasonShort(l, g.reasonKind!, g.reasonValues, g.reason) : '',
              ]
            : null,
        subtitleTooltips: hasPersonal
            ? [
                for (final g in d)
                  g.reasonKind != null ? pickReasonLabel(l, g.reasonKind!, g.reasonValues, g.reason) : '',
              ]
            : null,
        library: ref.watch(libraryProvider),
        posterOnly: false,
        ref: ref,
      ),
    );
  }
}

class _HomeRediscoverSection extends ConsumerWidget {
  const _HomeRediscoverSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final entries = ref.watch(rediscoverProvider);
    if (entries.isEmpty) return const SizedBox.shrink();
    final library = ref.watch(libraryProvider);
    final notifier = ref.read(libraryProvider.notifier);
    return Padding(
      padding: const EdgeInsets.only(bottom: 40),
      child: _PosterCardRow(
        kicker: context.l10n.homeKickerRediscover,
        title: context.l10n.homeRediscover,
        itemCount: entries.length,
        itemBuilder: (context, i) {
          final e = entries[i];
          return DesktopMediaCard(
            id: (e.isMovie ? 'movie' : 'show', e.id),
            title: e.title,
            subtitle: rediscoverSavedLabel(context.l10n, e.stored.addedAt),
            poster: e.poster,
            rating: e.rating,
            release: e.stored.comesOut,
            isFavorite: library.isFavorite(e.id),
            isWatched: library.isWatched(e.id),
            onTap: () => openLibraryEntry(context, e),
            onToggleFavorite: () => notifier.toggleFavorite(e),
            onToggleWatched: () => notifier.toggleWatched(e),
          );
        },
      ),
    );
  }
}

/// "New episodes": the next episode to watch of each followed show with a
/// newly aired one (built in Rust); a card opens the show at that episode.
class _HomeNewEpisodesSection extends ConsumerWidget {
  const _HomeNewEpisodesSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final items = ref.watch(shownNewEpisodesProvider).value ?? const [];
    if (items.isEmpty) return const SizedBox.shrink();
    final library = ref.watch(libraryProvider);
    final notifier = ref.read(libraryProvider.notifier);
    return Padding(
      padding: const EdgeInsets.only(bottom: 40),
      child: _PosterCardRow(
        kicker: context.l10n.homeKickerNewEpisodes,
        title: context.l10n.homeNewEpisodes,
        itemCount: items.length,
        itemBuilder: (context, i) {
          final item = items[i];
          final show = item.show_;
          return DesktopMediaCard(
            id: ('new-episode', show.imdbId, item.season, item.episode),
            title: show.title,
            subtitle: newEpisodeLabel(context.l10n, item),
            subtitleTooltip: item.premiere ? null : item.episodeTitle,
            poster: show.poster,
            rating: show.rating,
            isFavorite: library.isFavorite(show.imdbId),
            isWatched: library.isWatched(show.imdbId),
            onTap: () => context.push(
              '/show',
              extra: item.premiere
                  ? ShowRoute(show)
                  : ShowRoute(show, season: item.season, episode: item.episode),
            ),
            onToggleFavorite: () => notifier.toggleFavorite(LibraryEntry.show(show)),
            onToggleWatched: () => notifier.toggleWatched(LibraryEntry.show(show)),
          );
        },
      ),
    );
  }
}

class _HomeTopRatedSection extends ConsumerWidget {
  const _HomeTopRatedSection();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final topRated = ref.watch(topRatedMoviesProvider);
    final library = ref.watch(libraryProvider);
    final title = topRatedTitle(context.l10n, tmdb: ref.watch(usesTmdbProvider));
    return _asyncRailSlot(
      value: topRated,
      kicker: context.l10n.homeKickerAllTimeGreats,
      title: title,
      isEmpty: (d) => d.isEmpty,
      build: (d) => _HorizontalMovieRow(
        kicker: context.l10n.homeKickerAllTimeGreats,
        title: title,
        movies: d,
        library: library,
        posterOnly: false,
        ref: ref,
      ),
    );
  }
}

class _EditorialSectionHeader extends StatelessWidget {
  const _EditorialSectionHeader({
    required this.kicker,
    required this.title,
    this.note,
    this.trailing,
  });

  final String kicker;
  final String title;

  /// Small status next to the title.
  final Widget? note;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            PhoenixEyebrow(kicker),
            const SizedBox(height: 4),
            Text(
              title,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.title,
                fontWeight: FontWeight.w700,
                letterSpacing: -0.4,
                height: 1.15,
              ),
            ),
          ],
        ),
        if (note != null) ...[
          const SizedBox(width: 20),
          Expanded(
            child: Align(
              alignment: Alignment.bottomLeft,
              heightFactor: 1,
              child: Padding(padding: const EdgeInsets.only(bottom: 3), child: note),
            ),
          ),
          const SizedBox(width: 20),
        ] else
          const Spacer(),
        ?trailing,
      ],
    );
  }
}

class _SpotlightGrid extends StatefulWidget {
  const _SpotlightGrid({required this.items});

  final List<MovieItem> items;

  @override
  State<_SpotlightGrid> createState() => _SpotlightGridState();
}

class _SpotlightGridState extends State<_SpotlightGrid> {
  /// The card painted above the others: the last one the pointer entered. It
  /// stays on top while its tilt eases back, so a raised edge never slips
  /// under the card next to it.
  int _top = 0;

  @override
  Widget build(BuildContext context) {
    final items = widget.items;
    final hero = items.first;
    final side = items.skip(1).take(4).toList();

    return LayoutBuilder(
      builder: (context, constraints) {
        // A TV is 960 dp wide (880 dp of content) but has the room of a wide
        // window: keep the side-by-side layout there.
        final wide = constraints.maxWidth >= 920 || isTvUi;
        if (!wide) {
          return Column(
            children: [
              SizedBox(height: 360, child: _SpotlightHeroCard(movie: hero)),
              if (side.isNotEmpty) ...[
                const SizedBox(height: 14),
                GridView.count(
                  crossAxisCount: 2,
                  shrinkWrap: true,
                  physics: const NeverScrollableScrollPhysics(),
                  mainAxisSpacing: 14,
                  crossAxisSpacing: 14,
                  childAspectRatio: 1.65,
                  children: [
                    for (final m in side) _SpotlightMiniCard(movie: m),
                  ],
                ),
              ],
            ],
          );
        }
        // Wide: hero on the left, up to four minis in a 2x2 block on the right,
        // laid out by hand in a Stack so the paint order can follow the pointer.
        // TV: the whole Spotlight fits under the top bar on a 540 dp screen.
        final height = isTvUi ? 330.0 : 460.0;
        const gap = 14.0;
        final w = constraints.maxWidth;
        final heroW = side.isEmpty ? w : (w - gap) * 135 / 235;
        final sideX = heroW + gap;
        final sideW = w - sideX;
        final twoRows = side.length > 2;
        final rowH = twoRows ? (height - gap) / 2 : height;
        Rect miniRect(int i) {
          final row = i ~/ 2;
          final inRow = (twoRows && row == 1)
              ? side.length - 2
              : math.min(side.length, 2);
          final cellW = inRow > 1 ? (sideW - gap) / 2 : sideW;
          return Rect.fromLTWH(
            sideX + (i % 2) * (cellW + gap),
            row * (rowH + gap),
            cellW,
            rowH,
          );
        }

        final cards = <(int, Rect, Widget)>[
          (
            0,
            Rect.fromLTWH(0, 0, heroW, height),
            _SpotlightHeroCard(movie: hero),
          ),
          for (var i = 0; i < side.length; i++)
            (i + 1, miniRect(i), _SpotlightMiniCard(movie: side[i])),
        ];
        final top = cards.where((c) => c.$1 == _top);
        return SizedBox(
          height: height,
          child: Stack(
            clipBehavior: Clip.none,
            children: [
              for (final c in [...cards.where((c) => c.$1 != _top), ...top])
                Positioned.fromRect(
                  key: ValueKey('spotlight-${c.$1}'),
                  rect: c.$2,
                  child: MouseRegion(
                    onEnter: (_) {
                      if (_top != c.$1) setState(() => _top = c.$1);
                    },
                    child: c.$3,
                  ),
                ),
            ],
          ),
        );
      },
    );
  }
}

class _SpotlightHeroCard extends StatefulWidget {
  const _SpotlightHeroCard({required this.movie});

  final MovieItem movie;

  @override
  State<_SpotlightHeroCard> createState() => _SpotlightHeroCardState();
}

class _SpotlightHeroCardState extends State<_SpotlightHeroCard> {
  @override
  Widget build(BuildContext context) {
    final m = widget.movie;
    final art = m.fanart ?? m.poster;
    final meta = [
      if (m.year != null) '${m.year}',
      if (m.genres.isNotEmpty)
        m.genres.take(2).map((g) => genreLabel(context.l10n, g)).join(' · '),
    ].join('  ·  ');

    return TiltCard3D(
      onTap: () => context.push('/movie', extra: m),
      borderRadius: PhoenixRadius.xxl,
      // Wide card: a smaller angle keeps its far edge clear of the side cards.
      maxTilt: 0.022,
      hoverScale: 1.006,
      hoverLiftY: -2,
      child: Container(
        // Rim on top of the clipped art: drawn underneath, the art's antialiased
        // rounded edge left a thin dark seam along the curve.
        foregroundDecoration: BoxDecoration(
          borderRadius: BorderRadius.circular(PhoenixRadius.xxl),
          border: Border.all(color: PhoenixColors.glassRim),
        ),
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(PhoenixRadius.xxl),
          boxShadow: const [
            BoxShadow(
              color: Color(0x70000000),
              blurRadius: 28,
              offset: Offset(0, 14),
            ),
          ],
        ),
        child: ClipRRect(
          borderRadius: BorderRadius.circular(PhoenixRadius.xxl),
          child: Stack(
            fit: StackFit.expand,
            children: [
              _FrostedMeltArt(
                art: art,
                sharpWidth: 1280,
                meltFrom: 0.42,
                leftShade: true,
              ),
              Positioned(
                top: 16,
                left: 16,
                child: PhoenixGlass(
                  tone: GlassTone.smoke,
                  radius: PhoenixRadius.pill,
                  shadow: false,
                  padding: const EdgeInsets.symmetric(
                    horizontal: 11,
                    vertical: 5,
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        context.l10n.homeNumberOneTrending.toUpperCase(),
                        style: const TextStyle(
                          color: PhoenixColors.textPrimary,
                          fontSize: PhoenixType.micro,
                          fontWeight: FontWeight.w700,
                          letterSpacing: 0.8,
                        ),
                      ),
                    ],
                  ),
                ),
              ),
              if (m.rating != null)
                Positioned(
                  top: 14,
                  right: 14,
                  child: RatingPill(rating: m.rating!),
                ),
              // Text sits straight on the melted, frosted lower part of the art.
              Positioned(
                left: 28,
                right: 28,
                bottom: 24,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    UpcomingBadge(release: m.comesOut, dated: true, padding: const EdgeInsets.only(bottom: 10)),
                    if (meta.isNotEmpty) ...[
                      // Light text with a soft shadow: thin red text vanished on
                      // bright artwork (snow, sky) above the gradient.
                      Text(
                        meta.toUpperCase(),
                        style: const TextStyle(
                          color: Color(0xD9F4F4F6),
                          fontSize: PhoenixType.micro,
                          fontWeight: FontWeight.w600,
                          letterSpacing: 1.1,
                          shadows: _textShadow,
                        ),
                      ),
                      const SizedBox(height: 6),
                    ],
                    Text(
                      m.title,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Colors.white,
                        fontSize: PhoenixType.display,
                        fontWeight: FontWeight.w800,
                        letterSpacing: -0.8,
                        height: 1.08,
                        shadows: _textShadow,
                      ),
                    ),
                    if (m.synopsis.isNotEmpty) ...[
                      const SizedBox(height: 6),
                      ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 560),
                        child: Text(
                          m.synopsis,
                          maxLines: 2,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(
                            color: Color(0xE0E4E6EC),
                            fontSize: PhoenixType.body,
                            height: 1.48,
                            shadows: _textShadow,
                          ),
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _SpotlightMiniCard extends StatefulWidget {
  const _SpotlightMiniCard({required this.movie});

  final MovieItem movie;

  @override
  State<_SpotlightMiniCard> createState() => _SpotlightMiniCardState();
}

class _SpotlightMiniCardState extends State<_SpotlightMiniCard> {
  @override
  Widget build(BuildContext context) {
    final m = widget.movie;
    final art = m.fanart ?? m.poster;
    return TiltCard3D(
      onTap: () => context.push('/movie', extra: m),
      borderRadius: PhoenixRadius.xl,
      maxTilt: 0.05,
      hoverScale: 1.015,
      hoverLiftY: -3,
      child: DecoratedBox(
        // Rim on top of the clipped art: drawn underneath, the art's antialiased
        // rounded edge left a thin dark seam along the curve.
        position: DecorationPosition.foreground,
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(PhoenixRadius.xl),
          border: Border.all(color: PhoenixColors.glassRim),
        ),
        child: ClipRRect(
          borderRadius: BorderRadius.circular(PhoenixRadius.xl),
          child: Stack(
            fit: StackFit.expand,
            children: [
              _FrostedMeltArt(art: art, sharpWidth: 640, meltFrom: 0.5),
              if (m.rating != null)
                Positioned(
                  top: 10,
                  right: 10,
                  child: RatingPill(rating: m.rating!),
                ),
              Positioned(
                left: 16,
                right: 16,
                bottom: 14,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    UpcomingBadge(release: m.comesOut, padding: const EdgeInsets.only(bottom: 7)),
                    Text(
                      m.title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Colors.white,
                        fontSize: PhoenixType.lead,
                        fontWeight: FontWeight.w700,
                        letterSpacing: -0.3,
                        shadows: _textShadow,
                      ),
                    ),
                    if (m.year != null) ...[
                      const SizedBox(height: 2),
                      Text(
                        '${m.year}',
                        style: const TextStyle(
                          color: Color(0xFFC9CDD6),
                          fontSize: PhoenixType.caption,
                          fontFeatures: [FontFeature.tabularFigures()],
                          shadows: _textShadow,
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Soft shadow that keeps caption text legible where the art is still bright.
const _textShadow = [Shadow(color: Color(0x80000000), blurRadius: 12)];

/// Spotlight card artwork whose lower part melts into frosted glass: a blurred
/// copy of the same art fades in from [meltFrom] (fraction of the height) to the
/// bottom, under a deepening shade, so the caption sits on the picture itself.
///
/// The blurred copy ([PhoenixBakedBlur]) is decoded small and never changes, so
/// it costs one blur when the image arrives, unlike a live [BackdropFilter] (ADR 0015).
class _FrostedMeltArt extends StatelessWidget {
  const _FrostedMeltArt({
    required this.art,
    required this.sharpWidth,
    required this.meltFrom,
    this.leftShade = false,
  });

  final String? art;

  /// Decode width of the sharp image.
  final int sharpWidth;

  /// Where the frost starts, as a fraction of the card height.
  final double meltFrom;

  /// Extra shade on the left (long captions on the wide hero card).
  final bool leftShade;

  @override
  Widget build(BuildContext context) {
    final url = art;
    if (url == null) return const ColoredBox(color: PhoenixColors.bgElevated);
    final mid = meltFrom + (1 - meltFrom) * 0.45;
    return RepaintBoundary(
      child: Stack(
        fit: StackFit.expand,
        children: [
          PhoenixNetworkImage(
            imageUrl: url,
            memCacheWidth: sharpWidth,
            errorWidget: (_, _, _) =>
                const ColoredBox(color: PhoenixColors.bgElevated),
          ),
          // The frost: the same art, blurred, revealed towards the bottom.
          ShaderMask(
            blendMode: BlendMode.dstIn,
            shaderCallback: (rect) => LinearGradient(
              begin: Alignment.topCenter,
              end: Alignment.bottomCenter,
              stops: [meltFrom, mid, 1.0],
              colors: const [
                Color(0x00000000),
                Color(0xE6000000),
                Color(0xFF000000),
              ],
            ).createShader(rect),
            // Blurred once into a plain image: a live blur inside a card that
            // tilts in 3D is redrawn through the changing perspective every
            // frame and flickered.
            child: PhoenixBakedBlur(url: url, decodeWidth: 320, sigma: 22),
          ),
          // Deepening shade over the frost, for the text.
          DecoratedBox(
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                stops: [meltFrom - 0.08, 1.0],
                colors: const [Color(0x00070709), Color(0xB3070709)],
              ),
            ),
          ),
          if (leftShade)
            const DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.bottomLeft,
                  end: Alignment.topRight,
                  stops: [0.0, 0.55],
                  colors: [Color(0x66070709), Color(0x00070709)],
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _HorizontalMovieRow extends StatefulWidget {
  const _HorizontalMovieRow({
    required this.kicker,
    required this.title,
    required this.movies,
    required this.library,
    required this.posterOnly,
    required this.ref,
    this.subtitles,
    this.subtitleTooltips,
    this.note,
    this.trackActivity = false,
  });

  final String kicker;
  final String title;
  final Widget? note;
  final List<MovieItem> movies;
  final LibraryState library;
  final bool posterOnly;
  final WidgetRef ref;

  /// Per-card subtitle (e.g. why a title was recommended); defaults to the year.
  final List<String>? subtitles;

  /// Per-card hover text for [subtitles] (their long form).
  final List<String>? subtitleTooltips;

  /// Explicit opt-in for impression and open feedback tracking (personal Home
  /// rows only; never inferred from [subtitles]).
  final bool trackActivity;

  @override
  State<_HorizontalMovieRow> createState() => _HorizontalMovieRowState();
}

class _HorizontalMovieRowState extends State<_HorizontalMovieRow> {
  final _ctrl = ScrollController();

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  void _scrollBy(double delta) {
    if (!_ctrl.hasClients) return;
    final target = (_ctrl.offset + delta).clamp(
      0.0,
      _ctrl.position.maxScrollExtent,
    );
    _ctrl.animateTo(
      target,
      duration: const Duration(milliseconds: 280),
      curve: Curves.easeOut,
    );
  }

  @override
  Widget build(BuildContext context) {
    final cardHeight = widget.posterOnly ? 248.0 : 292.0;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _EditorialSectionHeader(
          kicker: widget.kicker,
          title: widget.title,
          note: widget.note,
          trailing: _RowArrows(
            onPrev: () => _scrollBy(-620),
            onNext: () => _scrollBy(620),
          ),
        ),
        const SizedBox(height: 14),
        SizedBox(
          height: cardHeight,
          child: ListView.separated(
            controller: _ctrl,
            scrollDirection: Axis.horizontal,
            scrollCacheExtent: const ScrollCacheExtent.pixels(700),
            clipBehavior: Clip.none,
            itemCount: widget.movies.length,
            separatorBuilder: (_, _) => const SizedBox(width: 16),
            itemBuilder: (context, i) {
              final m = widget.movies[i];
              final custom = widget.subtitles;
              final card = SizedBox(
                width: 166,
                child: DesktopMediaCard(
                  id: ('movie', m.imdbId),
                  title: m.title,
                  subtitle: custom != null && i < custom.length
                      ? custom[i]
                      : m.year?.toString() ?? '',
                  subtitleTooltip: widget.subtitleTooltips?.elementAtOrNull(i),
                  poster: m.poster,
                  rating: m.rating,
                  release: m.comesOut,
                  posterOnly: widget.posterOnly,
                  isFavorite: widget.library.isFavorite(m.imdbId),
                  isWatched: widget.library.isWatched(m.imdbId),
                  onTap: () {
                    if (widget.trackActivity) pickActivity.note(m.imdbId, opened: true);
                    context.push('/movie', extra: m);
                  },
                  onToggleFavorite: () => widget.ref
                      .read(libraryProvider.notifier)
                      .toggleFavorite(LibraryEntry.movie(m)),
                  onToggleWatched: () => widget.ref
                      .read(libraryProvider.notifier)
                      .toggleWatched(LibraryEntry.movie(m)),
                ),
              );
              return widget.trackActivity ? VisiblePick(id: m.imdbId, child: card) : card;
            },
          ),
        ),
      ],
    );
  }
}

/// A row of saved titles (movies and series mixed), each card saying when it
/// was saved; used by Rediscover.
/// A titled, arrow-scrolled row of poster cards (Rediscover, New episodes).
class _PosterCardRow extends StatefulWidget {
  const _PosterCardRow({
    required this.kicker,
    required this.title,
    required this.itemCount,
    required this.itemBuilder,
  });

  final String kicker;
  final String title;
  final int itemCount;
  final IndexedWidgetBuilder itemBuilder;

  @override
  State<_PosterCardRow> createState() => _PosterCardRowState();
}

class _PosterCardRowState extends State<_PosterCardRow> {
  final _ctrl = ScrollController();

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  void _scrollBy(double delta) {
    if (!_ctrl.hasClients) return;
    final target = (_ctrl.offset + delta).clamp(
      0.0,
      _ctrl.position.maxScrollExtent,
    );
    _ctrl.animateTo(
      target,
      duration: const Duration(milliseconds: 280),
      curve: Curves.easeOut,
    );
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _EditorialSectionHeader(
          kicker: widget.kicker,
          title: widget.title,
          trailing: _RowArrows(
            onPrev: () => _scrollBy(-620),
            onNext: () => _scrollBy(620),
          ),
        ),
        const SizedBox(height: 14),
        SizedBox(
          height: 292,
          child: ListView.separated(
            controller: _ctrl,
            scrollDirection: Axis.horizontal,
            scrollCacheExtent: const ScrollCacheExtent.pixels(700),
            clipBehavior: Clip.none,
            itemCount: widget.itemCount,
            separatorBuilder: (_, _) => const SizedBox(width: 16),
            itemBuilder: (context, i) => SizedBox(width: 166, child: widget.itemBuilder(context, i)),
          ),
        ),
      ],
    );
  }
}

/// "Top 10 Right Now": each poster stands in front of its huge rank numeral
/// (outlined, gradient-lit digits cut out of the page background).
class _TopTenRow extends StatefulWidget {
  const _TopTenRow({
    required this.movies,
    required this.library,
    required this.ref,
  });

  final List<MovieItem> movies;
  final LibraryState library;
  final WidgetRef ref;

  @override
  State<_TopTenRow> createState() => _TopTenRowState();
}

class _TopTenRowState extends State<_TopTenRow> {
  final _ctrl = ScrollController();

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  void _scrollBy(double delta) {
    if (!_ctrl.hasClients) return;
    final target = (_ctrl.offset + delta).clamp(
      0.0,
      _ctrl.position.maxScrollExtent,
    );
    _ctrl.animateTo(
      target,
      duration: const Duration(milliseconds: 280),
      curve: Curves.easeOut,
    );
  }

  @override
  Widget build(BuildContext context) {
    final movies = widget.movies.take(10).toList();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _EditorialSectionHeader(
          kicker: context.l10n.homeKickerCharts,
          title: context.l10n.homeTopTen,
          trailing: _RowArrows(
            onPrev: () => _scrollBy(-620),
            onNext: () => _scrollBy(620),
          ),
        ),
        const SizedBox(height: 14),
        SizedBox(
          height: _RankedPoster.height,
          child: ListView.separated(
            controller: _ctrl,
            scrollDirection: Axis.horizontal,
            scrollCacheExtent: const ScrollCacheExtent.pixels(700),
            clipBehavior: Clip.none,
            itemCount: movies.length,
            separatorBuilder: (_, _) => const SizedBox(width: 18),
            itemBuilder: (context, i) {
              final m = movies[i];
              return _RankedPoster(
                rank: i + 1,
                child: DesktopMediaCard(
                  id: ('movie', m.imdbId),
                  title: m.title,
                  subtitle: m.year?.toString() ?? '',
                  poster: m.poster,
                  rating: m.rating,
                  release: m.comesOut,
                  posterOnly: true,
                  isFavorite: widget.library.isFavorite(m.imdbId),
                  isWatched: widget.library.isWatched(m.imdbId),
                  onTap: () => context.push('/movie', extra: m),
                  onToggleFavorite: () => widget.ref
                      .read(libraryProvider.notifier)
                      .toggleFavorite(LibraryEntry.movie(m)),
                  onToggleWatched: () => widget.ref
                      .read(libraryProvider.notifier)
                      .toggleWatched(LibraryEntry.movie(m)),
                ),
              );
            },
          ),
        ),
      ],
    );
  }
}

/// One Top 10 entry: the rank numeral on the left, the poster overlapping its
/// right edge so the digits read as standing *behind* the cover art. The
/// numeral is measured so its slot fits exactly (no spill into the previous
/// poster) and its baseline sits on the poster's bottom edge.
class _RankedPoster extends StatelessWidget {
  const _RankedPoster({required this.rank, required this.child});

  final int rank;
  final Widget child;

  static const double posterWidth = 152;
  static const double height = 228;
  static const double _fontSize = 268;

  static TextStyle _style(int rank) => TextStyle(
    fontSize: _fontSize,
    fontWeight: FontWeight.w900,
    height: 1,
    letterSpacing: rank >= 10 ? -22 : 0,
  );

  static final Map<
    (int, String?, double),
    ({double w, double h, double baseline})
  >
  _metricsCache = {};

  static ({double w, double h, double baseline}) _measureRank(
    int rank,
    TextStyle style,
    TextScaler textScaler,
  ) {
    final key = (rank, style.fontFamily, textScaler.scale(_fontSize));
    final cached = _metricsCache[key];
    if (cached != null) return cached;
    final tp = TextPainter(
      text: TextSpan(text: '$rank', style: style),
      textDirection: TextDirection.ltr,
      textScaler: textScaler,
      maxLines: 1,
    )..layout();
    final measured = (
      w: tp.width,
      h: tp.height,
      baseline: tp.computeDistanceToActualBaseline(TextBaseline.alphabetic),
    );
    tp.dispose();
    if (_metricsCache.length > 64) _metricsCache.clear();
    _metricsCache[key] = measured;
    return measured;
  }

  @override
  Widget build(BuildContext context) {
    final label = '$rank';
    // Measure with the same inherited font the Text widgets render with (cached).
    final style = DefaultTextStyle.of(context).style.merge(_style(rank));
    final m = _measureRank(rank, style, MediaQuery.textScalerOf(context));
    final textW = m.w;
    final textH = m.h;
    final baseline = m.baseline;
    // The poster covers the right ~quarter of the digits.
    final overlap = textW * (rank >= 10 ? 0.2 : 0.26);
    const outline = [Color(0x99FFFFFF), Color(0x4DFFFFFF), Color(0x14FFFFFF)];
    // Glass numerals: a translucent body, so the wallpaper shows through.
    const fill = [Color(0x52FFFFFF), Color(0x1FFFFFFF), Color(0x0AFFFFFF)];

    return SizedBox(
      key: ValueKey('top10-rank-$rank'),
      width: textW - overlap + posterWidth,
      height: height,
      child: Stack(
        clipBehavior: Clip.none,
        children: [
          // Glass body + a lit outline fading towards the bottom.
          Positioned(
            left: 0,
            top: height - baseline,
            child: ExcludeSemantics(
              child: RepaintBoundary(
                child: CustomPaint(
                  size: Size(textW, textH),
                  painter: _RankNumeralPainter(
                    label: label,
                    style: style,
                    textScaler: MediaQuery.textScalerOf(context),
                    fill: fill,
                    outline: outline,
                  ),
                ),
              ),
            ),
          ),
          Positioned(
            right: 0,
            top: 0,
            bottom: 0,
            width: posterWidth,
            child: child,
          ),
        ],
      ),
    );
  }
}

/// A Top 10 rank numeral: translucent glass body and a thin lit rim.
///
/// The rim is the glyph minus the glyph shrunk by [_rim] (`ImageFilter.erode`),
/// not a stroked outline: system fonts (Segoe UI Variable, SF Pro) are
/// variable fonts whose glyphs are built from overlapping contours, and a
/// stroke draws those inner edges too (a stray line inside the "2").
class _RankNumeralPainter extends CustomPainter {
  _RankNumeralPainter({
    required this.label,
    required this.style,
    required this.textScaler,
    required this.fill,
    required this.outline,
  });

  final String label;
  final TextStyle style;
  final TextScaler textScaler;
  final List<Color> fill;
  final List<Color> outline;

  /// Rim width in logical pixels.
  static const double _rim = 1.4;

  void _text(Canvas canvas, Paint paint) {
    final tp = TextPainter(
      text: TextSpan(
        text: label,
        style: style.copyWith(foreground: paint),
      ),
      textDirection: TextDirection.ltr,
      textScaler: textScaler,
      maxLines: 1,
    )..layout();
    tp.paint(canvas, Offset.zero);
    tp.dispose();
  }

  @override
  void paint(Canvas canvas, Size size) {
    final rect = Offset.zero & size;
    Shader gradient(List<double> stops, List<Color> colors) => LinearGradient(
      begin: Alignment.topCenter,
      end: Alignment.bottomCenter,
      stops: stops,
      colors: colors,
    ).createShader(rect);

    _text(canvas, Paint()..shader = gradient(const [0.0, 0.55, 1.0], fill));

    // Rim: the lit glyph, with its shrunk copy punched out of it.
    final layer = rect.inflate(_rim * 4);
    canvas.saveLayer(layer, Paint());
    _text(canvas, Paint()..shader = gradient(const [0.2, 0.55, 0.95], outline));
    canvas.saveLayer(
      layer,
      Paint()
        ..blendMode = BlendMode.dstOut
        ..imageFilter = ui.ImageFilter.erode(radiusX: _rim, radiusY: _rim),
    );
    _text(canvas, Paint()..color = const Color(0xFFFFFFFF));
    canvas.restore();
    canvas.restore();
  }

  @override
  bool shouldRepaint(_RankNumeralPainter old) =>
      old.label != label ||
      old.style != style ||
      old.textScaler != textScaler ||
      !listEquals(old.fill, fill) ||
      !listEquals(old.outline, outline);
}

class _HorizontalShowRow extends StatefulWidget {
  const _HorizontalShowRow({
    required this.kicker,
    required this.title,
    required this.shows,
    required this.library,
    required this.ref,
    this.subtitles,
    this.subtitleTooltips,
    this.trackActivity = false,
  });

  final String kicker;
  final String title;
  final List<ShowItem> shows;
  final LibraryState library;
  final WidgetRef ref;

  /// Per-card subtitle (e.g. why a title was recommended); defaults to year and seasons.
  final List<String>? subtitles;

  /// Per-card hover text for [subtitles] (their long form).
  final List<String>? subtitleTooltips;

  /// Explicit opt-in for impression and open feedback tracking (personal Home
  /// rows only; never inferred from [subtitles]).
  final bool trackActivity;

  @override
  State<_HorizontalShowRow> createState() => _HorizontalShowRowState();
}

class _HorizontalShowRowState extends State<_HorizontalShowRow> {
  final _ctrl = ScrollController();

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  void _scrollBy(double delta) {
    if (!_ctrl.hasClients) return;
    final target = (_ctrl.offset + delta).clamp(
      0.0,
      _ctrl.position.maxScrollExtent,
    );
    _ctrl.animateTo(
      target,
      duration: const Duration(milliseconds: 280),
      curve: Curves.easeOut,
    );
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _EditorialSectionHeader(
          kicker: widget.kicker,
          title: widget.title,
          trailing: _RowArrows(
            onPrev: () => _scrollBy(-620),
            onNext: () => _scrollBy(620),
          ),
        ),
        const SizedBox(height: 14),
        SizedBox(
          height: 292,
          child: ListView.separated(
            controller: _ctrl,
            scrollDirection: Axis.horizontal,
            scrollCacheExtent: const ScrollCacheExtent.pixels(700),
            clipBehavior: Clip.none,
            itemCount: widget.shows.length,
            separatorBuilder: (_, _) => const SizedBox(width: 16),
            itemBuilder: (context, i) {
              final s = widget.shows[i];
              final custom = widget.subtitles;
              final sub = custom != null && i < custom.length
                  ? custom[i]
                  : [
                      if (s.year != null) '${s.year}',
                      if (s.numSeasons > 0) context.l10n.seasonCount(s.numSeasons),
                    ].join(' · ');
              final card = SizedBox(
                width: 166,
                child: DesktopMediaCard(
                  id: ('show', s.imdbId),
                  title: s.title,
                  subtitle: sub,
                  subtitleTooltip: widget.subtitleTooltips?.elementAtOrNull(i),
                  poster: s.poster,
                  rating: s.rating,
                  isFavorite: widget.library.isFavorite(s.imdbId),
                  isWatched: widget.library.isWatched(s.imdbId),
                  onTap: () {
                    if (widget.trackActivity) pickActivity.note(s.imdbId, opened: true);
                    context.push('/show', extra: s);
                  },
                  onToggleFavorite: () => widget.ref
                      .read(libraryProvider.notifier)
                      .toggleFavorite(LibraryEntry.show(s)),
                  onToggleWatched: () => widget.ref
                      .read(libraryProvider.notifier)
                      .toggleWatched(LibraryEntry.show(s)),
                ),
              );
              return widget.trackActivity ? VisiblePick(id: s.imdbId, child: card) : card;
            },
          ),
        ),
      ],
    );
  }
}

/// Header + spinner shown while a rail's first load is running, so rails
/// below don't jump when it arrives.
class _RailPlaceholder extends StatelessWidget {
  const _RailPlaceholder({required this.kicker, required this.title, this.note});

  final String kicker;
  final String title;
  final Widget? note;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _EditorialSectionHeader(kicker: kicker, title: title, note: note),
        const SizedBox(height: 14),
        const SizedBox(
          height: 292,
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
      ],
    );
  }
}

class _ContinueWatchingRow extends StatelessWidget {
  const _ContinueWatchingRow({
    required this.items,
    required this.onResume,
    required this.onOpenDetails,
    required this.onDismiss,
  });

  final List<WatchProgressItem> items;
  final ValueChanged<WatchProgressItem> onResume;
  final ValueChanged<WatchProgressItem> onOpenDetails;
  final ValueChanged<WatchProgressItem> onDismiss;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _EditorialSectionHeader(
          kicker: context.l10n.homeKickerResume,
          title: context.l10n.homeContinueWatching,
        ),
        const SizedBox(height: 14),
        SizedBox(
          height: 172,
          child: ListView.separated(
            scrollDirection: Axis.horizontal,
            clipBehavior: Clip.none,
            itemCount: items.length,
            separatorBuilder: (_, _) => const SizedBox(width: 16),
            itemBuilder: (_, i) {
              final p = items[i];
              return ClickTarget(
                p.key,
                child: _ContinueWatchingCard(
                  item: p,
                  onTap: () => onResume(p),
                  onOpenDetails: () => onOpenDetails(p),
                  onDismiss: () => onDismiss(p),
                ),
              );
            },
          ),
        ),
      ],
    );
  }
}

class _ContinueWatchingCard extends StatefulWidget {
  const _ContinueWatchingCard({
    required this.item,
    required this.onTap,
    required this.onOpenDetails,
    required this.onDismiss,
  });

  final WatchProgressItem item;
  final VoidCallback onTap;
  final VoidCallback onOpenDetails;
  final VoidCallback onDismiss;

  @override
  State<_ContinueWatchingCard> createState() => _ContinueWatchingCardState();
}

class _ContinueWatchingCardState extends State<_ContinueWatchingCard> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final p = widget.item;
    final art = p.media.fanart ?? p.media.poster;
    final frac = p.durationSecs > 0
        ? (p.positionSecs / p.durationSecs).clamp(0.0, 1.0)
        : 0.0;
    final epLabel = p.season != null && p.episode != null
        ? 'S${p.season!.toString().padLeft(2, '0')}E${p.episode!.toString().padLeft(2, '0')} · '
        : '';

    return TvFocusable(
      onActivate: widget.onTap,
      radius: PhoenixRadius.xl,
      onFocusChange: (f) => setState(() => _hovered = f),
      child: _buildCard(context, p, art, frac, epLabel),
    );
  }

  Widget _buildCard(
    BuildContext context,
    WatchProgressItem p,
    String? art,
    double frac,
    String epLabel,
  ) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 140),
          width: 300,
          // Rim on top of the clipped art: drawn underneath, the art's antialiased
          // rounded edge left a thin dark seam along the curve.
          foregroundDecoration: BoxDecoration(
            borderRadius: BorderRadius.circular(PhoenixRadius.xl),
            border: Border.all(
              color: _hovered
                  ? const Color(0x48FFFFFF)
                  : PhoenixColors.glassRim,
            ),
          ),
          child: ClipRRect(
            borderRadius: BorderRadius.circular(PhoenixRadius.xl),
            child: Stack(
              fit: StackFit.expand,
              children: [
                // Same frosted melt as the Spotlight cards: the caption sits on
                // the picture, no box.
                _FrostedMeltArt(art: art, sharpWidth: 520, meltFrom: 0.38),
                Positioned(top: 10, left: 10, child: UpcomingBadge(release: p.media.comesOut)),

                // Mouse only: the remote can't reach these small buttons.
                if (_hovered && !isTvUi)
                  Positioned(
                    top: 8,
                    right: 8,
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Tooltip(
                          message: context.l10n.openDetailsTooltip,
                          child: GestureDetector(
                            onTap: widget.onOpenDetails,
                            child: Container(
                              width: 24,
                              height: 24,
                              decoration: BoxDecoration(
                                color: PhoenixColors.glassSmoke,
                                borderRadius: BorderRadius.circular(
                                  PhoenixRadius.sm,
                                ),
                                border: Border.all(
                                  color: PhoenixColors.glassRimStrong,
                                ),
                              ),
                              child: const Icon(
                                Icons.info_outline_rounded,
                                size: 13,
                                color: Colors.white,
                              ),
                            ),
                          ),
                        ),
                        const SizedBox(width: 6),
                        Tooltip(
                          message: context.l10n.removeFromContinueWatching,
                          child: GestureDetector(
                            onTap: widget.onDismiss,
                            child: Container(
                              width: 24,
                              height: 24,
                              decoration: BoxDecoration(
                                color: PhoenixColors.glassSmoke,
                                borderRadius: BorderRadius.circular(
                                  PhoenixRadius.sm,
                                ),
                                border: Border.all(
                                  color: PhoenixColors.glassRimStrong,
                                ),
                              ),
                              child: const Icon(
                                Icons.close_rounded,
                                size: 13,
                                color: Colors.white,
                              ),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                Positioned(
                  left: 14,
                  right: 14,
                  bottom: 12,
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        p.media.title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: PhoenixType.bodyLarge,
                          fontWeight: FontWeight.w700,
                          shadows: _textShadow,
                        ),
                      ),
                      const SizedBox(height: 3),
                      Text(
                        [
                          if (epLabel.isNotEmpty) epLabel.replaceAll(' · ', ''),
                          '${formatTimestamp(p.positionSecs)} / ${formatTimestamp(p.durationSecs)}',
                          if (p.sourceLabel != null &&
                              p.sourceLabel!.isNotEmpty)
                            p.sourceLabel!,
                        ].join('  ·  '),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: Color(0xFFC9CDD6),
                          fontSize: PhoenixType.caption,
                          fontFeatures: [FontFeature.tabularFigures()],
                          shadows: _textShadow,
                        ),
                      ),
                      const SizedBox(height: 9),
                      // Solid progress line.
                      ClipRRect(
                        borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                        child: SizedBox(
                          height: 3,
                          child: Stack(
                            fit: StackFit.expand,
                            children: [
                              const ColoredBox(color: Color(0x33FFFFFF)),
                              FractionallySizedBox(
                                alignment: Alignment.centerLeft,
                                widthFactor: frac,
                                child: const ColoredBox(
                                  color: PhoenixColors.accent,
                                ),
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
      ),
    );
  }
}

class _RowArrows extends StatelessWidget {
  const _RowArrows({required this.onPrev, required this.onNext});

  final VoidCallback onPrev;
  final VoidCallback onNext;

  @override
  Widget build(BuildContext context) {
    // TV: the D-pad scrolls the row by moving along it.
    if (isTvUi) return const SizedBox.shrink();
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        PhoenixGlassButton(
          icon: Icons.chevron_left_rounded,
          onTap: onPrev,
          height: 36,
        ),
        const SizedBox(width: 6),
        PhoenixGlassButton(
          icon: Icons.chevron_right_rounded,
          onTap: onNext,
          height: 36,
        ),
      ],
    );
  }
}
