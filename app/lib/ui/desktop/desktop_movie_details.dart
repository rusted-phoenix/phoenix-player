import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/stray_clicks.dart';
import '../../app/top_route.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/release.dart';
import '../../features/player/presentation/player_screen.dart';
import '../../src/rust/api/types.dart';
import '../mobile/mobile_platform.dart' show openExternalLink;
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_controls.dart';
import '../theme/phoenix_poster_marks.dart';
import '../theme/phoenix_theme.dart';
import 'details_common.dart';
import 'watch_now_split_button.dart';
import 'window_chrome.dart';
import '../../l10n/l10n.dart';
import '../../features/player/application/storage_space.dart';

export 'details_common.dart'
    show defaultQualityFilter, mergeAndSortSources, pinResumableSources, safePickBestSource;

/// Full-width Cinema Noir Movie Details screen, built from the same parts as
/// Show Details (`details_common.dart`):
/// - Full-bleed fanart hero with poster, title, meta, synopsis and actions
/// - Available Sources (quality chips + resumable-first torrent list)
/// - "More Like This" rail ranked by the Rust recommender (all genres, director,
///   cast, franchise, year, rating).
class DesktopMovieDetailsScreen extends ConsumerStatefulWidget {
  const DesktopMovieDetailsScreen({super.key, required this.movie});

  final MovieItem movie;

  @override
  ConsumerState<DesktopMovieDetailsScreen> createState() => _DesktopMovieDetailsScreenState();
}

class _DesktopMovieDetailsScreenState extends ConsumerState<DesktopMovieDetailsScreen> {
  SourceItem? _manualSelection;
  String? _qualityFilter; // null = All (only meaningful once _filterTouched)
  bool _filterTouched = false; // until the user taps a chip, the filter is derived

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) ref.invalidate(cachedTorrentHashesProvider);
    });
  }

  @override
  Widget build(BuildContext context) {
    final m = widget.movie;
    final library = ref.watch(libraryProvider);
    final maxH = ref.watch(settingsProvider.select((s) => s.defaultQualityHeight));
    final isFav = library.isFavorite(m.imdbId);
    final isWatched = library.isWatched(m.imdbId);
    final hidden = ref.watch(recommendationFeedbackProvider).contains(m.imdbId);
    final extraAsync = ref.watch(movieSourcesProvider(m.imdbId));
    final allSources = mergeAndSortSources(m.sources, extraAsync.value?.sources ?? const []);

    // Per-torrent resume lookup: only match progress saved for the exact torrent info-hash.
    ref.watch(continueWatchingProvider);
    final cwNotifier = ref.read(continueWatchingProvider.notifier);
    final progressByHash = cwNotifier.byHashForScope(imdbId: m.imdbId);
    final cachedHashes = ref.watch(cachedTorrentHashesProvider).value ?? const <String>{};
    final resumedSource =
        findResumedSource(allSources, cwNotifier.latestForScope(imdbId: m.imdbId));

    final selection = resolveSourceSelection(
      allSources: allSources,
      progressByHash: progressByHash,
      resumedSource: resumedSource,
      manualSelection: _manualSelection,
      filterTouched: _filterTouched,
      qualityFilter: _qualityFilter,
      maxHeight: maxH,
    fits: ref.watch(sourceFitsProvider),
    );
    final selected = selection.selected;
    final selectedHash = selected != null ? extractInfoHash(selected.magnet) : null;
    final selectedProgress = selectedHash != null ? progressByHash[selectedHash] : null;
    final resumeSecs = selectedProgress?.positionSecs;
    final loadingSources = extraAsync.isLoading && allSources.isEmpty;

    final similarAsync = ref.watch(similarMoviesProvider(m.imdbId));
    final collection = ref.watch(movieCollectionProvider(m.imdbId)).value;
    final collectionMovies = collectionOthers(collection, m.imdbId);
    final similar = similarBesides(similarAsync.value ?? const <MovieItem>[], collectionMovies);

    PlayRequest buildRequest(SourceItem src, {bool resume = true, CastDeviceItem? castDevice}) {
      final hash = extractInfoHash(src.magnet);
      final srcProgress = hash != null ? progressByHash[hash] : null;
      return PlayRequest(
        title: m.title,
        source: src,
        imdbId: m.imdbId,
        mediaSnapshot: LibraryEntry.movie(m).stored,
        resumePositionSecs: resume ? srcProgress?.positionSecs : null,
        fallbackDurationSecs: m.runtimeMinutes != null && m.runtimeMinutes! > 0
            ? m.runtimeMinutes! * 60
            : null,
        fileIndex: src.fileIndex,
        initialCastDevice: castDevice,
        alternatives: allSources,
      );
    }

    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      // The movie's own art, blurred, under the whole page (the hero fades into it).
      body: PhoenixWallpaper(
        imageUrl: m.fanart ?? m.poster,
        child: Stack(
        fit: StackFit.expand,
        children: [
          CustomScrollView(
            slivers: [
              // 1. FULL-BLEED HERO STAGE (shared with Show Details)
              SliverToBoxAdapter(
                child: DetailsHeroStage(
                  heroArt: m.fanart ?? m.poster,
                  poster: m.poster,
                  title: m.title,
                  eyebrow: m.genres.take(3).map((g) => genreLabel(context.l10n, g).toUpperCase()).join('  ·  '),
                  meta: DetailsMetaLine(
                    lead: UpcomingMovieBadge(movie: m, padding: const EdgeInsets.only(right: 12)),
                    items: [
                      if (m.year != null) DetailsMetaLine.text('${m.year}'),
                      if (m.runtimeMinutes != null) DetailsMetaLine.text(context.l10n.runtimeMinutes(m.runtimeMinutes!)),
                      if (m.certification != null && m.certification!.isNotEmpty)
                        DetailsMetaLine.badge(m.certification!),
                      if (m.rating != null) DetailsMetaLine.rating(m.rating!),
                      if (m.imdbId.startsWith('tt')) DetailsMetaLine.imdbLink(m.imdbId),
                    ],
                  ),
                  synopsis: m.synopsis,
                  credits: (m.directors.isNotEmpty || m.cast.isNotEmpty)
                      ? DetailsCreditsLine(
                          directorLabel: context.l10n.director,
                          directors: m.directors,
                          cast: m.cast,
                        )
                      : null,
                  actions: [
                    WatchNowSplitButton(
                      label: loadingSources
                          ? context.l10n.findingStreams
                          : resumeSecs != null && resumeSecs >= kMinResumeSecs
                              ? context.l10n.resumeAt(formatTimestamp(resumeSecs))
                              : context.l10n.watchNow,
                      onPlay: selected == null
                          ? null
                          : (externalPlayer) => openPlayer(
                                GoRouter.of(context),
                                buildRequest(selected, castDevice: externalPlayer),
                              ),
                    ),
                    if (selected != null && resumeSecs != null && resumeSecs >= kMinResumeSecs)
                      PhoenixGlassButton(
                        icon: Icons.replay_rounded,
                        label: context.l10n.startOver,
                        onTap: () {
                          final ext = ref.read(selectedExternalPlayerProvider);
                          openPlayer(
                            GoRouter.of(context),
                            buildRequest(selected, resume: false, castDevice: ext),
                          );
                        },
                      ),
                    if (selected != null)
                      PhoenixGlassButton(
                        icon: Icons.download_rounded,
                        label: context.l10n.download,
                        onTap: () => unawaited(
                          queueTorrentDownload(
                            context,
                            source: selected,
                            fallbackTitle: m.title,
                          ),
                        ),
                      ),
                    if (m.trailer != null && m.trailer!.trim().isNotEmpty)
                      PhoenixGlassButton(
                        icon: Icons.smart_display_outlined,
                        label: context.l10n.trailer,
                        onTap: () => unawaited(openExternalLink(m.trailer!)),
                      ),
                    ClickTarget(
                      ('details-action', 'favorite'),
                      child: PhoenixGlassButton(
                        icon: isFav ? Icons.favorite_rounded : Icons.favorite_border_rounded,
                        iconColor: isFav ? PhoenixColors.favorite : null,
                        label: isFav ? context.l10n.inFavorites : context.l10n.addToFavorites,
                        onTap: () => ref
                            .read(libraryProvider.notifier)
                            .toggleFavorite(LibraryEntry.movie(m)),
                      ),
                    ),
                    ClickTarget(
                      ('details-action', 'watched'),
                      child: PhoenixGlassButton(
                        icon: isWatched ? Icons.check_rounded : Icons.visibility_outlined,
                        iconColor: isWatched ? PhoenixColors.accent : null,
                        label: isWatched ? context.l10n.watched : context.l10n.markWatched,
                        onTap: () => ref
                            .read(libraryProvider.notifier)
                            .toggleWatched(LibraryEntry.movie(m)),
                      ),
                    ),
                    ClickTarget(
                      ('details-action', 'not-interested'),
                      child: PhoenixGlassButton(
                        icon: hidden ? Icons.undo_rounded : Icons.thumb_down_outlined,
                        label: hidden ? context.l10n.showInRecommendations : context.l10n.notInterested,
                        onTap: () => unawaited(
                          ref.read(recommendationFeedbackProvider.notifier).toggle(m.imdbId),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              // 2. AVAILABLE SOURCES (shared with Show Details)
              SliverPadding(
                padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 14, PhoenixMetrics.pageGutter, 0),
                sliver: SliverToBoxAdapter(
                  child: SourcesSection(
                    allSources: allSources,
                    selection: selection,
                    status: extraAsync.value,
                    loading: extraAsync.isLoading,
                    progressByHash: progressByHash,
                    cachedHashes: cachedHashes,
                    onFilter: (q) => setState(() {
                      _filterTouched = true;
                      _qualityFilter = q;
                      if (q != null) {
                        final matches = allSources.where((s) => s.quality == q).toList();
                        if (matches.isNotEmpty) _manualSelection = matches.first;
                      }
                    }),
                    onSelect: (s) => setState(() => _manualSelection = s),
                    onDoubleTapPlay: (s) {
                      setState(() => _manualSelection = s);
                      final ext = ref.read(selectedExternalPlayerProvider);
                      openPlayer(GoRouter.of(context), buildRequest(s, castDevice: ext));
                    },
                    onDownload: (s) => unawaited(
                      queueTorrentDownload(
                        context,
                        source: s,
                        fallbackTitle: m.title,
                      ),
                    ),
                  ),
                ),
              ),
              // 3. THE MOVIE'S COLLECTION (TMDB): its other films in release order
              if (collection != null && collectionMovies.isNotEmpty)
                SliverPadding(
                  padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 36, PhoenixMetrics.pageGutter, 0),
                  sliver: SliverToBoxAdapter(
                    child: SimilarTitlesRail(
                      eyebrow: context.l10n.movieCollection,
                      title: collection.name,
                      loading: false,
                      library: library,
                      titles: [
                        for (final item in collectionMovies)
                          SimilarRailTitle(
                            imdbId: item.imdbId,
                            isMovie: true,
                            title: item.title,
                            year: item.year,
                            poster: item.poster,
                            rating: item.rating,
                            release: item.comesOut,
                            onTap: () => context.push('/movie', extra: item),
                            onToggleFavorite: () => ref
                                .read(libraryProvider.notifier)
                                .toggleFavorite(LibraryEntry.movie(item)),
                            onToggleWatched: () => ref
                                .read(libraryProvider.notifier)
                                .toggleWatched(LibraryEntry.movie(item)),
                          ),
                      ],
                    ),
                  ),
                ),
              // 4. FULL-WIDTH "MORE LIKE THIS" RAIL (ranked in Rust; same 166×292 scale as Home)
              if (similar.isNotEmpty || similarAsync.isLoading)
                SliverPadding(
                  padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 36, PhoenixMetrics.pageGutter, 52),
                  sliver: SliverToBoxAdapter(
                    child: SimilarTitlesRail(
                      loading: similarAsync.isLoading && similar.isEmpty,
                      library: library,
                      titles: [
                        for (final item in similar)
                          SimilarRailTitle(
                            imdbId: item.imdbId,
                            isMovie: true,
                            title: item.title,
                            year: item.year,
                            poster: item.poster,
                            rating: item.rating,
                            release: item.comesOut,
                            onTap: () => context.push('/movie', extra: item),
                            onToggleFavorite: () => ref
                                .read(libraryProvider.notifier)
                                .toggleFavorite(LibraryEntry.movie(item)),
                            onToggleWatched: () => ref
                                .read(libraryProvider.notifier)
                                .toggleWatched(LibraryEntry.movie(item)),
                          ),
                      ],
                    ),
                  ),
                )
              else
                const SliverToBoxAdapter(child: SizedBox(height: 48)),
            ],
          ),
          // Floating seamless top bar aligned at 36px left rail
          Positioned(
            top: 0,
            left: 0,
            right: 0,
            child: DecoratedBox(
              decoration: const BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  colors: [Color(0xB3070709), Colors.transparent],
                ),
              ),
              child: DesktopDetailTopBar(onBack: () => context.pop()),
            ),
          ),
        ],
      ),
      ),
    );
  }
}
