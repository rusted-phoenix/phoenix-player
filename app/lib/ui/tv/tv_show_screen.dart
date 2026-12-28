import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/top_route.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/details/presentation/show_details_screen.dart' show showDetailProvider;
import '../../features/diagnostics/presentation/phoenix_error_text.dart';
import '../../features/player/presentation/player_screen.dart' show PlayRequest;
import '../../l10n/l10n.dart';
import '../../src/rust/api/types.dart';
import '../desktop/desktop_show_details.dart'
    show episodeCode, formatAirDate, nextEpisodeAirDate, pickInitialEpisode;
import '../desktop/details_common.dart';
import '../theme/phoenix_theme.dart';
import 'tv_movie_screen.dart'
    show TvBadgeText, TvPosterArt, TvRatingText, TvSourceSummary, TvTitleBlock, showTvTitleActions;
import 'tv_sources_panel.dart';
import 'tv_theme.dart';
import 'tv_widgets.dart';
import '../../features/player/application/device_decoders.dart';

/// Size of an episode still in the TV episode row.
const Size _episodeCard = Size(200, 112);

/// Height of the text under an episode still.
const double _episodeCaption = 72;

/// Android TV series page: a hero with Play / Resume for the next episode,
/// season chips over a row of episode stills, and More like this.
///
/// OK on an episode plays it (once its streams are found); holding OK opens
/// its quick actions (play, pick a source, mark watched, mark the season).
class TvShowScreen extends ConsumerStatefulWidget {
  const TvShowScreen({super.key, required this.show, this.requested});

  final ShowItem show;

  /// Episode to open first (Home "New episodes"), when the show lists it.
  final ({int season, int episode})? requested;

  @override
  ConsumerState<TvShowScreen> createState() => _TvShowScreenState();
}

/// What to do once the active episode's streams are in.
enum _Pending { none, play, sources }

class _TvShowScreenState extends ConsumerState<TvShowScreen> {
  final _scroll = ScrollController();
  final _sourcesButton = FocusNode(debugLabel: 'tv-sources-button');
  final _retryButton = FocusNode(debugLabel: 'tv-retry-button');
  int? _season;
  int? _episodeNum;
  _Pending _pending = _Pending.none;
  int _selectionGen = 0;
  late final _sources = ValueNotifier<TvSourcesData>(
    TvSourcesData(
      title: widget.show.title,
      sources: const [],
      progressByHash: const {},
      cachedHashes: const {},
      loading: true,
    ),
  );

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) ref.invalidate(cachedTorrentHashesProvider);
    });
  }

  @override
  void dispose() {
    _scroll.dispose();
    _sourcesButton.dispose();
    _retryButton.dispose();
    _sources.dispose();
    super.dispose();
  }

  void _select({required int season, int? episode, _Pending then = _Pending.none}) => setState(() {
    _selectionGen++;
    _season = season;
    _episodeNum = episode;
    _pending = then;
  });

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final show = widget.show;
    final detail = ref.watch(showDetailProvider(show.imdbId));
    final library = ref.watch(libraryProvider);
    final maxH = ref.watch(settingsProvider.select((s) => s.defaultQualityHeight));
    final progress = ref.watch(continueWatchingProvider);
    final cw = ref.read(continueWatchingProvider.notifier);
    final d = detail.value;
    final newEpisodesHidden = ref.watch(newEpisodesHiddenProvider).contains(show.imdbId);

    final allEpisodes = d?.episodes ?? const <EpisodeItem>[];
    final nextAirSecs = nextEpisodeAirDate(allEpisodes, DateTime.now().millisecondsSinceEpoch ~/ 1000);
    final nextAir = nextAirSecs == null ? null : formatAirDate(nextAirSecs);
    final bySeason = <int, List<EpisodeItem>>{};
    for (final e in allEpisodes) {
      (bySeason[e.season] ??= []).add(e);
    }
    final seasons = bySeason.keys.toList()..sort();
    WatchProgressItem? lastProgress;
    final progressByEp = <(int, int), WatchProgressItem>{};
    for (final p in progress) {
      if (p.media.imdbId != show.imdbId || p.season == null || p.episode == null) continue;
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
    final episodes = List<EpisodeItem>.of(bySeason[season] ?? const <EpisodeItem>[])
      ..sort((a, b) => a.episode.compareTo(b.episode));
    final wantedEp = _episodeNum ?? (_season == null ? initial.episode : null);
    final activeEp = episodes.isEmpty
        ? null
        : episodes.firstWhere((e) => e.episode == wantedEp, orElse: () => episodes.first);

    final extraAsync = activeEp == null
        ? const AsyncData(emptySourceResults)
        : ref.watch(episodeSourcesProvider((imdbId: show.imdbId, season: activeEp.season, episode: activeEp.episode)));
    final allSources = activeEp == null
        ? const <SourceItem>[]
        : mergeAndSortSources(activeEp.sources, extraAsync.value?.sources ?? const []);
    final progressByHash = activeEp == null
        ? const <String, WatchProgressItem>{}
        : cw.byHashForScope(imdbId: show.imdbId, season: activeEp.season, episode: activeEp.episode);
    final resumed = activeEp == null
        ? null
        : findResumedSource(
            allSources,
            cw.latestForScope(imdbId: show.imdbId, season: activeEp.season, episode: activeEp.episode),
          );
    final cachedHashes = ref.watch(cachedTorrentHashesProvider).value ?? const <String>{};
    final selected = resolveSourceSelection(
      allSources: allSources,
      progressByHash: progressByHash,
      resumedSource: resumed,
      manualSelection: null,
      filterTouched: false,
      qualityFilter: null,
      maxHeight: maxH,
    fits: ref.watch(sourcePlayableProvider),
    ).selected;
    final selectedHash = selected != null ? extractInfoHash(selected.magnet) : null;
    final resumeSecs = selectedHash != null ? progressByHash[selectedHash]?.positionSecs : null;
    final canResume = resumeSecs != null && resumeSecs >= kMinResumeSecs;
    final code = activeEp != null ? episodeCode(activeEp.season, activeEp.episode) : null;
    final episodeTitle = code == null ? show.title : '${show.title} · $code';
    final loadingSources = activeEp != null && extraAsync.isLoading && allSources.isEmpty;

    final data = TvSourcesData(
      title: episodeTitle,
      sources: allSources,
      progressByHash: progressByHash,
      cachedHashes: cachedHashes,
      status: extraAsync.value,
      loading: activeEp == null ? d == null : extraAsync.isLoading,
      selected: selected,
    );
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _sources.value = data;
    });
    // No stream to play: the remote starts on Sources (it says why).
    if (!data.loading && selected == null) tvFocusIfNothingFocused(context, _sourcesButton);
    final notLoaded = detail.hasError && d == null;
    if (notLoaded) tvFocusIfNothingFocused(context, _retryButton);

    PlayRequest request(SourceItem src, {bool resume = true}) {
      final hash = extractInfoHash(src.magnet);
      return PlayRequest(
        title: episodeTitle,
        source: src,
        season: activeEp!.season,
        episode: activeEp.episode,
        imdbId: show.imdbId,
        mediaSnapshot: LibraryEntry.show(show).stored,
        resumePositionSecs: resume && hash != null ? progressByHash[hash]?.positionSecs : null,
        fileIndex: src.fileIndex,
        initialCastDevice: ref.read(selectedExternalPlayerProvider),
        alternatives: allSources,
      );
    }

    void play(SourceItem s, {bool resume = true}) =>
        openPlayer(GoRouter.of(context), request(s, resume: resume));

    void openSources() => showTvSourcesPanel(
      context,
      data: _sources,
      onPlay: play,
    );

    // An episode was picked with OK (or "pick a source"): act once its
    // streams are in, or quietly give up when none were found. Not when the
    // user went on to another page or opened the search or a panel over this
    // one: it would start over that, or when they come back.
    if (!TickerMode.valuesOf(context).enabled || !(ModalRoute.isCurrentOf(context) ?? true)) _pending = _Pending.none;
    if (_pending != _Pending.none && activeEp != null && !extraAsync.isLoading) {
      final pending = _pending;
      final gen = _selectionGen;
      _pending = _Pending.none;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted || gen != _selectionGen) return;
        if (!TickerMode.valuesOf(context).enabled || !(ModalRoute.isCurrentOf(context) ?? true)) return;
        if (pending == _Pending.play && selected != null) play(selected);
        if (pending == _Pending.sources) openSources();
      });
    }

    final isFav = library.isFavorite(show.imdbId);
    final isWatched = library.isWatched(show.imdbId);
    final seasonWatched =
        episodes.isNotEmpty && episodes.every((e) => library.isEpisodeWatched(show.imdbId, e.season, e.episode));
    final similar = ref.watch(similarShowsProvider(show.imdbId)).value ?? const <ShowItem>[];
    final regularSeasons = seasons.where((s) => s > 0).length;
    String seasonLabel(int s) => s == 0 ? l.specials : l.seasonNumber(s);

    void episodeActions(EpisodeItem ep) {
      final watched = library.isEpisodeWatched(show.imdbId, ep.season, ep.episode);
      final notifier = ref.read(libraryProvider.notifier);
      unawaited(
        showTvActions(
          context,
          title: '${episodeCode(ep.season, ep.episode)} · ${ep.title}',
          actions: [
            TvAction(
              icon: Icons.play_arrow_rounded,
              label: l.play,
              onSelected: () => _select(season: ep.season, episode: ep.episode, then: _Pending.play),
            ),
            TvAction(
              icon: Icons.format_list_bulleted_rounded,
              label: l.tvChooseSource,
              onSelected: () => _select(season: ep.season, episode: ep.episode, then: _Pending.sources),
            ),
            TvAction(
              icon: watched ? Icons.check_circle_rounded : Icons.check_circle_outline_rounded,
              label: watched ? l.markEpisodeUnwatched : l.markEpisodeWatched,
              onSelected: () => notifier.toggleEpisodeWatched(show.imdbId, ep.season, ep.episode),
            ),
            TvAction(
              icon: Icons.done_all_rounded,
              label: seasonWatched ? l.seasonWatchedAction : l.markSeasonWatched,
              onSelected: () => notifier.setSeasonWatched(
                show.imdbId,
                ep.season,
                [for (final e in episodes) e.episode],
                !seasonWatched,
              ),
            ),
          ],
        ),
      );
    }

    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      body: Stack(
        children: [
          Positioned(
            right: 0,
            top: 0,
            width: 650,
            height: 330,
            child: TvHeroBackdrop(url: show.fanart ?? show.poster, fallback: show.poster),
          ),
          Positioned.fill(
            child: SingleChildScrollView(
              controller: _scroll,
              physics: const NeverScrollableScrollPhysics(),
              clipBehavior: Clip.none,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  TvSection(
                    top: true,
                    child: Padding(
                      padding: const EdgeInsets.fromLTRB(TvMetrics.detailsInset, 36, TvMetrics.safeRight, 0),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          SizedBox(
                            width: 560,
                            child: TvTitleBlock(
                              kicker: (d?.genres ?? const <String>[])
                                  .take(3)
                                  .map((g) => genreLabel(l, g).toUpperCase())
                                  .join('  ·  '),
                              title: show.title,
                              meta: [
                                if (show.year != null) Text('${show.year}'),
                                if (regularSeasons > 0) Text(l.seasonCount(regularSeasons)),
                                if (show.rating != null && show.rating! > 0) TvRatingText(show.rating!),
                                if (d?.status != null && d!.status!.isNotEmpty)
                                  TvBadgeText(showStatusLabel(l, d.status!)),
                                if (nextAir != null) Text(l.showNextEpisode(nextAir)),
                              ],
                              synopsis: d?.synopsis ?? '',
                              synopsisLines: 2,
                            ),
                          ),
                          const SizedBox(height: 18),
                          Row(
                            children: [
                              TvButton(
                                autofocus: true,
                                icon: Icons.play_arrow_rounded,
                                label: (d == null && !notLoaded) || loadingSources
                                    ? l.findingStreams
                                    : code == null
                                    ? l.play
                                    : canResume
                                    ? l.resumeEpisodeAt(code, formatTimestamp(resumeSecs))
                                    : l.playEpisode(code),
                                onPressed: selected == null || activeEp == null ? null : () => play(selected),
                              ),
                              if (selected != null && canResume) ...[
                                const SizedBox(width: 12),
                                TvButton(
                                  icon: Icons.replay_rounded,
                                  label: l.startOver,
                                  onPressed: () => play(selected, resume: false),
                                ),
                              ],
                              const SizedBox(width: 12),
                              TvButton(
                                focusNode: _sourcesButton,
                                icon: Icons.format_list_bulleted_rounded,
                                label: l.tvSourcesCount(allSources.length),
                                onPressed: activeEp == null ? null : openSources,
                              ),
                              const SizedBox(width: 12),
                              TvButton(
                                icon: isFav ? Icons.favorite_rounded : Icons.favorite_border_rounded,
                                iconColor: isFav ? PhoenixColors.favorite : null,
                                tooltip: isFav ? l.inFavorites : l.addToFavorites,
                                onPressed: () =>
                                    ref.read(libraryProvider.notifier).toggleFavorite(LibraryEntry.show(show)),
                              ),
                              const SizedBox(width: 12),
                              TvButton(
                                icon: isWatched ? Icons.check_circle_rounded : Icons.check_circle_outline_rounded,
                                iconColor: isWatched ? PhoenixColors.accent : null,
                                tooltip: isWatched ? l.watched : l.markWatched,
                                onPressed: () =>
                                    ref.read(libraryProvider.notifier).toggleWatched(LibraryEntry.show(show)),
                              ),
                              const SizedBox(width: 12),
                              TvButton(
                                icon: newEpisodesHidden
                                    ? Icons.notifications_active_outlined
                                    : Icons.notifications_off_outlined,
                                tooltip: newEpisodesHidden ? l.showNewEpisodes : l.hideNewEpisodes,
                                onPressed: () =>
                                    unawaited(ref.read(newEpisodesHiddenProvider.notifier).toggle(show.imdbId)),
                              ),
                            ],
                          ),
                          if (selected != null) ...[const SizedBox(height: 12), TvSourceSummary(source: selected)],
                        ],
                      ),
                    ),
                  ),
                  if (notLoaded)
                    Padding(
                      padding: const EdgeInsets.fromLTRB(TvMetrics.detailsInset, 28, TvMetrics.safeRight, 0),
                      child: Row(
                        children: [
                          Flexible(
                            child: PhoenixErrorText.error(detail.error!, source: 'show', center: true),
                          ),
                          const SizedBox(width: 16),
                          TvButton(
                            focusNode: _retryButton,
                            icon: Icons.refresh_rounded,
                            label: l.retry,
                            onPressed: () => ref.invalidate(showDetailProvider(show.imdbId)),
                          ),
                        ],
                      ),
                    )
                  else if (d != null && seasons.isEmpty)
                    Padding(
                      padding: const EdgeInsets.fromLTRB(TvMetrics.detailsInset, 28, TvMetrics.safeRight, 0),
                      child: Text(
                        l.noEpisodesYet,
                        style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.bodyLarge),
                      ),
                    )
                  else if (episodes.isNotEmpty)
                    TvSection(
                      child: Padding(
                        padding: const EdgeInsets.only(top: 28),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            if (seasons.length > 1)
                              SizedBox(
                                height: 36,
                                child: ListView.separated(
                                  scrollDirection: Axis.horizontal,
                                  clipBehavior: Clip.none,
                                  padding: const EdgeInsets.symmetric(horizontal: TvMetrics.detailsInset),
                                  itemCount: seasons.length,
                                  separatorBuilder: (_, _) => const SizedBox(width: 8),
                                  itemBuilder: (context, i) => Center(
                                    child: TvChip(
                                      label: seasonLabel(seasons[i]),
                                      active: seasons[i] == season,
                                      onPressed: () => _select(season: seasons[i]),
                                    ),
                                  ),
                                ),
                              ),
                            const SizedBox(height: 14),
                            TvCardRow(
                              key: ValueKey('season-$season'),
                              title: '${seasonLabel(season)} · ${l.episodes}',
                              itemCount: episodes.length,
                              cardSize: _episodeCard,
                              captionHeight: _episodeCaption,
                              initialIndex: activeEp == null ? 0 : episodes.indexOf(activeEp),
                              semanticLabel: (i) => '${episodeCode(episodes[i].season, episodes[i].episode)} '
                                  '${episodes[i].title}',
                              cardBuilder: (context, i, focused) => _EpisodeStill(
                                episode: episodes[i],
                                fallbackArt: show.fanart ?? show.poster,
                                watched: library.isEpisodeWatched(show.imdbId, episodes[i].season, episodes[i].episode),
                                progress: progressByEp[(episodes[i].season, episodes[i].episode)],
                                focused: focused,
                              ),
                              captionBuilder: (context, i, focused) =>
                                  _EpisodeCaption(episode: episodes[i], focused: focused),
                              onActivate: (i) =>
                                  _select(season: episodes[i].season, episode: episodes[i].episode, then: _Pending.play),
                              onLongActivate: (i) => episodeActions(episodes[i]),
                            ),
                            Padding(
                              padding: const EdgeInsets.only(left: TvMetrics.detailsInset, top: 4),
                              child: TvKeyHints(
                                hints: [
                                  TvKeyHint(l.tvKeyOk, l.tvHintPlayEpisode),
                                  TvKeyHint(l.tvKeyHoldOk, l.tvHintEpisodeActions),
                                ],
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  if (similar.isNotEmpty)
                    TvSection(
                      child: Padding(
                        padding: const EdgeInsets.only(top: 28, bottom: TvMetrics.safeBottom + 8),
                        child: TvCardRow(
                          title: l.moreLikeThis,
                          itemCount: similar.length,
                          cardSize: TvMetrics.posterCard,
                          semanticLabel: (i) => similar[i].title,
                          cardBuilder: (context, i, _) => TvPosterArt(
                            title: similar[i].title,
                            urls: [?similar[i].poster, ?similar[i].fanart],
                          ),
                          onActivate: (i) => context.push('/show', extra: similar[i]),
                          onLongActivate: (i) => showTvTitleActions(context, ref, LibraryEntry.show(similar[i])),
                        ),
                      ),
                    )
                  else
                    const SizedBox(height: 60),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _EpisodeStill extends StatelessWidget {
  const _EpisodeStill({
    required this.episode,
    required this.fallbackArt,
    required this.watched,
    required this.progress,
    required this.focused,
  });

  final EpisodeItem episode;
  final String? fallbackArt;
  final bool watched;
  final WatchProgressItem? progress;
  final bool focused;

  @override
  Widget build(BuildContext context) {
    final p = progress;
    final fraction = p != null && p.durationSecs > 0 ? (p.positionSecs / p.durationSecs).clamp(0.0, 1.0) : null;
    return Stack(
      fit: StackFit.expand,
      children: [
        TvArt(urls: [?episode.thumbnail, ?fallbackArt], memCacheWidth: 400),
        if (watched)
          Positioned(
            right: 7,
            top: 7,
            child: Container(
              padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 3),
              decoration: BoxDecoration(
                color: TvColors.badgeBackground,
                borderRadius: BorderRadius.circular(PhoenixRadius.pill),
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  const Icon(Icons.check_rounded, size: 12, color: PhoenixColors.healthyGreen),
                  const SizedBox(width: 3),
                  Text(
                    context.l10n.watched,
                    style: const TextStyle(
                      color: PhoenixColors.healthyGreen,
                      fontSize: PhoenixType.caption,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                ],
              ),
            ),
          ),
        if (focused)
          Center(
            child: Container(
              width: 40,
              height: 40,
              decoration: const BoxDecoration(color: Color(0xEBFFFFFF), shape: BoxShape.circle),
              child: const Icon(Icons.play_arrow_rounded, size: 26, color: PhoenixColors.ctaPrimaryOn),
            ),
          ),
        if (fraction != null)
          Positioned(
            left: 0,
            right: 0,
            bottom: 0,
            height: 4,
            child: ColoredBox(
              color: const Color(0x40FFFFFF),
              child: FractionallySizedBox(
                alignment: Alignment.centerLeft,
                widthFactor: fraction,
                child: const ColoredBox(color: PhoenixColors.accent),
              ),
            ),
          ),
      ],
    );
  }
}

class _EpisodeCaption extends StatelessWidget {
  const _EpisodeCaption({required this.episode, required this.focused});

  final EpisodeItem episode;
  final bool focused;

  @override
  Widget build(BuildContext context) {
    final aired = formatAirDate(episode.firstAired);
    final overview = episode.overview.trim();
    return Padding(
      padding: EdgeInsets.only(top: focused ? 11 : 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            episode.title.isEmpty ? context.l10n.episodeNumber(episode.episode) : '${episode.episode} · ${episode.title}',
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              color: focused ? PhoenixColors.textPrimary : TvColors.textSoft,
              fontSize: PhoenixType.body,
              fontWeight: focused ? FontWeight.w700 : FontWeight.w500,
            ),
          ),
          const SizedBox(height: 3),
          Text(
            focused && overview.isNotEmpty ? overview : (aired ?? ''),
            maxLines: focused ? 2 : 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small, height: 1.35),
          ),
        ],
      ),
    );
  }
}
