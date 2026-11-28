import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/cast/presentation/cast_picker_dialog.dart';
import '../../features/details/presentation/show_details_screen.dart' show showDetailProvider;
import '../../features/player/presentation/player_screen.dart';
import '../../src/rust/api/types.dart';
import '../theme/phoenix_theme.dart';
import 'details_common.dart';
import 'watch_now_split_button.dart';
import 'window_chrome.dart';

/// `S03E01` code for an episode.
String episodeCode(int season, int episode) =>
    'S${season.toString().padLeft(2, '0')}E${episode.toString().padLeft(2, '0')}';

/// `Sep 2, 2022` for a Unix-seconds air date, or null.
String? formatAirDate(int? unixSecs) {
  if (unixSecs == null || unixSecs <= 0) return null;
  const months = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
  final d = DateTime.fromMillisecondsSinceEpoch(unixSecs * 1000, isUtc: true);
  return '${months[d.month - 1]} ${d.day}, ${d.year}';
}

/// Picks the initial season & episode when opening a show:
/// 1. Active in-progress resume episode (`>= kMinResumeSecs`), if it still exists.
/// 2. If any episode of this show is marked watched, the next unwatched episode
///    after the highest watched one (wrapping to the first unwatched if needed).
/// 3. Otherwise, Episode 1 of the latest regular season.
({int season, int? episode}) pickInitialEpisode({
  required List<EpisodeItem> allEpisodes,
  required WatchProgressItem? lastProgress,
  required Set<String> watchedEpisodes,
  required String showImdbId,
}) {
  if (allEpisodes.isEmpty) return (season: 1, episode: null);
  final seasons = {for (final e in allEpisodes) e.season}.toList()..sort();
  if (lastProgress != null &&
      lastProgress.positionSecs >= kMinResumeSecs &&
      lastProgress.season != null &&
      seasons.contains(lastProgress.season)) {
    return (season: lastProgress.season!, episode: lastProgress.episode);
  }

  final regular = allEpisodes.where((e) => e.season > 0).toList()
    ..sort((a, b) {
      final s = a.season.compareTo(b.season);
      return s != 0 ? s : a.episode.compareTo(b.episode);
    });
  if (regular.isNotEmpty) {
    var highestWatchedIdx = -1;
    for (var i = 0; i < regular.length; i++) {
      final e = regular[i];
      if (watchedEpisodes.contains(episodeWatchedKey(showImdbId, e.season, e.episode))) {
        highestWatchedIdx = i;
      }
    }
    if (highestWatchedIdx >= 0) {
      for (var i = highestWatchedIdx + 1; i < regular.length; i++) {
        final e = regular[i];
        if (!watchedEpisodes.contains(episodeWatchedKey(showImdbId, e.season, e.episode))) {
          return (season: e.season, episode: e.episode);
        }
      }
      for (final e in regular) {
        if (!watchedEpisodes.contains(episodeWatchedKey(showImdbId, e.season, e.episode))) {
          return (season: e.season, episode: e.episode);
        }
      }
      final last = regular.last;
      return (season: last.season, episode: last.episode);
    }
  }

  final fallbackSeason = seasons.where((s) => s > 0).lastOrNull ?? seasons.last;
  return (season: fallbackSeason, episode: null);
}

/// Cinema Noir Series Details, built from the same parts as Movie Details
/// (`details_common.dart`) so both read as one design:
/// - The same full-bleed hero (poster, gold genres, title, meta, synopsis,
///   actions); its Watch Now / Resume / Cast act on the selected episode
/// - Episodes: season chips, episode list and episode synopsis
/// - The same Available Sources section (quality chips + torrent list)
class DesktopShowDetailsScreen extends ConsumerStatefulWidget {
  const DesktopShowDetailsScreen({super.key, required this.show});

  final ShowItem show;

  @override
  ConsumerState<DesktopShowDetailsScreen> createState() => _DesktopShowDetailsScreenState();
}

class _DesktopShowDetailsScreenState extends ConsumerState<DesktopShowDetailsScreen> {
  int? _season;
  int? _episodeNum;
  SourceItem? _manualSelection;
  String? _qualityFilter;
  bool _filterTouched = false;

  @override
  void initState() {
    super.initState();
    // Local interest signal for the personal "For You" picks.
    recordTitleView(LibraryEntry.show(widget.show));
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) ref.invalidate(cachedTorrentHashesProvider);
    });
  }

  void _selectEpisode({int? season, int? episode}) => setState(() {
        if (season != null) _season = season;
        _episodeNum = episode;
        _manualSelection = null;
        _qualityFilter = null;
        _filterTouched = false;
      });

  @override
  Widget build(BuildContext context) {
    final show = widget.show;
    final detail = ref.watch(showDetailProvider(show.imdbId));
    final library = ref.watch(libraryProvider);
    final maxH = ref.watch(settingsProvider).defaultQualityHeight;
    final isFav = library.isFavorite(show.imdbId);
    final isWatched = library.isWatched(show.imdbId);
    final progress = ref.watch(continueWatchingProvider);
    final cwNotifier = ref.read(continueWatchingProvider.notifier);
    final d = detail.value;

    // Seasons / episodes: group once per build instead of re-filtering per season/row.
    final allEpisodes = d?.episodes ?? const <EpisodeItem>[];
    final episodesBySeason = <int, List<EpisodeItem>>{};
    for (final e in allEpisodes) {
      (episodesBySeason[e.season] ??= []).add(e);
    }
    final seasons = episodesBySeason.keys.toList()..sort();
    WatchProgressItem? lastProgress;
    final progressByEp = <(int, int), WatchProgressItem>{};
    for (final p in progress) {
      if (p.media.imdbId != show.imdbId || p.season == null || p.episode == null) continue;
      lastProgress ??= p;
      final hash = p.infoHash ?? (p.magnet != null ? extractInfoHash(p.magnet!) : null);
      if (hash != null && hash.isNotEmpty) {
        progressByEp.putIfAbsent((p.season!, p.episode!), () => p);
      }
    }
    final initial = pickInitialEpisode(
      allEpisodes: allEpisodes,
      lastProgress: lastProgress,
      watchedEpisodes: library.watchedEpisodes,
      showImdbId: show.imdbId,
    );
    final season = _season ?? initial.season;
    final episodes = List<EpisodeItem>.of(episodesBySeason[season] ?? const <EpisodeItem>[])
      ..sort((a, b) => a.episode.compareTo(b.episode));
    final wantedEp = _episodeNum ?? (_season == null ? initial.episode : null);
    final EpisodeItem? activeEp = episodes.isEmpty
        ? null
        : episodes.firstWhere((e) => e.episode == wantedEp, orElse: () => episodes.first);

    // Sources for the active episode (same rules as movies).
    final extraAsync = activeEp == null
        ? const AsyncData<List<SourceItem>>([])
        : ref.watch(
            episodeSourcesProvider(
              (imdbId: show.imdbId, season: activeEp.season, episode: activeEp.episode),
            ),
          );
    final allSources = activeEp == null
        ? const <SourceItem>[]
        : mergeAndSortSources(activeEp.sources, extraAsync.value ?? const []);
    final progressByHash = activeEp == null
        ? const <String, WatchProgressItem>{}
        : cwNotifier.byHashForScope(
            imdbId: show.imdbId,
            season: activeEp.season,
            episode: activeEp.episode,
          );
    final resumedSource = activeEp == null
        ? null
        : findResumedSource(
            allSources,
            cwNotifier.latestForScope(
              imdbId: show.imdbId,
              season: activeEp.season,
              episode: activeEp.episode,
            ),
          );
    final cachedHashes = ref.watch(cachedTorrentHashesProvider).value ?? const <String>{};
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
    final code = activeEp != null ? episodeCode(activeEp.season, activeEp.episode) : null;
    final snapshot = LibraryEntry.show(show).stored;

    List<PlayRequest> nextQueue() {
      if (activeEp == null) return const [];
      final idx = episodes.indexWhere((e) => e.episode == activeEp.episode);
      if (idx < 0 || idx + 1 >= episodes.length) return const [];
      final requests = <PlayRequest>[];
      // Built tail-first so each episode carries the rest of the season as its nextQueue.
      for (final ep in episodes.sublist(idx + 1).reversed) {
        final best = safePickBestSource(ep.sources, maxH);
        if (best == null) continue;
        requests.insert(
          0,
          PlayRequest(
            title: '${show.title} · ${episodeCode(ep.season, ep.episode)}',
            source: best,
            season: ep.season,
            episode: ep.episode,
            imdbId: show.imdbId,
            mediaSnapshot: snapshot,
            nextQueue: List.unmodifiable(requests),
            alternatives: ep.sources,
          ),
        );
      }
      return requests;
    }

    PlayRequest buildRequest(SourceItem src, {bool resume = true, CastDeviceItem? castDevice}) {
      final hash = extractInfoHash(src.magnet);
      return PlayRequest(
        title: '${show.title} · $code',
        source: src,
        season: activeEp!.season,
        episode: activeEp.episode,
        imdbId: show.imdbId,
        mediaSnapshot: snapshot,
        resumePositionSecs: resume && hash != null ? progressByHash[hash]?.positionSecs : null,
        fileIndex: src.fileIndex,
        initialCastDevice: castDevice,
        nextQueue: nextQueue(),
        alternatives: allSources,
      );
    }

    final loadingSources = activeEp != null && extraAsync.isLoading && allSources.isEmpty;
    final similarAsync = ref.watch(similarShowsProvider(show.imdbId));
    final similar = similarAsync.value ?? const <ShowItem>[];
    final showRail = similar.isNotEmpty || similarAsync.isLoading;
    final playLabel = d == null || loadingSources
        ? 'Finding streams…'
        : code == null
            ? 'Watch Now'
            : canResume
                ? 'Resume $code (${formatTimestamp(resumeSecs)})'
                : 'Play $code';

    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      body: Stack(
        fit: StackFit.expand,
        children: [
          CustomScrollView(
            slivers: [
              // 1. FULL-BLEED HERO STAGE (shared with Movie Details)
              SliverToBoxAdapter(
                child: DetailsHeroStage(
                  heroArt: show.fanart ?? show.poster,
                  poster: show.poster,
                  title: show.title,
                  fallbackIcon: Icons.tv_rounded,
                  eyebrow: d?.genres.take(3).map((g) => g.toUpperCase()).join('  ·  '),
                  meta: DetailsMetaLine(
                    items: [
                      if (show.year != null) DetailsMetaLine.text('${show.year}'),
                      if (seasons.where((s) => s > 0).isNotEmpty)
                        DetailsMetaLine.text(
                          '${seasons.where((s) => s > 0).length} '
                          '${seasons.where((s) => s > 0).length == 1 ? 'season' : 'seasons'}',
                        ),
                      if (d?.status != null && d!.status!.isNotEmpty) DetailsMetaLine.badge(d.status!),
                      if (d?.network != null && d!.network!.isNotEmpty) DetailsMetaLine.text(d.network!),
                      if (show.rating != null) DetailsMetaLine.rating(show.rating!),
                      if (show.imdbId.startsWith('tt')) DetailsMetaLine.imdbLink(show.imdbId),
                    ],
                  ),
                  synopsis: d?.synopsis ?? '',
                  credits: d != null && (d.creators.isNotEmpty || d.cast.isNotEmpty)
                      ? DetailsCreditsLine(
                          directorLabel: 'Creator',
                          directors: d.creators,
                          cast: d.cast,
                        )
                      : null,
                  actions: [
                    WatchNowSplitButton(
                      label: playLabel,
                      onPlay: selected == null || activeEp == null
                          ? null
                          : (externalPlayer) => context.push(
                                '/player',
                                extra: buildRequest(selected, castDevice: externalPlayer),
                              ),
                    ),
                    if (selected != null && canResume)
                      GhostActionButton(
                        icon: Icons.replay_rounded,
                        label: 'Start over',
                        onTap: () {
                          final ext = ref.read(selectedExternalPlayerProvider);
                          context.push(
                            '/player',
                            extra: buildRequest(selected, resume: false, castDevice: ext),
                          );
                        },
                      ),
                    if (selected != null && activeEp != null)
                      GhostActionButton(
                        icon: Icons.download_rounded,
                        label: 'Download',
                        onTap: () => unawaited(
                          queueTorrentDownload(
                            context,
                            ref,
                            source: selected,
                            fallbackTitle: '${show.title} · $code',
                            season: activeEp.season,
                            episode: activeEp.episode,
                          ),
                        ),
                      ),
                    if (selected != null && activeEp != null)
                      GhostActionButton(
                        icon: Icons.cast_rounded,
                        label: 'Cast',
                        onTap: () async {
                          final picked = await showCastPickerDialog(context);
                          if (picked != null && context.mounted) {
                            await context.push(
                              '/player',
                              extra: buildRequest(selected, castDevice: picked),
                            );
                          }
                        },
                      ),
                    GhostActionButton(
                      icon: isFav ? Icons.favorite_rounded : Icons.favorite_border_rounded,
                      iconColor: isFav ? PhoenixColors.favorite : null,
                      label: isFav ? 'In Favorites' : 'Add to Favorites',
                      onTap: () => ref
                          .read(libraryProvider.notifier)
                          .toggleFavorite(LibraryEntry.show(show)),
                    ),
                    GhostActionButton(
                      icon: isWatched ? Icons.check_rounded : Icons.visibility_outlined,
                      iconColor: isWatched ? PhoenixColors.accent : null,
                      label: isWatched ? 'Watched' : 'Mark watched',
                      onTap: () => ref
                          .read(libraryProvider.notifier)
                          .toggleWatched(LibraryEntry.show(show)),
                    ),
                  ],
                ),
              ),
              // 2. EPISODES (season chips + episode list + episode synopsis)
              SliverPadding(
                padding: const EdgeInsets.fromLTRB(36, 14, 36, 0),
                sliver: SliverToBoxAdapter(
                  child: detail.when(
                    loading: () => const _SectionPlaceholder(
                      child: SizedBox(
                        width: 20,
                        height: 20,
                        child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.accent),
                      ),
                    ),
                    error: (e, _) => _SectionPlaceholder(
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Text('$e', style: const TextStyle(color: PhoenixColors.textSecondary)),
                          const SizedBox(height: 12),
                          PhoenixGoldButton(
                            label: 'Retry',
                            onPressed: () => ref.invalidate(showDetailProvider(show.imdbId)),
                          ),
                        ],
                      ),
                    ),
                    data: (_) => seasons.isEmpty
                        ? const _SectionPlaceholder(
                            child: Text(
                              'No episodes yet',
                              style: TextStyle(color: PhoenixColors.textMuted, fontSize: 13),
                            ),
                          )
                        : _EpisodesSection(
                            seasons: seasons,
                            season: season,
                            episodes: episodes,
                            activeEpisode: activeEp,
                            isWatched: (ep) =>
                                library.isEpisodeWatched(show.imdbId, ep.season, ep.episode),
                            isSeasonFullyWatched: (s) {
                              final inSeason = episodesBySeason[s];
                              return inSeason != null &&
                                  inSeason.isNotEmpty &&
                                  inSeason.every(
                                    (e) => library.isEpisodeWatched(show.imdbId, e.season, e.episode),
                                  );
                            },
                            progressFor: (ep) => progressByEp[(ep.season, ep.episode)],
                            onSelectSeason: (s) => _selectEpisode(season: s),
                            onSelectEpisode: (ep) => _selectEpisode(episode: ep.episode),
                            onToggleEpisodeWatched: (ep) {
                              setState(() {
                                _season ??= season;
                                _episodeNum ??= activeEp?.episode;
                              });
                              ref
                                  .read(libraryProvider.notifier)
                                  .toggleEpisodeWatched(show.imdbId, ep.season, ep.episode);
                            },
                            onSetSeasonWatched: (watched) {
                              setState(() {
                                _season ??= season;
                                _episodeNum ??= activeEp?.episode;
                              });
                              ref.read(libraryProvider.notifier).setSeasonWatched(
                                    show.imdbId,
                                    season,
                                    [for (final e in episodes) e.episode],
                                    watched,
                                  );
                            },
                          ),
                  ),
                ),
              ),
              // 3. AVAILABLE SOURCES for the selected episode (shared with Movie Details)
              if (activeEp != null)
                SliverPadding(
                  padding: EdgeInsets.fromLTRB(36, 30, 36, showRail ? 0 : 52),
                  sliver: SliverToBoxAdapter(
                    child: SourcesSection(
                      allSources: allSources,
                      selection: selection,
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
                        context.push('/player', extra: buildRequest(s, castDevice: ext));
                      },
                      onDownload: (s) => unawaited(
                        queueTorrentDownload(
                          context,
                          ref,
                          source: s,
                          fallbackTitle: '${show.title} · $code',
                          season: activeEp.season,
                          episode: activeEp.episode,
                        ),
                      ),
                    ),
                  ),
                )
              else if (!showRail)
                const SliverToBoxAdapter(child: SizedBox(height: 48)),
              // 4. FULL-WIDTH "MORE LIKE THIS" RAIL (ranked in Rust; same as Movie Details)
              if (showRail)
                SliverPadding(
                  padding: const EdgeInsets.fromLTRB(36, 36, 36, 52),
                  sliver: SliverToBoxAdapter(
                    child: SimilarTitlesRail(
                      loading: similarAsync.isLoading && similar.isEmpty,
                      library: library,
                      titles: [
                        for (final item in similar)
                          SimilarRailTitle(
                            imdbId: item.imdbId,
                            title: item.title,
                            year: item.year,
                            poster: item.poster,
                            rating: item.rating,
                            onTap: () => context.pushReplacement('/show', extra: item),
                            onToggleFavorite: () => ref
                                .read(libraryProvider.notifier)
                                .toggleFavorite(LibraryEntry.show(item)),
                            onToggleWatched: () => ref
                                .read(libraryProvider.notifier)
                                .toggleWatched(LibraryEntry.show(item)),
                          ),
                      ],
                    ),
                  ),
                ),
            ],
          ),
          // Floating seamless top bar aligned at 36px left rail (same as Movie Details)
          Positioned(
            top: 0,
            left: 0,
            right: 0,
            child: DecoratedBox(
              decoration: const BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  colors: [Color(0xC2070709), Colors.transparent],
                ),
              ),
              child: DesktopDetailTopBar(onBack: () => context.pop()),
            ),
          ),
        ],
      ),
    );
  }
}

/// Card surface shared by the episode list and episode synopsis (matches the
/// torrent sources list).
BoxDecoration _cardDecoration() => BoxDecoration(
      color: PhoenixColors.bgElevated,
      borderRadius: BorderRadius.circular(11),
      border: Border.all(color: PhoenixColors.borderSubtle),
    );

class _SectionPlaceholder extends StatelessWidget {
  const _SectionPlaceholder({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Container(
      height: 120,
      alignment: Alignment.center,
      decoration: _cardDecoration(),
      child: child,
    );
  }
}

class _EpisodesSection extends StatelessWidget {
  const _EpisodesSection({
    required this.seasons,
    required this.season,
    required this.episodes,
    required this.activeEpisode,
    required this.isWatched,
    required this.isSeasonFullyWatched,
    required this.progressFor,
    required this.onSelectSeason,
    required this.onSelectEpisode,
    required this.onToggleEpisodeWatched,
    required this.onSetSeasonWatched,
  });

  final List<int> seasons;
  final int season;
  final List<EpisodeItem> episodes;
  final EpisodeItem? activeEpisode;
  final bool Function(EpisodeItem) isWatched;
  final bool Function(int season) isSeasonFullyWatched;
  final WatchProgressItem? Function(EpisodeItem) progressFor;
  final ValueChanged<int> onSelectSeason;
  final ValueChanged<EpisodeItem> onSelectEpisode;
  final ValueChanged<EpisodeItem> onToggleEpisodeWatched;
  final ValueChanged<bool> onSetSeasonWatched;

  static const double _panelHeight = 330;

  @override
  Widget build(BuildContext context) {
    final ep = activeEpisode;
    final epWatched = ep != null && isWatched(ep);
    final aired = formatAirDate(ep?.firstAired);
    final watchedCount = episodes.where(isWatched).length;
    final watchedFrac = episodes.isEmpty ? 0.0 : watchedCount / episodes.length;
    final allSeasonWatched = episodes.isNotEmpty && watchedCount == episodes.length;
    final eyebrow = watchedCount > 0
        ? 'EPISODES · ${episodes.length}  ·  $watchedCount WATCHED'
        : 'EPISODES · ${episodes.length}';
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        DetailsSectionHeader(
          eyebrow: eyebrow,
          title: season == 0 ? 'Specials' : 'Season $season',
          trailing: Wrap(
            spacing: 6,
            runSpacing: 6,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              if (episodes.isNotEmpty)
                FilterPill(
                  label: allSeasonWatched ? 'Season watched ✓' : 'Mark season watched',
                  active: allSeasonWatched,
                  activeColor: PhoenixColors.healthyGreen,
                  onTap: () => onSetSeasonWatched(!allSeasonWatched),
                ),
              if (seasons.length > 1)
                for (final s in seasons)
                  FilterPill(
                    label: s == 0 ? 'Specials' : 'Season $s',
                    active: s == season,
                    trailingIcon: isSeasonFullyWatched(s) ? Icons.check_circle_rounded : null,
                    trailingIconColor: PhoenixColors.healthyGreen,
                    onTap: () => onSelectSeason(s),
                  ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        SizedBox(
          height: _panelHeight,
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                flex: 5,
                child: Container(
                  decoration: _cardDecoration(),
                  child: ClipRRect(
                    borderRadius: BorderRadius.circular(10),
                    child: Column(
                      children: [
                        if (watchedCount > 0)
                          SizedBox(
                            height: 3,
                            child: LinearProgressIndicator(
                              value: watchedFrac,
                              backgroundColor: const Color(0x14FFFFFF),
                              color: PhoenixColors.healthyGreen,
                            ),
                          ),
                        Expanded(
                          child: ListView.separated(
                            itemCount: episodes.length,
                            separatorBuilder: (_, _) =>
                                const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            itemBuilder: (_, i) {
                              final e = episodes[i];
                              final p = progressFor(e);
                              return _EpisodeRow(
                                episode: e,
                                active: e.episode == ep?.episode,
                                watched: isWatched(e),
                                resumeSecs: p != null && p.positionSecs >= kMinResumeSecs ? p.positionSecs : null,
                                onTap: () => onSelectEpisode(e),
                                onToggleWatched: () => onToggleEpisodeWatched(e),
                              );
                            },
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 16),
              Expanded(
                flex: 7,
                child: Container(
                  padding: const EdgeInsets.fromLTRB(24, 22, 24, 22),
                  decoration: _cardDecoration(),
                  child: ep == null
                      ? const SizedBox.shrink()
                      : Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Row(
                              children: [
                                Expanded(
                                  child: Text(
                                    [
                                      episodeCode(ep.season, ep.episode),
                                      if (aired != null) 'AIRED ${aired.toUpperCase()}',
                                    ].join('  ·  '),
                                    style: detailsEyebrowStyle,
                                  ),
                                ),
                                _WatchedStatusPill(
                                  watched: epWatched,
                                  showUnwatchedLabel: true,
                                  onTap: () => onToggleEpisodeWatched(ep),
                                ),
                              ],
                            ),
                            const SizedBox(height: 7),
                            Text(
                              ep.title.isEmpty ? 'Episode ${ep.episode}' : ep.title,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                color: Colors.white,
                                fontSize: 24,
                                fontWeight: FontWeight.w700,
                                letterSpacing: -0.5,
                                height: 1.15,
                              ),
                            ),
                            const SizedBox(height: 12),
                            Expanded(
                              child: SingleChildScrollView(
                                child: Text(
                                  ep.overview.isEmpty
                                      ? 'No episode overview available.'
                                      : ep.overview,
                                  style: const TextStyle(
                                    color: Color(0xD6E2E5EC),
                                    fontSize: 13.5,
                                    height: 1.55,
                                  ),
                                ),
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
    );
  }
}

/// Interactive emerald "Watched" badge used both on watched episode rows and
/// in the selected episode synopsis header.
class _WatchedStatusPill extends StatefulWidget {
  const _WatchedStatusPill({
    required this.watched,
    required this.onTap,
    this.showUnwatchedLabel = false,
    this.parentHovered = false,
  });

  final bool watched;
  final VoidCallback onTap;
  final bool showUnwatchedLabel;
  final bool parentHovered;

  @override
  State<_WatchedStatusPill> createState() => _WatchedStatusPillState();
}

class _WatchedStatusPillState extends State<_WatchedStatusPill> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final watched = widget.watched;
    final showPill = watched || widget.showUnwatchedLabel;
    return Tooltip(
      message: watched ? 'Mark episode unwatched' : 'Mark episode watched',
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 120),
            height: 24,
            padding: EdgeInsets.symmetric(horizontal: showPill ? 8.5 : 5),
            decoration: BoxDecoration(
              color: watched
                  ? (_hovered ? const Color(0x3D34C759) : const Color(0x2834C759))
                  : showPill
                      ? (_hovered ? const Color(0x1EFFFFFF) : const Color(0x10FFFFFF))
                      : (_hovered ? const Color(0x18FFFFFF) : Colors.transparent),
              borderRadius: BorderRadius.circular(12),
              border: Border.all(
                color: watched
                    ? (_hovered ? PhoenixColors.healthyGreen : const Color(0x8834C759))
                    : showPill
                        ? (_hovered ? PhoenixColors.borderStrong : PhoenixColors.borderSubtle)
                        : Colors.transparent,
              ),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  watched ? Icons.check_rounded : Icons.visibility_outlined,
                  size: 13.5,
                  color: watched
                      ? const Color(0xFF4ADE80)
                      : (_hovered || widget.parentHovered
                          ? PhoenixColors.textSecondary
                          : PhoenixColors.textDim),
                ),
                if (showPill) ...[
                  const SizedBox(width: 4),
                  Text(
                    watched ? 'Watched' : 'Mark watched',
                    style: TextStyle(
                      color: watched
                          ? const Color(0xFF4ADE80)
                          : (_hovered ? PhoenixColors.textPrimary : PhoenixColors.textSecondary),
                      fontSize: 11,
                      fontWeight: watched ? FontWeight.w700 : FontWeight.w500,
                      letterSpacing: watched ? 0.15 : 0,
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Episode row styled like a torrent row: 48px, phoenix-red left border when
/// selected, dramatic emerald wash + left bar + dimmed strikethrough title +
/// "Watched" pill when seen, and amber/red resume badge when partially watched.
class _EpisodeRow extends StatefulWidget {
  const _EpisodeRow({
    required this.episode,
    required this.active,
    required this.watched,
    required this.resumeSecs,
    required this.onTap,
    required this.onToggleWatched,
  });

  final EpisodeItem episode;
  final bool active;
  final bool watched;
  final int? resumeSecs;
  final VoidCallback onTap;
  final VoidCallback onToggleWatched;

  @override
  State<_EpisodeRow> createState() => _EpisodeRowState();
}

class _EpisodeRowState extends State<_EpisodeRow> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final e = widget.episode;
    final aired = formatAirDate(e.firstAired);
    final watched = widget.watched;
    final active = widget.active;

    final Color bgColor;
    if (active && watched) {
      bgColor = const Color(0xFF131D19);
    } else if (active) {
      bgColor = const Color(0xFF171922);
    } else if (watched) {
      bgColor = _hovered ? const Color(0x2234C759) : const Color(0x1334C759);
    } else if (_hovered) {
      bgColor = const Color(0xFF12141B);
    } else {
      bgColor = Colors.transparent;
    }

    final Border? leftBorder = active
        ? const Border(left: BorderSide(color: PhoenixColors.accent, width: 3))
        : watched
            ? const Border(left: BorderSide(color: Color(0xCC34C759), width: 3))
            : null;

    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 120),
          height: 48,
          padding: const EdgeInsets.symmetric(horizontal: 14),
          decoration: BoxDecoration(color: bgColor, border: leftBorder),
          child: Row(
            children: [
              SizedBox(
                width: 26,
                child: Text(
                  e.episode.toString().padLeft(2, '0'),
                  style: TextStyle(
                    color: active
                        ? PhoenixColors.accent
                        : watched
                            ? const Color(0xB84ADE80)
                            : PhoenixColors.textDim,
                    fontSize: 12,
                    fontWeight: FontWeight.w700,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  e.title.isEmpty ? 'Episode ${e.episode}' : e.title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: active
                        ? (watched ? const Color(0xFFD2E5D8) : Colors.white)
                        : watched
                            ? const Color(0x99A1A6B2)
                            : PhoenixColors.textPrimary,
                    fontSize: 13,
                    fontWeight: active ? FontWeight.w600 : FontWeight.w400,
                    decoration: watched ? TextDecoration.lineThrough : null,
                    decorationColor: const Color(0x884ADE80),
                    decorationThickness: 1.4,
                  ),
                ),
              ),
              if (widget.resumeSecs != null) ...[
                const SizedBox(width: 8),
                Container(
                  padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
                  decoration: BoxDecoration(
                    color: const Color(0x24EF4A3C),
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(color: const Color(0x55EF4A3C)),
                  ),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const Icon(Icons.history_rounded, size: 11, color: PhoenixColors.accent),
                      const SizedBox(width: 3),
                      Text(
                        formatTimestamp(widget.resumeSecs!),
                        style: const TextStyle(
                          color: PhoenixColors.accent,
                          fontSize: 10.5,
                          fontWeight: FontWeight.w600,
                          fontFeatures: [FontFeature.tabularFigures()],
                        ),
                      ),
                    ],
                  ),
                ),
              ],
              if (aired != null) ...[
                const SizedBox(width: 10),
                Text(
                  aired,
                  style: TextStyle(
                    color: watched ? PhoenixColors.textDim : PhoenixColors.textMuted,
                    fontSize: 11.5,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
              ],
              const SizedBox(width: 10),
              _WatchedStatusPill(
                watched: watched,
                parentHovered: _hovered,
                onTap: widget.onToggleWatched,
              ),
            ],
          ),
        ),
      ),
    );
  }
}
