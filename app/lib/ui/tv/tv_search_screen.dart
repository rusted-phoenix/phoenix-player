import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/diagnostics/presentation/phoenix_error_text.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/types.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_theme.dart';
import 'tv_keyboard.dart';
import 'tv_movie_screen.dart' show showTvTitleActions;
import 'tv_title_page.dart';
import 'tv_widgets.dart';

/// Rows of titles per kind before "Show all".
const _rowsPerKind = 2;

/// Android TV search: a [TvTitlePage] with the search field as its first line
/// and the movies and series found below it.
///
/// The remote moves over the field like any button; OK opens the app's own
/// keyboard ([showTvKeyboard]) at the bottom, with the results updating live
/// above it. Search or Back closes it and keeps the search; its "TV keyboard"
/// key types with the TV's own keyboard instead (see [tvTypingKeyEvent]).
class TvSearchScreen extends ConsumerStatefulWidget {
  const TvSearchScreen({super.key, required this.query});

  final String query;

  @override
  ConsumerState<TvSearchScreen> createState() => _TvSearchScreenState();
}

class _TvSearchScreenState extends ConsumerState<TvSearchScreen> {
  late final _controller = TextEditingController(text: widget.query);

  /// The field as a button (what the remote moves to).
  final _boxNode = FocusNode(debugLabel: 'tv-search-box');

  /// The text field itself; on a TV it only takes focus while typing.
  final _editNode = FocusNode(debugLabel: 'tv-search-field');
  final _retryNode = FocusNode(debugLabel: 'tv-retry');
  bool _focused = false;

  /// TV: OK was pressed on the field and the keyboard is up. Kept in state and
  /// passed to the TextField (it resets its node's `canRequestFocus` on every
  /// build), never set on the node from a focus listener (that throws while
  /// Flutter applies the focus change).
  bool _typing = false;

  /// The app's own keyboard is open over the lower half of the page.
  bool _keyboardOpen = false;

  /// What the results show while the app's keyboard is up (typed, not yet in
  /// the page's address); null = [TvSearchScreen.query].
  String? _liveQuery;
  Timer? _liveTimer;

  @override
  void initState() {
    super.initState();
    _boxNode.addListener(_onFocus);
    _editNode.addListener(_onFocus);
  }

  @override
  void didUpdateWidget(TvSearchScreen old) {
    super.didUpdateWidget(old);
    if (old.query != widget.query && _controller.text != widget.query) _controller.text = widget.query;
  }

  @override
  void dispose() {
    _liveTimer?.cancel();
    _boxNode.removeListener(_onFocus);
    _editNode.removeListener(_onFocus);
    _boxNode.dispose();
    _editNode.dispose();
    _retryNode.dispose();
    _controller.dispose();
    super.dispose();
  }

  void _onFocus() {
    if (!mounted) return;
    setState(() {
      if (isTvUi && !_editNode.hasFocus) _typing = false;
      _focused = _boxNode.hasFocus || _editNode.hasFocus;
    });
  }

  Future<void> _startTyping() async {
    if (_editNode.hasFocus) {
      // OK in the field after Back hid the TV's keyboard: bring it back.
      unawaited(SystemChannels.textInput.invokeMethod<void>('TextInput.show'));
      return;
    }
    setState(() => _keyboardOpen = true);
    final result = await showTvKeyboard(
      context,
      controller: _controller,
      preview: false,
      search: true,
      dimPage: false,
      onChanged: _searchLive,
    );
    _liveTimer?.cancel();
    if (!mounted) return;
    setState(() => _keyboardOpen = false);
    if (result == TvKeyboardResult.system) {
      _startSystemTyping();
    } else {
      // Done or Back: keep what was typed as the search.
      _submit(_controller.text);
    }
  }

  /// Shows results for [text] once typing pauses.
  void _searchLive(String text) {
    _liveTimer?.cancel();
    _liveTimer = Timer(const Duration(milliseconds: 600), () {
      if (mounted) setState(() => _liveQuery = text);
    });
  }

  /// Types with the TV's own keyboard.
  void _startSystemTyping() {
    setState(() => _typing = true);
    _editNode.canRequestFocus = true;
    _editNode.requestFocus();
  }

  void _stopTyping() {
    if (!isTvUi) return;
    _boxNode.requestFocus();
    setState(() => _typing = false);
  }

  /// The remote while typing, see [tvTypingKeyEvent].
  KeyEventResult _onEditKey(FocusNode _, KeyEvent event) =>
      tvTypingKeyEvent(context, event, typing: _typing && _editNode.hasFocus, stopTyping: _stopTyping);

  void _submit(String value) {
    _stopTyping();
    final q = value.trim();
    setState(() => _liveQuery = null);
    if (q == widget.query.trim()) return;
    context.go(q.isEmpty ? '/home/search' : Uri(path: '/home/search', queryParameters: {'q': q}).toString());
  }

  /// The movies or series found: a heading, two rows and the way to the rest.
  TvTitleSection _section(BrowseKind kind, String q, AsyncValue<BrowsePage> page) {
    final l = context.l10n;
    final movies = kind == BrowseKind.movies;
    final found = page.value?.items ?? const <Object>[];
    const room = _rowsPerKind * kTvTitleColumns;
    return TvTitleSection(
      heading: movies ? l.navMovies : l.navSeries,
      items: found.length > room ? found.sublist(0, room - 1) : found,
      tile: found.length > room
          ? TvTitleTile(
              icon: Icons.arrow_forward_rounded,
              label: movies ? l.searchShowAllMovies : l.searchShowAllSeries,
              onPressed: () {
                ref.read(browseFilterProvider(kind).notifier).setKeywords(q);
                context.go(movies ? '/movies' : '/shows');
              },
            )
          : found.isEmpty && page.hasError
          ? TvTitleTile(icon: Icons.refresh_rounded, label: l.retry, onPressed: () => _retry(q))
          : null,
    );
  }

  /// Asks again for what failed.
  void _retry(String q) {
    for (final kind in BrowseKind.values) {
      final provider = browseProvider(searchQuery(kind, q));
      if (ref.read(provider).hasError) ref.invalidate(provider);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final q = (_liveQuery ?? widget.query).trim();
    final results = {
      if (q.isNotEmpty)
        for (final kind in BrowseKind.values) kind: ref.watch(browseProvider(searchQuery(kind, q))),
    };
    final found = results.values.any((page) => page.value?.items.isNotEmpty ?? false);
    final loading = results.values.any((page) => page.isLoading);
    final failed = results.values.where((page) => page.hasError).firstOrNull;

    return TvTitlePage(
      list: q,
      sections: [
        if (found)
          for (final MapEntry(key: kind, value: page) in results.entries) _section(kind, q, page),
      ],
      startsOnHeader: true,
      coveredHeight: _keyboardOpen ? TvKeyboard.height : 0,
      headerNode: _boxNode,
      header: Align(
        alignment: Alignment.centerLeft,
        child: SizedBox(width: 420, height: TvButton.height, child: _field(context)),
      ),
      placeholder: q.isEmpty
          ? TvListMessage.text(icon: Icons.search_rounded, title: l.searchTitlesHint)
          : loading
          ? const TvListLoading()
          : failed != null
          ? TvListMessage(
              icon: Icons.cloud_off_rounded,
              message: PhoenixErrorText.error(failed.error!, source: 'browse', center: true),
              button: TvButton(
                focusNode: _retryNode,
                icon: Icons.refresh_rounded,
                label: l.retry,
                onPressed: () => _retry(q),
              ),
            )
          : TvListMessage.text(
              icon: Icons.search_off_rounded,
              title: l.nothingFound,
              hint: l.searchNoResultsHint,
            ),
      emptyFocus: _boxNode,
      onOpen: (item) => context.push(item is MovieItem ? '/movie' : '/show', extra: item),
      onActions: (item) => showTvTitleActions(
        context,
        ref,
        item is MovieItem ? LibraryEntry.movie(item) : LibraryEntry.show(item as ShowItem),
      ),
    );
  }

  Widget _field(BuildContext context) => TvFocusable(
      focusNode: _boxNode,
      ring: false,
      scrollIntoView: false,
      onActivate: _startTyping,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 120),
        padding: const EdgeInsets.symmetric(horizontal: 14),
        decoration: BoxDecoration(
          color: const Color(0x14FFFFFF),
          borderRadius: BorderRadius.circular(PhoenixRadius.md),
          border: Border.all(
            color: _focused && isTvUi ? kTvFocusColor : PhoenixColors.borderMedium,
            width: _focused && isTvUi ? kTvFocusRingWidth : 1,
          ),
        ),
        child: Row(
          children: [
            const Icon(Icons.search_rounded, size: 20, color: PhoenixColors.textSecondary),
            const SizedBox(width: 10),
            Expanded(
              child: Focus(
                canRequestFocus: false,
                skipTraversal: true,
                onKeyEvent: _onEditKey,
                child: TextField(
                  controller: _controller,
                  focusNode: _editNode,
                  canRequestFocus: !isTvUi || _typing,
                  textInputAction: TextInputAction.search,
                  style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.lead),
                  cursorColor: PhoenixColors.accent,
                  onSubmitted: _submit,
                  // Keep the focus here (on the field) instead of dropping it.
                  onEditingComplete: () {},
                  decoration: InputDecoration(
                    hintText: context.l10n.searchTitlesHint,
                    hintStyle: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.lead),
                    border: InputBorder.none,
                    isCollapsed: true,
                    contentPadding: EdgeInsets.zero,
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
}
