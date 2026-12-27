import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/pick_activity.dart';
import '../../features/browse/application/release.dart';
import '../../features/browse/presentation/visible_pick.dart';
import '../../features/details/application/show_route.dart';
import '../../features/recommendations/presentation/library_progress.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/discover.dart' as discover;
import '../../src/rust/api/types.dart';
import '../desktop/desktop_browse_screen.dart' show openLibraryEntry;
import '../desktop/desktop_home_screen.dart' show resumeWatchProgress;
import '../theme/phoenix_fade.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_poster_marks.dart';
import '../theme/phoenix_theme.dart';
import 'tv_shell.dart' show TvShellScope;
import 'tv_movie_screen.dart' show showTvTitleActions;
import 'tv_poster_marks.dart';
import 'tv_theme.dart';
import 'tv_update_button.dart';
import 'tv_widgets.dart';
import '../../features/browse/presentation/metadata_source_down.dart';
import '../../features/browse/application/metadata_source.dart';

/// Android TV Home, in the style TV launchers use: one row of cards in focus,
/// the next one peeking in below, and a large hero at the top that describes
/// whatever card has the focus (backdrop, title, year, rating, synopsis).
///
/// Left/Right moves along a row, which slides so the focused card stays at
/// the left edge; Up/Down moves between rows, each remembering its place.
/// Left on a row's first card opens the side rail (see `TvShell`), Up from the
/// first row reaches the update button while a newer version is known.
class TvHomeScreen extends ConsumerStatefulWidget {
  const TvHomeScreen({super.key});

  @override
  ConsumerState<TvHomeScreen> createState() => _TvHomeScreenState();
}

/// The two card shapes of a row.
enum _CardShape { landscape, poster }

/// One card: what it shows, what the hero says about it, and what OK does.
class _TvItem {
  const _TvItem({
    required this.id,
    required this.title,
    required this.kicker,
    required this.meta,
    required this.onOpen,
    required this.entry,
    this.watch,
    this.rating,
    this.poster,
    this.backdrop,
    this.synopsis,
    this.progress,
  });

  final String id;
  final String title;
  final String kicker;

  /// Year, runtime or seasons, genres (the rating is shown on its own).
  final List<String> meta;
  final double? rating;
  final String? poster;
  final String? backdrop;
  final String? synopsis;

  /// How far it was watched (0–1), for Continue watching.
  final double? progress;
  final void Function(BuildContext context, WidgetRef ref) onOpen;

  /// The title, for the quick actions (hold OK).
  final LibraryEntry entry;

  /// The Continue watching card this item stands for.
  final WatchProgressItem? watch;
}

class _TvRowData {
  const _TvRowData({required this.id, required this.title, required this.shape, required this.items});

  final String id;
  final String title;
  final _CardShape shape;
  final List<_TvItem> items;

  /// Height of the row: title, cards and the space below.
  double get height => _rowTitleHeight + _rowTitleGap + _cardSize(shape).height + _rowGap;
}

const double _rowTitleHeight = 22;
const double _rowTitleGap = 10;
const double _rowGap = 26;

/// Where the rows start, below the hero.
const double _rowsTop = 300;

Size _cardSize(_CardShape shape) =>
    shape == _CardShape.landscape ? TvMetrics.landscapeCard : TvMetrics.posterCard;

/// Focus and scroll state of one row, kept while the screen lives.
class _RowState {
  final scroll = ScrollController();
  final nodes = <FocusNode>[];
  int col = 0;

  FocusNode node(int i) {
    while (nodes.length <= i) {
      nodes.add(FocusNode(debugLabel: 'tv-card'));
    }
    return nodes[i];
  }

  void dispose() {
    scroll.dispose();
    for (final n in nodes) {
      n.dispose();
    }
  }
}

class _TvHomeScreenState extends ConsumerState<TvHomeScreen> {
  final _vScroll = ScrollController();
  final _rowStates = <String, _RowState>{};
  final _updateNode = FocusNode(debugLabel: 'tv-update');
  List<_TvRowData> _rows = const [];
  String? _focusedRow;
  int? _lastFocusedIndex;

  _RowState _stateOf(String rowId) => _rowStates.putIfAbsent(rowId, _RowState.new);

  @override
  void dispose() {
    _vScroll.dispose();
    _updateNode.dispose();
    for (final s in _rowStates.values) {
      s.dispose();
    }
    super.dispose();
  }

  int get _focusedIndex {
    final i = _rows.indexWhere((r) => r.id == _focusedRow);
    return i < 0 ? 0 : i;
  }

  _TvItem? get _heroItem {
    if (_rows.isEmpty) return null;
    final row = _rows[_focusedIndex];
    if (row.items.isEmpty) return null;
    return row.items[_stateOf(row.id).col.clamp(0, row.items.length - 1)];
  }

  /// Offset that puts row [index] at the top of the rows area.
  double _offsetOf(int index) {
    var y = 0.0;
    for (var i = 0; i < index && i < _rows.length; i++) {
      y += _rows[i].height;
    }
    return y;
  }

  void _syncVertical({required bool animate}) {
    if (!_vScroll.hasClients) return;
    final target = _offsetOf(_focusedIndex).clamp(0.0, _vScroll.position.maxScrollExtent);
    if (animate) {
      _vScroll.animateTo(target, duration: const Duration(milliseconds: 240), curve: Curves.easeOutCubic);
    } else {
      _vScroll.jumpTo(target);
    }
  }

  void _syncHorizontal(String rowId, {required bool animate}) {
    final s = _stateOf(rowId);
    final row = _rows.where((r) => r.id == rowId).firstOrNull;
    if (row == null || !s.scroll.hasClients) return;
    final step = _cardSize(row.shape).width + TvMetrics.cardGap;
    final target = (s.col * step).clamp(0.0, s.scroll.position.maxScrollExtent);
    if (animate) {
      s.scroll.animateTo(target, duration: const Duration(milliseconds: 220), curve: Curves.easeOutCubic);
    } else {
      s.scroll.jumpTo(target);
    }
  }

  void _onCardFocus(String rowId, int col) {
    final rowChanged = rowId != _focusedRow;
    setState(() {
      _focusedRow = rowId;
      _stateOf(rowId).col = col;
    });
    _syncHorizontal(rowId, animate: true);
    if (rowChanged) _syncVertical(animate: true);
  }

  void _focusCard(int rowIndex, int col) {
    final row = _rows[rowIndex];
    if (row.items.isEmpty) return;
    final c = col.clamp(0, row.items.length - 1);
    final node = _stateOf(row.id).node(c);
    if (node.context != null) {
      node.requestFocus();
      return;
    }
    // Not built yet (far along a row): slide there first.
    _stateOf(row.id).col = c;
    _syncHorizontal(row.id, animate: false);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) node.requestFocus();
    });
  }

  /// From the update button back to the card the focus came from.
  void _leaveUpdateButton() => _focusCard(_focusedIndex, _stateOf(_rows[_focusedIndex].id).col);

  Widget _updateButton({VoidCallback? onLeave}) => Positioned(
    top: TvMetrics.safeTop,
    right: TvMetrics.safeRight,
    child: TvUpdateButton(focusNode: _updateNode, onLeave: onLeave),
  );

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent || _rows.isEmpty) return KeyEventResult.ignored;
    final primary = FocusManager.instance.primaryFocus;
    final r = _focusedIndex;
    final row = _rows[r];
    final s = _stateOf(row.id);
    final col = s.nodes.indexWhere((n) => identical(n, primary));
    if (col < 0) return KeyEventResult.ignored;
    final key = event.logicalKey;
    if (key == LogicalKeyboardKey.arrowRight) {
      if (col + 1 < row.items.length) _focusCard(r, col + 1);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.arrowLeft) {
      if (col == 0) {
        final shell = TvShellScope.maybeOf(context);
        if (shell == null) return KeyEventResult.ignored;
        shell.openRail();
        return KeyEventResult.handled;
      }
      _focusCard(r, col - 1);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.arrowDown || key == LogicalKeyboardKey.arrowUp) {
      final next = r + (key == LogicalKeyboardKey.arrowDown ? 1 : -1);
      if (next >= 0 && next < _rows.length) {
        _focusCard(next, _stateOf(_rows[next].id).col);
      } else if (next < 0 && event is KeyDownEvent && (_updateNode.context?.mounted ?? false)) {
        // Only a new press: holding Up to get back to the top must not end on
        // a button whose OK starts an update.
        _updateNode.requestFocus();
      }
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  void _showActions(_TvItem item) {
    final watch = item.watch;
    showTvTitleActions(
      context,
      ref,
      item.entry,
      onRemoveFromContinue: watch == null ? null : () => ref.read(continueWatchingProvider.notifier).removeCard(watch),
    );
  }

  List<_TvRowData> _buildRows(BuildContext context, HomeFeed feed) {
    final l = context.l10n;
    final rows = <_TvRowData>[];
    void add(String id, String title, _CardShape shape, List<_TvItem> items) {
      if (items.isNotEmpty) rows.add(_TvRowData(id: id, title: title, shape: shape, items: items));
    }

    add(
      'continue',
      l.homeContinueWatching,
      _CardShape.landscape,
      [for (final p in continueWatchingCards(ref.watch(continueWatchingProvider))) _progressItem(l, p)],
    );
    add('newEpisodes', l.homeNewEpisodes, _CardShape.poster, [
      for (final item in ref.watch(shownNewEpisodesProvider).value ?? const <discover.NewEpisodeItem>[])
        _newEpisodeItem(l, item),
    ]);
    add('spotlight', l.homeSpotlight, _CardShape.landscape, [
      for (final m in feed.spotlight) _movieItem(l, m, l.homeKickerFeatured),
    ]);
    final hasHistory = ref.watch(hasTasteHistoryProvider);
    if (hasHistory) {
      add('picks', l.homeTopPicks, _CardShape.poster, [
        for (final r in ref.watch(shownMoviePicksProvider).value ?? const <discover.RecommendedMovie>[])
          _movieItem(l, r.movie, pickReasonShort(l, r.reasonKind, r.reasonValues, r.reason)),
      ]);
    }
    add('top10', l.homeTopTen, _CardShape.poster, [
      for (final (i, m) in feed.topTenMovies.indexed) _movieItem(l, m, '${l.homeKickerCharts} · #${i + 1}'),
    ]);
    final tmdb = ref.watch(usesTmdbProvider);
    add('new', l.homeNewReleases, _CardShape.poster, [
      for (final m in ref.watch(newReleasesProvider).value ?? const <MovieItem>[])
        _movieItem(l, m, l.homeKickerJustReleased),
    ]);
    if (hasHistory) {
      add('showPicks', l.homeSeriesForYou, _CardShape.poster, [
        for (final r in ref.watch(shownShowPicksProvider).value ?? const <discover.RecommendedShow>[])
          _showItem(l, r.show_, pickReasonShort(l, r.reasonKind, r.reasonValues, r.reason)),
      ]);
    }
    add('rediscover', l.homeRediscover, _CardShape.poster, [
      for (final e in ref.watch(rediscoverProvider)) _entryItem(l, e),
    ]);
    if (tmdb) {
      add('gems', l.homeHiddenGems, _CardShape.poster, [
        for (final g in ref.watch(shownHiddenGemsProvider).value ?? const <discover.HiddenGemItem>[])
          _movieItem(
            l,
            g.movie,
            g.reasonKind != null
                ? pickReasonShort(l, g.reasonKind!, g.reasonValues, g.reason)
                : l.homeKickerHiddenGems,
          ),
      ]);
    }
    add('topRated', topRatedTitle(l, tmdb: ref.watch(usesTmdbProvider)), _CardShape.poster, [
      for (final m in ref.watch(topRatedMoviesProvider).value ?? const <MovieItem>[])
        _movieItem(l, m, l.homeKickerAllTimeGreats),
    ]);
    add('trendingShows', l.homeTrendingSeries, _CardShape.poster, [
      for (final s in feed.trendingShows) _showItem(l, s, l.homeKickerOnAir),
    ]);
    return rows;
  }

  _TvItem _movieItem(AppLocalizations l, MovieItem m, String kicker) => _TvItem(
    id: 'm:${m.imdbId}',
    title: m.title,
    kicker: kicker,
    meta: [
      if (m.year != null) '${m.year}',
      if (m.runtimeMinutes != null && m.runtimeMinutes! > 0) l.runtimeMinutes(m.runtimeMinutes!),
      if (m.genres.isNotEmpty) m.genres.take(2).join(', '),
    ],
    rating: m.rating,
    poster: m.poster,
    backdrop: m.fanart,
    synopsis: m.synopsis.isEmpty ? null : m.synopsis,
    onOpen: (context, _) => context.push('/movie', extra: m),
    entry: LibraryEntry.movie(m),
  );

  _TvItem _showItem(AppLocalizations l, ShowItem s, String kicker) => _TvItem(
    id: 's:${s.imdbId}',
    title: s.title,
    kicker: kicker,
    meta: [
      if (s.year != null) '${s.year}',
      if (s.numSeasons > 0) l.seasonCount(s.numSeasons),
    ],
    rating: s.rating,
    poster: s.poster,
    backdrop: s.fanart,
    synopsis: s.synopsis,
    onOpen: (context, _) => context.push('/show', extra: s),
    entry: LibraryEntry.show(s),
  );

  _TvItem _newEpisodeItem(AppLocalizations l, discover.NewEpisodeItem item) {
    final s = item.show_;
    return _TvItem(
      id: 'n:${s.imdbId}',
      title: s.title,
      kicker: newEpisodeLabel(l, item),
      meta: [if (!item.premiere && item.episodeTitle.isNotEmpty) item.episodeTitle],
      rating: s.rating,
      poster: s.poster,
      backdrop: s.fanart,
      onOpen: (context, _) => context.push(
        '/show',
        extra: item.premiere ? ShowRoute(s) : ShowRoute(s, season: item.season, episode: item.episode),
      ),
      entry: LibraryEntry.show(s),
    );
  }

  _TvItem _entryItem(AppLocalizations l, LibraryEntry e) => _TvItem(
    id: 'f:${e.id}',
    title: e.title,
    kicker: rediscoverSavedLabel(l, e.stored.addedAt),
    meta: [
      if (e.year != null) '${e.year}',
      if (!e.isMovie && e.numSeasons > 0) l.seasonCount(e.numSeasons),
    ],
    rating: e.rating,
    poster: e.poster,
    backdrop: e.fanart,
    onOpen: (context, _) => openLibraryEntry(context, e),
    entry: e,
  );

  _TvItem _progressItem(AppLocalizations l, WatchProgressItem p) {
    final m = p.media;
    final episode = p.season != null && p.episode != null
        ? 'S${p.season!.toString().padLeft(2, '0')}E${p.episode!.toString().padLeft(2, '0')}'
        : null;
    return _TvItem(
      id: 'p:${p.key}',
      title: m.title,
      kicker: [
        l.homeKickerResume,
        ?episode,
        if (p.durationSecs > 0) '${formatTimestamp(p.positionSecs)} / ${formatTimestamp(p.durationSecs)}',
      ].join(' · '),
      meta: [
        if (m.year != null) '${m.year}',
        if (!m.isMovie && m.numSeasons > 0) l.seasonCount(m.numSeasons),
      ],
      rating: m.rating,
      poster: m.poster,
      backdrop: m.fanart,
      progress: p.durationSecs > 0 ? (p.positionSecs / p.durationSecs).clamp(0.0, 1.0) : null,
      onOpen: (context, ref) => resumeWatchProgress(context, ref, p),
      entry: LibraryEntry.fromStored(m),
      watch: p,
    );
  }

  @override
  Widget build(BuildContext context) {
    final feed = ref.watch(homeFeedProvider);
    final data = feed.value;
    if (data == null) {
      if (feed.hasError) {
        // An update may be what brings the source back.
        return Stack(
          children: [
            Positioned.fill(child: MetadataSourceDownView(error: feed.error!)),
            _updateButton(),
          ],
        );
      }
      return const Center(
        child: SizedBox(
          width: 24,
          height: 24,
          child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textSecondary),
        ),
      );
    }

    _rows = _buildRows(context, data);
    final focusedIndex = _focusedIndex;
    if (focusedIndex != _lastFocusedIndex) {
      // A row appeared or went above the focused one: keep that row in place.
      final animate = _lastFocusedIndex != null && _rows.any((r) => r.id == _focusedRow);
      _lastFocusedIndex = focusedIndex;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _syncVertical(animate: animate);
      });
    }
    final hero = _heroItem;

    return Stack(
      children: [
        Positioned(
          right: 0,
          top: 0,
          width: 660,
          height: 371,
          child: TvHeroBackdrop(url: hero?.backdrop ?? hero?.poster, fallback: hero?.poster),
        ),
        Positioned(
          left: TvMetrics.pageInset,
          top: 52,
          width: 470,
          child: hero == null ? const SizedBox.shrink() : _Hero(item: hero),
        ),
        Positioned(
          left: 0,
          right: 0,
          top: _rowsTop,
          bottom: 0,
          child: ClipRect(
            child: Focus(
              canRequestFocus: false,
              skipTraversal: true,
              onKeyEvent: _onKey,
              child: SingleChildScrollView(
                controller: _vScroll,
                physics: const NeverScrollableScrollPhysics(),
                clipBehavior: Clip.none,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    for (final (i, row) in _rows.indexed)
                      _TvRow(
                        key: ValueKey(row.id),
                        row: row,
                        state: _stateOf(row.id),
                        focusedRow: i == focusedIndex,
                        autofocusFirst: i == 0,
                        onFocus: (col) => _onCardFocus(row.id, col),
                        onOpen: (item) => item.onOpen(context, ref),
                        onActions: _showActions,
                      ),
                    // Room for the last row to come up to the top.
                    const SizedBox(height: 540 - _rowsTop),
                  ],
                ),
              ),
            ),
          ),
        ),
        _updateButton(onLeave: _rows.isEmpty ? null : _leaveUpdateButton),
      ],
    );
  }
}

class _Hero extends StatelessWidget {
  const _Hero({required this.item});

  final _TvItem item;

  @override
  Widget build(BuildContext context) {
    const dot = Text('·', style: TextStyle(color: TvColors.textSoft, fontSize: PhoenixType.bodyLarge));
    final meta = <Widget>[
      for (final m in item.meta)
        Text(m, style: const TextStyle(color: TvColors.textSoft, fontSize: PhoenixType.bodyLarge)),
      if (item.rating != null && item.rating! > 0)
        Text(
          '★ ${item.rating!.toStringAsFixed(1)}',
          style: const TextStyle(color: PhoenixColors.rating, fontSize: PhoenixType.bodyLarge, fontWeight: FontWeight.w700),
        ),
    ];
    return AnimatedSwitcher(
      duration: const Duration(milliseconds: 160),
      layoutBuilder: (current, previous) => fadingLayers(current, previous, alignment: Alignment.topLeft),
      child: Column(
        key: ValueKey(item.id),
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            item.kicker.toUpperCase(),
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
          Text(
            item.title,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: PhoenixType.jumbo,
              fontWeight: FontWeight.w900,
              height: 1.05,
              letterSpacing: -1,
            ),
          ),
          UpcomingBadge(
            release: item.entry.stored.comesOut,
            dated: true,
            padding: const EdgeInsets.only(top: 12),
          ),
          if (meta.isNotEmpty) ...[
            const SizedBox(height: 12),
            Wrap(
              spacing: 10,
              runSpacing: 4,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                for (final (i, w) in meta.indexed) ...[if (i > 0) dot, w],
              ],
            ),
          ],
          if (item.synopsis != null) ...[
            const SizedBox(height: 12),
            Text(
              item.synopsis!,
              maxLines: 3,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(color: TvColors.synopsis, fontSize: PhoenixType.bodyLarge, height: 1.45),
            ),
          ],
        ],
      ),
    );
  }
}

class _TvRow extends StatelessWidget {
  const _TvRow({
    super.key,
    required this.row,
    required this.state,
    required this.focusedRow,
    required this.autofocusFirst,
    required this.onFocus,
    required this.onOpen,
    required this.onActions,
  });

  final _TvRowData row;
  final _RowState state;
  final bool focusedRow;
  final bool autofocusFirst;
  final ValueChanged<int> onFocus;
  final ValueChanged<_TvItem> onOpen;
  final ValueChanged<_TvItem> onActions;

  @override
  Widget build(BuildContext context) {
    final size = _cardSize(row.shape);
    return SizedBox(
      height: row.height,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            height: _rowTitleHeight,
            // Large text is higher than this: into the gap below instead of cut.
            child: OverflowBox(
              maxHeight: _rowTitleHeight + 2 * _rowTitleGap,
              child: Padding(
                padding: const EdgeInsets.only(left: TvMetrics.pageInset),
                child: Row(
                  children: [
                    Text(
                      row.title,
                      style: TextStyle(
                        color: focusedRow ? PhoenixColors.textPrimary : TvColors.textSoft,
                        fontSize: PhoenixType.lead,
                        fontWeight: FontWeight.w700,
                      ),
                    ),
                    if (row.id == 'picks')
                      const Flexible(child: LibraryProgressLine(padding: EdgeInsets.only(left: 18))),
                  ],
                ),
              ),
            ),
          ),
          const SizedBox(height: _rowTitleGap),
          SizedBox(
            height: size.height,
            child: ListView.separated(
              controller: state.scroll,
              scrollDirection: Axis.horizontal,
              physics: const NeverScrollableScrollPhysics(),
              clipBehavior: Clip.none,
              padding: const EdgeInsets.only(left: TvMetrics.pageInset, right: TvMetrics.safeRight),
              itemCount: row.items.length,
              separatorBuilder: (_, _) => const SizedBox(width: TvMetrics.cardGap),
              itemBuilder: (context, i) {
                final personal = row.id == 'picks' || row.id == 'showPicks';
                final id = row.items[i].entry.id;
                final card = _TvCard(
                  item: row.items[i],
                  shape: row.shape,
                  focusNode: state.node(i),
                  autofocus: autofocusFirst && i == 0,
                  dim: focusedRow ? 0.72 : 0.5,
                  onFocus: () => onFocus(i),
                  onOpen: () {
                    if (personal) pickActivity.note(id, opened: true);
                    onOpen(row.items[i]);
                  },
                  onActions: () => onActions(row.items[i]),
                );
                return personal ? VisiblePick(id: id, child: card) : card;
              },
            ),
          ),
        ],
      ),
    );
  }
}

class _TvCard extends StatefulWidget {
  const _TvCard({
    required this.item,
    required this.shape,
    required this.focusNode,
    required this.autofocus,
    required this.dim,
    required this.onFocus,
    required this.onOpen,
    required this.onActions,
  });

  final _TvItem item;
  final _CardShape shape;
  final FocusNode focusNode;
  final bool autofocus;

  /// Opacity when not focused.
  final double dim;
  final VoidCallback onFocus;
  final VoidCallback onOpen;
  final VoidCallback onActions;

  @override
  State<_TvCard> createState() => _TvCardState();
}

class _TvCardState extends State<_TvCard> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final item = widget.item;
    final size = _cardSize(widget.shape);
    final landscape = widget.shape == _CardShape.landscape;
    final arts = landscape ? [?item.backdrop, ?item.poster] : [?item.poster, ?item.backdrop];
    final art = arts.firstOrNull;
    final radius = BorderRadius.circular(PhoenixRadius.sm);

    final card = ClipRRect(
      borderRadius: radius,
      child: SizedBox.fromSize(
        size: size,
        child: Stack(
          fit: StackFit.expand,
          children: [
            const ColoredBox(color: PhoenixColors.bgElevated),
            if (art != null)
              TvArt(urls: arts, memCacheWidth: landscape ? 400 : 240),
            // Watched / favorite marks on poster cards, as on desktop and phones
            // (Continue watching shows its progress instead).
            if (!landscape && item.watch == null)
              TvPosterMarks(id: item.entry.id, release: item.entry.stored.comesOut, hasArt: art != null)
            else
              TvTopUpcoming(release: item.entry.stored.comesOut),
            if (art == null && !landscape && item.watch == null)
              TvCardTitle(id: item.entry.id, title: item.title)
            else if (landscape || art == null) ...[
              if (landscape)
                const DecoratedBox(
                  decoration: BoxDecoration(
                    gradient: LinearGradient(
                      begin: Alignment.bottomCenter,
                      end: Alignment.topCenter,
                      stops: [0.0, 0.6],
                      colors: [Color(0xB3000000), Color(0x00000000)],
                    ),
                  ),
                ),
              Positioned(
                left: 10,
                right: 10,
                bottom: item.progress != null ? 12 : 9,
                child: Text(
                  item.title,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.body,
                    fontWeight: FontWeight.w700,
                    shadows: [Shadow(color: Color(0xB3000000), blurRadius: 8)],
                  ),
                ),
              ),
            ],
            if (item.progress != null)
              Positioned(
                left: 0,
                right: 0,
                bottom: 0,
                height: 4,
                child: ColoredBox(
                  color: const Color(0x40FFFFFF),
                  child: FractionallySizedBox(
                    alignment: Alignment.centerLeft,
                    widthFactor: item.progress,
                    child: const ColoredBox(color: PhoenixColors.accent),
                  ),
                ),
              ),
          ],
        ),
      ),
    );

    return Semantics(
      button: true,
      label: item.title,
      child: GestureDetector(
        onTap: widget.onOpen,
        onLongPress: widget.onActions,
        child: TvFocusable(
          focusNode: widget.focusNode,
          autofocus: widget.autofocus,
          ring: false,
          scrollIntoView: false,
          onActivate: widget.onOpen,
          onLongActivate: widget.onActions,
          onFocusChange: (f) {
            setState(() => _focused = f);
            if (f) widget.onFocus();
          },
          child: AnimatedOpacity(
            opacity: _focused ? 1 : widget.dim,
            duration: const Duration(milliseconds: 140),
            child: AnimatedScale(
              scale: _focused ? TvMetrics.focusScale : 1,
              duration: const Duration(milliseconds: 140),
              curve: Curves.easeOutCubic,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  borderRadius: radius,
                  boxShadow: _focused
                      ? const [BoxShadow(color: Color(0xBF000000), blurRadius: 32, offset: Offset(0, 14))]
                      : null,
                ),
                child: TvFocusRing(focused: _focused, radius: PhoenixRadius.sm, outside: true, child: card),
              ),
            ),
          ),
        ),
      ),
    );
  }
}
