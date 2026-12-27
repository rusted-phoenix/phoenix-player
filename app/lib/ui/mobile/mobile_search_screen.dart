import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../features/search/application/search_page.dart';
import '../../features/search/application/search_session.dart';
import '../../features/search/presentation/search_actions.dart';
import '../../features/search/presentation/search_known_titles.dart';
import '../../features/search/presentation/search_page_topics.dart';
import '../../features/search/presentation/search_row_view.dart';
import '../../l10n/l10n.dart';
import '../desktop/desktop_browse_screen.dart' show browseFanartOf, browsePosterOf;
import '../desktop/desktop_wallpaper.dart' show SetShellWallpaper;
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';
import 'mobile_browse_screen.dart' show buildMobilePosterTile;
import 'mobile_glass_header.dart';
import 'mobile_shell.dart' show mobileDockClearance;
import 'mobile_widgets.dart';

/// Counts taps on the Search tab while it is open: each starts a new search.
class SearchTabTaps extends Notifier<int> {
  @override
  int build() => 0;

  void add() => state++;
}

final searchTabTapsProvider = NotifierProvider<SearchTabTaps, int>(SearchTabTaps.new);

/// End of a phone search page: above the dock, and above an open keyboard.
double _bottomPadding(BuildContext context) =>
    math.max(mobileDockClearance(context), MediaQuery.viewInsetsOf(context).bottom + 20);

/// The Search tab: suggestions, then what fits while typing. The keyboard's
/// Search key opens [MobileSearchResultsScreen].
class MobileSearchScreen extends ConsumerStatefulWidget {
  const MobileSearchScreen({super.key});

  @override
  ConsumerState<MobileSearchScreen> createState() => _MobileSearchScreenState();
}

class _MobileSearchScreenState extends ConsumerState<MobileSearchScreen> {
  final _controller = TextEditingController();
  final _focus = FocusNode(debugLabel: 'mobile-search');
  final _scroll = ScrollController();

  /// The row being opened (a title may have to be looked up first).
  SearchRow? _opening;

  @override
  void dispose() {
    _controller.dispose();
    _focus.dispose();
    _scroll.dispose();
    super.dispose();
  }

  void _setText(String text) {
    ref.read(searchProvider.notifier).setText(text);
    if (_opening != null) setState(() => _opening = null);
    if (_scroll.hasClients) _scroll.jumpTo(0);
  }

  void _clear() {
    _controller.clear();
    _setText('');
    _focus.requestFocus();
  }

  Future<void> _open(SearchRow row, [BrowseKind? page]) async {
    // Another row takes the place of one that is still looked up.
    if (_opening?.id == row.id) return;
    setState(() => _opening = row);
    void done() {
      _focus.unfocus();
      if (mounted) setState(() => _opening = null);
    }

    await openSearchRow(context, ref, row, page: page, leave: done);
    // Not another one, chosen since.
    if (mounted && identical(_opening, row)) setState(() => _opening = null);
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    ref.listen(searchTabTapsProvider, (_, _) => _clear());
    final search = ref.watch(searchProvider);
    final sections = ref.watch(searchSectionsProvider);
    final pageRow = search.query.isEmpty ? null : SearchPageRow(search.query);
    final poster = [for (final s in sections) for (final r in s.rows) ?searchRowArt(r).poster].firstOrNull;

    Widget view(SearchRow row) => SearchRowView(
      row: row,
      large: true,
      busy: row.id == _opening?.id || row is SearchPageRow && search.asking,
      onOpen: (page) => unawaited(_open(row, page)),
    );

    return MobileGlassHeaderPage(
      header: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SetShellWallpaper(tab: kSearchRoute, url: poster),
          Padding(
            padding: const EdgeInsets.fromLTRB(kMobilePagePadding, 12, kMobilePagePadding, 12),
            child: Row(
              children: [
                Expanded(child: MobilePageTitle(l.searchEyebrow)),
                const SizedBox(width: 12),
                const MobileSettingsButton(),
              ],
            ),
          ),
          Padding(
            padding: const EdgeInsets.fromLTRB(kMobilePagePadding, 0, kMobilePagePadding, 10),
            child: _SearchField(
              controller: _controller,
              focusNode: _focus,
              hintText: ref.watch(usesTmdbProvider) ? l.searchFieldHint : l.searchTitlesHint,
              onChanged: _setText,
              onSubmitted: (text) {
                if (text.trim().isNotEmpty) unawaited(_open(SearchPageRow(text.trim())));
              },
              onClear: _clear,
            ),
          ),
        ],
      ),
      body: (context, headerHeight) => ListView(
        controller: _scroll,
        keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
        // The rows have their own inset, so a pressed one can reach out a little.
        padding: EdgeInsets.fromLTRB(kMobilePagePadding - 12, headerHeight, kMobilePagePadding - 12, _bottomPadding(context)),
        children: [
          for (final section in sections) ...[
            Padding(
              padding: const EdgeInsets.fromLTRB(12, 14, 12, 4),
              child: Text(
                section.heading(l),
                style: const TextStyle(
                  color: PhoenixColors.textMuted,
                  fontSize: PhoenixType.small,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
            for (final row in section.rows) view(row),
          ],
          if (pageRow != null) ...[const SizedBox(height: 6), view(pageRow)],
        ],
      ),
    );
  }
}

/// The search page on a phone: movies and series as posters, two rows each
/// until "Show all" opens the rest in place.
class MobileSearchResultsScreen extends ConsumerStatefulWidget {
  const MobileSearchResultsScreen({super.key, required this.query});

  final String query;

  @override
  ConsumerState<MobileSearchResultsScreen> createState() => _MobileSearchResultsScreenState();
}

class _MobileSearchResultsScreenState extends ConsumerState<MobileSearchResultsScreen> {
  static const _columns = 3;
  static const _rows = 2;

  /// The kinds that show everything.
  final _all = <BrowseKind>{};

  @override
  void didUpdateWidget(MobileSearchResultsScreen old) {
    super.didUpdateWidget(old);
    if (old.query != widget.query) _all.clear();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final q = widget.query.trim();
    final results = ref.watch(searchPageProvider(q));
    final first = results.titles.values.expand((t) => t).firstOrNull;

    return MobileGlassHeaderPage(
      header: Padding(
        padding: const EdgeInsets.fromLTRB(kMobilePagePadding, 12, kMobilePagePadding, 12),
        child: Row(
          children: [
            const MobileBackButton(),
            const SizedBox(width: 12),
            Expanded(child: MobileSectionTitle(l.searchHeading(q), maxLines: 3)),
            SetShellWallpaper(
              tab: kSearchRoute,
              url: first == null ? null : browseFanartOf(first) ?? browsePosterOf(first),
            ),
          ],
        ),
      ),
      body: (context, headerHeight) {
        final bottom = EdgeInsets.only(bottom: _bottomPadding(context));
        return CustomScrollView(
          slivers: [
            SliverPadding(
              padding: EdgeInsets.fromLTRB(kMobilePagePadding, headerHeight, kMobilePagePadding, 0),
              sliver: SliverMainAxisGroup(
                slivers: [
                  // On this device, so there at once.
                  if (ref.watch(searchPageTopicsProvider(q)) != null)
                    SliverToBoxAdapter(
                      child: Padding(
                        padding: const EdgeInsets.only(bottom: 8),
                        child: SearchPageTopics(text: q, large: true),
                      ),
                    ),
                  if (results.loading)
                    SliverFillRemaining(
                      hasScrollBody: false,
                      child: Padding(
                        padding: bottom,
                        child: const Center(child: CircularProgressIndicator(color: PhoenixColors.accent)),
                      ),
                    )
                  else if (results.error == null && results.isEmpty)
                    SliverFillRemaining(
                      hasScrollBody: false,
                      child: Padding(
                        padding: bottom,
                        child: MobileStateMessage(
                          icon: Icons.search_off_rounded,
                          title: l.nothingFound,
                          message: l.searchNoResultsHint,
                        ),
                      ),
                    )
                  else ...[
                    if (results.error != null)
                      SliverToBoxAdapter(child: SearchKnownTitles(text: q, results: results, large: true)),
                    for (final MapEntry(key: kind, value: titles) in results.titles.entries)
                      if (titles.isNotEmpty) ..._section(l, kind, titles),
                    SliverPadding(padding: bottom),
                  ],
                ],
              ),
            ),
          ],
        );
      },
    );
  }

  List<Widget> _section(AppLocalizations l, BrowseKind kind, List<Object> titles) {
    final movies = kind == BrowseKind.movies;
    final shown = _all.contains(kind) ? titles : titles.take(_columns * _rows).toList();
    return [
      SliverToBoxAdapter(
        child: Padding(
          padding: const EdgeInsets.only(top: 8, bottom: 10),
          child: Row(
            children: [
              Expanded(child: MobileSectionTitle(movies ? l.navMovies : l.navSeries)),
              if (titles.length > shown.length)
                TextButton(
                  onPressed: () => setState(() => _all.add(kind)),
                  style: phoenixTextButtonStyle(),
                  // The heading beside it says of what; "Show all movies" has
                  // no room there in every language.
                  child: Text(l.recHistoryLoadMore),
                ),
            ],
          ),
        ),
      ),
      SliverGrid.builder(
        gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(
          crossAxisCount: _columns,
          childAspectRatio: 0.58,
          crossAxisSpacing: 12,
          mainAxisSpacing: 14,
        ),
        itemCount: shown.length,
        itemBuilder: (context, i) => buildMobilePosterTile(context, shown[i]),
      ),
      const SliverToBoxAdapter(child: SizedBox(height: 14)),
    ];
  }
}

class _SearchField extends StatefulWidget {
  const _SearchField({
    required this.controller,
    required this.focusNode,
    required this.hintText,
    required this.onChanged,
    required this.onSubmitted,
    required this.onClear,
  });

  final TextEditingController controller;
  final FocusNode focusNode;
  final String hintText;
  final ValueChanged<String> onChanged;
  final ValueChanged<String> onSubmitted;
  final VoidCallback onClear;

  @override
  State<_SearchField> createState() => _SearchFieldState();
}

class _SearchFieldState extends State<_SearchField> {
  FocusNode get _focus => widget.focusNode;
  bool _focused = false;
  late bool _hasText = widget.controller.text.isNotEmpty;

  @override
  void initState() {
    super.initState();
    _focus.addListener(_onFocusChange);
    widget.controller.addListener(_onText);
  }

  void _onText() {
    final hasText = widget.controller.text.isNotEmpty;
    if (mounted && hasText != _hasText) setState(() => _hasText = hasText);
  }

  void _onFocusChange() {
    if (mounted) setState(() => _focused = _focus.hasFocus);
  }

  @override
  void dispose() {
    _focus.removeListener(_onFocusChange);
    widget.controller.removeListener(_onText);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: _focus.requestFocus,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 140),
        // Higher only for a hint that needs a second line (large text).
        constraints: const BoxConstraints(minHeight: 46),
        padding: EdgeInsets.fromLTRB(14, _hasText ? 0 : 4, _hasText ? 4 : 14, _hasText ? 0 : 4),
        decoration: BoxDecoration(
          color: PhoenixColors.glassIsland,
          borderRadius: BorderRadius.circular(PhoenixRadius.md),
          border: Border.all(color: _focused ? PhoenixColors.borderStrong : PhoenixGlass.rim),
        ),
        child: Row(
          children: [
            Icon(
              Icons.search_rounded,
              size: 20,
              color: _focused ? PhoenixColors.textSecondary : PhoenixColors.textMuted,
            ),
            const SizedBox(width: 10),
            Expanded(
              child: TextField(
                focusNode: _focus,
                controller: widget.controller,
                style: const TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: PhoenixType.bodyLarge,
                ),
                textInputAction: TextInputAction.search,
                autocorrect: false,
                onChanged: widget.onChanged,
                onSubmitted: widget.onSubmitted,
                decoration: InputDecoration(
                  isCollapsed: true,
                  hintText: widget.hintText,
                  hintMaxLines: 4,
                  maintainHintSize: false,
                  hintStyle: const TextStyle(
                    color: PhoenixColors.textMuted,
                    fontSize: PhoenixType.bodyLarge,
                  ),
                  border: InputBorder.none,
                  contentPadding: EdgeInsets.zero,
                ),
              ),
            ),
            if (_hasText)
              SizedBox(
                height: 44,
                child: IconButton(
                  tooltip: context.l10n.clearSearch,
                  icon: const Icon(Icons.close_rounded, size: 19, color: PhoenixColors.textMuted),
                  onPressed: widget.onClear,
                ),
              ),
          ],
        ),
      ),
    );
  }
}
