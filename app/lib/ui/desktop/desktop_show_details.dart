import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart' show DateFormat;
import 'package:material_ui/material_ui.dart';

import '../../app/stray_clicks.dart';
import '../../app/top_route.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/details/presentation/show_details_screen.dart' show showDetailProvider;
import '../../features/player/presentation/player_screen.dart';
import '../../src/rust/api/types.dart';
import '../theme/phoenix_beside_or_below.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_controls.dart';
import '../theme/phoenix_theme.dart';
import 'details_common.dart';
import 'watch_now_split_button.dart';
import 'window_chrome.dart';
import '../../l10n/l10n.dart';
import '../../features/player/application/storage_space.dart';
import '../../features/diagnostics/presentation/phoenix_error_text.dart';

/// `S03E01` code for an episode.
String episodeCode(int season, int episode) =>
    'S${season.toString().padLeft(2, '0')}E${episode.toString().padLeft(2, '0')}';

/// `Sep 2, 2022` (in the active UI language) for a Unix-seconds air date, or null.
String? formatAirDate(int? unixSecs) {
  if (unixSecs == null || unixSecs <= 0) return null;
  final d = DateTime.fromMillisecondsSinceEpoch(unixSecs * 1000, isUtc: true);
  return DateFormat.yMMMd(currentL10n.localeName).format(d);
}

/// Air date (unix secs) of the earliest regular episode not out yet, or `null`
/// when none is listed. Like Home "New episodes", an episode is out a day after
/// its air date (dates have no time zone), so one airing today still counts.
int? nextEpisodeAirDate(List<EpisodeItem> episodes, int nowSecs) {
  const outDelay = 86400;
  int? next;
  for (final e in episodes) {
    final t = e.firstAired;
    if (e.season > 0 && t != null && t + outDelay > nowSecs && (next == null || t < next)) next = t;
  }
  return next;
}

/// Picks the initial season & episode when opening a show:
/// 1. Active in-progress resume episode (`>= kMinResumeSecs`), if it still exists.
/// 2. If any episode of this show is marked watched, the next unwatched aired
///    episode after the highest watched one (wrapping to the first unwatched if
///    needed); caught up, the latest aired one. Episodes that haven't aired yet
///    have no sources, so they are never picked here.
/// 3. Otherwise, the first regular episode (S01E01; specials are skipped).
/// 4. With only specials, the last special season.
///
/// A [requested] episode (opened from Home "New episodes") comes before all of
/// these when the show lists it and it isn't watched yet (back from playing it
/// to the end, the page moves on as usual).
({int season, int? episode}) pickInitialEpisode({
  required List<EpisodeItem> allEpisodes,
  required WatchProgressItem? lastProgress,
  required Set<String> watchedEpisodes,
  required String showImdbId,
  int? nowUnixSecs,
  ({int season, int episode})? requested,
}) {
  if (allEpisodes.isEmpty) return (season: 1, episode: null);
  if (requested != null &&
      !watchedEpisodes.contains(episodeWatchedKey(showImdbId, requested.season, requested.episode)) &&
      allEpisodes.any((e) => e.season == requested.season && e.episode == requested.episode)) {
    return (season: requested.season, episode: requested.episode);
  }
  final now = nowUnixSecs ?? DateTime.now().millisecondsSinceEpoch ~/ 1000;
  bool aired(EpisodeItem e) => e.firstAired == null || e.firstAired! <= now;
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
      bool unwatched(EpisodeItem e) =>
          aired(e) && !watchedEpisodes.contains(episodeWatchedKey(showImdbId, e.season, e.episode));
      for (var i = highestWatchedIdx + 1; i < regular.length; i++) {
        final e = regular[i];
        if (unwatched(e)) return (season: e.season, episode: e.episode);
      }
      for (final e in regular) {
        if (unwatched(e)) return (season: e.season, episode: e.episode);
      }
      final last = regular.lastWhere(aired, orElse: () => regular[highestWatchedIdx]);
      return (season: last.season, episode: last.episode);
    }
    // Nothing watched yet: start at the beginning (S01E01), like any streaming
    // app, instead of dropping the viewer into the newest season.
    final first = regular.first;
    return (season: first.season, episode: first.episode);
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
  const DesktopShowDetailsScreen({super.key, required this.show, this.requested});

  final ShowItem show;

  /// Episode to open first (Home "New episodes"), when the show lists it.
  final ({int season, int episode})? requested;

  @override
  ConsumerState<DesktopShowDetailsScreen> createState() => _DesktopShowDetailsScreenState();
}

class _DesktopShowDetailsScreenState extends ConsumerState<DesktopShowDetailsScreen> {
  int? _season;
  int? _episodeNum;
  SourceItem? _manualSelection;
  String? _qualityFilter;
  bool _filterTouched = false;

  /// Set by double-clicking an episode: play this exact episode once its sources are in.
  ({int season, int episode})? _playTarget;

  /// Incremented on every episode or season change so a scheduled post-frame
  /// play callback cannot fire for a superseded selection.
  int _selectionGen = 0;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) ref.invalidate(cachedTorrentHashesProvider);
    });
  }

  void _selectEpisode({int? season, int? episode}) => setState(() {
        _selectionGen++;
        _playTarget = null;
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
    final maxH = ref.watch(settingsProvider.select((s) => s.defaultQualityHeight));
    final isFav = library.isFavorite(show.imdbId);
    final isWatched = library.isWatched(show.imdbId);
    final hidden = ref.watch(recommendationFeedbackProvider).contains(show.imdbId);
    final newEpisodesHidden = ref.watch(newEpisodesHiddenProvider).contains(show.imdbId);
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
    final nextAirSecs = nextEpisodeAirDate(allEpisodes, DateTime.now().millisecondsSinceEpoch ~/ 1000);
    final nextAir = nextAirSecs == null ? null : formatAirDate(nextAirSecs);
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
      requested: widget.requested,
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
        ? const AsyncData(emptySourceResults)
        : ref.watch(
            episodeSourcesProvider(
              (imdbId: show.imdbId, season: activeEp.season, episode: activeEp.episode),
            ),
          );
    final allSources = activeEp == null
        ? const <SourceItem>[]
        : mergeAndSortSources(activeEp.sources, extraAsync.value?.sources ?? const []);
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
    fits: ref.watch(sourceFitsProvider),
    );
    final selected = selection.selected;
    final selectedHash = selected != null ? extractInfoHash(selected.magnet) : null;
    final resumeSecs = selectedHash != null ? progressByHash[selectedHash]?.positionSecs : null;
    final canResume = resumeSecs != null && resumeSecs >= kMinResumeSecs;
    final code = activeEp != null ? episodeCode(activeEp.season, activeEp.episode) : null;
    final snapshot = LibraryEntry.show(show).stored;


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
        alternatives: allSources,
      );
    }

    final loadingSources = activeEp != null && extraAsync.isLoading && allSources.isEmpty;

    void playSelected() {
      if (selected == null || activeEp == null) return;
      final ext = ref.read(selectedExternalPlayerProvider);
      openPlayer(GoRouter.of(context), buildRequest(selected, castDevice: ext));
    }

    // Double-clicked episode: start it once its sources have loaded (or give
    // up quietly if none were found; the sources section says why). Not when
    // the user went on to another page or opened a window (the search) over this
    // one: it would start over that, or when they come back.
    if (!TickerMode.valuesOf(context).enabled || !(ModalRoute.isCurrentOf(context) ?? true)) {
      _playTarget = null;
    }
    final target = _playTarget;
    if (target != null &&
        activeEp != null &&
        activeEp.season == target.season &&
        activeEp.episode == target.episode &&
        !extraAsync.isLoading) {
      _playTarget = null;
      if (selected != null) {
        final gen = _selectionGen;
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (!mounted || gen != _selectionGen) return;
          if (!TickerMode.valuesOf(context).enabled || !(ModalRoute.isCurrentOf(context) ?? true)) {
            return;
          }
          playSelected();
        });
      }
    }
    final similarAsync = ref.watch(similarShowsProvider(show.imdbId));
    final similar = similarAsync.value ?? const <ShowItem>[];
    final showRail = similar.isNotEmpty || similarAsync.isLoading;
    final l = context.l10n;
    final playLabel = (d == null && !detail.hasError) || loadingSources
        ? l.findingStreams
        : code == null
            ? l.watchNow
            : canResume
                ? l.resumeEpisodeAt(code, formatTimestamp(resumeSecs))
                : l.playEpisode(code);

    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      // The show's own art, blurred, under the whole page (the hero fades into it).
      body: PhoenixWallpaper(
        imageUrl: show.fanart ?? show.poster,
        child: Stack(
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
                  eyebrow: d?.genres.take(3).map((g) => genreLabel(l, g).toUpperCase()).join('  ·  '),
                  meta: DetailsMetaLine(
                    items: [
                      if (show.year != null) DetailsMetaLine.text('${show.year}'),
                      if (seasons.where((s) => s > 0).isNotEmpty)
                        DetailsMetaLine.text(l.seasonCount(seasons.where((s) => s > 0).length)),
                      if (d?.status != null && d!.status!.isNotEmpty)
                        DetailsMetaLine.badge(showStatusLabel(l, d.status!)),
                      if (d?.network != null && d!.network!.isNotEmpty) DetailsMetaLine.text(d.network!),
                      if (nextAir != null) DetailsMetaLine.text(l.showNextEpisode(nextAir)),
                      if (show.rating != null) DetailsMetaLine.rating(show.rating!),
                      if (show.imdbId.startsWith('tt')) DetailsMetaLine.imdbLink(show.imdbId),
                    ],
                  ),
                  synopsis: d?.synopsis ?? '',
                  credits: d != null && (d.creators.isNotEmpty || d.cast.isNotEmpty)
                      ? DetailsCreditsLine(
                          directorLabel: l.creator,
                          directors: d.creators,
                          cast: d.cast,
                        )
                      : null,
                  actions: [
                    WatchNowSplitButton(
                      label: playLabel,
                      onPlay: selected == null || activeEp == null
                          ? null
                          : (externalPlayer) => openPlayer(
                                GoRouter.of(context),
                                buildRequest(selected, castDevice: externalPlayer),
                              ),
                    ),
                    if (selected != null && canResume)
                      PhoenixGlassButton(
                        icon: Icons.replay_rounded,
                        label: l.startOver,
                        onTap: () {
                          final ext = ref.read(selectedExternalPlayerProvider);
                          openPlayer(
                            GoRouter.of(context),
                            buildRequest(selected, resume: false, castDevice: ext),
                          );
                        },
                      ),
                    if (selected != null && activeEp != null)
                      PhoenixGlassButton(
                        icon: Icons.download_rounded,
                        label: l.download,
                        onTap: () => unawaited(
                          queueTorrentDownload(
                            context,
                            source: selected,
                            fallbackTitle: '${show.title} · $code',
                            season: activeEp.season,
                            episode: activeEp.episode,
                          ),
                        ),
                      ),
                    ClickTarget(
                      ('details-action', 'favorite'),
                      child: PhoenixGlassButton(
                        icon: isFav ? Icons.favorite_rounded : Icons.favorite_border_rounded,
                        iconColor: isFav ? PhoenixColors.favorite : null,
                        label: isFav ? l.inFavorites : l.addToFavorites,
                        onTap: () => ref
                            .read(libraryProvider.notifier)
                            .toggleFavorite(LibraryEntry.show(show)),
                      ),
                    ),
                    ClickTarget(
                      ('details-action', 'watched'),
                      child: PhoenixGlassButton(
                        icon: isWatched ? Icons.check_rounded : Icons.visibility_outlined,
                        iconColor: isWatched ? PhoenixColors.accent : null,
                        label: isWatched ? l.watched : l.markWatched,
                        onTap: () => ref
                            .read(libraryProvider.notifier)
                            .toggleWatched(LibraryEntry.show(show)),
                      ),
                    ),
                    ClickTarget(
                      ('details-action', 'not-interested'),
                      child: PhoenixGlassButton(
                        icon: hidden ? Icons.undo_rounded : Icons.thumb_down_outlined,
                        label: hidden ? context.l10n.showInRecommendations : context.l10n.notInterested,
                        onTap: () => unawaited(
                          ref.read(recommendationFeedbackProvider.notifier).toggle(show.imdbId),
                        ),
                      ),
                    ),
                    ClickTarget(
                      ('details-action', 'new-episodes'),
                      child: PhoenixGlassButton(
                        icon: newEpisodesHidden
                            ? Icons.notifications_active_outlined
                            : Icons.notifications_off_outlined,
                        label: newEpisodesHidden ? l.showNewEpisodes : l.hideNewEpisodes,
                        onTap: () => unawaited(
                          ref.read(newEpisodesHiddenProvider.notifier).toggle(show.imdbId),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              // 2. EPISODES (season chips + episode list + episode synopsis)
              SliverPadding(
                padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 14, PhoenixMetrics.pageGutter, 0),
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
                          PhoenixErrorText.error(e, source: 'show', center: true),
                          const SizedBox(height: 12),
                          PhoenixGoldButton(
                            label: l.retry,
                            onPressed: () => ref.invalidate(showDetailProvider(show.imdbId)),
                          ),
                        ],
                      ),
                    ),
                    data: (_) => seasons.isEmpty
                        ? _SectionPlaceholder(
                            child: Text(
                              l.noEpisodesYet,
                              style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.body),
                            ),
                          )
                        : _EpisodesSection(
                            showImdbId: show.imdbId,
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
                            onPlayEpisode: (ep) {
                              if (ep.season != activeEp?.season || ep.episode != activeEp?.episode) {
                                _selectEpisode(season: ep.season, episode: ep.episode);
                              }
                              setState(() => _playTarget = (season: ep.season, episode: ep.episode));
                            },
                            fallbackArt: show.fanart ?? show.poster,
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
                  padding: EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 30, PhoenixMetrics.pageGutter, showRail ? 0 : 52),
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
                  padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 36, PhoenixMetrics.pageGutter, 52),
                  sliver: SliverToBoxAdapter(
                    child: SimilarTitlesRail(
                      loading: similarAsync.isLoading && similar.isEmpty,
                      library: library,
                      titles: [
                        for (final item in similar)
                          SimilarRailTitle(
                            imdbId: item.imdbId,
                            isMovie: false,
                            title: item.title,
                            year: item.year,
                            poster: item.poster,
                            rating: item.rating,
                            onTap: () => context.push('/show', extra: item),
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

/// Card surface shared by the episode list and episode synopsis (matches the
/// torrent sources list).
BoxDecoration _cardDecoration() => phoenixPanelDecoration();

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
    required this.showImdbId,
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
    required this.onPlayEpisode,
    this.fallbackArt,
  });

  final String showImdbId;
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

  /// Double-click on an episode row: select it and play it.
  final ValueChanged<EpisodeItem> onPlayEpisode;

  /// Image shown when the episode has no still (the show's backdrop/poster).
  final String? fallbackArt;


  @override
  Widget build(BuildContext context) {
    final ep = activeEpisode;
    final epWatched = ep != null && isWatched(ep);
    final aired = formatAirDate(ep?.firstAired);
    final watchedCount = episodes.where(isWatched).length;
    final watchedFrac = episodes.isEmpty ? 0.0 : watchedCount / episodes.length;
    final allSeasonWatched = episodes.isNotEmpty && watchedCount == episodes.length;
    final l = context.l10n;
    final eyebrow = (watchedCount > 0
            ? l.episodesEyebrowWatched(episodes.length, watchedCount)
            : l.episodesEyebrow(episodes.length))
        .toUpperCase();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        DetailsSectionHeader(
          eyebrow: eyebrow,
          title: season == 0 ? l.specials : l.seasonNumber(season),
          // An action, not a tab: sits by the season title, away from the season chips.
          titleAction: episodes.isEmpty
              ? null
              : _SeasonWatchedAction(
                  watched: allSeasonWatched,
                  onTap: () => onSetSeasonWatched(!allSeasonWatched),
                ),
          trailing: Wrap(
            spacing: 6,
            runSpacing: 6,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              if (seasons.length > 1)
                for (final s in seasons)
                  FilterPill(
                    label: s == 0 ? l.specials : l.seasonNumber(s),
                    active: s == season,
                    trailingIcon: isSeasonFullyWatched(s) ? Icons.check_circle_rounded : null,
                    trailingIconColor: PhoenixColors.healthyGreen,
                    onTap: () => onSelectSeason(s),
                  ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        // No fixed height or inner scroll: a capped episode list inside the
        // scrolling page grabbed the mouse wheel whenever it passed under the
        // pointer. The list takes its full height; the synopsis panel sizes to
        // its content and sits at the top.
        Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Expanded(
              flex: 5,
              child: Container(
                decoration: _cardDecoration(),
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(PhoenixRadius.lg),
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
                      for (var i = 0; i < episodes.length; i++) ...[
                        if (i > 0) const Divider(height: 1, color: PhoenixColors.borderSubtle),
                        Builder(builder: (_) {
                          final e = episodes[i];
                          final p = progressFor(e);
                          return _EpisodeRow(
                            showImdbId: showImdbId,
                            episode: e,
                            active: e.episode == ep?.episode,
                            watched: isWatched(e),
                            resumeSecs: p != null && p.positionSecs >= kMinResumeSecs ? p.positionSecs : null,
                            onTap: () => onSelectEpisode(e),
                            onDoubleTap: () => onPlayEpisode(e),
                            onToggleWatched: () => onToggleEpisodeWatched(e),
                          );
                        }),
                      ],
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
                    : _EpisodePanelLayout(
                        image: _EpisodeStill(url: ep.thumbnail ?? fallbackArt),
                        details: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          PhoenixBesideOrBelow(
                            lines: null,
                            name: Text(
                              [
                                episodeCode(ep.season, ep.episode),
                                if (aired != null) l.airedOn(aired).toUpperCase(),
                              ].join('  ·  '),
                              style: detailsEyebrowStyle,
                            ),
                            actions: _WatchedStatusPill(
                              watched: epWatched,
                              showUnwatchedLabel: true,
                              onTap: () => onToggleEpisodeWatched(ep),
                            ),
                          ),
                          const SizedBox(height: 7),
                          Text(
                            ep.title.isEmpty ? l.episodeNumber(ep.episode) : ep.title,
                            maxLines: 2,
                            overflow: TextOverflow.ellipsis,
                            style: const TextStyle(
                              color: Colors.white,
                              fontSize: PhoenixType.heading,
                              fontWeight: FontWeight.w700,
                              letterSpacing: -0.5,
                              height: 1.15,
                            ),
                          ),
                          const SizedBox(height: 12),
                          Text(
                            ep.overview.isEmpty ? l.noEpisodeOverview : ep.overview,
                            style: const TextStyle(
                              color: Color(0xD6E2E5EC),
                              fontSize: PhoenixType.body,
                              height: 1.55,
                            ),
                          ),
                        ],
                      ),
                      ),
              ),
            ),
          ],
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
    this.tvFocusable = true,
  });

  final bool watched;
  final VoidCallback onTap;
  final bool showUnwatchedLabel;
  final bool parentHovered;

  /// False inside an episode row: the remote stops on the row, not on the
  /// small pill within it (the episode panel has its own pill).
  final bool tvFocusable;

  @override
  State<_WatchedStatusPill> createState() => _WatchedStatusPillState();
}

class _WatchedStatusPillState extends State<_WatchedStatusPill> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final pill = _buildPill(context);
    if (!widget.tvFocusable) return pill;
    return TvFocusable(
      onActivate: widget.onTap,
      radius: PhoenixRadius.lg,
      onFocusChange: (f) => setState(() => _hovered = f),
      child: pill,
    );
  }

  Widget _buildPill(BuildContext context) {
    final watched = widget.watched;
    final showPill = watched || widget.showUnwatchedLabel;
    return Tooltip(
      message: watched ? context.l10n.markEpisodeUnwatched : context.l10n.markEpisodeWatched,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 120),
            constraints: const BoxConstraints(minHeight: 24),
            padding: EdgeInsets.symmetric(horizontal: showPill ? 8.5 : 5, vertical: 2),
            decoration: BoxDecoration(
              color: watched
                  ? (_hovered ? const Color(0x3D34C759) : const Color(0x2834C759))
                  : showPill
                      ? (_hovered ? const Color(0x1EFFFFFF) : PhoenixColors.surfaceControl)
                      : (_hovered ? const Color(0x18FFFFFF) : Colors.transparent),
              borderRadius: BorderRadius.circular(PhoenixRadius.lg),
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
                      ? PhoenixColors.healthyGreen
                      : (_hovered || widget.parentHovered
                          ? PhoenixColors.textSecondary
                          : PhoenixColors.textDim),
                ),
                if (showPill) ...[
                  const SizedBox(width: 4),
                  Flexible(
                    child: Text(
                      watched ? context.l10n.watched : context.l10n.markWatched,
                      style: TextStyle(
                        color: watched
                            ? PhoenixColors.healthyGreen
                            : (_hovered ? PhoenixColors.textPrimary : PhoenixColors.textSecondary),
                        fontSize: PhoenixType.caption,
                        fontWeight: watched ? FontWeight.w700 : FontWeight.w500,
                        letterSpacing: watched ? 0.15 : 0,
                      ),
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
    required this.showImdbId,
    required this.episode,
    required this.active,
    required this.watched,
    required this.resumeSecs,
    required this.onTap,
    required this.onDoubleTap,
    required this.onToggleWatched,
  });

  final String showImdbId;
  final EpisodeItem episode;
  final bool active;
  final bool watched;
  final int? resumeSecs;
  final VoidCallback onTap;
  final VoidCallback onDoubleTap;
  final VoidCallback onToggleWatched;

  @override
  State<_EpisodeRow> createState() => _EpisodeRowState();
}

class _EpisodeRowState extends State<_EpisodeRow> {
  bool _hovered = false;
  final _clicks = DoubleClicks();

  void _handleTap() {
    if (_clicks.isSecondOn((
      'episode',
      widget.showImdbId,
      widget.episode.season,
      widget.episode.episode,
    ))) {
      widget.onDoubleTap();
    } else {
      widget.onTap();
    }
  }

  @override
  Widget build(BuildContext context) {
    final e = widget.episode;
    final aired = formatAirDate(e.firstAired);
    final watched = widget.watched;
    final active = widget.active;

    final Color bgColor;
    if (active && watched) {
      bgColor = const Color(0x2634C759);
    } else if (active) {
      bgColor = const Color(0x1FEF4A3C);
    } else if (watched) {
      bgColor = _hovered ? const Color(0x2234C759) : const Color(0x1334C759);
    } else if (_hovered) {
      bgColor = const Color(0x0DFFFFFF);
    } else {
      bgColor = Colors.transparent;
    }

    final Border? leftBorder = active
        ? const Border(left: BorderSide(color: PhoenixColors.accent, width: 3))
        : watched
            ? const Border(left: BorderSide(color: Color(0xCC34C759), width: 3))
            : null;

    // TV remote: OK selects the episode (its streams load), OK again plays it.
    return TvFocusable(
      onActivate: active ? widget.onDoubleTap : widget.onTap,
      radius: PhoenixRadius.xs,
      onFocusChange: (f) => setState(() => _hovered = f),
      child: _buildRow(context, e, aired, watched, active, bgColor, leftBorder),
    );
  }

  Widget _buildRow(
    BuildContext context,
    EpisodeItem e,
    String? aired,
    bool watched,
    bool active,
    Color bgColor,
    Border? leftBorder,
  ) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: _handleTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 120),
          constraints: const BoxConstraints(minHeight: 48),
          alignment: Alignment.center,
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 4),
          decoration: BoxDecoration(color: bgColor, border: leftBorder),
          // Large text puts date and mark under the title.
          child: PhoenixBesideOrBelow(
            nameWidth: 34 + MediaQuery.textScalerOf(context).scale(64),
            gap: 10,
            belowAtEnd: true,
            name: Row(
              children: [
                SizedBox(
                  width: 26,
                  // Four digits or large text: smaller rather than on two lines.
                  child: FittedBox(
                    fit: BoxFit.scaleDown,
                    alignment: Alignment.centerLeft,
                    child: Text(
                      e.episode.toString().padLeft(2, '0'),
                      style: TextStyle(
                        color: active
                            ? PhoenixColors.accent
                            : watched
                            ? const Color(0xB834C759)
                            : PhoenixColors.textDim,
                        fontSize: PhoenixType.small,
                        fontWeight: FontWeight.w700,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    e.title.isEmpty ? context.l10n.episodeNumber(e.episode) : e.title,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: active
                          ? (watched ? const Color(0xFFD2E5D8) : Colors.white)
                          : watched
                          ? const Color(0x99A1A6B2)
                          : PhoenixColors.textPrimary,
                      fontSize: PhoenixType.body,
                      fontWeight: active ? FontWeight.w600 : FontWeight.w400,
                      decoration: watched ? TextDecoration.lineThrough : null,
                      decorationColor: const Color(0x8834C759),
                      decorationThickness: 1.4,
                    ),
                  ),
                ),
              ],
            ),
            actions: Wrap(
              alignment: WrapAlignment.end,
              crossAxisAlignment: WrapCrossAlignment.center,
              spacing: 10,
              runSpacing: 4,
              children: [
                if (widget.resumeSecs != null)
                  Container(
                    padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
                    decoration: BoxDecoration(
                      color: PhoenixColors.accentTint,
                      borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                      border: Border.all(color: PhoenixColors.accentDisabled),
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
                            fontSize: PhoenixType.micro,
                            fontWeight: FontWeight.w600,
                            fontFeatures: [FontFeature.tabularFigures()],
                          ),
                        ),
                      ],
                    ),
                  ),
                if (aired != null)
                  Text(
                    aired,
                    style: TextStyle(
                      color: watched ? PhoenixColors.textDim : PhoenixColors.textMuted,
                      fontSize: PhoenixType.caption,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
                _WatchedStatusPill(
                  watched: watched,
                  parentHovered: _hovered,
                  tvFocusable: false,
                  onTap: widget.onToggleWatched,
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Episode panel: still on the left, details on the right; stacks the still
/// on top when the panel is narrow.
class _EpisodePanelLayout extends StatelessWidget {
  const _EpisodePanelLayout({required this.image, required this.details});

  final Widget image;
  final Widget details;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, c) {
        if (c.maxWidth < 560) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [image, const SizedBox(height: 16), details],
          );
        }
        final imageWidth = (c.maxWidth * 0.4).clamp(240.0, 360.0);
        return Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            SizedBox(width: imageWidth, child: image),
            const SizedBox(width: 22),
            Expanded(child: details),
          ],
        );
      },
    );
  }
}

/// 16:9 episode still (or the show art when the episode has none).
class _EpisodeStill extends StatelessWidget {
  const _EpisodeStill({required this.url});

  final String? url;

  @override
  Widget build(BuildContext context) {
    final dpr = MediaQuery.devicePixelRatioOf(context);
    final placeholder = Container(
      color: PhoenixColors.bgSurface,
      alignment: Alignment.center,
      child: const Icon(Icons.tv_rounded, size: 28, color: PhoenixColors.textDim),
    );
    final u = url;
    return AspectRatio(
      aspectRatio: 16 / 9,
      child: ClipRRect(
        borderRadius: BorderRadius.circular(PhoenixRadius.md),
        child: u == null
            ? placeholder
            : PhoenixNetworkImage(
                imageUrl: u,
                memCacheWidth: (360 * dpr).round(),
                errorWidget: (_, _, _) => placeholder,
              ),
      ),
    );
  }
}

/// "Mark season watched" as a quiet text action next to the season title.
class _SeasonWatchedAction extends StatefulWidget {
  const _SeasonWatchedAction({required this.watched, required this.onTap});

  final bool watched;
  final VoidCallback onTap;

  @override
  State<_SeasonWatchedAction> createState() => _SeasonWatchedActionState();
}

class _SeasonWatchedActionState extends State<_SeasonWatchedAction> {
  bool _hover = false;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final color = widget.watched
        ? PhoenixColors.healthyGreen
        : _hover
            ? PhoenixColors.textPrimary
            : PhoenixColors.textMuted;
    return TvFocusable(
      onActivate: widget.onTap,
      radius: PhoenixRadius.xs,
      onFocusChange: (f) => setState(() => _hover = f),
      child: _buildAction(l, color),
    );
  }

  Widget _buildAction(AppLocalizations l, Color color) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hover = true),
      onExit: (_) => setState(() => _hover = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 4),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                widget.watched ? Icons.check_circle_rounded : Icons.check_circle_outline_rounded,
                size: 15,
                color: color,
              ),
              const SizedBox(width: 5),
              Text(
                widget.watched ? l.seasonWatchedAction : l.markSeasonWatched,
                style: TextStyle(
                  color: color,
                  fontSize: PhoenixType.small,
                  fontWeight: FontWeight.w500,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
