import 'dart:async';

import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/details/presentation/show_details_screen.dart' show showDetailProvider;
import '../../features/details/presentation/source_picker.dart' show formatBytes;
import '../../features/player/presentation/player_screen.dart';
import '../../src/rust/api/types.dart';
import '../desktop/desktop_show_details.dart' show episodeCode, pickInitialEpisode;
import '../desktop/details_common.dart'
    show
        findResumedSource,
        mergeAndSortSources,
        qualitiesFor,
        resolveSourceSelection,
        safePickBestSource;
import '../theme/phoenix_theme.dart';
import 'mobile_home_screen.dart' show MobilePosterTile;
import 'mobile_platform.dart' show openExternalLink;
import 'mobile_widgets.dart';

/// How many sources the lists show before "Show all".
const _collapsedSourceCount = 8;

/// iOS-first Liquid Glass Movie Details screen.
///
/// Same data rules as desktop (`desktop_movie_details.dart`): live
/// multi-provider sources merged with catalog torrents, per-torrent resume,
/// preferred-quality selection, and a full [PlayRequest] (IMDb id for
/// subtitles, progress saving and Trakt).
class MobileMovieDetailsScreen extends ConsumerStatefulWidget {
  const MobileMovieDetailsScreen({super.key, required this.movie});

  final MovieItem movie;

  @override
  ConsumerState<MobileMovieDetailsScreen> createState() => _MobileMovieDetailsScreenState();
}

class _MobileMovieDetailsScreenState extends ConsumerState<MobileMovieDetailsScreen> {
  SourceItem? _manualSelection;
  String? _qualityFilter;
  bool _filterTouched = false;
  bool _showAllSources = false;

  @override
  void initState() {
    super.initState();
    // Local interest signal for the personal "For You" picks.
    recordTitleView(LibraryEntry.movie(widget.movie));
  }

  @override
  Widget build(BuildContext context) {
    final m = widget.movie;
    final library = ref.watch(libraryProvider);
    final maxH = ref.watch(settingsProvider).defaultQualityHeight;
    final isFav = library.isFavorite(m.imdbId);
    final isWatched = library.isWatched(m.imdbId);
    final extraAsync = ref.watch(movieSourcesProvider(m.imdbId));
    final allSources = mergeAndSortSources(m.sources, extraAsync.value ?? const []);

    ref.watch(continueWatchingProvider);
    final cw = ref.read(continueWatchingProvider.notifier);
    final progressByHash = cw.byHashForScope(imdbId: m.imdbId);
    final resumedSource = findResumedSource(allSources, cw.latestForScope(imdbId: m.imdbId));
    final selection = resolveSourceSelection(
      allSources: allSources,
      progressByHash: progressByHash,
      resumedSource: resumedSource,
      manualSelection: _manualSelection,
      filterTouched: _filterTouched,
      qualityFilter: _qualityFilter,
      maxHeight: maxH,
    );
    final selected = selection.selected;
    final selectedHash = selected != null ? extractInfoHash(selected.magnet) : null;
    final resumeSecs = selectedHash != null ? progressByHash[selectedHash]?.positionSecs : null;
    final canResume = resumeSecs != null && resumeSecs >= kMinResumeSecs;
    final searching = extraAsync.isLoading && allSources.isEmpty;
    final similar = ref.watch(similarMoviesProvider(m.imdbId)).value ?? const <MovieItem>[];

    void play(SourceItem src, {bool resume = true}) {
      final hash = extractInfoHash(src.magnet);
      unawaited(
        context.push(
          '/player',
          extra: PlayRequest(
            title: m.title,
            source: src,
            imdbId: m.imdbId,
            mediaSnapshot: LibraryEntry.movie(m).stored,
            resumePositionSecs: resume && hash != null ? progressByHash[hash]?.positionSecs : null,
            fallbackDurationSecs: (m.runtimeMinutes ?? 0) > 0 ? m.runtimeMinutes! * 60 : null,
            fileIndex: src.fileIndex,
            alternatives: allSources,
          ),
        ),
      );
    }

    final playLabel = searching
        ? 'Finding streams…'
        : selected == null
        ? 'No streams found'
        : canResume
        ? 'Resume ${formatTimestamp(resumeSecs)}'
        : 'Watch Now · ${selected.quality}';

    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      body: Stack(
        fit: StackFit.expand,
        children: [
          MobileStatusBarScrim(
            revealAfter: 320, // movie hero is 380 px
            child: CustomScrollView(
              slivers: [
                SliverToBoxAdapter(
                  child: _MobileHero(
                    art: m.fanart ?? m.poster,
                    height: 380,
                    title: m.title,
                    meta: [
                      if (m.year != null) '${m.year}',
                      if (m.runtimeMinutes != null && m.runtimeMinutes! > 0)
                        '${m.runtimeMinutes} min',
                      if (m.certification != null && m.certification!.isNotEmpty) m.certification!,
                      if (m.rating != null) '★ ${m.rating!.toStringAsFixed(1)}',
                    ],
                    genres: m.genres,
                    isFavorite: isFav,
                    isWatched: isWatched,
                    onToggleFavorite: () =>
                        ref.read(libraryProvider.notifier).toggleFavorite(LibraryEntry.movie(m)),
                    onToggleWatched: () =>
                        ref.read(libraryProvider.notifier).toggleWatched(LibraryEntry.movie(m)),
                  ),
                ),
                SliverPadding(
                  padding: EdgeInsets.fromLTRB(
                    20,
                    8,
                    20,
                    32 + MediaQuery.viewPaddingOf(context).bottom,
                  ),
                  sliver: SliverList.list(
                    children: [
                      SizedBox(
                        width: double.infinity,
                        child: PhoenixGoldButton(
                          height: 44,
                          label: playLabel,
                          icon: canResume ? Icons.history_rounded : Icons.play_arrow_rounded,
                          onPressed: selected == null ? null : () => play(selected),
                        ),
                      ),
                  if ((selected != null && canResume) || _hasTrailer(m.trailer)) ...[
                    const SizedBox(height: 10),
                    Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      children: [
                        if (selected != null && canResume)
                          MobilePillButton(
                            icon: Icons.replay_rounded,
                            label: 'Start over',
                            onTap: () => play(selected, resume: false),
                          ),
                        if (_hasTrailer(m.trailer))
                          MobilePillButton(
                            icon: Icons.smart_display_outlined,
                            label: 'Trailer',
                            onTap: () => unawaited(openExternalLink(m.trailer!)),
                          ),
                      ],
                    ),
                  ],
                  if (m.synopsis.isNotEmpty) ...[
                    const SizedBox(height: 18),
                    Text(
                      m.synopsis,
                      style: const TextStyle(
                        color: PhoenixColors.textSecondary,
                        fontSize: 14.5,
                        height: 1.55,
                      ),
                    ),
                  ],
                  _CreditsLine(label: 'Director', people: m.directors, cast: m.cast),
                  const SizedBox(height: 24),
                  _SourcesSection(
                    allSources: allSources,
                    visible: selection.visible,
                    activeFilter: selection.activeFilter,
                    selected: selected,
                    loading: extraAsync.isLoading,
                    progressByHash: progressByHash,
                    showAll: _showAllSources,
                    onShowAll: () => setState(() => _showAllSources = true),
                    onFilter: (q) => setState(() {
                      _filterTouched = true;
                      _qualityFilter = q;
                      _manualSelection = null;
                    }),
                    onSelect: (s) => setState(() => _manualSelection = s),
                  ),
                  if (similar.isNotEmpty) ...[
                    const SizedBox(height: 28),
                    _PosterRail(
                      title: 'More Like This',
                      items: [
                        for (final s in similar)
                          (
                            title: s.title,
                            poster: s.poster,
                            rating: s.rating,
                            onTap: () => context.pushReplacement('/movie', extra: s),
                          ),
                      ],
                    ),
                  ],
                    ],
                  ),
                ),
              ],
            ),
          ),
          const Positioned(left: 0, right: 0, bottom: 0, child: MobileAndroidNavScrim()),
        ],
      ),
    );
  }
}

/// iOS-first Liquid Glass Series Details screen.
///
/// Tapping an episode opens a sources sheet with the same live
/// multi-provider lookup, resume and selection rules as desktop.
class MobileShowDetailsScreen extends ConsumerStatefulWidget {
  const MobileShowDetailsScreen({super.key, required this.show});

  final ShowItem show;

  @override
  ConsumerState<MobileShowDetailsScreen> createState() => _MobileShowDetailsScreenState();
}

class _MobileShowDetailsScreenState extends ConsumerState<MobileShowDetailsScreen> {
  int? _season;

  @override
  void initState() {
    super.initState();
    recordTitleView(LibraryEntry.show(widget.show));
  }

  @override
  Widget build(BuildContext context) {
    final show = widget.show;
    final detail = ref.watch(showDetailProvider(show.imdbId));
    final library = ref.watch(libraryProvider);
    final progress = ref.watch(continueWatchingProvider);
    final isFav = library.isFavorite(show.imdbId);
    final isWatched = library.isWatched(show.imdbId);
    final d = detail.value;

    final allEpisodes = d?.episodes ?? const <EpisodeItem>[];
    final bySeason = <int, List<EpisodeItem>>{};
    for (final e in allEpisodes) {
      (bySeason[e.season] ??= []).add(e);
    }
    for (final list in bySeason.values) {
      list.sort((a, b) => a.episode.compareTo(b.episode));
    }
    final seasons = bySeason.keys.toList()..sort();

    WatchProgressItem? lastProgress;
    final progressByEp = <(int, int), WatchProgressItem>{};
    for (final p in progress) {
      if (p.media.imdbId != show.imdbId || p.season == null || p.episode == null) {
        continue;
      }
      lastProgress ??= p;
      progressByEp.putIfAbsent((p.season!, p.episode!), () => p);
    }
    final initial = pickInitialEpisode(
      allEpisodes: allEpisodes,
      lastProgress: lastProgress,
      watchedEpisodes: library.watchedEpisodes,
      showImdbId: show.imdbId,
    );
    final season = _season ?? initial.season;
    final episodes = bySeason[season] ?? const <EpisodeItem>[];
    final upNextList = bySeason[initial.season] ?? const <EpisodeItem>[];
    final EpisodeItem? upNext = upNextList.isEmpty
        ? null
        : upNextList.firstWhere(
            (e) => e.episode == initial.episode,
            orElse: () => upNextList.first,
          );
    final upNextProgress = upNext != null ? progressByEp[(upNext.season, upNext.episode)] : null;
    final similar = ref.watch(similarShowsProvider(show.imdbId)).value ?? const <ShowItem>[];
    final regularSeasons = seasons.where((s) => s > 0).length;

    void openEpisode(EpisodeItem ep) {
      unawaited(
        showModalBottomSheet<void>(
          context: context,
          isScrollControlled: true,
          useSafeArea: true,
          backgroundColor: Colors.transparent,
          builder: (_) => _EpisodeSourcesSheet(
            show: show,
            episode: ep,
            seasonEpisodes: bySeason[ep.season] ?? const [],
          ),
        ),
      );
    }

    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      body: Stack(
        fit: StackFit.expand,
        children: [
          MobileStatusBarScrim(
            revealAfter: 270, // series hero is 330 px
            child: CustomScrollView(
              slivers: [
            SliverToBoxAdapter(
              child: _MobileHero(
                art: show.fanart ?? show.poster,
                height: 330,
                title: show.title,
                meta: [
                  if (show.year != null) '${show.year}',
                  if (regularSeasons > 0)
                    '$regularSeasons ${regularSeasons == 1 ? 'season' : 'seasons'}',
                  if (d?.status != null && d!.status!.isNotEmpty) d.status!,
                  if (show.rating != null) '★ ${show.rating!.toStringAsFixed(1)}',
                ],
                genres: d?.genres ?? const [],
                isFavorite: isFav,
                isWatched: isWatched,
                onToggleFavorite: () =>
                    ref.read(libraryProvider.notifier).toggleFavorite(LibraryEntry.show(show)),
                onToggleWatched: () =>
                    ref.read(libraryProvider.notifier).toggleWatched(LibraryEntry.show(show)),
              ),
            ),
            if (detail.isLoading && d == null)
              const SliverToBoxAdapter(
                child: Padding(
                  padding: EdgeInsets.all(40),
                  child: Center(child: CircularProgressIndicator(color: PhoenixColors.accent)),
                ),
              )
            else if (d == null)
              SliverToBoxAdapter(
                child: Padding(
                  padding: const EdgeInsets.all(24),
                  child: Column(
                    children: [
                      const Text(
                        "Couldn't load this series.",
                        style: TextStyle(color: PhoenixColors.textSecondary),
                      ),
                      const SizedBox(height: 12),
                      PhoenixGoldButton(
                        label: 'Retry',
                        icon: Icons.refresh_rounded,
                        onPressed: () => ref.invalidate(showDetailProvider(show.imdbId)),
                      ),
                    ],
                  ),
                ),
              )
            else
              SliverPadding(
                padding: EdgeInsets.fromLTRB(
                  20,
                  8,
                  20,
                  32 + MediaQuery.viewPaddingOf(context).bottom,
                ),
                sliver: SliverList.list(
                  children: [
                    if (upNext != null)
                      SizedBox(
                        width: double.infinity,
                        child: PhoenixGoldButton(
                          height: 44,
                          label:
                              upNextProgress != null &&
                                  upNextProgress.positionSecs >= kMinResumeSecs
                              ? 'Resume ${episodeCode(upNext.season, upNext.episode)}'
                              : 'Play ${episodeCode(upNext.season, upNext.episode)}',
                          icon: Icons.play_arrow_rounded,
                          onPressed: () => openEpisode(upNext),
                        ),
                      ),
                    if (d.synopsis.isNotEmpty) ...[
                      const SizedBox(height: 18),
                      Text(
                        d.synopsis,
                        style: const TextStyle(
                          color: PhoenixColors.textSecondary,
                          fontSize: 14,
                          height: 1.5,
                        ),
                      ),
                    ],
                    _CreditsLine(label: 'Creator', people: d.creators, cast: d.cast),
                    const SizedBox(height: 18),
                    const MobileSectionTitle('Episodes'),
                    const SizedBox(height: 12),
                    if (seasons.isNotEmpty)
                      MobileChipStrip(
                        children: [
                          for (final s in seasons)
                            MobileChip(
                              label: s == 0 ? 'Specials' : 'Season $s',
                              active: s == season,
                              onTap: () => setState(() => _season = s),
                            ),
                        ],
                      ),
                    const SizedBox(height: 14),
                    if (episodes.isEmpty)
                      const Padding(
                        padding: EdgeInsets.symmetric(vertical: 24),
                        child: Text(
                          'No episodes listed for this season yet.',
                          style: TextStyle(color: PhoenixColors.textMuted),
                        ),
                      ),
                    for (final ep in episodes)
                      _MobileEpisodeCard(
                        episode: ep,
                        watched: library.isEpisodeWatched(show.imdbId, ep.season, ep.episode),
                        progress: progressByEp[(ep.season, ep.episode)],
                        highlighted: ep.season == initial.season && ep.episode == initial.episode,
                        onTap: () => openEpisode(ep),
                        onToggleWatched: () => ref
                            .read(libraryProvider.notifier)
                            .toggleEpisodeWatched(show.imdbId, ep.season, ep.episode),
                      ),
                    if (similar.isNotEmpty) ...[
                      const SizedBox(height: 24),
                      _PosterRail(
                        title: 'More Like This',
                        items: [
                          for (final s in similar)
                            (
                              title: s.title,
                              poster: s.poster,
                              rating: s.rating,
                              onTap: () => context.pushReplacement('/show', extra: s),
                            ),
                        ],
                      ),
                    ],
                    ],
                  ),
                ),
              ],
            ),
          ),
          const Positioned(left: 0, right: 0, bottom: 0, child: MobileAndroidNavScrim()),
        ],
      ),
    );
  }
}

/// Bottom sheet for one episode: live sources, Play / Resume / Start over.
class _EpisodeSourcesSheet extends ConsumerStatefulWidget {
  const _EpisodeSourcesSheet({
    required this.show,
    required this.episode,
    required this.seasonEpisodes,
  });

  final ShowItem show;
  final EpisodeItem episode;

  /// The episode's season, sorted, for the autoplay queue.
  final List<EpisodeItem> seasonEpisodes;

  @override
  ConsumerState<_EpisodeSourcesSheet> createState() => _EpisodeSourcesSheetState();
}

class _EpisodeSourcesSheetState extends ConsumerState<_EpisodeSourcesSheet> {
  SourceItem? _manualSelection;
  String? _qualityFilter;
  bool _filterTouched = false;
  bool _showAllSources = false;

  @override
  Widget build(BuildContext context) {
    final show = widget.show;
    final ep = widget.episode;
    final maxH = ref.watch(settingsProvider).defaultQualityHeight;
    final extraAsync = ref.watch(
      episodeSourcesProvider((imdbId: show.imdbId, season: ep.season, episode: ep.episode)),
    );
    final allSources = mergeAndSortSources(ep.sources, extraAsync.value ?? const []);
    ref.watch(continueWatchingProvider);
    final cw = ref.read(continueWatchingProvider.notifier);
    final progressByHash = cw.byHashForScope(
      imdbId: show.imdbId,
      season: ep.season,
      episode: ep.episode,
    );
    final resumedSource = findResumedSource(
      allSources,
      cw.latestForScope(imdbId: show.imdbId, season: ep.season, episode: ep.episode),
    );
    final selection = resolveSourceSelection(
      allSources: allSources,
      progressByHash: progressByHash,
      resumedSource: resumedSource,
      manualSelection: _manualSelection,
      filterTouched: _filterTouched,
      qualityFilter: _qualityFilter,
      maxHeight: maxH,
    );
    final selected = selection.selected;
    final selectedHash = selected != null ? extractInfoHash(selected.magnet) : null;
    final resumeSecs = selectedHash != null ? progressByHash[selectedHash]?.positionSecs : null;
    final canResume = resumeSecs != null && resumeSecs >= kMinResumeSecs;
    final searching = extraAsync.isLoading && allSources.isEmpty;
    final code = episodeCode(ep.season, ep.episode);
    final snapshot = LibraryEntry.show(show).stored;

    List<PlayRequest> nextQueue() {
      final list = widget.seasonEpisodes;
      final idx = list.indexWhere((e) => e.episode == ep.episode);
      if (idx < 0 || idx + 1 >= list.length) return const [];
      final requests = <PlayRequest>[];
      // Built tail-first so each episode carries the rest of the season.
      for (final next in list.sublist(idx + 1).reversed) {
        final best = safePickBestSource(next.sources, maxH);
        if (best == null) continue;
        requests.insert(
          0,
          PlayRequest(
            title: '${show.title} · ${episodeCode(next.season, next.episode)}',
            source: best,
            season: next.season,
            episode: next.episode,
            imdbId: show.imdbId,
            mediaSnapshot: snapshot,
            nextQueue: List.unmodifiable(requests),
            alternatives: next.sources,
          ),
        );
      }
      return requests;
    }

    void play(SourceItem src, {bool resume = true}) {
      final hash = extractInfoHash(src.magnet);
      final request = PlayRequest(
        title: '${show.title} · $code',
        source: src,
        season: ep.season,
        episode: ep.episode,
        imdbId: show.imdbId,
        mediaSnapshot: snapshot,
        resumePositionSecs: resume && hash != null ? progressByHash[hash]?.positionSecs : null,
        fileIndex: src.fileIndex,
        nextQueue: nextQueue(),
        alternatives: allSources,
      );
      final router = GoRouter.of(context);
      Navigator.of(context).pop();
      unawaited(router.push('/player', extra: request));
    }

    final playLabel = searching
        ? 'Finding streams…'
        : selected == null
        ? 'No streams found'
        : canResume
        ? 'Resume ${formatTimestamp(resumeSecs)}'
        : 'Play $code · ${selected.quality}';

    return DraggableScrollableSheet(
      expand: false,
      initialChildSize: 0.72,
      minChildSize: 0.4,
      maxChildSize: 0.95,
      builder: (context, controller) => DecoratedBox(
        decoration: const BoxDecoration(
          color: PhoenixColors.bgElevated,
          borderRadius: BorderRadius.vertical(top: Radius.circular(24)),
          border: Border(top: BorderSide(color: PhoenixColors.borderSubtle)),
        ),
        child: ListView(
          controller: controller,
          padding: EdgeInsets.fromLTRB(20, 10, 20, 24 + MediaQuery.viewPaddingOf(context).bottom),
          children: [
            Center(
              child: Container(
                width: 40,
                height: 4,
                decoration: BoxDecoration(
                  color: Colors.white24,
                  borderRadius: BorderRadius.circular(2),
                ),
              ),
            ),
            const SizedBox(height: 16),
            Text(
              code,
              style: const TextStyle(
                color: PhoenixColors.accent,
                fontSize: 12,
                fontWeight: FontWeight.w700,
                letterSpacing: 1.2,
              ),
            ),
            const SizedBox(height: 4),
            Text(
              ep.title.isEmpty ? 'Episode ${ep.episode}' : ep.title,
              style: const TextStyle(
                color: Colors.white,
                fontSize: 20,
                fontWeight: FontWeight.w800,
              ),
            ),
            if (ep.overview.isNotEmpty) ...[
              const SizedBox(height: 8),
              Text(
                ep.overview,
                style: const TextStyle(
                  color: PhoenixColors.textSecondary,
                  fontSize: 13.5,
                  height: 1.5,
                ),
              ),
            ],
            const SizedBox(height: 16),
            SizedBox(
              width: double.infinity,
              child: PhoenixGoldButton(
                height: 44,
                label: playLabel,
                icon: canResume ? Icons.history_rounded : Icons.play_arrow_rounded,
                onPressed: selected == null ? null : () => play(selected),
              ),
            ),
            if (selected != null && canResume) ...[
              const SizedBox(height: 10),
              Align(
                alignment: Alignment.centerLeft,
                child: MobilePillButton(
                  icon: Icons.replay_rounded,
                  label: 'Start over',
                  onTap: () => play(selected, resume: false),
                ),
              ),
            ],
            const SizedBox(height: 22),
            _SourcesSection(
              allSources: allSources,
              visible: selection.visible,
              activeFilter: selection.activeFilter,
              selected: selected,
              loading: extraAsync.isLoading,
              progressByHash: progressByHash,
              showAll: _showAllSources,
              onShowAll: () => setState(() => _showAllSources = true),
              onFilter: (q) => setState(() {
                _filterTouched = true;
                _qualityFilter = q;
                _manualSelection = null;
              }),
              onSelect: (s) => setState(() => _manualSelection = s),
            ),
          ],
        ),
      ),
    );
  }
}

bool _hasTrailer(String? trailer) => trailer != null && trailer.trim().isNotEmpty;

/// Full-bleed art with back / watched / favorite buttons, title and meta.
class _MobileHero extends StatelessWidget {
  const _MobileHero({
    required this.art,
    required this.height,
    required this.title,
    required this.meta,
    required this.genres,
    required this.isFavorite,
    required this.isWatched,
    required this.onToggleFavorite,
    required this.onToggleWatched,
  });

  final String? art;
  final double height;
  final String title;
  final List<String> meta;
  final List<String> genres;
  final bool isFavorite;
  final bool isWatched;
  final VoidCallback onToggleFavorite;
  final VoidCallback onToggleWatched;

  @override
  Widget build(BuildContext context) {
    final topInset = MediaQuery.viewPaddingOf(context).top;
    return SizedBox(
      height: height + topInset,
      child: Stack(
        fit: StackFit.expand,
        children: [
          if (art != null)
            CachedNetworkImage(
              imageUrl: art!,
              fit: BoxFit.cover,
              memCacheWidth: 1080,
              errorWidget: (_, _, _) => const ColoredBox(color: PhoenixColors.bgElevated),
            )
          else
            const ColoredBox(color: PhoenixColors.bgElevated),
          const DecoratedBox(
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                stops: [0.0, 0.35, 0.8, 1.0],
                colors: [Color(0x99090A0D), Color(0x10090A0D), Color(0xD0090A0D), PhoenixColors.bg],
              ),
            ),
          ),
          Positioned(
            top: topInset + 8,
            left: 16,
            right: 16,
            child: Row(
              children: [
                const MobileBackButton(),

                const Spacer(),
                MobileRoundButton(
                  icon: isWatched ? Icons.visibility_rounded : Icons.visibility_outlined,
                  tooltip: isWatched ? 'Mark as not watched' : 'Mark as watched',
                  color: isWatched ? PhoenixColors.accent : Colors.white,
                  onTap: onToggleWatched,
                ),
                const SizedBox(width: 8),
                MobileRoundButton(
                  icon: isFavorite ? Icons.favorite_rounded : Icons.favorite_border_rounded,
                  tooltip: isFavorite ? 'Remove from Favorites' : 'Add to Favorites',
                  color: isFavorite ? PhoenixColors.favorite : Colors.white,
                  onTap: onToggleFavorite,
                ),
              ],
            ),
          ),
          Positioned(
            left: 20,
            right: 20,
            bottom: 10,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (genres.isNotEmpty)
                  Text(
                    genres.take(3).map((g) => g.toUpperCase()).join('  ·  '),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      color: PhoenixColors.accent,
                      fontSize: 10.5,
                      fontWeight: FontWeight.w700,
                      letterSpacing: 1.3,
                    ),
                  ),
                const SizedBox(height: 6),
                Text(
                  title,
                  maxLines: 3,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: Colors.white,
                    fontSize: 28,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.5,
                    height: 1.1,
                  ),
                ),
                if (meta.isNotEmpty) ...[
                  const SizedBox(height: 6),
                  Text(
                    meta.join('  ·  '),
                    style: const TextStyle(
                      color: PhoenixColors.textSecondary,
                      fontSize: 13,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _CreditsLine extends StatelessWidget {
  const _CreditsLine({required this.label, required this.people, required this.cast});

  final String label;
  final List<String> people;
  final List<String> cast;

  @override
  Widget build(BuildContext context) {
    if (people.isEmpty && cast.isEmpty) return const SizedBox.shrink();
    const labelStyle = TextStyle(color: PhoenixColors.textMuted, fontSize: 12.5);
    const valueStyle = TextStyle(color: PhoenixColors.textSecondary, fontSize: 12.5);
    return Padding(
      padding: const EdgeInsets.only(top: 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (people.isNotEmpty)
            Text.rich(
              TextSpan(
                children: [
                  TextSpan(text: '$label  ', style: labelStyle),
                  TextSpan(text: people.take(2).join(', '), style: valueStyle),
                ],
              ),
            ),
          if (cast.isNotEmpty) ...[
            const SizedBox(height: 4),
            Text.rich(
              TextSpan(
                children: [
                  const TextSpan(text: 'Cast  ', style: labelStyle),
                  TextSpan(text: cast.take(4).join(', '), style: valueStyle),
                ],
              ),
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
            ),
          ],
        ],
      ),
    );
  }
}

/// "Sources" header, quality chips and the torrent list.
class _SourcesSection extends ConsumerWidget {
  const _SourcesSection({
    required this.allSources,
    required this.visible,
    required this.activeFilter,
    required this.selected,
    required this.loading,
    required this.progressByHash,
    required this.showAll,
    required this.onShowAll,
    required this.onFilter,
    required this.onSelect,
  });

  final List<SourceItem> allSources;
  final List<SourceItem> visible;
  final String? activeFilter;
  final SourceItem? selected;
  final bool loading;
  final Map<String, WatchProgressItem> progressByHash;
  final bool showAll;
  final VoidCallback onShowAll;
  final ValueChanged<String?> onFilter;
  final ValueChanged<SourceItem> onSelect;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final qualities = qualitiesFor(allSources);
    final shown = showAll ? visible : visible.take(_collapsedSourceCount).toList();
    final settings = ref.watch(settingsProvider);
    final status = ref.watch(sourceProviderStatusProvider);
    final hasProviders = status?.hasConfiguredProviders ?? settings.hasConfiguredStreamSources;
    final coolingHosts = status?.coolingDownHosts ?? const <String>[];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            Expanded(
              child: MobileSectionTitle(
                'Sources',
                trailing: allSources.isEmpty
                    ? null
                    : Text(
                        '${allSources.length}',
                        style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 13),
                      ),
              ),
            ),
            if (loading)
              const SizedBox(
                width: 16,
                height: 16,
                child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.accent),
              ),
          ],
        ),
        const SizedBox(height: 10),
        if (qualities.length > 1) ...[
          MobileChipStrip(
            children: [
              MobileChip(label: 'All', active: activeFilter == null, onTap: () => onFilter(null)),
              for (final q in qualities)
                MobileChip(label: q, active: activeFilter == q, onTap: () => onFilter(q)),
            ],
          ),
          const SizedBox(height: 12),
        ],
        if (allSources.isEmpty && !loading && !hasProviders)
          Container(
            padding: const EdgeInsets.all(14),
            decoration: BoxDecoration(
              color: const Color(0xFF12141A),
              borderRadius: BorderRadius.circular(14),
              border: Border.all(color: PhoenixColors.borderSubtle),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                const Text(
                  'No stream sources configured yet',
                  style: TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: 13.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 4),
                const Text(
                  'Add a Stremio addon in Settings.',
                  style: TextStyle(color: PhoenixColors.textSecondary, fontSize: 12.5, height: 1.4),
                ),
                const SizedBox(height: 10),
                FilledButton(
                  onPressed: () => unawaited(context.push('/settings')),
                  style: phoenixAccentButtonStyle(),
                  child: const Text('Configure Sources'),
                ),
              ],
            ),
          )
        else if (allSources.isEmpty && !loading)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 12),
            child: Text(
              coolingHosts.isNotEmpty
                  ? 'No torrents found yet. Rate-limited or cooling down: ${coolingHosts.join(', ')}.'
                  : 'No torrents found for this title yet.',
              style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 13, height: 1.4),
            ),
          ),
        if (allSources.isEmpty && loading)
          const Padding(
            padding: EdgeInsets.symmetric(vertical: 12),
            child: Text(
              'Searching configured torrent providers…',
              style: TextStyle(color: PhoenixColors.textMuted, fontSize: 13),
            ),
          ),
        for (final s in shown)
          _SourceTile(
            source: s,
            selected: s.magnet == selected?.magnet,
            progress: _progressFor(s),
            onTap: () => onSelect(s),
          ),
        if (!showAll && visible.length > _collapsedSourceCount)
          TextButton(
            onPressed: onShowAll,
            style: TextButton.styleFrom(foregroundColor: PhoenixColors.accent),
            child: Text('Show all ${visible.length} sources'),
          ),
      ],
    );
  }

  WatchProgressItem? _progressFor(SourceItem s) {
    final hash = extractInfoHash(s.magnet);
    return hash == null ? null : progressByHash[hash];
  }
}

class _SourceTile extends StatelessWidget {
  const _SourceTile({
    required this.source,
    required this.selected,
    required this.progress,
    required this.onTap,
  });

  final SourceItem source;
  final bool selected;
  final WatchProgressItem? progress;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final s = source;
    final p = progress;
    final resumable = p != null && p.positionSecs >= kMinResumeSecs;
    final headline = [
      s.quality,
      if (s.language != null && s.language!.isNotEmpty) s.language!.toUpperCase(),
      if (s.provider != null && s.provider!.isNotEmpty) s.provider!,
    ].join('  ·  ');
    final stats = [
      '${s.seeds} seeds',
      '${s.peers} peers',
      if (s.sizeBytes != null && s.sizeBytes! > 0) formatBytes(s.sizeBytes!.toDouble()),
    ].join('  ·  ');
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Material(
        color: selected ? PhoenixColors.accent.withValues(alpha: 0.14) : const Color(0xFF12141A),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(14),
          side: BorderSide(color: selected ? PhoenixColors.accent : PhoenixColors.borderSubtle),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onTap,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 12),
            child: Row(
              children: [
                Container(
                  width: 9,
                  height: 9,
                  decoration: BoxDecoration(
                    shape: BoxShape.circle,
                    color: torrentHealthColor(s.seeds),
                  ),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        headline,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(
                          color: Colors.white,
                          fontWeight: FontWeight.w700,
                          fontSize: 13.5,
                        ),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        resumable ? '$stats  ·  at ${formatTimestamp(p.positionSecs)}' : stats,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: resumable ? PhoenixColors.accent : PhoenixColors.textMuted,
                          fontSize: 12,
                        ),
                      ),
                      if (s.title != null && s.title!.isNotEmpty) ...[
                        const SizedBox(height: 2),
                        Text(
                          s.title!,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 11),
                        ),
                      ],
                    ],
                  ),
                ),
                if (selected) ...[
                  const SizedBox(width: 8),
                  const Icon(Icons.check_circle_rounded, color: PhoenixColors.accent, size: 20),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _MobileEpisodeCard extends StatelessWidget {
  const _MobileEpisodeCard({
    required this.episode,
    required this.watched,
    required this.progress,
    required this.highlighted,
    required this.onTap,
    required this.onToggleWatched,
  });

  final EpisodeItem episode;
  final bool watched;
  final WatchProgressItem? progress;
  final bool highlighted;
  final VoidCallback onTap;
  final VoidCallback onToggleWatched;

  @override
  Widget build(BuildContext context) {
    final code = episodeCode(episode.season, episode.episode);
    final p = progress;
    final fraction = p != null && p.durationSecs > 0
        ? (p.positionSecs / p.durationSecs).clamp(0.0, 1.0)
        : null;
    return Padding(
      padding: const EdgeInsets.only(bottom: 10),
      child: Material(
        color: highlighted ? PhoenixColors.accent.withValues(alpha: 0.10) : const Color(0xFF12141A),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(16),
          side: BorderSide(
            color: highlighted
                ? PhoenixColors.accent.withValues(alpha: 0.55)
                : PhoenixColors.borderSubtle,
          ),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onTap,
          child: Column(
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(14, 12, 4, 12),
                child: Row(
                  children: [
                    Container(
                      width: 40,
                      height: 40,
                      decoration: BoxDecoration(
                        shape: BoxShape.circle,
                        color: PhoenixColors.accent.withValues(alpha: 0.18),
                      ),
                      child: const Icon(Icons.play_arrow_rounded, color: PhoenixColors.accent),
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            '$code · ${episode.title.isEmpty ? 'Episode ${episode.episode}' : episode.title}',
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              color: watched ? PhoenixColors.textSecondary : Colors.white,
                              fontWeight: FontWeight.w700,
                              fontSize: 14,
                            ),
                          ),
                          if (episode.overview.isNotEmpty) ...[
                            const SizedBox(height: 4),
                            Text(
                              episode.overview,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 12),
                            ),
                          ],
                        ],
                      ),
                    ),
                    IconButton(
                      tooltip: watched ? 'Mark unwatched' : 'Mark watched',
                      onPressed: onToggleWatched,
                      icon: Icon(
                        watched ? Icons.check_circle_rounded : Icons.radio_button_unchecked_rounded,
                        color: watched ? PhoenixColors.accent : Colors.white38,
                        size: 22,
                      ),
                    ),
                  ],
                ),
              ),
              if (fraction != null && fraction > 0)
                LinearProgressIndicator(
                  value: fraction,
                  minHeight: 3,
                  color: PhoenixColors.accent,
                  backgroundColor: Colors.white10,
                ),
            ],
          ),
        ),
      ),
    );
  }
}

typedef _RailItem = ({String title, String? poster, double? rating, VoidCallback onTap});

/// "More Like This" rail: the same poster tiles and title style as Home.
class _PosterRail extends StatelessWidget {
  const _PosterRail({required this.title, required this.items});

  final String title;
  final List<_RailItem> items;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        MobileSectionTitle(title),
        const SizedBox(height: 12),
        SizedBox(
          height: 206,
          child: ListView.separated(
            scrollDirection: Axis.horizontal,
            itemCount: items.length,
            separatorBuilder: (_, _) => const SizedBox(width: 12),
            itemBuilder: (_, i) {
              final item = items[i];
              return MobilePosterTile(
                width: 126,
                title: item.title,
                poster: item.poster,
                rating: item.rating,
                onTap: item.onTap,
              );
            },
          ),
        ),
      ],
    );
  }
}
