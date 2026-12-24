import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/release.dart';
import '../../features/details/presentation/show_details_screen.dart' show showDetailProvider;
import '../../features/details/presentation/source_picker.dart' show emptySourceHint, formatBytes;
import '../../features/player/presentation/player_screen.dart';
import '../../src/rust/api/types.dart';
import '../desktop/desktop_show_details.dart'
    show episodeCode, formatAirDate, nextEpisodeAirDate, pickInitialEpisode;
import '../desktop/details_common.dart'
    show
        findResumedSource,
        mergeAndSortSources,
        qualitiesFor,
        resolveSourceSelection,
        sourceProviderLabel,
        sourceSwarmParts;
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_poster_marks.dart';
import '../theme/phoenix_theme.dart';
import 'mobile_glass_header.dart';
import 'mobile_home_screen.dart' show MobilePosterTile;
import 'mobile_platform.dart' show openExternalLink;
import 'mobile_widgets.dart';
import '../../l10n/l10n.dart';
import '../../features/player/application/storage_space.dart';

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
  Widget build(BuildContext context) {
    final m = widget.movie;
    final library = ref.watch(libraryProvider);
    final maxH = ref.watch(settingsProvider.select((s) => s.defaultQualityHeight));
    final isFav = library.isFavorite(m.imdbId);
    final isWatched = library.isWatched(m.imdbId);
    final extraAsync = ref.watch(movieSourcesProvider(m.imdbId));
    final allSources = mergeAndSortSources(m.sources, extraAsync.value?.sources ?? const []);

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
    fits: ref.watch(sourceFitsProvider),
    );
    final selected = selection.selected;
    final selectedHash = selected != null ? extractInfoHash(selected.magnet) : null;
    final resumeSecs = selectedHash != null ? progressByHash[selectedHash]?.positionSecs : null;
    final canResume = resumeSecs != null && resumeSecs >= kMinResumeSecs;
    final searching = extraAsync.isLoading && allSources.isEmpty;
    final collection = ref.watch(movieCollectionProvider(m.imdbId)).value;
    final collectionMovies = collectionOthers(collection, m.imdbId);
    final similar = similarBesides(
      ref.watch(similarMoviesProvider(m.imdbId)).value ?? const <MovieItem>[],
      collectionMovies,
    );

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

    final l = context.l10n;
    final playLabel = searching
        ? l.findingStreams
        : selected == null
        ? l.noStreamsFound
        : canResume
        ? l.resumeTime(formatTimestamp(resumeSecs))
        : l.watchNowQuality(selected.quality);

    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      // The movie's own art, blurred, under the whole page (the hero melts into it).
      body: PhoenixWallpaper(
        imageUrl: m.fanart ?? m.poster,
        child: Stack(
        fit: StackFit.expand,
        children: [
          // The top bar stays while the page scrolls and frosts over it.
          MobileGlassHeaderPage(
            header: _MobileDetailsTopBar(
              imdbId: m.imdbId,
              isFavorite: isFav,
              isWatched: isWatched,
              onToggleFavorite: () =>
                  ref.read(libraryProvider.notifier).toggleFavorite(LibraryEntry.movie(m)),
              onToggleWatched: () =>
                  ref.read(libraryProvider.notifier).toggleWatched(LibraryEntry.movie(m)),
            ),
            // No top padding: the hero runs full-bleed under the bar.
            body: (context, _) => CustomScrollView(
              slivers: [
                SliverToBoxAdapter(
                  child: _MobileHero(
                    art: m.fanart ?? m.poster,
                    height: 380,
                    title: m.title,
                    meta: [
                      if (m.year != null) '${m.year}',
                      if (m.runtimeMinutes != null && m.runtimeMinutes! > 0)
                        l.runtimeMinutes(m.runtimeMinutes!),
                      if (m.certification != null && m.certification!.isNotEmpty) m.certification!,
                      if (m.rating != null) '★ ${m.rating!.toStringAsFixed(1)}',
                    ],
                    genres: m.genres,
                    badge: UpcomingMovieBadge(movie: m, padding: const EdgeInsets.only(top: 9, bottom: 2)),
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
                            label: l.startOver,
                            onTap: () => play(selected, resume: false),
                          ),
                        if (_hasTrailer(m.trailer))
                          MobilePillButton(
                            icon: Icons.smart_display_outlined,
                            label: l.trailer,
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
                        fontSize: PhoenixType.bodyLarge,
                        height: 1.55,
                      ),
                    ),
                  ],
                  _CreditsLine(label: l.director, people: m.directors, cast: m.cast),
                  const SizedBox(height: 24),
                  _SourcesSection(
                    allSources: allSources,
                    visible: selection.visible,
                    activeFilter: selection.activeFilter,
                    selected: selected,
                    status: extraAsync.value,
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
                  if (collection != null && collectionMovies.isNotEmpty) ...[
                    const SizedBox(height: 28),
                    _PosterRail(
                      title: context.l10n.movieCollectionTitle(collection.name),
                      items: [
                        for (final s in collectionMovies)
                          (
                            title: s.title,
                            poster: s.poster,
                            rating: s.rating,
                            release: s.comesOut,
                            imdbId: s.imdbId,
                            onTap: () => context.push('/movie', extra: s),
                          ),
                      ],
                    ),
                  ],
                  if (similar.isNotEmpty) ...[
                    const SizedBox(height: 28),
                    _PosterRail(
                      title: context.l10n.moreLikeThis,
                      items: [
                        for (final s in similar)
                          (
                            title: s.title,
                            poster: s.poster,
                            rating: s.rating,
                            release: s.comesOut,
                            imdbId: s.imdbId,
                            onTap: () => context.push('/movie', extra: s),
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
      ),
    );
  }
}

/// iOS-first Liquid Glass Series Details screen.
///
/// Tapping an episode opens a sources sheet with the same live
/// multi-provider lookup, resume and selection rules as desktop.
class MobileShowDetailsScreen extends ConsumerStatefulWidget {
  const MobileShowDetailsScreen({super.key, required this.show, this.requested});

  final ShowItem show;

  /// Episode to open first (Home "New episodes"), when the show lists it.
  final ({int season, int episode})? requested;

  @override
  ConsumerState<MobileShowDetailsScreen> createState() => _MobileShowDetailsScreenState();
}

class _MobileShowDetailsScreenState extends ConsumerState<MobileShowDetailsScreen> {
  int? _season;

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
    final nextAirSecs = nextEpisodeAirDate(allEpisodes, DateTime.now().millisecondsSinceEpoch ~/ 1000);
    final nextAir = nextAirSecs == null ? null : formatAirDate(nextAirSecs);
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
      requested: widget.requested,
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
      body: PhoenixWallpaper(
        imageUrl: show.fanart ?? show.poster,
        child: Stack(
        fit: StackFit.expand,
        children: [
          // The top bar stays while the page scrolls and frosts over it.
          MobileGlassHeaderPage(
            header: _MobileDetailsTopBar(
              imdbId: show.imdbId,
              isShow: true,
              isFavorite: isFav,
              isWatched: isWatched,
              onToggleFavorite: () =>
                  ref.read(libraryProvider.notifier).toggleFavorite(LibraryEntry.show(show)),
              onToggleWatched: () =>
                  ref.read(libraryProvider.notifier).toggleWatched(LibraryEntry.show(show)),
            ),
            // No top padding: the hero runs full-bleed under the bar.
            body: (context, _) => CustomScrollView(
              slivers: [
            SliverToBoxAdapter(
              child: _MobileHero(
                art: show.fanart ?? show.poster,
                height: 330,
                title: show.title,
                meta: [
                  if (show.year != null) '${show.year}',
                  if (regularSeasons > 0)
                    context.l10n.seasonCount(regularSeasons),
                  if (d?.status != null && d!.status!.isNotEmpty)
                    showStatusLabel(context.l10n, d.status!),
                  if (nextAir != null) context.l10n.showNextEpisode(nextAir),
                  if (show.rating != null) '★ ${show.rating!.toStringAsFixed(1)}',
                ],
                genres: d?.genres ?? const [],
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
                      Text(
                        context.l10n.couldNotLoadSeries,
                        style: TextStyle(color: PhoenixColors.textSecondary),
                      ),
                      const SizedBox(height: 12),
                      PhoenixGoldButton(
                        label: context.l10n.retry,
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
                              ? context.l10n.resumeEpisode(episodeCode(upNext.season, upNext.episode))
                              : context.l10n.playEpisode(episodeCode(upNext.season, upNext.episode)),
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
                          fontSize: PhoenixType.bodyLarge,
                          height: 1.5,
                        ),
                      ),
                    ],
                    _CreditsLine(label: context.l10n.creator, people: d.creators, cast: d.cast),
                    const SizedBox(height: 18),
                    MobileSectionTitle(context.l10n.episodes),
                    const SizedBox(height: 12),
                    if (seasons.isNotEmpty)
                      MobileChipStrip(
                        children: [
                          for (final s in seasons)
                            MobileChip(
                              label: s == 0 ? context.l10n.specials : context.l10n.seasonNumber(s),
                              active: s == season,
                              onTap: () => setState(() => _season = s),
                            ),
                        ],
                      ),
                    const SizedBox(height: 14),
                    if (episodes.isEmpty)
                      Padding(
                        padding: EdgeInsets.symmetric(vertical: 24),
                        child: Text(
                          context.l10n.noEpisodesThisSeason,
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
                        title: context.l10n.moreLikeThis,
                        items: [
                          for (final s in similar)
                            (
                              title: s.title,
                              poster: s.poster,
                              rating: s.rating,
                              release: null,
                              imdbId: s.imdbId,
                              onTap: () => context.push('/show', extra: s),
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
    final maxH = ref.watch(settingsProvider.select((s) => s.defaultQualityHeight));
    final extraAsync = ref.watch(
      episodeSourcesProvider((imdbId: show.imdbId, season: ep.season, episode: ep.episode)),
    );
    final allSources = mergeAndSortSources(ep.sources, extraAsync.value?.sources ?? const []);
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
    fits: ref.watch(sourceFitsProvider),
    );
    final selected = selection.selected;
    final selectedHash = selected != null ? extractInfoHash(selected.magnet) : null;
    final resumeSecs = selectedHash != null ? progressByHash[selectedHash]?.positionSecs : null;
    final canResume = resumeSecs != null && resumeSecs >= kMinResumeSecs;
    final searching = extraAsync.isLoading && allSources.isEmpty;
    final code = episodeCode(ep.season, ep.episode);
    final snapshot = LibraryEntry.show(show).stored;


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
        alternatives: allSources,
      );
      final router = GoRouter.of(context);
      Navigator.of(context).pop();
      unawaited(router.push('/player', extra: request));
    }

    final l = context.l10n;
    final playLabel = searching
        ? l.findingStreams
        : selected == null
        ? l.noStreamsFound
        : canResume
        ? l.resumeTime(formatTimestamp(resumeSecs))
        : l.playEpisodeQuality(code, selected.quality);

    return DraggableScrollableSheet(
      expand: false,
      initialChildSize: 0.72,
      minChildSize: 0.4,
      maxChildSize: 0.95,
      builder: (context, controller) => MobileGlassSheet(
        child: ListView(
          controller: controller,
          padding: EdgeInsets.fromLTRB(20, 10, 20, 24 + MediaQuery.viewPaddingOf(context).bottom),
          children: [
            const MobileSheetHandle(),
            const SizedBox(height: 16),
            Text(
              code,
              style: const TextStyle(
                color: PhoenixColors.accent,
                fontSize: PhoenixType.small,
                fontWeight: FontWeight.w700,
                letterSpacing: 1.2,
              ),
            ),
            const SizedBox(height: 4),
            Text(
              ep.title.isEmpty ? l.episodeNumber(ep.episode) : ep.title,
              style: const TextStyle(
                color: Colors.white,
                fontSize: PhoenixType.title,
                fontWeight: FontWeight.w800,
              ),
            ),
            if (ep.overview.isNotEmpty) ...[
              const SizedBox(height: 8),
              Text(
                ep.overview,
                style: const TextStyle(
                  color: PhoenixColors.textSecondary,
                  fontSize: PhoenixType.body,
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
                  label: l.startOver,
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
              status: extraAsync.value,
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

/// Details pages' top bar: back on the left, watched and favorite on the right.
/// Pinned by [MobileGlassHeaderPage] (clear over the art, frosted once the page
/// scrolls), with the same height and margins as the tabs' top bars.
class _MobileDetailsTopBar extends ConsumerWidget {
  const _MobileDetailsTopBar({
    required this.imdbId,
    this.isShow = false,
    required this.isFavorite,
    required this.isWatched,
    required this.onToggleFavorite,
    required this.onToggleWatched,
  });

  final String imdbId;

  /// Series pages also get the "Hide new episodes" button.
  final bool isShow;
  final bool isFavorite;
  final bool isWatched;
  final VoidCallback onToggleFavorite;
  final VoidCallback onToggleWatched;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final hidden = ref.watch(recommendationFeedbackProvider).contains(imdbId);
    final newEpisodesHidden = isShow && ref.watch(newEpisodesHiddenProvider).contains(imdbId);
    return SizedBox(
      height: kMobileTopBarHeight,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(kMobilePagePadding, 12, kMobilePagePadding, 4),
        child: Row(
          children: [
            const MobileBackButton(),
            const Spacer(),
            if (isShow) ...[
              MobileRoundButton(
                icon: newEpisodesHidden ? Icons.notifications_active_outlined : Icons.notifications_off_outlined,
                tooltip: newEpisodesHidden ? context.l10n.showNewEpisodes : context.l10n.hideNewEpisodes,
                onTap: () => unawaited(ref.read(newEpisodesHiddenProvider.notifier).toggle(imdbId)),
              ),
              const SizedBox(width: 8),
            ],
            MobileRoundButton(
              icon: hidden ? Icons.undo_rounded : Icons.thumb_down_outlined,
              tooltip: hidden ? context.l10n.showInRecommendations : context.l10n.notInterested,
              onTap: () => unawaited(ref.read(recommendationFeedbackProvider.notifier).toggle(imdbId)),
            ),
            const SizedBox(width: 8),
            MobileRoundButton(
              icon: isWatched ? Icons.visibility_rounded : Icons.visibility_outlined,
              tooltip: isWatched ? context.l10n.markAsNotWatched : context.l10n.markAsWatched,
              color: isWatched ? PhoenixColors.accent : Colors.white,
              onTap: onToggleWatched,
            ),
            const SizedBox(width: 8),
            MobileRoundButton(
              icon: isFavorite ? Icons.favorite_rounded : Icons.favorite_border_rounded,
              tooltip: isFavorite ? context.l10n.removeFromFavorites : context.l10n.addToFavorites,
              color: isFavorite ? PhoenixColors.favorite : Colors.white,
              onTap: onToggleFavorite,
            ),
          ],
        ),
      ),
    );
  }
}

/// Full-bleed art with the title and meta (the top bar floats over it).
class _MobileHero extends StatelessWidget {
  const _MobileHero({
    required this.art,
    required this.height,
    required this.title,
    required this.meta,
    required this.genres,
    this.badge,
  });

  final String? art;
  final double height;
  final String title;
  final List<String> meta;
  final List<String> genres;

  /// Under the title (a movie's "Upcoming").
  final Widget? badge;

  @override
  Widget build(BuildContext context) {
    final topInset = MediaQuery.viewPaddingOf(context).top;
    return SizedBox(
      height: height + topInset,
      child: Stack(
        fit: StackFit.expand,
        children: [
          if (art != null) MobileHeroArt(url: art!),
          Positioned(
            left: 20,
            right: 20,
            bottom: 10,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (genres.isNotEmpty)
                  Text(
                    genres.take(3).map((g) => genreLabel(context.l10n, g).toUpperCase()).join('  ·  '),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(
                      color: PhoenixColors.accent,
                      fontSize: PhoenixType.micro,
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
                    fontSize: PhoenixType.display,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.5,
                    height: 1.1,
                  ),
                ),
                ?badge,
                if (meta.isNotEmpty) ...[
                  const SizedBox(height: 6),
                  Text(
                    meta.join('  ·  '),
                    style: const TextStyle(
                      color: PhoenixColors.textSecondary,
                      fontSize: PhoenixType.body,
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
    const labelStyle = TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small);
    const valueStyle = TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small);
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
                  TextSpan(text: '${context.l10n.castLabel}  ', style: labelStyle),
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
    required this.status,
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

  final SourceResultsItem? status;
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
    final fits = ref.watch(sourceFitsProvider);
    final hasProviders = ref.watch(settingsProvider.select((s) => s.hasConfiguredStreamSources));
    final coolingHosts = status?.coolingDownHosts ?? const <String>[];
    final webOnlyAddons = status?.webOnlyAddons ?? const <String>[];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            Expanded(
              child: MobileSectionTitle(
                context.l10n.sources,
                trailing: allSources.isEmpty
                    ? null
                    : Text(
                        '${allSources.length}',
                        style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.body),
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
              MobileChip(
                label: context.l10n.filterAll,
                active: activeFilter == null,
                onTap: () => onFilter(null),
              ),
              for (final q in qualities)
                MobileChip(label: q, active: activeFilter == q, onTap: () => onFilter(q)),
            ],
          ),
          const SizedBox(height: 12),
        ],
        if (allSources.isEmpty && !loading && !hasProviders)
          Container(
            padding: const EdgeInsets.all(14),
            decoration: phoenixPanelDecoration(radius: PhoenixRadius.md, shadow: false),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  context.l10n.noSourcesConfigured,
                  style: TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.body,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  context.l10n.noSourcesConfiguredMobileHint,
                  style: TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small, height: 1.4),
                ),
                const SizedBox(height: 10),
                FilledButton(
                  onPressed: () => unawaited(context.push('/settings')),
                  style: phoenixAccentButtonStyle(),
                  child: Text(context.l10n.configureSources),
                ),
              ],
            ),
          )
        else if (allSources.isEmpty && !loading)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 12),
            child: Text(
              emptySourceHint(context.l10n, coolingHosts, webOnlyAddons, compact: true),
              style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.body, height: 1.4),
            ),
          ),
        if (allSources.isEmpty && loading)
          Padding(
            padding: EdgeInsets.symmetric(vertical: 12),
            child: Text(
              context.l10n.searchingTorrentProviders,
              style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.body),
            ),
          ),
        for (final s in shown)
          _SourceTile(
            source: s,
            selected: s.magnet == selected?.magnet,
            progress: _progressFor(s),
            tooBig: !fits(s),
            onTap: () => onSelect(s),
          ),
        if (!showAll && visible.length > _collapsedSourceCount)
          TextButton(
            onPressed: onShowAll,
            style: TextButton.styleFrom(foregroundColor: PhoenixColors.accent),
            child: Text(context.l10n.showAllSources(visible.length)),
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
    this.tooBig = false,
  });

  final SourceItem source;
  final bool selected;
  final WatchProgressItem? progress;
  final VoidCallback onTap;

  /// Doesn't fit on the device: greyed out, can't be picked.
  final bool tooBig;

  @override
  Widget build(BuildContext context) {
    final s = source;
    final p = progress;
    final resumable = p != null && p.positionSecs >= kMinResumeSecs;
    final headline = [
      s.quality,
      if (s.language != null && s.language!.isNotEmpty) s.language!.toUpperCase(),
      if (sourceProviderLabel(s).isNotEmpty) sourceProviderLabel(s),
    ].join('  ·  ');
    final stats = [
      ...sourceSwarmParts(context.l10n, s),
      if (s.sizeBytes != null && s.sizeBytes! > 0) formatBytes(s.sizeBytes!.toDouble()),
      if (tooBig) context.l10n.sourceTooBig,
    ].join('  ·  ');
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Opacity(
        opacity: tooBig ? 0.4 : 1,
        child: _tile(context, s, p, resumable, headline, stats),
      ),
    );
  }

  Widget _tile(BuildContext context, SourceItem s, WatchProgressItem? p, bool resumable, String headline, String stats) {
    return Material(
        color: selected ? PhoenixColors.accentTint : PhoenixGlass.panelFill,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(PhoenixRadius.md),
          side: BorderSide(color: selected ? PhoenixColors.accent : PhoenixGlass.rim),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: tooBig ? null : onTap,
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
                          fontSize: PhoenixType.body,
                        ),
                      ),
                      const SizedBox(height: 2),
                      Text(
                        resumable ? '$stats  ·  ${context.l10n.atTime(formatTimestamp(p!.positionSecs))}' : stats,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: resumable ? PhoenixColors.accent : PhoenixColors.textMuted,
                          fontSize: PhoenixType.small,
                        ),
                      ),
                      if (s.title != null && s.title!.isNotEmpty) ...[
                        const SizedBox(height: 2),
                        Text(
                          s.title!,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.caption),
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
        color: highlighted ? PhoenixColors.accentTint : PhoenixGlass.panelFill,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(PhoenixRadius.lg),
          side: BorderSide(color: highlighted ? PhoenixColors.borderAccent : PhoenixGlass.rim),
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
                            '$code · ${episode.title.isEmpty ? context.l10n.episodeNumber(episode.episode) : episode.title}',
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              color: watched ? PhoenixColors.textSecondary : Colors.white,
                              fontWeight: FontWeight.w700,
                              fontSize: PhoenixType.bodyLarge,
                            ),
                          ),
                          if (episode.overview.isNotEmpty) ...[
                            const SizedBox(height: 4),
                            Text(
                              episode.overview,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                            ),
                          ],
                        ],
                      ),
                    ),
                    IconButton(
                      tooltip: watched ? context.l10n.markUnwatched : context.l10n.markWatched,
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

typedef _RailItem = ({
  String title,
  String? poster,
  double? rating,
  MovieRelease? release,
  String imdbId,
  VoidCallback onTap,
});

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
                release: item.release,
                imdbId: item.imdbId,
                onTap: item.onTap,
              );
            },
          ),
        ),
      ],
    );
  }
}
