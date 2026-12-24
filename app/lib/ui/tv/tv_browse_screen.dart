import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../features/diagnostics/presentation/phoenix_error_text.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/types.dart';
import '../desktop/desktop_browse_screen.dart' show BrowseEndListener;
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_theme.dart';
import 'tv_browse_filters.dart';
import 'tv_movie_screen.dart' show TvPosterArt, TvRatingText, TvTitleBlock, showTvTitleActions;
import 'tv_poster_marks.dart';
import 'tv_shell.dart' show TvShellScope;
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// Titles in a row.
const int _columns = 6;

/// Where the details of the focused title start, below the Filters button.
const double _heroTop = TvMetrics.safeTop + TvButton.height + 14;

/// Where the grid starts, below the details.
const double _gridTop = 256;

/// Room above the first row for a focused card to grow and show its ring.
const double _gridPad = 16;

/// Space between two rows.
const double _rowGap = 26;

/// How long the focus rests on a title before its backdrop loads: holding
/// Down past fifty titles must not load fifty backdrops.
const _backdropDelay = Duration(milliseconds: 220);

/// What the page shows below its first line.
enum _Phase { loading, titles, empty, failed }

/// The Movies and Series lists on Android TV: six posters a row, the details
/// of the focused title on top and one Filters button.
///
/// The focused row is always the top one, the next peeks in below. Up from the
/// first row reaches Filters, Left in the first column opens the side rail,
/// and Back further down returns to the first title.
class TvBrowseScreen extends ConsumerStatefulWidget {
  const TvBrowseScreen({super.key, required this.kind});

  final BrowseKind kind;

  @override
  ConsumerState<TvBrowseScreen> createState() => _TvBrowseScreenState();
}

class _TvBrowseScreenState extends ConsumerState<TvBrowseScreen> {
  final _scroll = ScrollController(keepScrollOffset: false);
  final _filtersNode = FocusNode(debugLabel: 'tv-filters');
  final _retryNode = FocusNode(debugLabel: 'tv-retry');
  final _nodes = <FocusNode>[];

  /// The title the details describe: the focused one, or the last that was.
  /// Notifiers, so moving the focus does not rebuild the grid.
  final _selected = ValueNotifier<int>(0);

  /// The title that has the remote's focus, null when none has.
  final _focused = ValueNotifier<int?>(null);

  /// The title whose backdrop shows (follows [_selected] after a moment).
  final _backdrop = ValueNotifier<int>(0);
  Timer? _backdropTimer;

  /// The remote may go to the Filters button. Not from the start: the page
  /// opens on its first title, and the shell focuses what is at the top left.
  bool _filtersReachable = false;

  BrowseQuery? _query;
  _Phase _phase = _Phase.loading;
  List<Object> _items = const [];
  double _rowExtent = 1;

  @override
  void dispose() {
    _backdropTimer?.cancel();
    _scroll.dispose();
    _filtersNode.dispose();
    _retryNode.dispose();
    for (final n in _nodes) {
      n.dispose();
    }
    _selected.dispose();
    _focused.dispose();
    _backdrop.dispose();
    super.dispose();
  }

  FocusNode _node(int i) {
    while (_nodes.length <= i) {
      _nodes.add(FocusNode(debugLabel: 'tv-title-${_nodes.length}'));
    }
    return _nodes[i];
  }

  double _offsetOf(int index) => (index ~/ _columns * _rowExtent).clamp(0.0, _scroll.position.maxScrollExtent);

  void _onTitleFocus(int i, bool focused) {
    if (!focused) {
      if (_focused.value == i) _focused.value = null;
      return;
    }
    _focused.value = i;
    _selected.value = i;
    if (!_filtersReachable) setState(() => _filtersReachable = true);
    _backdropTimer?.cancel();
    _backdropTimer = Timer(_backdropDelay, () => _backdrop.value = i);
    if (!_scroll.hasClients) return;
    final target = _offsetOf(i);
    if (target == _scroll.offset) return;
    unawaited(_scroll.animateTo(target, duration: const Duration(milliseconds: 220), curve: Curves.easeOutCubic));
  }

  void _focusTitle(int i) {
    final node = _node(i);
    if (node.context?.mounted ?? false) {
      node.requestFocus();
      return;
    }
    // Not built (far away in the list): go there first.
    if (_scroll.hasClients) _scroll.jumpTo(_offsetOf(i));
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && (node.context?.mounted ?? false)) node.requestFocus();
    });
  }

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent || _items.isEmpty) return KeyEventResult.ignored;
    final key = event.logicalKey;
    final last = _items.length - 1;
    final i = _focused.value;
    if (i == null) {
      if (!_filtersNode.hasPrimaryFocus) return KeyEventResult.ignored;
      if (key == LogicalKeyboardKey.arrowDown) {
        _focusTitle(math.min(_selected.value, last));
        return KeyEventResult.handled;
      }
      // Nothing beside or above it. (Left is the shell's: it opens the rail.)
      final stays = key == LogicalKeyboardKey.arrowRight || key == LogicalKeyboardKey.arrowUp;
      return stays ? KeyEventResult.handled : KeyEventResult.ignored;
    }
    final column = i % _columns;
    switch (key) {
      case LogicalKeyboardKey.arrowRight:
        if (column < _columns - 1 && i < last) _focusTitle(i + 1);
      case LogicalKeyboardKey.arrowLeft:
        if (column > 0) {
          _focusTitle(i - 1);
        } else {
          final shell = TvShellScope.maybeOf(context);
          if (shell == null) return KeyEventResult.ignored;
          shell.openRail();
        }
      case LogicalKeyboardKey.arrowDown:
        // A last row that is shorter: its last title.
        if (i ~/ _columns < last ~/ _columns) _focusTitle(math.min(i + _columns, last));
      case LogicalKeyboardKey.arrowUp:
        if (i >= _columns) {
          _focusTitle(i - _columns);
        } else {
          _filtersNode.requestFocus();
        }
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  Future<void> _openFilters() async {
    // Its button gets the focus back, also when it was only open meanwhile.
    if (!_filtersReachable) setState(() => _filtersReachable = true);
    await showTvBrowseFilters(context, widget.kind);
  }

  /// Notes what the list shows now. A new list starts at its first title, and
  /// the remote always has somewhere to start: that title, Filters when there
  /// is none, Retry when loading failed.
  void _sync(BrowseQuery query, AsyncValue<BrowsePage> page, List<Object> items) {
    final newList = query != _query;
    final phase = items.isNotEmpty
        ? _Phase.titles
        : page.isLoading
        ? _Phase.loading
        : page.hasError
        ? _Phase.failed
        : _Phase.empty;
    final changed = newList || phase != _phase;
    _query = query;
    _phase = phase;
    _items = items;
    if (!changed) return;
    _backdropTimer?.cancel();
    // After this frame: listeners of these notifiers are being built now.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      if (newList) {
        _selected.value = 0;
        _backdrop.value = 0;
        if (_scroll.hasClients) _scroll.jumpTo(0);
      }
      switch (phase) {
        case _Phase.titles:
          tvFocusIfNothingFocused(context, _node(math.min(_selected.value, _items.length - 1)));
        case _Phase.empty:
          tvFocusIfNothingFocused(context, _filtersNode);
        case _Phase.failed:
          // The shell put the focus on Filters while the page was loading.
          if (!_filtersReachable && _filtersNode.hasPrimaryFocus) _filtersNode.unfocus();
          tvFocusIfNothingFocused(context, _retryNode);
        case _Phase.loading:
          break;
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final kind = widget.kind;
    final filter = ref.watch(browseFilterProvider(kind));
    final tmdb = ref.watch(usesTmdbProvider);
    final query = filter.toQuery(kind, tmdb: tmdb);
    final page = ref.watch(browseProvider(query));
    final years = ref.watch(yearsProvider(kind)).value ?? const <String>[];
    final studios = tmdb ? ref.watch(studiosProvider(kind)).value ?? const <StudioItem>[] : const <StudioItem>[];
    final items = page.value?.items ?? const <Object>[];
    _sync(query, page, items);
    final searching = filter.keywords.isNotEmpty;

    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: _onKey,
      child: ValueListenableBuilder(
        valueListenable: _focused,
        builder: (context, focused, child) => PopScope(
          canPop: focused == null || focused < _columns,
          onPopInvokedWithResult: (didPop, _) {
            if (!didPop) _focusTitle(0);
          },
          child: child!,
        ),
        child: Stack(
          children: [
            Positioned(
              right: 0,
              top: 0,
              width: 600,
              height: 338,
              child: ValueListenableBuilder(
                valueListenable: _backdrop,
                builder: (_, i, _) {
                  final item = i < items.length ? _TitleInfo.of(l, items[i]) : null;
                  return TvHeroBackdrop(url: item?.fanart ?? item?.poster, fallback: item?.poster);
                },
              ),
            ),
            Positioned(
              left: TvMetrics.pageInset,
              right: TvMetrics.safeRight,
              top: TvMetrics.safeTop,
              height: TvButton.height,
              child: Row(
                children: [
                  Text(
                    kind == BrowseKind.movies ? l.navMovies : l.navSeries,
                    style: const TextStyle(
                      color: PhoenixColors.textPrimary,
                      fontSize: PhoenixType.title,
                      fontWeight: FontWeight.w800,
                    ),
                  ),
                  const SizedBox(width: 18),
                  ExcludeFocus(
                    excluding: items.isNotEmpty && !_filtersReachable,
                    // A search ignores the filters: the button clears it.
                    child: TvButton(
                      focusNode: _filtersNode,
                      icon: searching ? Icons.close_rounded : Icons.filter_list_rounded,
                      label: searching ? l.clearSearch : l.filters,
                      onPressed: searching ? ref.read(browseFilterProvider(kind).notifier).clearSearch : _openFilters,
                    ),
                  ),
                  const SizedBox(width: 18),
                  Flexible(
                    child: Text(
                      browseHeading(
                        l,
                        filter,
                        tmdb: tmdb,
                        year: tmdb ? query.year : query.year ?? years.firstOrNull,
                        studioName: studioNameOf(query.studio, studios),
                      ),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: TvColors.textSoft, fontSize: PhoenixType.bodyLarge),
                    ),
                  ),
                ],
              ),
            ),
            if (items.isNotEmpty) ...[
              Positioned(
                left: TvMetrics.pageInset,
                top: _heroTop,
                width: 500,
                height: _gridTop - _heroTop,
                child: ValueListenableBuilder(
                  valueListenable: _selected,
                  builder: (_, i, _) => _Details(item: _TitleInfo.of(l, items[math.min(i, items.length - 1)])),
                ),
              ),
              Positioned(left: 0, right: 0, top: _gridTop, bottom: 0, child: _grid(l, query, items)),
            ] else
              Positioned.fill(top: _heroTop, child: Center(child: _state(l, query, page))),
          ],
        ),
      ),
    );
  }

  Widget _grid(AppLocalizations l, BrowseQuery query, List<Object> items) => LayoutBuilder(
    builder: (context, constraints) {
      const gaps = (_columns - 1) * TvMetrics.cardGap;
      final width = (constraints.maxWidth - TvMetrics.pageInset - TvMetrics.safeRight - gaps) / _columns;
      final size = Size(width, width * 1.5);
      _rowExtent = size.height + _rowGap;
      return ClipRect(
        child: BrowseEndListener(
          // Two screens ahead: a held Down key moves several rows a second.
          ahead: (m) => m.viewportDimension + 4 * _rowExtent,
          onNearEnd: () => ref.read(browseProvider(query).notifier).loadMore(),
          child: ListView.builder(
            controller: _scroll,
            physics: const NeverScrollableScrollPhysics(),
            clipBehavior: Clip.none,
            itemExtent: _rowExtent,
            scrollCacheExtent: ScrollCacheExtent.pixels(2 * _rowExtent),
            // Below the last row: room for it to come up to the top.
            padding: EdgeInsets.only(top: _gridPad, bottom: math.max(0, constraints.maxHeight - _gridPad - _rowExtent)),
            itemCount: (items.length / _columns).ceil(),
            itemBuilder: (context, row) => Padding(
              padding: const EdgeInsets.only(left: TvMetrics.pageInset, bottom: _rowGap),
              child: Row(
                children: [
                  for (var i = row * _columns; i < math.min(items.length, (row + 1) * _columns); i++) ...[
                    if (i % _columns > 0) const SizedBox(width: TvMetrics.cardGap),
                    _Poster(
                      item: _TitleInfo.of(l, items[i]),
                      size: size,
                      focusNode: _node(i),
                      onFocusChange: (f) => _onTitleFocus(i, f),
                      onOpen: () => _open(items[i]),
                      onActions: () => unawaited(showTvTitleActions(this.context, ref, _entryOf(items[i]))),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      );
    },
  );

  /// Loading, nothing found or an error, where the grid would be.
  Widget _state(AppLocalizations l, BrowseQuery query, AsyncValue<BrowsePage> page) => page.when(
    loading: () => const SizedBox(
      width: 24,
      height: 24,
      child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textSecondary),
    ),
    error: (e, _) => Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        const Icon(Icons.cloud_off_rounded, size: 40, color: PhoenixColors.textMuted),
        const SizedBox(height: 14),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: TvMetrics.safeRight),
          child: PhoenixErrorText.error(e, source: 'browse', center: true),
        ),
        const SizedBox(height: 20),
        TvButton(
          focusNode: _retryNode,
          icon: Icons.refresh_rounded,
          label: l.retry,
          onPressed: () => ref.invalidate(browseProvider(query)),
        ),
      ],
    ),
    data: (_) => Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        const Icon(Icons.search_off_rounded, size: 40, color: PhoenixColors.textMuted),
        const SizedBox(height: 14),
        Text(l.nothingFound, style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.lead)),
        const SizedBox(height: 6),
        Text(
          l.nothingFoundHint,
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.bodyLarge),
        ),
      ],
    ),
  );

  void _open(Object item) =>
      unawaited(context.push(item is MovieItem ? '/movie' : '/show', extra: item));
}

LibraryEntry _entryOf(Object item) =>
    item is MovieItem ? LibraryEntry.movie(item) : LibraryEntry.show(item as ShowItem);

/// What the page shows of a list entry ([MovieItem] or [ShowItem]).
class _TitleInfo {
  const _TitleInfo({
    required this.id,
    required this.title,
    required this.meta,
    this.rating,
    this.poster,
    this.fanart,
    this.synopsis = '',
  });

  factory _TitleInfo.of(AppLocalizations l, Object item) => switch (item) {
    MovieItem m => _TitleInfo(
      id: m.imdbId,
      title: m.title,
      meta: [
        if (m.year != null) '${m.year}',
        if (m.runtimeMinutes != null && m.runtimeMinutes! > 0) l.runtimeMinutes(m.runtimeMinutes!),
        if (m.genres.isNotEmpty) m.genres.take(2).map((g) => genreLabel(l, g)).join(', '),
      ],
      rating: m.rating,
      poster: m.poster,
      fanart: m.fanart,
      synopsis: m.synopsis,
    ),
    ShowItem s => _TitleInfo(
      id: s.imdbId,
      title: s.title,
      meta: [
        if (s.year != null) '${s.year}',
        // Search hits don't carry a season count (0): show nothing then.
        if (s.numSeasons > 0) l.seasonCount(s.numSeasons),
      ],
      rating: s.rating,
      poster: s.poster,
      fanart: s.fanart,
      synopsis: s.synopsis ?? '',
    ),
    _ => throw ArgumentError.value(item),
  };

  final String id;
  final String title;

  /// Year, runtime or seasons, genres (the rating is shown on its own).
  final List<String> meta;
  final double? rating;
  final String? poster;
  final String? fanart;
  final String synopsis;
}

/// The focused title's name, facts and synopsis.
class _Details extends StatelessWidget {
  const _Details({required this.item});

  final _TitleInfo item;

  @override
  Widget build(BuildContext context) => ClipRect(
    child: AnimatedSwitcher(
      duration: const Duration(milliseconds: 160),
      layoutBuilder: (current, previous) => Stack(children: [...previous, ?current]),
      child: OverflowBox(
        key: ValueKey(item.id),
        alignment: Alignment.topLeft,
        maxHeight: double.infinity,
        child: TvTitleBlock(
          compact: true,
          title: item.title,
          meta: [
            for (final m in item.meta) Text(m),
            if (item.rating != null && item.rating! > 0) TvRatingText(item.rating!),
          ],
          synopsis: item.synopsis,
        ),
      ),
    ),
  );
}

/// One poster of the grid. It keeps its own focus look, so moving the focus
/// redraws two posters and not the page.
class _Poster extends StatefulWidget {
  const _Poster({
    required this.item,
    required this.size,
    required this.focusNode,
    required this.onFocusChange,
    required this.onOpen,
    required this.onActions,
  });

  final _TitleInfo item;
  final Size size;
  final FocusNode focusNode;
  final ValueChanged<bool> onFocusChange;
  final VoidCallback onOpen;
  final VoidCallback onActions;

  @override
  State<_Poster> createState() => _PosterState();
}

class _PosterState extends State<_Poster> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final item = widget.item;
    return Semantics(
      button: true,
      label: item.title,
      excludeSemantics: true,
      child: GestureDetector(
        onTap: widget.onOpen,
        onLongPress: widget.onActions,
        child: TvFocusable(
          focusNode: widget.focusNode,
          ring: false,
          scrollIntoView: false,
          onActivate: widget.onOpen,
          onLongActivate: widget.onActions,
          onFocusChange: (f) {
            setState(() => _focused = f);
            widget.onFocusChange(f);
          },
          child: TvCardFrame(
            focused: _focused,
            size: widget.size,
            child: Stack(
              fit: StackFit.expand,
              children: [
                TvPosterArt(title: item.title, urls: [?item.poster, ?item.fanart]),
                TvPosterMarks(id: item.id),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
