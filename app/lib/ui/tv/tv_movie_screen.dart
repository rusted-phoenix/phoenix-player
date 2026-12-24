import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/release.dart';
import '../../features/details/presentation/source_picker.dart' show formatBytes;
import '../../features/player/presentation/player_screen.dart' show PlayRequest;
import '../../l10n/l10n.dart';
import '../../src/rust/api/types.dart';
import '../desktop/desktop_browse_screen.dart' show openLibraryEntry;
import '../desktop/details_common.dart';
import '../mobile/mobile_platform.dart' show openExternalLink;
import '../theme/phoenix_poster_marks.dart';
import '../theme/phoenix_theme.dart';
import 'tv_poster_marks.dart';
import 'tv_sources_panel.dart';
import 'tv_theme.dart';
import 'tv_widgets.dart';
import '../../features/player/application/device_decoders.dart';

/// Android TV movie page: a large hero (backdrop, title, meta, synopsis,
/// credits), one row of buttons (Play / Resume, Start over, Sources, Trailer,
/// Favorite, Watched) and More like this below. Sources open in a side
/// panel; Play uses the same pick as the desktop page.
class TvMovieScreen extends ConsumerStatefulWidget {
  const TvMovieScreen({super.key, required this.movie});

  final MovieItem movie;

  @override
  ConsumerState<TvMovieScreen> createState() => _TvMovieScreenState();
}

class _TvMovieScreenState extends ConsumerState<TvMovieScreen> {
  final _scroll = ScrollController();
  final _sourcesButton = FocusNode(debugLabel: 'tv-sources-button');
  late final _sources = ValueNotifier<TvSourcesData>(
    TvSourcesData(
      title: widget.movie.title,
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
    _sources.dispose();
    super.dispose();
  }

  void _play(PlayRequest request) {
    unawaited(context.push('/player', extra: request));
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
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
    final cachedHashes = ref.watch(cachedTorrentHashesProvider).value ?? const <String>{};
    final selection = resolveSourceSelection(
      allSources: allSources,
      progressByHash: progressByHash,
      resumedSource: findResumedSource(allSources, cw.latestForScope(imdbId: m.imdbId)),
      manualSelection: null,
      filterTouched: false,
      qualityFilter: null,
      maxHeight: maxH,
    fits: ref.watch(sourcePlayableProvider),
    );
    final selected = selection.selected;
    final selectedHash = selected != null ? extractInfoHash(selected.magnet) : null;
    final resumeSecs = selectedHash != null ? progressByHash[selectedHash]?.positionSecs : null;
    final canResume = resumeSecs != null && resumeSecs >= kMinResumeSecs;
    final loadingSources = extraAsync.isLoading && allSources.isEmpty;
    final similarAsync = ref.watch(similarMoviesProvider(m.imdbId));
    final collection = ref.watch(movieCollectionProvider(m.imdbId)).value;
    final collectionMovies = collectionOthers(collection, m.imdbId);
    final similar = similarBesides(similarAsync.value ?? const <MovieItem>[], collectionMovies);

    final data = TvSourcesData(
      title: m.title,
      sources: allSources,
      progressByHash: progressByHash,
      cachedHashes: cachedHashes,
      status: extraAsync.value,
      loading: extraAsync.isLoading,
      selected: selected,
    );
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _sources.value = data;
    });
    // No stream to play: the remote starts on Sources (it says why).
    if (!data.loading && selected == null) tvFocusIfNothingFocused(context, _sourcesButton);

    PlayRequest request(SourceItem src, {bool resume = true}) {
      final hash = extractInfoHash(src.magnet);
      return PlayRequest(
        title: m.title,
        source: src,
        imdbId: m.imdbId,
        mediaSnapshot: LibraryEntry.movie(m).stored,
        resumePositionSecs: resume && hash != null ? progressByHash[hash]?.positionSecs : null,
        fallbackDurationSecs: m.runtimeMinutes != null && m.runtimeMinutes! > 0 ? m.runtimeMinutes! * 60 : null,
        fileIndex: src.fileIndex,
        initialCastDevice: ref.read(selectedExternalPlayerProvider),
        alternatives: allSources,
      );
    }

    final kicker = m.genres.take(3).map((g) => genreLabel(l, g).toUpperCase()).join('  ·  ');
    final credits = [
      if (m.directors.isNotEmpty) '${l.director} ${m.directors.take(2).join(', ')}',
      if (m.cast.isNotEmpty) '${l.starring} ${m.cast.take(3).join(', ')}',
    ].join('   ·   ');

    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      body: Stack(
        children: [
          Positioned(
            right: 0,
            top: 0,
            width: 700,
            height: 430,
            child: TvHeroBackdrop(url: m.fanart ?? m.poster, fallback: m.poster),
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
                      padding: const EdgeInsets.fromLTRB(TvMetrics.detailsInset, 44, TvMetrics.safeRight, 0),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          SizedBox(
                            width: 560,
                            child: TvTitleBlock(
                              kicker: kicker,
                              title: m.title,
                              badge: UpcomingMovieBadge(movie: m, padding: const EdgeInsets.only(right: 12)),
                              meta: [
                                if (m.year != null) Text('${m.year}'),
                                if (m.runtimeMinutes != null && m.runtimeMinutes! > 0)
                                  Text(l.runtimeMinutes(m.runtimeMinutes!)),
                                if (m.rating != null && m.rating! > 0) TvRatingText(m.rating!),
                                if (m.certification != null && m.certification!.isNotEmpty)
                                  TvBadgeText(m.certification!),
                              ],
                              synopsis: m.synopsis,
                              credits: credits.isEmpty ? null : credits,
                            ),
                          ),
                          const SizedBox(height: 20),
                          Row(
                            children: [
                              TvButton(
                                autofocus: true,
                                icon: Icons.play_arrow_rounded,
                                label: loadingSources
                                    ? l.findingStreams
                                    : canResume
                                    ? l.resumeAt(formatTimestamp(resumeSecs))
                                    : l.play,
                                onPressed: selected == null ? null : () => _play(request(selected)),
                              ),
                              if (selected != null && canResume) ...[
                                const SizedBox(width: 12),
                                TvButton(
                                  icon: Icons.replay_rounded,
                                  label: l.startOver,
                                  onPressed: () => _play(request(selected, resume: false)),
                                ),
                              ],
                              const SizedBox(width: 12),
                              TvButton(
                                focusNode: _sourcesButton,
                                icon: Icons.format_list_bulleted_rounded,
                                label: l.tvSourcesCount(allSources.length),
                                onPressed: () => showTvSourcesPanel(
                                  context,
                                  data: _sources,
                                  onPlay: (s) => _play(request(s)),
                                ),
                              ),
                              if (m.trailer != null && m.trailer!.trim().isNotEmpty) ...[
                                const SizedBox(width: 12),
                                TvButton(
                                  icon: Icons.smart_display_outlined,
                                  label: l.trailer,
                                  onPressed: () => unawaited(openExternalLink(m.trailer!)),
                                ),
                              ],
                              const SizedBox(width: 12),
                              TvButton(
                                icon: isFav ? Icons.favorite_rounded : Icons.favorite_border_rounded,
                                iconColor: isFav ? PhoenixColors.favorite : null,
                                tooltip: isFav ? l.inFavorites : l.addToFavorites,
                                onPressed: () =>
                                    ref.read(libraryProvider.notifier).toggleFavorite(LibraryEntry.movie(m)),
                              ),
                              const SizedBox(width: 12),
                              TvButton(
                                icon: isWatched ? Icons.check_circle_rounded : Icons.check_circle_outline_rounded,
                                iconColor: isWatched ? PhoenixColors.accent : null,
                                tooltip: isWatched ? l.watched : l.markWatched,
                                onPressed: () =>
                                    ref.read(libraryProvider.notifier).toggleWatched(LibraryEntry.movie(m)),
                              ),
                            ],
                          ),
                          const SizedBox(height: 14),
                          if (selected != null) TvSourceSummary(source: selected),
                        ],
                      ),
                    ),
                  ),
                  if (collection != null && collectionMovies.isNotEmpty)
                    TvSection(
                      child: Padding(
                        padding: EdgeInsets.only(top: 34, bottom: similar.isEmpty ? TvMetrics.safeBottom + 8 : 0),
                        child: TvCardRow(
                          title: l.movieCollectionTitle(collection.name),
                          itemCount: collectionMovies.length,
                          cardSize: TvMetrics.posterCard,
                          semanticLabel: (i) => collectionMovies[i].title,
                          cardBuilder: (context, i, _) => TvPosterArt(
                            title: collectionMovies[i].title,
                            release: collectionMovies[i].comesOut,
                            urls: [?collectionMovies[i].poster, ?collectionMovies[i].fanart],
                          ),
                          onActivate: (i) => context.push('/movie', extra: collectionMovies[i]),
                          onLongActivate: (i) =>
                              showTvTitleActions(context, ref, LibraryEntry.movie(collectionMovies[i])),
                        ),
                      ),
                    ),
                  if (similar.isNotEmpty)
                    TvSection(
                      child: Padding(
                        padding: const EdgeInsets.only(top: 34, bottom: TvMetrics.safeBottom + 8),
                        child: TvCardRow(
                          title: l.moreLikeThis,
                          itemCount: similar.length,
                          cardSize: TvMetrics.posterCard,
                          semanticLabel: (i) => similar[i].title,
                          cardBuilder: (context, i, _) => TvPosterArt(
                            title: similar[i].title,
                            release: similar[i].comesOut,
                            urls: [?similar[i].poster, ?similar[i].fanart],
                          ),
                          onActivate: (i) => context.push('/movie', extra: similar[i]),
                          onLongActivate: (i) => showTvTitleActions(context, ref, LibraryEntry.movie(similar[i])),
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

/// Kicker, big title, meta line, synopsis and credits of a TV details hero.
class TvTitleBlock extends StatelessWidget {
  const TvTitleBlock({
    super.key,
    required this.title,
    required this.meta,
    this.kicker = '',
    this.synopsis = '',
    this.credits,
    this.synopsisLines = 3,
    this.compact = false,
    this.badge,
  });

  final String kicker;
  final String title;
  final List<Widget> meta;

  /// Stands before [meta] (a movie's "Upcoming").
  final Widget? badge;
  final String synopsis;
  final String? credits;
  final int synopsisLines;

  /// Smaller texts, for the lists: the grid needs most of the screen.
  final bool compact;

  @override
  Widget build(BuildContext context) {
    const metaStyle = TextStyle(color: TvColors.textSoft, fontSize: PhoenixType.bodyLarge);
    final line = Wrap(
      spacing: 10,
      runSpacing: 4,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        for (final (i, w) in meta.indexed) ...[if (i > 0) const Text('·'), w],
      ],
    );
    final badge = this.badge;
    final facts = badge == null
        ? line
        : Wrap(runSpacing: 6, crossAxisAlignment: WrapCrossAlignment.center, children: [badge, line]);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (kicker.isNotEmpty) ...[
          Text(
            kicker,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(
              color: TvColors.textSoft,
              fontSize: PhoenixType.small,
              fontWeight: FontWeight.w700,
              letterSpacing: 1,
            ),
          ),
          const SizedBox(height: 10),
        ],
        Text(
          title,
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
          style: TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: compact ? PhoenixType.display : PhoenixType.jumbo,
            fontWeight: FontWeight.w900,
            height: 1.05,
            letterSpacing: compact ? -0.6 : -1,
          ),
        ),
        if (meta.isNotEmpty) ...[
          SizedBox(height: compact ? 8 : 12),
          DefaultTextStyle.merge(
            style: metaStyle,
            // Compact: one line that shrinks when it is too long.
            child: compact ? FittedBox(fit: BoxFit.scaleDown, child: facts) : facts,
          ),
        ],
        if (synopsis.isNotEmpty) ...[
          SizedBox(height: compact ? 8 : 12),
          Text(
            synopsis,
            maxLines: synopsisLines,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              color: TvColors.synopsis,
              fontSize: compact ? PhoenixType.bodyLarge : PhoenixType.lead,
              height: 1.45,
            ),
          ),
        ],
        if (credits != null) ...[
          const SizedBox(height: 10),
          Text(
            credits!,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
          ),
        ],
      ],
    );
  }
}

/// `★ 7.3` in the rating colour.
class TvRatingText extends StatelessWidget {
  const TvRatingText(this.rating, {super.key});

  final double rating;

  @override
  Widget build(BuildContext context) => Text(
    '★ ${rating.toStringAsFixed(1)}',
    style: const TextStyle(color: PhoenixColors.rating, fontWeight: FontWeight.w700),
  );
}

/// An outlined badge in a meta line (certification, status).
class TvBadgeText extends StatelessWidget {
  const TvBadgeText(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
    decoration: BoxDecoration(
      borderRadius: BorderRadius.circular(PhoenixRadius.xs),
      border: Border.all(color: PhoenixColors.textMuted),
    ),
    child: Text(text, style: const TextStyle(fontSize: PhoenixType.small, fontWeight: FontWeight.w700)),
  );
}

/// "Plays: 1080p · 1.2 GB · 214 seeds" under the buttons.
class TvSourceSummary extends StatelessWidget {
  const TvSourceSummary({super.key, required this.source});

  final SourceItem source;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = source;
    final details = [
      s.quality,
      if (s.sizeBytes != null && s.sizeBytes! > 0) formatBytes(s.sizeBytes!.toDouble()),
      l.seedCount(s.seeds),
    ].join(' · ');
    return Row(
      children: [
        Container(
          width: 7,
          height: 7,
          decoration: BoxDecoration(shape: BoxShape.circle, color: torrentHealthColor(s.seeds)),
        ),
        const SizedBox(width: 8),
        Text(
          l.tvPlaysSource(details),
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
        ),
      ],
    );
  }
}

/// A poster card's artwork, or its title when there is none.
class TvPosterArt extends StatelessWidget {
  const TvPosterArt({super.key, required this.title, required this.urls, this.release});

  final String title;
  final List<String> urls;

  /// When a movie comes out, for cards without [TvPosterMarks].
  final MovieRelease? release;

  @override
  Widget build(BuildContext context) {
    final art = _art();
    if (release == null) return art;
    return Stack(
      fit: StackFit.expand,
      children: [
        art,
        if (urls.isEmpty) TvTopUpcoming(release: release) else PosterBottomMarks(inset: 8, release: release),
      ],
    );
  }

  Widget _art() {
    if (urls.isNotEmpty) return TvArt(urls: urls, memCacheWidth: kTvPosterDecodeWidth);
    return Padding(
      padding: const EdgeInsets.all(10),
      child: Align(
        alignment: Alignment.bottomLeft,
        child: Text(
          title,
          maxLines: 3,
          overflow: TextOverflow.ellipsis,
          style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.body, fontWeight: FontWeight.w700),
        ),
      ),
    );
  }
}

/// Decode width of the TV posters.
const kTvPosterDecodeWidth = 240;

/// Holding OK on a title card: open it, favorite it, mark it watched.
Future<void> showTvTitleActions(
  BuildContext context,
  WidgetRef ref,
  LibraryEntry entry, {
  VoidCallback? onRemoveFromContinue,
}) {
  final l = context.l10n;
  final library = ref.read(libraryProvider);
  final notifier = ref.read(libraryProvider.notifier);
  final fav = library.isFavorite(entry.id);
  final watched = library.isWatched(entry.id);
  final hidden = ref.read(recommendationFeedbackProvider).contains(entry.id);
  return showTvActions(
    context,
    title: entry.stored.title,
    actions: [
      TvAction(icon: Icons.info_outline_rounded, label: l.details, onSelected: () => openLibraryEntry(context, entry)),
      TvAction(
        icon: fav ? Icons.favorite_rounded : Icons.favorite_border_rounded,
        iconColor: fav ? PhoenixColors.favorite : null,
        label: fav ? l.removeFromFavorites : l.addToFavorites,
        onSelected: () => notifier.toggleFavorite(entry),
      ),
      TvAction(
        icon: watched ? Icons.check_circle_rounded : Icons.check_circle_outline_rounded,
        label: watched ? l.markUnwatched : l.markWatched,
        onSelected: () => notifier.toggleWatched(entry),
      ),
      TvAction(
        icon: hidden ? Icons.undo_rounded : Icons.thumb_down_outlined,
        label: hidden ? l.showInRecommendations : l.notInterested,
        onSelected: () => ref.read(recommendationFeedbackProvider.notifier).toggle(entry.id),
      ),
      if (onRemoveFromContinue != null)
        TvAction(
          icon: Icons.remove_circle_outline_rounded,
          label: l.removeFromContinueWatching,
          onSelected: onRemoveFromContinue,
        ),
    ],
  );
}
