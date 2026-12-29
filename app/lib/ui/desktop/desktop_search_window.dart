import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/shortcut_keys.dart';
import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../features/search/application/search_session.dart';
import '../../features/search/presentation/search_actions.dart';
import '../../features/search/presentation/search_row_view.dart';
import '../../l10n/l10n.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';
import 'desktop_shortcuts_dialog.dart' show PhoenixKeyCap;

/// Whether the search window is open (at most one is).
bool get isDesktopSearchOpen => _openWindow?._route?.isCurrent ?? false;
_SearchWindowState? _openWindow;

/// Closes the search window if it is open.
void closeDesktopSearch() => _openWindow?._close();

/// Opens the search window over the page, with [text] in it.
Future<void> showDesktopSearch(BuildContext context, {String text = ''}) {
  if (isDesktopSearchOpen) return Future.value();
  return showGeneralDialog<void>(
    context: context,
    barrierDismissible: true,
    barrierLabel: context.l10n.close,
    barrierColor: PhoenixColors.scrim,
    transitionDuration: const Duration(milliseconds: 120),
    pageBuilder: (_, _, _) => _SearchWindow(text: text),
    transitionBuilder: (_, animation, _, child) => FadeTransition(
      opacity: CurvedAnimation(parent: animation, curve: Curves.easeOutCubic),
      child: child,
    ),
  );
}

class _SearchWindow extends ConsumerStatefulWidget {
  const _SearchWindow({required this.text});

  final String text;

  @override
  ConsumerState<_SearchWindow> createState() => _SearchWindowState();
}

class _SearchWindowState extends ConsumerState<_SearchWindow> {
  late final _controller = TextEditingController(text: widget.text)
    ..selection = TextSelection(baseOffset: 0, extentOffset: widget.text.length);
  final _focus = FocusNode(debugLabel: 'desktop-search');
  final _scroll = ScrollController();

  /// The row picked with the arrow keys or the mouse. None until then: Enter
  /// must never open something nobody picked.
  String? _selected;
  bool _byMouse = false;

  /// Themes, genres and studios switched to their other page.
  final _pages = <String, BrowseKind>{};

  /// The row being opened (a title may have to be looked up first).
  SearchRow? _opening;

  /// To scroll the picked row into view.
  final _keys = <String, GlobalKey>{};

  List<SearchRow> _rows = const [];

  /// Not current any more while the window fades out.
  ModalRoute<Object?>? _route;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _route = ModalRoute.of(context);
  }

  @override
  void initState() {
    super.initState();
    _openWindow = this;
    if (widget.text.isNotEmpty) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) ref.read(searchProvider.notifier).setText(widget.text);
      });
    }
  }

  @override
  void dispose() {
    if (identical(_openWindow, this)) _openWindow = null;
    _controller.dispose();
    _focus.dispose();
    _scroll.dispose();
    super.dispose();
  }

  void _close() {
    if (_route?.isCurrent ?? false) Navigator.of(context).pop();
  }

  void _onChanged(String text) {
    ref.read(searchProvider.notifier).setText(text);
    setState(() {
      _selected = null;
      _opening = null;
    });
    if (_scroll.hasClients) _scroll.jumpTo(0);
  }

  SearchRow? get _picked => _rows.where((r) => r.id == _selected).firstOrNull;

  BrowseKind _pageOf(SearchTopicRow row) => _pages[row.id] ?? row.topic.pages.first;

  void _move(int by) {
    if (_rows.isEmpty) return;
    final at = _rows.indexWhere((r) => r.id == _selected);
    // Up from the first row leaves the list, Down from none enters it.
    final next = math.min(at + by, _rows.length - 1);
    setState(() {
      _byMouse = false;
      _selected = next < 0 ? null : _rows[next].id;
    });
    final row = _keys[_selected]?.currentContext;
    if (row != null) {
      unawaited(
        Scrollable.ensureVisible(
          row,
          duration: const Duration(milliseconds: 90),
          alignmentPolicy: by > 0
              ? ScrollPositionAlignmentPolicy.keepVisibleAtEnd
              : ScrollPositionAlignmentPolicy.keepVisibleAtStart,
        ),
      );
    } else if (next < 0 && _scroll.hasClients) {
      _scroll.jumpTo(0);
    }
  }

  /// Switches the picked theme to [page], or to its other page.
  bool _switchPage([BrowseKind? page]) {
    final row = _picked;
    if (row is! SearchTopicRow || row.topic.pages.length < 2) return false;
    final now = _pageOf(row);
    final next = page ?? (now == BrowseKind.movies ? BrowseKind.shows : BrowseKind.movies);
    if (next == now) return false;
    setState(() => _pages[row.id] = next);
    return true;
  }

  Future<void> _open(SearchRow row, [BrowseKind? page]) async {
    // Another row takes the place of one that is still looked up.
    if (_opening?.id == row.id) return;
    setState(() => _opening = row);
    await openSearchRow(
      context,
      ref,
      row,
      page: page ?? (row is SearchTopicRow ? _pageOf(row) : null),
      leave: _close,
    );
    // Not another one, chosen since.
    if (mounted && identical(_opening, row)) setState(() => _opening = null);
  }

  /// Opens the picked row; a theme, genre or studio with [series] on Series.
  void _enter({bool series = false}) {
    final query = _controller.text.trim();
    final row = _picked ?? (query.isEmpty ? null : SearchPageRow(query));
    if (row == null) return;
    unawaited(_open(row, series && row is SearchTopicRow && row.topic.shows ? BrowseKind.shows : null));
  }

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent) return KeyEventResult.ignored;
    // Enter and the arrows belong to an input method while it composes.
    if (_controller.value.composing.isValid) return KeyEventResult.ignored;
    final keyboard = HardwareKeyboard.instance;
    final plain = !keyboard.isShiftPressed && !keyboard.isControlPressed && !keyboard.isMetaPressed && !keyboard.isAltPressed;
    final caret = _controller.selection;
    switch (event.logicalKey) {
      case LogicalKeyboardKey.arrowDown:
        _move(1);
      case LogicalKeyboardKey.arrowUp:
        _move(-1);
      case LogicalKeyboardKey.enter || LogicalKeyboardKey.numpadEnter:
        if (event is KeyDownEvent) {
          _enter(series: keyboard.isShiftPressed || keyboard.isControlPressed || keyboard.isMetaPressed);
        }
      case LogicalKeyboardKey.tab:
        // Nothing else here takes the focus.
        _switchPage();
      case LogicalKeyboardKey.arrowRight
          when plain && caret.isCollapsed && caret.end == _controller.text.length && _switchPage(BrowseKind.shows):
      case LogicalKeyboardKey.arrowLeft when plain && _switchPage(BrowseKind.movies):
        break;
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  /// What Enter does now, and what Shift+Enter does if that is something else.
  (String?, String?) _actions(AppLocalizations l, SearchRow? row, String query) => switch (row) {
    null => (query.isEmpty ? null : l.searchEyebrow, null),
    SearchPageRow() => (l.searchEyebrow, null),
    SearchResumeRow() => (l.resume, null),
    SearchTopicRow(:final topic) when _pageOf(row) == BrowseKind.movies => (l.navMovies, topic.shows ? l.navSeries : null),
    SearchTopicRow() => (l.navSeries, null),
    _ => (l.tvSettingsOpen, null),
  };

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final search = ref.watch(searchProvider);
    final sections = ref.watch(searchSectionsProvider);
    final pageRow = search.query.isEmpty ? null : SearchPageRow(search.query);
    _rows = [for (final s in sections) ...s.rows, ?pageRow];
    final size = MediaQuery.sizeOf(context);

    Widget view(SearchRow row) => MouseRegion(
      key: _keys.putIfAbsent(row.id, GlobalKey.new),
      cursor: SystemMouseCursors.click,
      // Not onEnter: rows that appear under a resting mouse are not picked.
      onHover: (_) {
        if (_selected == row.id && _byMouse) return;
        setState(() {
          _byMouse = true;
          _selected = row.id;
        });
      },
      child: SearchRowView(
        row: row,
        selected: row.id == _selected,
        page: row is SearchTopicRow ? _pageOf(row) : null,
        busy: row.id == _opening?.id || row is SearchPageRow && search.asking,
        onOpen: (page) => unawaited(_open(row, page)),
      ),
    );

    return Align(
      alignment: Alignment.topCenter,
      child: Padding(
        padding: EdgeInsets.fromLTRB(24, math.min(size.height * 0.13, 130), 24, 24),
        child: ConstrainedBox(
          constraints: BoxConstraints(maxWidth: 640, maxHeight: math.min(size.height * 0.74, 640)),
          child: Material(
            type: MaterialType.transparency,
            child: PhoenixFrost(
              radius: PhoenixRadius.xl,
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  _field(l),
                  if (_rows.isNotEmpty) ...[
                    const Divider(height: 1, color: PhoenixColors.borderSubtle),
                    Flexible(
                      child: MouseRegion(
                        onExit: (_) {
                          if (_byMouse) setState(() => _selected = null);
                        },
                        child: SingleChildScrollView(
                          controller: _scroll,
                          padding: const EdgeInsets.fromLTRB(8, 6, 8, 8),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              for (final section in sections) ...[
                                Padding(
                                  padding: const EdgeInsets.fromLTRB(10, 8, 10, 4),
                                  child: Text(
                                    section.heading(l),
                                    style: const TextStyle(
                                      color: PhoenixColors.textMuted,
                                      fontSize: PhoenixType.caption,
                                      fontWeight: FontWeight.w600,
                                    ),
                                  ),
                                ),
                                for (final row in section.rows) view(row),
                              ],
                              if (pageRow != null) ...[
                                if (sections.isNotEmpty) const SizedBox(height: 4),
                                view(pageRow),
                              ],
                            ],
                          ),
                        ),
                      ),
                    ),
                  ],
                  const Divider(height: 1, color: PhoenixColors.borderSubtle),
                  _footer(l, _actions(l, _picked, search.query)),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _field(AppLocalizations l) => Padding(
    padding: const EdgeInsets.symmetric(horizontal: 18),
    child: Row(
      children: [
        const Icon(Icons.search_rounded, size: 20, color: PhoenixColors.textSecondary),
        const SizedBox(width: 14),
        Expanded(
          child: Focus(
            canRequestFocus: false,
            skipTraversal: true,
            onKeyEvent: _onKey,
            child: TextField(
              controller: _controller,
              focusNode: _focus,
              autofocus: true,
              onChanged: _onChanged,
              // A keyboard on the screen has no key events.
              onSubmitted: (_) => _enter(),
              onEditingComplete: () {},
              onTapOutside: (_) {},
              textInputAction: TextInputAction.search,
              cursorColor: PhoenixColors.accent,
              style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.lead),
              decoration: InputDecoration(
                hintText: ref.watch(usesTmdbProvider) ? l.searchFieldHint : l.searchTitlesHint,
                hintStyle: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.lead),
                border: InputBorder.none,
                isCollapsed: true,
                contentPadding: const EdgeInsets.symmetric(vertical: 19),
              ),
            ),
          ),
        ),
      ],
    ),
  );

  Widget _footer(AppLocalizations l, (String?, String?) actions) {
    final (enter, shiftEnter) = actions;
    final enterKey = usesCommandKey ? '↩' : 'Enter';
    Widget hint(String label, String key) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(label, style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.caption)),
        const SizedBox(width: 8),
        PhoenixKeyCap(label: key),
      ],
    );
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 9),
      child: Row(
        mainAxisAlignment: MainAxisAlignment.end,
        children: [
          if (enter != null) ...[hint(enter, enterKey), const SizedBox(width: 18)],
          if (shiftEnter != null) ...[
            hint(shiftEnter, shortcutCaps(shiftKeyLabel(l), [enterKey]).join()),
            const SizedBox(width: 18),
          ],
          hint(l.close, 'Esc'),
        ],
      ),
    );
  }
}
