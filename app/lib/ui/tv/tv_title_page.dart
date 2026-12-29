import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/release.dart';
import '../../features/browse/application/title_details.dart';
import '../../features/search/application/search_session.dart' show SearchRow;
import '../../features/search/presentation/search_row_view.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/types.dart';
import '../desktop/desktop_browse_screen.dart' show BrowseEndListener;
import '../theme/phoenix_fade.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_poster_marks.dart';
import '../theme/phoenix_theme.dart';
import 'tv_movie_screen.dart' show TvPosterArt, TvRatingText, TvTitleBlock;
import 'tv_poster_marks.dart';
import 'tv_shell.dart' show TvShellScope;
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// Titles in a row.
const int kTvTitleColumns = 6;

/// Where the details of the focused title start, below the first line.
const double _heroTop = TvMetrics.safeTop + TvButton.height + 14;

/// Where the grid starts, below the details.
const double _gridTop = 256;

/// Room above the first row for a focused card to grow and show its ring.
const double _gridPad = 16;

/// Space between two rows.
const double _rowGap = 26;

/// Height of a section's heading, above its first row.
const double _headingHeight = 38;

/// How long the focus rests on a title before its backdrop and missing details
/// load: holding Down past fifty titles must not load fifty of them.
const _restDelay = Duration(milliseconds: 220);

/// Titles that belong together in a [TvTitlePage].
class TvTitleSection {
  const TvTitleSection({required this.items, this.heading, this.tile});

  /// [MovieItem]s, [ShowItem]s, [LibraryEntry]s, title rows of the search
  /// ([SearchRow]) or [TvTitleTile]s.
  final List<Object> items;
  final String? heading;

  /// A card after the last title.
  final TvTitleTile? tile;
}

/// A card that does something else than open a title ("Show all movies", a
/// theme).
class TvTitleTile {
  const TvTitleTile({required this.icon, required this.label, required this.onPressed});

  final IconData icon;
  final String label;
  final VoidCallback onPressed;
}

/// A page of titles on Android TV: a first line with one control, the details
/// of the focused title and below them six posters a row.
///
/// The focused row is always the top one, the next peeks in below. Up from the
/// first row reaches the control in the first line, Left in the first column
/// opens the side rail, and Back further down returns to the first title.
class TvTitlePage extends StatefulWidget {
  const TvTitlePage({
    super.key,
    required this.list,
    required this.sections,
    required this.header,
    required this.headerNode,
    required this.placeholder,
    required this.onOpen,
    required this.onActions,
    this.emptyFocus,
    this.onNearEnd,
    this.paginationKey,
    this.startsOnHeader = false,
    this.coveredHeight = 0,
  });

  /// What the titles are of (a query, a filter): another value is a new list,
  /// which starts at its first title.
  final Object list;
  final List<TvTitleSection> sections;

  /// The first line; [headerNode] is its control.
  final Widget header;
  final FocusNode headerNode;

  /// Shown instead of details and grid when there are no titles.
  final Widget placeholder;

  /// Gets the focus when there are no titles; null while they load.
  final FocusNode? emptyFocus;

  /// The end of the titles is near: load more.
  final VoidCallback? onNearEnd;

  /// Changes when the underlying paged state transitions so short grids whose
  /// scroll extent did not change still re-check [onNearEnd].
  final Object? paginationKey;

  /// The page starts on [headerNode] instead of the first title.
  final bool startsOnHeader;

  /// How much of the screen's bottom a keyboard covers. The details then make
  /// room, so that the first titles show above it.
  final double coveredHeight;

  /// OK on a title, and OK held on it. Both end when the user is back here.
  final Future<void> Function(Object item) onOpen;
  final Future<void> Function(Object item) onActions;

  @override
  State<TvTitlePage> createState() => _TvTitlePageState();
}

/// A place in the grid: a title or a tile.
class _Cell {
  const _Cell({required this.row, required this.column, this.item, this.tile});

  final int row;
  final int column;
  final Object? item;
  final TvTitleTile? tile;

  /// Tells two places apart, also after the list changed.
  String get id => switch (item) {
    MovieItem m => m.imdbId,
    ShowItem s => s.imdbId,
    LibraryEntry e => e.id,
    SearchRow r => r.id,
    _ => 'tile:${tile?.label}',
  };
}

class _Row {
  const _Row({required this.first, required this.count, this.heading});

  /// Index of its first cell.
  final int first;
  final int count;
  final String? heading;
}

class _TvTitlePageState extends State<TvTitlePage> {
  final _scroll = ScrollController(keepScrollOffset: false);
  final _nodes = <FocusNode>[];

  /// The cell the details describe: the focused one, or the last that was.
  /// Notifiers, so moving the focus does not rebuild the grid.
  final _selected = ValueNotifier<int>(0);

  /// The cell that has the remote's focus, null when none has.
  final _focused = ValueNotifier<int?>(null);

  /// The cell the focus rests on (follows [_selected] after a moment).
  final _rested = ValueNotifier<int>(0);
  Timer? _restTimer;

  /// The remote may go to the first line. Not from the start: the page opens
  /// on its first title, and the shell focuses what is at the top left.
  bool _headerReachable = false;

  /// The remote has been on a title of this list: the page keeps its place.
  bool _visited = false;

  TvTitlePage? _synced;
  FocusNode? _emptyFocus;
  List<_Cell> _cells = const [];
  List<_Row> _rows = const [];
  double _rowExtent = 1;

  @override
  void dispose() {
    _restTimer?.cancel();
    _scroll.dispose();
    for (final n in _nodes) {
      n.dispose();
    }
    _selected.dispose();
    _focused.dispose();
    _rested.dispose();
    super.dispose();
  }

  FocusNode _node(int i) {
    while (_nodes.length <= i) {
      _nodes.add(FocusNode(debugLabel: 'tv-title-${_nodes.length}'));
    }
    return _nodes[i];
  }

  double _extentOf(int row) => _rowExtent + (_rows[row].heading == null ? 0 : _headingHeight);

  double _offsetOf(int index) {
    var offset = 0.0;
    for (var row = 0; row < _cells[index].row; row++) {
      offset += _extentOf(row);
    }
    return offset.clamp(0.0, _scroll.position.maxScrollExtent);
  }

  void _onTitleFocus(int i, bool focused) {
    if (!focused) {
      if (_focused.value == i) _focused.value = null;
      return;
    }
    _visited = true;
    _focused.value = i;
    _selected.value = i;
    if (!_headerReachable) setState(() => _headerReachable = true);
    _restTimer?.cancel();
    _restTimer = Timer(_restDelay, () => _rested.value = i);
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
    if (event is KeyUpEvent || _cells.isEmpty) return KeyEventResult.ignored;
    final key = event.logicalKey;
    final i = _focused.value;
    if (i == null) {
      if (!widget.headerNode.hasPrimaryFocus) return KeyEventResult.ignored;
      if (key == LogicalKeyboardKey.arrowDown) {
        _focusTitle(math.min(_selected.value, _cells.length - 1));
        return KeyEventResult.handled;
      }
      // Nothing beside or above it. (Left is the shell's: it opens the rail.)
      final stays = key == LogicalKeyboardKey.arrowRight || key == LogicalKeyboardKey.arrowUp;
      return stays ? KeyEventResult.handled : KeyEventResult.ignored;
    }
    final cell = _cells[i];
    // A row that is shorter: its last title.
    int inRow(int row) => _rows[row].first + math.min(cell.column, _rows[row].count - 1);
    switch (key) {
      case LogicalKeyboardKey.arrowRight:
        if (cell.column < _rows[cell.row].count - 1) _focusTitle(i + 1);
      case LogicalKeyboardKey.arrowLeft:
        if (cell.column > 0) {
          _focusTitle(i - 1);
        } else {
          final shell = TvShellScope.maybeOf(context);
          if (shell == null) return KeyEventResult.ignored;
          shell.openRail();
        }
      case LogicalKeyboardKey.arrowDown:
        if (cell.row < _rows.length - 1) _focusTitle(inRow(cell.row + 1));
      case LogicalKeyboardKey.arrowUp:
        if (cell.row > 0) {
          _focusTitle(inRow(cell.row - 1));
        } else {
          widget.headerNode.requestFocus();
        }
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  void _layOut(List<TvTitleSection> sections) {
    final cells = <_Cell>[];
    final rows = <_Row>[];
    for (final section in sections) {
      final count = section.items.length + (section.tile == null ? 0 : 1);
      for (var first = 0; first < count; first += kTvTitleColumns) {
        rows.add(
          _Row(
            first: cells.length,
            count: math.min(kTvTitleColumns, count - first),
            heading: first == 0 ? section.heading : null,
          ),
        );
        for (var i = first; i < math.min(count, first + kTvTitleColumns); i++) {
          final item = i < section.items.length ? section.items[i] : section.tile;
          cells.add(
            _Cell(
              row: rows.length - 1,
              column: i - first,
              item: item is TvTitleTile ? null : item,
              tile: item is TvTitleTile ? item : null,
            ),
          );
        }
      }
    }
    _cells = cells;
    _rows = rows;
  }

  /// Where the title the details describe is after a change of the same list:
  /// titles are added above it (a sync) or it is gone itself, and the one that
  /// took its place is next. The first title as long as the remote was on none.
  int _placeAfterChange(List<_Cell> before) {
    final at = _selected.value;
    if (!_visited || _cells.isEmpty || at >= before.length) return 0;
    final id = before[at].id;
    if (at < _cells.length && _cells[at].id == id) return at;
    final now = _cells.indexWhere((c) => c.id == id);
    return now >= 0 ? now : math.min(at, _cells.length - 1);
  }

  /// Notes what the page shows now. A new list starts at its first title, and
  /// the remote always has somewhere to start: that title, or
  /// [TvTitlePage.emptyFocus] when there is none.
  void _sync() {
    if (identical(widget, _synced)) return;
    final newList = widget.list != _synced?.list;
    final before = _cells;
    _synced = widget;
    if (newList) _visited = false;
    _layOut(widget.sections);
    final at = newList ? 0 : _placeAfterChange(before);
    final moved = at != _selected.value;
    final emptyFocus = _cells.isEmpty ? widget.emptyFocus : null;
    final changed = newList || moved || before.isNotEmpty != _cells.isNotEmpty || emptyFocus != _emptyFocus;
    _emptyFocus = emptyFocus;
    if (!changed) return;
    // A panel was opened while the titles were loading: its button gets the
    // focus back when it closes.
    if (_cells.isNotEmpty && !_headerReachable && !isOnTopScreen(context)) _headerReachable = true;
    _restTimer?.cancel();
    // After this frame: listeners of these notifiers are being built now.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      final hadFocus = _focused.value != null;
      if (newList || moved) {
        _selected.value = at;
        _rested.value = at;
        if (_cells.isNotEmpty && _scroll.hasClients) _scroll.jumpTo(_offsetOf(at));
      }
      if (_cells.isEmpty) _focused.value = null;
      if (_cells.isNotEmpty) {
        if (moved && hadFocus && !newList) {
          _focusTitle(at);
        } else if (newList && widget.startsOnHeader) {
          tvFocusIfNothingFocused(context, widget.headerNode);
        } else {
          tvFocusIfNothingFocused(context, _node(at));
        }
      } else if (emptyFocus != null) {
        // The shell put the focus on the first line while the titles loaded.
        final header = widget.headerNode;
        if (!_headerReachable && header != emptyFocus && header.hasPrimaryFocus) header.unfocus();
        tvFocusIfNothingFocused(context, emptyFocus);
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    _sync();
    final l = context.l10n;
    final hasTitles = _cells.isNotEmpty;
    final covered = widget.coveredHeight > 0;
    final headerReachable = _headerReachable || widget.startsOnHeader;

    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: _onKey,
      child: ValueListenableBuilder(
        valueListenable: _focused,
        builder: (context, focused, child) => PopScope(
          canPop: focused == null || focused < kTvTitleColumns,
          onPopInvokedWithResult: (didPop, _) {
            if (!didPop) _focusTitle(0);
          },
          child: child!,
        ),
        child: Stack(
          // Keys: parts come and go, and the rest must keep its state (a text
          // field in the first line its focus).
          children: [
            if (!covered)
              Positioned(
                key: const ValueKey('backdrop'),
                right: 0,
                top: 0,
                width: 600,
                height: 338,
                child: ValueListenableBuilder(
                  valueListenable: _rested,
                  builder: (_, i, _) {
                    final title = i < _cells.length ? _infoOf(l, _cells[i]) : null;
                    return TvHeroBackdrop(url: title?.fanart ?? title?.poster, fallback: title?.poster);
                  },
                ),
              ),
            Positioned(
              key: const ValueKey('header'),
              left: TvMetrics.pageInset,
              right: TvMetrics.safeRight,
              top: TvMetrics.safeTop,
              height: TvButton.height,
              child: ExcludeFocus(excluding: hasTitles && !headerReachable, child: widget.header),
            ),
            if (hasTitles) ...[
              if (!covered)
                Positioned(
                  key: const ValueKey('details'),
                  left: TvMetrics.pageInset,
                  top: _heroTop,
                  width: 500,
                  height: _gridTop - _heroTop,
                  child: ValueListenableBuilder(
                    valueListenable: _selected,
                    builder: (_, i, _) {
                      final cell = _cells[math.min(i, _cells.length - 1)];
                      return _Details(
                        info: _infoOf(l, cell),
                        missing: _missingOf(cell.item),
                        rested: _rested,
                        place: i,
                      );
                    },
                  ),
                ),
              Positioned(
                key: const ValueKey('grid'),
                left: 0,
                right: 0,
                top: covered ? _heroTop : _gridTop,
                bottom: 0,
                child: _grid(l),
              ),
            ] else
              Positioned.fill(
                key: const ValueKey('placeholder'),
                top: _heroTop,
                bottom: widget.coveredHeight,
                child: Center(child: widget.placeholder),
              ),
          ],
        ),
      ),
    );
  }

  Widget _grid(AppLocalizations l) => LayoutBuilder(
    builder: (context, constraints) {
      const gaps = (kTvTitleColumns - 1) * TvMetrics.cardGap;
      final width = (constraints.maxWidth - TvMetrics.pageInset - TvMetrics.safeRight - gaps) / kTvTitleColumns;
      final size = Size(width, width * 1.5);
      _rowExtent = size.height + _rowGap;
      final lastRow = _extentOf(_rows.length - 1);
      return ClipRect(
        child: BrowseEndListener(
          // Two screens ahead: a held Down key moves several rows a second.
          ahead: (m) => m.viewportDimension + 4 * _rowExtent,
          recheckKey: widget.paginationKey,
          onNearEnd: () => widget.onNearEnd?.call(),
          child: ListView.builder(
            controller: _scroll,
            physics: const NeverScrollableScrollPhysics(),
            clipBehavior: Clip.none,
            itemExtentBuilder: (row, _) => row < _rows.length ? _extentOf(row) : null,
            scrollCacheExtent: ScrollCacheExtent.pixels(2 * _rowExtent),
            // Below the last row: room for it to come up to the top.
            padding: EdgeInsets.only(top: _gridPad, bottom: math.max(0, constraints.maxHeight - _gridPad - lastRow)),
            itemCount: _rows.length,
            itemBuilder: (context, row) => _row(l, _rows[row], size),
          ),
        ),
      );
    },
  );

  Widget _row(AppLocalizations l, _Row row, Size size) => Padding(
    padding: const EdgeInsets.only(left: TvMetrics.pageInset, bottom: _rowGap),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (row.heading != null)
          Container(
            height: _headingHeight,
            alignment: Alignment.topLeft,
            child: Text(
              row.heading!,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.lead,
                fontWeight: FontWeight.w700,
              ),
            ),
          ),
        Row(
          children: [
            for (var i = row.first; i < row.first + row.count; i++) ...[
              if (i > row.first) const SizedBox(width: TvMetrics.cardGap),
              _Card(
                info: _infoOf(l, _cells[i]),
                tile: _cells[i].tile,
                size: size,
                focusNode: _node(i),
                onFocusChange: (f) => _onTitleFocus(i, f),
                onPressed: () => _press(i),
                onLongPressed: _cells[i].item == null ? null : () => _thenReturn(widget.onActions(_cells[i].item!)),
              ),
            ],
          ],
        ),
      ],
    ),
  );

  void _press(int i) {
    final cell = _cells[i];
    if (cell.item == null) {
      cell.tile?.onPressed();
    } else {
      _thenReturn(widget.onOpen(cell.item!));
    }
  }

  /// After [visit] the title may be gone from the list, and its card with it:
  /// the one in its place gets the focus.
  Future<void> _thenReturn(Future<void> visit) async {
    await visit;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _cells.isNotEmpty) tvFocusIfNothingFocused(context, _node(_selected.value));
    });
  }
}

/// The title to look up, when [item] came without its synopsis.
TitleKey? _missingOf(Object? item) => switch (item) {
  MovieItem m when m.synopsis.isEmpty => (id: m.imdbId, isMovie: true),
  ShowItem s when (s.synopsis ?? '').isEmpty => (id: s.imdbId, isMovie: false),
  LibraryEntry e when e.movie != null => _missingOf(e.movie),
  LibraryEntry e when e.show != null => _missingOf(e.show),
  LibraryEntry e => (id: e.id, isMovie: e.isMovie),
  SearchRow r => switch (searchRowImdbId(r)) {
    final id? => (id: id, isMovie: searchRowIsMovie(r)),
    null => null,
  },
  _ => null,
};

_TitleInfo _infoOf(AppLocalizations l, _Cell cell) =>
    cell.item == null ? _TitleInfo(id: cell.id, title: cell.tile?.label ?? '', meta: const []) : _TitleInfo.of(l, cell.item!);

/// What the page shows of a title.
class _TitleInfo {
  const _TitleInfo({
    required this.id,
    required this.title,
    required this.meta,
    this.rating,
    this.poster,
    this.fanart,
    this.synopsis = '',
    this.release,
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
      release: m.comesOut,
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
    LibraryEntry(:final MovieItem movie) => _TitleInfo.of(l, movie),
    LibraryEntry(:final ShowItem show) => _TitleInfo.of(l, show),
    LibraryEntry e => _TitleInfo(
      id: e.id,
      title: e.title,
      meta: [if (e.year != null) '${e.year}'],
      rating: e.rating,
      poster: e.poster,
      fanart: e.fanart,
      release: e.stored.comesOut,
    ),
    SearchRow r => _TitleInfo(
      id: searchRowImdbId(r) ?? r.id,
      title: searchRowTitle(l, r),
      meta: [
        if (searchRowArt(r).year case final year?) '$year',
        ?searchRowNote(l, r),
      ],
      poster: searchRowArt(r).poster,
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
  final MovieRelease? release;

  _TitleInfo named(String title) => _TitleInfo(
    id: id,
    title: title,
    meta: meta,
    rating: rating,
    poster: poster,
    fanart: fanart,
    synopsis: synopsis,
    release: release,
  );
}

/// The focused title's name, facts and synopsis. What the list does not know
/// ([missing]) is looked up once the focus rests on the title.
class _Details extends StatelessWidget {
  const _Details({required this.info, required this.missing, required this.rested, required this.place});

  final _TitleInfo info;
  final TitleKey? missing;

  /// The place the focus rests on, and the one of this title.
  final ValueNotifier<int> rested;
  final int place;

  @override
  Widget build(BuildContext context) {
    final missing = this.missing;
    if (missing == null) return _block(info);
    return ValueListenableBuilder(
      valueListenable: rested,
      builder: (_, at, _) => Consumer(
        builder: (context, ref, _) {
          final full = at != place
              ? null
              : missing.isMovie
              ? watchMovieDetails(ref, missing.id, listed: info.release?.listed)
              : ref.watch(titleDetailsProvider(missing)).value;
          // Under its own name: a title may be called differently by now, and
          // the list is sorted by the name it was saved with.
          return _block(full == null ? info : _TitleInfo.of(context.l10n, full).named(info.title));
        },
      ),
    );
  }

  Widget _block(_TitleInfo info) => ClipRect(
    child: AnimatedSwitcher(
      duration: const Duration(milliseconds: 160),
      layoutBuilder: (current, previous) => fadingLayers(current, previous, alignment: Alignment.topLeft),
      child: OverflowBox(
        key: ValueKey(info.id),
        alignment: Alignment.topLeft,
        maxHeight: double.infinity,
        child: TvTitleBlock(
          compact: true,
          title: info.title,
          badge: UpcomingBadge(release: info.release, dated: true, padding: const EdgeInsets.only(right: 12)),
          meta: [
            for (final m in info.meta) Text(m),
            if (info.rating != null && info.rating! > 0) TvRatingText(info.rating!),
          ],
          synopsis: info.synopsis,
        ),
      ),
    ),
  );
}

/// One card of the grid. It keeps its own focus look, so moving the focus
/// redraws two cards and not the page.
class _Card extends StatefulWidget {
  const _Card({
    required this.info,
    required this.tile,
    required this.size,
    required this.focusNode,
    required this.onFocusChange,
    required this.onPressed,
    required this.onLongPressed,
  });

  final _TitleInfo info;
  final TvTitleTile? tile;
  final Size size;
  final FocusNode focusNode;
  final ValueChanged<bool> onFocusChange;
  final VoidCallback onPressed;
  final VoidCallback? onLongPressed;

  @override
  State<_Card> createState() => _CardState();
}

class _CardState extends State<_Card> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final info = widget.info;
    final tile = widget.tile;
    return Semantics(
      button: true,
      label: info.title,
      excludeSemantics: true,
      child: GestureDetector(
        onTap: widget.onPressed,
        onLongPress: widget.onLongPressed,
        child: TvFocusable(
          focusNode: widget.focusNode,
          ring: false,
          scrollIntoView: false,
          onActivate: widget.onPressed,
          onLongActivate: widget.onLongPressed,
          onFocusChange: (f) {
            setState(() => _focused = f);
            widget.onFocusChange(f);
          },
          child: TvCardFrame(
            focused: _focused,
            size: widget.size,
            child: tile != null
                ? _TileFace(tile: tile)
                : Stack(
                    fit: StackFit.expand,
                    children: [
                      TvPosterArt(id: info.id, title: info.title, urls: [?info.poster, ?info.fanart]),
                      TvPosterMarks(
                        id: info.id,
                        release: info.release,
                        hasArt: info.poster != null || info.fanart != null,
                      ),
                    ],
                  ),
          ),
        ),
      ),
    );
  }
}

class _TileFace extends StatelessWidget {
  const _TileFace({required this.tile});

  final TvTitleTile tile;

  @override
  Widget build(BuildContext context) => Container(
    color: const Color(0x1FFFFFFF),
    padding: const EdgeInsets.all(10),
    child: Column(
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        Icon(tile.icon, size: 28, color: PhoenixColors.textPrimary),
        const SizedBox(height: 10),
        Text(
          tile.label,
          textAlign: TextAlign.center,
          maxLines: 3,
          overflow: TextOverflow.ellipsis,
          style: const TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: PhoenixType.body,
            fontWeight: FontWeight.w700,
          ),
        ),
      ],
    ),
  );
}

/// The first line of a list: its name, one button and what the list shows.
class TvListHeader extends StatelessWidget {
  const TvListHeader({super.key, required this.title, this.button, this.caption = ''});

  final String title;
  final Widget? button;
  final String caption;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Text(
        title,
        style: const TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: PhoenixType.title,
          fontWeight: FontWeight.w800,
        ),
      ),
      if (button != null) ...[const SizedBox(width: 18), button!],
      const SizedBox(width: 18),
      Flexible(
        child: Text(
          caption,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: const TextStyle(color: TvColors.textSoft, fontSize: PhoenixType.bodyLarge),
        ),
      ),
    ],
  );
}

/// Why a list has no titles, with an optional button to go on.
class TvListMessage extends StatelessWidget {
  const TvListMessage({super.key, required this.icon, required this.message, this.hint, this.button});

  final IconData icon;
  final Widget message;
  final String? hint;
  final Widget? button;

  /// Nothing in the list: [title] says so, [hint] what to do.
  factory TvListMessage.text({required IconData icon, required String title, String? hint, Widget? button}) =>
      TvListMessage(
        icon: icon,
        message: Text(
          title,
          textAlign: TextAlign.center,
          style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.lead),
        ),
        hint: hint,
        button: button,
      );

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.symmetric(horizontal: TvMetrics.safeRight),
    child: Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(icon, size: 40, color: PhoenixColors.textMuted),
        const SizedBox(height: 14),
        message,
        if (hint != null) ...[
          const SizedBox(height: 6),
          Text(
            hint!,
            textAlign: TextAlign.center,
            style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.bodyLarge),
          ),
        ],
        if (button != null) ...[const SizedBox(height: 20), button!],
      ],
    ),
  );
}

/// The titles are still loading.
class TvListLoading extends StatelessWidget {
  const TvListLoading({super.key});

  @override
  Widget build(BuildContext context) => const SizedBox(
    width: 24,
    height: 24,
    child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textSecondary),
  );
}
