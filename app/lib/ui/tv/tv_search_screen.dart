import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../features/diagnostics/presentation/phoenix_error_text.dart';
import '../../features/search/application/search_page.dart';
import '../../features/search/application/search_session.dart';
import '../../features/search/application/search_topics.dart';
import '../../features/search/presentation/search_actions.dart';
import '../../features/search/presentation/search_row_view.dart';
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
/// and below it what the search shows: suggestions while nothing is typed, then
/// what this device finds for the text, and for a text in the page's address
/// ([query]) the movies and series the metadata source finds.
///
/// The remote moves over the field like any button; OK opens the app's own
/// keyboard ([showTvKeyboard]) at the bottom, with the results following each
/// letter above it. Its Search key asks the metadata source, Back keeps the
/// results; its "TV keyboard" key types with the TV's own keyboard instead (see
/// [tvTypingKeyEvent]).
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

  /// The page shows what this device finds for the typed text, which isn't in
  /// the page's address (yet).
  bool _live = false;

  /// The kinds that show everything.
  final _all = <BrowseKind>{};

  @override
  void initState() {
    super.initState();
    _boxNode.addListener(_onFocus);
    _editNode.addListener(_onFocus);
  }

  @override
  void didUpdateWidget(TvSearchScreen old) {
    super.didUpdateWidget(old);
    if (old.query == widget.query) return;
    _all.clear();
    _live = false;
    if (_controller.text != widget.query) _controller.text = widget.query;
  }

  @override
  void dispose() {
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
    if (!mounted) return;
    setState(() => _keyboardOpen = false);
    switch (result) {
      case TvKeyboardResult.system:
        _startSystemTyping();
      case TvKeyboardResult.done:
        _submit(_controller.text);
      case null:
        // Back: the remote goes to what is there now.
        _boxNode.requestFocus();
    }
  }

  /// Shows what this device finds for [text].
  void _searchLive(String text) {
    ref.read(searchProvider.notifier).setText(text);
    setState(() => _live = text.trim() != widget.query.trim());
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
    setState(() => _live = false);
    if (q == widget.query.trim()) return;
    context.go(q.isEmpty ? kSearchRoute : searchPageLocation(UiMode.tv, q));
  }

  /// A theme, genre or studio: its page, or first the question which one.
  void _openTopic(SearchTopic topic) {
    final l = context.l10n;
    if (topic.pages.length == 1) return openSearchTopic(context, ref, topic, topic.pages.first);
    unawaited(
      showTvActions(
        context,
        title: topic.label(l),
        actions: [
          for (final page in topic.pages)
            TvAction(
              icon: page == BrowseKind.movies ? Icons.movie_outlined : Icons.live_tv_rounded,
              label: page == BrowseKind.movies ? l.navMovies : l.navSeries,
              onSelected: () => openSearchTopic(context, ref, topic, page),
            ),
        ],
      ),
    );
  }

  /// The suggestions, or what this device finds.
  List<TvTitleSection> _deviceSections(AppLocalizations l, List<SearchSection> sections, String typed) => [
    for (final section in sections)
      TvTitleSection(
        heading: section.heading(l),
        items: [
          for (final row in section.rows)
            if (row case SearchTopicRow(:final topic))
              TvTitleTile(
                icon: searchTopicIcon(topic.kind),
                label: topic.label(l),
                onPressed: () => _openTopic(topic),
              )
            else
              row,
        ],
      ),
    if (typed.isNotEmpty)
      TvTitleSection(
        items: [
          TvTitleTile(icon: Icons.search_rounded, label: l.searchFor(typed), onPressed: () => _submit(typed)),
        ],
      ),
  ];

  /// The movies or series found: a heading, two rows and the way to the rest.
  TvTitleSection _section(BrowseKind kind, String q, AsyncValue<BrowsePage> page, List<SearchRow> known) {
    final l = context.l10n;
    final movies = kind == BrowseKind.movies;
    final found = page.value?.items ?? const <Object>[];
    final room = _all.contains(kind) ? found.length : _rowsPerKind * kTvTitleColumns;
    return TvTitleSection(
      heading: movies ? l.navMovies : l.navSeries,
      items: found.isEmpty
          ? known
          : found.length > room
          ? found.sublist(0, room - 1)
          : found,
      tile: found.length > room
          ? TvTitleTile(
              icon: Icons.arrow_forward_rounded,
              label: movies ? l.searchShowAllMovies : l.searchShowAllSeries,
              onPressed: () => setState(() => _all.add(kind)),
            )
          : found.isEmpty && page.hasError
          ? TvTitleTile(icon: Icons.refresh_rounded, label: l.retry, onPressed: () => _retry(q))
          : null,
    );
  }

  /// Asks again for what failed.
  void _retry(String q) => retrySearchPage(ref, q);

  /// OK held on a title.
  Future<void> _showActions(Object item) async {
    final entry = switch (item) {
      MovieItem m => LibraryEntry.movie(m),
      ShowItem s => LibraryEntry.show(s),
      SearchRow row => await loadSearchEntry(context, ref, row),
      _ => null,
    };
    if (entry != null && mounted) await showTvTitleActions(context, ref, entry);
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final q = _live ? '' : widget.query.trim();
    // Kept alive, so typing goes on where it was.
    final typed = ref.watch(searchProvider.select((s) => s.query));
    final live = ref.watch(searchSectionsProvider);
    final suggestions = _live ? live : ref.watch(searchSuggestionsProvider);
    final results = {
      if (q.isNotEmpty)
        for (final kind in BrowseKind.values) kind: ref.watch(browseProvider(searchQuery(kind, q))),
    };
    final found = results.values.any((page) => page.value?.items.isNotEmpty ?? false);
    final loading = results.values.any((page) => page.isLoading);
    final failed = results.values.where((page) => page.hasError).firstOrNull;
    // What this device knows, for what could not be asked.
    final known = failed == null || loading ? const <SearchRow>[] : ref.watch(searchPageProvider(q)).known;
    // With the titles, or in their place; not over the way to try again.
    final showTopics = found || known.isNotEmpty || (!loading && failed == null);
    final topics = q.isEmpty || !showTopics ? null : ref.watch(searchPageTopicsProvider(q));

    return TvTitlePage(
      list: (live: _live, text: _live ? typed : q),
      sections: q.isEmpty
          ? _deviceSections(l, suggestions, _live ? typed : '')
          : [
              if (topics != null) ..._deviceSections(l, [topics], ''),
              if (found || known.isNotEmpty)
                for (final MapEntry(key: kind, value: page) in results.entries)
                  _section(kind, q, page, [
                    for (final row in known)
                      if (searchRowIsMovie(row) == (kind == BrowseKind.movies)) row,
                  ]),
            ],
      startsOnHeader: true,
      coveredHeight: _keyboardOpen ? TvKeyboard.height : 0,
      headerNode: _boxNode,
      header: Row(
        children: [
          SizedBox(width: 420, height: TvButton.height, child: _field(context)),
          if (known.isNotEmpty) ...[
            const SizedBox(width: 18),
            Expanded(
              child: PhoenixErrorText.error(
                failed!.error!,
                source: 'browse',
                describe: (reason) => '$reason ${l.searchSomeMissing}',
              ),
            ),
          ],
        ],
      ),
      placeholder: q.isEmpty
          ? TvListMessage.text(icon: Icons.search_rounded, title: _hint(l))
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
      onOpen: (item) => item is SearchRow
          ? openSearchRow(context, ref, item)
          : context.push(item is MovieItem ? '/movie' : '/show', extra: item),
      onActions: _showActions,
    );
  }

  String _hint(AppLocalizations l) => ref.watch(usesTmdbProvider) ? l.searchFieldHint : l.searchTitlesHint;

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
                  autocorrect: false,
                  style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.lead),
                  cursorColor: PhoenixColors.accent,
                  onChanged: _searchLive,
                  onSubmitted: _submit,
                  // Keep the focus here (on the field) instead of dropping it.
                  onEditingComplete: () {},
                  decoration: InputDecoration(
                    hintText: _hint(context.l10n),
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
