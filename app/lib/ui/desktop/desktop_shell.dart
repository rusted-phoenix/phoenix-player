import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/shortcut_keys.dart';
import '../../features/accounts/application/accounts_providers.dart';
import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../src/rust/api/types.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_menu.dart';
import '../theme/phoenix_controls.dart';
import '../theme/phoenix_theme.dart';
import 'desktop_wallpaper.dart';
import 'desktop_browse_screen.dart' show warmUpBrowsePosters;
import 'desktop_shortcuts_dialog.dart';
import 'window_chrome.dart';
import '../../l10n/l10n.dart';

/// Route of the combined movies + series search results (desktop).
const kSearchRoute = '/home/search';

/// Active callback set by [DesktopShell] so `Ctrl+F` (`⌘F` on macOS) focuses the catalog search bar.
VoidCallback? activeDesktopSearchFocusHandler;

/// Architectural 48px seamless desktop shell: minimal brand mark, refined text
/// navigation with amber hairline indicator, ghost Genre/Sort menus, compact
/// command-style search field, hairline settings trigger, and native Win11
/// caption controls (or the macOS traffic lights in their own island).
class DesktopShell extends ConsumerStatefulWidget {
  const DesktopShell({
    super.key,
    required this.location,
    required this.child,
    this.onSelectBranch,
    this.query,
  });

  final String location;

  /// `q` of the current URL (search results page).
  final String? query;
  final Widget child;
  final ValueChanged<int>? onSelectBranch;

  @override
  ConsumerState<DesktopShell> createState() => _DesktopShellState();
}

class _DesktopShellState extends ConsumerState<DesktopShell> {
  final _searchCtrl = TextEditingController();
  final _searchFocus = FocusNode();

  /// TV: the remote starts on the Home tab.
  final _homeTabFocus = FocusNode(debugLabel: 'tv-home-tab');
  String? _syncedSearchKey;
  Timer? _warmUpTimer;

  BrowseKind? get _activeBrowseKind {
    if (widget.location.startsWith('/movies')) return BrowseKind.movies;
    if (widget.location.startsWith('/shows')) return BrowseKind.shows;
    return null;
  }

  bool get _onSearchPage => widget.location.startsWith(kSearchRoute);

  /// Tabs whose page is scrolled away from the top (each tab keeps its own
  /// scroll position in the indexed stack). Drives the fade under the top bar.
  final _scrolledTabs = <String>{};

  bool _onPageScroll(ScrollNotification n) {
    // Only the page itself; horizontal rails scroll on their own.
    if (n.metrics.axis != Axis.vertical) return false;
    final tab = wallpaperKeyFor(widget.location);
    final scrolled = n.metrics.pixels > 2;
    if (scrolled != _scrolledTabs.contains(tab)) {
      setState(() => scrolled ? _scrolledTabs.add(tab) : _scrolledTabs.remove(tab));
    }
    return false;
  }

  void _focusSearch() {
    if (!mounted) return;
    _searchFocus.requestFocus();
    _searchCtrl.selection = TextSelection(
      baseOffset: 0,
      extentOffset: _searchCtrl.text.length,
    );
  }

  @override
  void initState() {
    super.initState();
    activeDesktopSearchFocusHandler = _focusSearch;
    unawaited(_scheduleBrowseWarmUp());
    if (isTvUi) {
      // After the first frame: the tab's own navigator claims focus for its
      // first page while it builds, which would win over `autofocus`.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        final primary = FocusManager.instance.primaryFocus;
        if (mounted && (primary == null || primary is FocusScopeNode)) _homeTabFocus.requestFocus();
      });
    }
  }

  /// Once Home has its data, give its own posters a head start, then warm the
  /// Movies and Series posters in the background.
  Future<void> _scheduleBrowseWarmUp() async {
    try {
      await ref.read(homeFeedProvider.future);
    } catch (_) {
      // Home failed to load; the browse tabs will show their own error.
    }
    if (!mounted) return;
    _warmUpTimer = Timer(const Duration(milliseconds: 1500), () {
      if (mounted) unawaited(warmUpBrowsePosters(context, ref));
    });
  }

  @override
  void dispose() {
    _warmUpTimer?.cancel();
    if (identical(activeDesktopSearchFocusHandler, _focusSearch)) {
      activeDesktopSearchFocusHandler = null;
    }
    _searchFocus.dispose();
    _homeTabFocus.dispose();
    _searchCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    // Background Trakt sync while the app runs (never throws).
    ref.watch(traktAutoSyncProvider);
    final kind = _activeBrowseKind;
    // The field shows the active tab's query: the browse filter on Movies /
    // Series, the results page's query there, empty on the other tabs.
    final searchQuery = _onSearchPage ? (widget.query ?? '') : null;
    final syncKey = kind?.name ?? (searchQuery != null ? 'search:$searchQuery' : 'none');
    if (syncKey != _syncedSearchKey) {
      _syncedSearchKey = syncKey;
      final text = kind != null ? ref.read(browseFilterProvider(kind)).keywords : (searchQuery ?? '');
      if (_searchCtrl.text != text) _searchCtrl.text = text;
    }

    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      body: PhoenixWallpaper(
        imageUrl: ref.watch(shellWallpaperProvider(wallpaperKeyFor(widget.location))),
        // The bar floats over the page: content scrolls under the islands
        // (pages pad their top by PhoenixMetrics.shellBarExtent) instead of
        // being cut at a hard edge.
        child: Stack(
          children: [
            Positioned.fill(
              child: NotificationListener<ScrollNotification>(
                onNotification: _onPageScroll,
                child: widget.child,
              ),
            ),
            // Once the page moves, it fades out into the dark behind the bar.
            Positioned(
              top: 0,
              left: 0,
              right: 0,
              height: PhoenixMetrics.shellBarExtent + 48,
              child: IgnorePointer(
                child: AnimatedOpacity(
                  opacity: _scrolledTabs.contains(wallpaperKeyFor(widget.location)) ? 1 : 0,
                  duration: const Duration(milliseconds: 180),
                  child: const DecoratedBox(
                    decoration: BoxDecoration(
                      gradient: LinearGradient(
                        begin: Alignment.topCenter,
                        end: Alignment.bottomCenter,
                        stops: [0.0, 0.5, 1.0],
                        colors: [Color(0xF0070709), Color(0xB3070709), Color(0x00070709)],
                      ),
                    ),
                  ),
                ),
              ),
            ),
            Positioned(
              top: 0,
              left: 0,
              right: 0,
              child: _TopNavBar(
                location: widget.location,
                activeKind: kind,
                searchCtrl: _searchCtrl,
                searchFocus: _searchFocus,
                homeTabFocus: _homeTabFocus,
                onSelectBranch: widget.onSelectBranch,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _TopNavBar extends ConsumerWidget {
  const _TopNavBar({
    required this.location,
    required this.activeKind,
    required this.searchCtrl,
    required this.searchFocus,
    required this.homeTabFocus,
    this.onSelectBranch,
  });

  final String location;
  final BrowseKind? activeKind;
  final TextEditingController searchCtrl;
  final FocusNode searchFocus;
  final FocusNode homeTabFocus;
  final ValueChanged<int>? onSelectBranch;

  /// Gap between an island's rim and the controls in it; with 40px controls
  /// this makes the island exactly [PhoenixMetrics.islandHeight].
  static const _islandInset = (PhoenixMetrics.islandHeight - PhoenixMetrics.controlHeight) / 2;

  static const _tabs = [
    (path: '/home', label: _navHome),
    (path: '/movies', label: _navMovies),
    (path: '/shows', label: _navSeries),
    (path: '/favorites', label: _navFavorites),
    (path: '/watched', label: _navWatched),
  ];

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final kind = activeKind;
    final filter = kind != null ? ref.watch(browseFilterProvider(kind)) : null;
    final onSearch = location.startsWith(kSearchRoute);

    // Two floating glass islands on the page gutter: navigation on the left,
    // search + tools + window buttons on the right. The space between them is
    // the window's drag area (the whole strip is), so the wallpaper shows
    // through like an open title bar.
    return RepaintBoundary(
      child: DesktopWindowDragArea(
        child: Padding(
          padding: EdgeInsets.fromLTRB(
            PhoenixMetrics.pageGutter,
            PhoenixMetrics.shellBarTop,
            PhoenixMetrics.pageGutter,
            0,
          ),
          child: SizedBox(
            height: PhoenixMetrics.islandHeight,
            child: Row(
              children: [
                const MacTrafficLightIsland(),
                PhoenixGlass(
                  tone: GlassTone.island,
                  radius: PhoenixRadius.lg,
                  shadow: false,
                  blur: true,
                  padding: const EdgeInsets.all(_islandInset),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const _BrandMark(),
                      const SizedBox(width: 4),
                      for (var i = 0; i < _tabs.length; i++) ...[
                        // A little air so a hovered tab never touches the active one.
                        if (i > 0) const SizedBox(width: 4),
                        PhoenixTextButton(
                          label: _tabs[i].label(context.l10n),
                          focusNode: i == 0 ? homeTabFocus : null,
                          active: !onSearch &&
                              (location == _tabs[i].path || location.startsWith('${_tabs[i].path}/')),
                          onTap: () => onSelectBranch != null ? onSelectBranch!(i) : context.go(_tabs[i].path),
                        ),
                      ],
                    ],
                  ),
                ),
                const Spacer(),
                PhoenixGlass(
                  tone: GlassTone.island,
                  radius: PhoenixRadius.lg,
                  shadow: false,
                  blur: true,
                  padding: const EdgeInsets.all(_islandInset),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      // On Movies / Series it filters that grid; anywhere else it
                      // opens the combined movies + series results page.
                      _CommandSearchField(
                        controller: searchCtrl,
                        focusNode: searchFocus,
                        hasKeywords: kind != null && filter != null ? filter.keywords.isNotEmpty : onSearch,
                        onSubmitted: (v) {
                          final q = v.trim();
                          if (kind != null) {
                            ref.read(browseFilterProvider(kind).notifier).setKeywords(q);
                          } else if (q.isNotEmpty) {
                            context.go(Uri(path: kSearchRoute, queryParameters: {'q': q}).toString());
                          }
                        },
                        onClear: () {
                          searchCtrl.clear();
                          if (kind != null) {
                            ref.read(browseFilterProvider(kind).notifier).clearSearch();
                          } else if (onSearch) {
                            context.go('/home');
                          }
                        },
                      ),
                      const _IslandDivider(),
                      if (!isTvUi)
                        PhoenixIconButton(
                          icon: Icons.keyboard_alt_outlined,
                          iconSize: 18,
                          tooltip: context.l10n.shellShortcutsTooltip,
                          onTap: () => unawaited(showKeyboardShortcutsDialog(context)),
                        ),
                      PhoenixIconButton(
                        icon: Icons.downloading_rounded,
                        iconSize: 18,
                        tooltip: context.l10n.shellDownloadsTooltip,
                        active: location == '/downloads',
                        onTap: () => context.push('/downloads'),
                      ),
                      PhoenixIconButton(
                        icon: Icons.tune_rounded,
                        iconSize: 18,
                        tooltip: context.l10n.shellSettingsTooltip(shortcutLabel(context.l10n, ',')),
                        active: location == '/settings',
                        onTap: () => context.push('/settings'),
                      ),
                      if (hasDesktopCaptionButtons) ...[
                        const _IslandDivider(),
                        const DesktopWindowButtons(compact: true),
                      ],
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Hairline between groups inside an island.
class _IslandDivider extends StatelessWidget {
  const _IslandDivider();

  @override
  Widget build(BuildContext context) {
    return Container(
      width: 1,
      height: 22,
      margin: const EdgeInsets.symmetric(horizontal: 6),
      color: const Color(0x1AFFFFFF),
    );
  }
}

/// The Phoenix mark at the start of the left island (brand only, no action).
class _BrandMark extends StatelessWidget {
  const _BrandMark();

  @override
  Widget build(BuildContext context) {
    return const SizedBox(
      width: 44,
      height: PhoenixMetrics.controlHeight,
      child: Center(child: PhoenixMark(size: 32)),
    );
  }
}

String _navHome(AppLocalizations l) => l.navHome;
String _navMovies(AppLocalizations l) => l.navMovies;
String _navSeries(AppLocalizations l) => l.navSeries;
String _navFavorites(AppLocalizations l) => l.navFavorites;
String _navWatched(AppLocalizations l) => l.navWatched;

/// Sort picker for the Movies / Series toolbar.
class BrowseSortMenu extends StatelessWidget {
  const BrowseSortMenu({super.key, required this.selected, required this.onSelected, this.tmdb = false});

  final SortBy selected;
  final ValueChanged<SortBy> onSelected;

  /// TMDB mode: more sorts, and Featured reads Top rated.
  final bool tmdb;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return PhoenixMenuButton<SortBy>(
      tooltip: l.sortBy,
      selected: selected,
      onSelected: onSelected,
      items: [
        for (final s in browseSorts(tmdb: tmdb)) PhoenixMenuItem(value: s, label: sortLabel(l, s, tmdb: tmdb)),
      ],
      child: _GhostDropdownLabel(prefix: l.sort, value: sortLabel(l, selected, tmdb: tmdb)),
    );
  }
}

/// Year picker for the Movies / Series toolbar: Legacy's Newest takes one
/// year; TMDB offers All years (`null`), recent years and decades.
class BrowseYearMenu extends StatelessWidget {
  const BrowseYearMenu({super.key, required this.years, required this.selected, required this.onSelected});

  /// Menu entries, newest first (`null` = All years).
  final List<String?> years;
  final String? selected;
  final ValueChanged<String?> onSelected;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    // A closed menu answers null, so All years travels as ''.
    return PhoenixMenuButton<String>(
      tooltip: l.sortYear,
      selected: selected ?? '',
      onSelected: (y) => onSelected(y.isEmpty ? null : y),
      items: [for (final y in years) PhoenixMenuItem(value: y ?? '', label: yearLabel(l, y))],
      child: _GhostDropdownLabel(prefix: l.sortYear, value: yearLabel(l, selected)),
    );
  }
}

/// Studio picker for the Movies / Series toolbar (TMDB mode): All studios
/// (`null`) and the big studios and networks.
class BrowseStudioMenu extends StatelessWidget {
  const BrowseStudioMenu({
    super.key,
    required this.studios,
    required this.selected,
    required this.onSelected,
    this.selectedName,
  });

  /// The menu, in order.
  final List<StudioItem> studios;
  final String? selected;

  /// [selected]'s name when it isn't in [studios] (a Home row's studio).
  final String? selectedName;
  final ValueChanged<String?> onSelected;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final name = studioNameOf(selected, studios, fallback: selectedName);
    final listed = selected == null || studios.any((s) => s.key == selected);
    // A closed menu answers null, so All studios travels as ''.
    return PhoenixMenuButton<String>(
      tooltip: l.sortStudio,
      selected: selected ?? '',
      onSelected: (k) => onSelected(k.isEmpty ? null : k),
      items: [
        PhoenixMenuItem(value: '', label: l.filterAllStudios),
        if (!listed) PhoenixMenuItem(value: selected!, label: name ?? selected!),
        for (final s in studios) PhoenixMenuItem(value: s.key, label: s.name),
      ],
      child: _GhostDropdownLabel(prefix: l.sortStudio, value: name ?? l.filterAllStudios),
    );
  }
}

class _GhostDropdownLabel extends StatefulWidget {
  const _GhostDropdownLabel({required this.prefix, required this.value});

  final String prefix;
  final String value;

  @override
  State<_GhostDropdownLabel> createState() => _GhostDropdownLabelState();
}

class _GhostDropdownLabelState extends State<_GhostDropdownLabel> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: PhoenixGlass(
        radius: PhoenixRadius.md,
        shadow: false,
        borderColor: _hovered ? const Color(0x40FFFFFF) : null,
        child: SizedBox(
          height: PhoenixMetrics.controlHeight,
          child: Padding(
            padding: const EdgeInsets.only(left: 14, right: 10),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  '${widget.prefix}  ',
                  style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                ),
                Text(
                  widget.value,
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.small,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                const SizedBox(width: 6),
                const Icon(Icons.keyboard_arrow_down_rounded, color: PhoenixColors.textSecondary, size: 16),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Compact, dead-center command-style search field (no clunky oval border).
class _CommandSearchField extends StatefulWidget {
  const _CommandSearchField({
    required this.controller,
    required this.focusNode,
    required this.hasKeywords,
    required this.onSubmitted,
    required this.onClear,
  });

  final TextEditingController controller;
  final FocusNode focusNode;
  final bool hasKeywords;
  final ValueChanged<String> onSubmitted;
  final VoidCallback onClear;

  @override
  State<_CommandSearchField> createState() => _CommandSearchFieldState();
}

class _CommandSearchFieldState extends State<_CommandSearchField> {
  bool _focused = false;

  /// TV: the remote lands on the field as a whole; OK starts typing.
  final _tvNode = FocusNode(debugLabel: 'tv-search');

  void _onFocusChanged() {
    if (!mounted) return;
    final focused = widget.focusNode.hasFocus;
    setState(() => _focused = focused);
    if (isTvUi && !focused) {
      // Done typing: the D-pad walks past the field again, and the remote's
      // focus stays on it instead of getting lost.
      widget.focusNode.canRequestFocus = false;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        final primary = FocusManager.instance.primaryFocus;
        if (mounted && (primary == null || primary is FocusScopeNode)) _tvNode.requestFocus();
      });
    }
  }

  void _startTyping() {
    widget.focusNode.canRequestFocus = true;
    widget.focusNode.requestFocus();
  }

  @override
  void initState() {
    super.initState();
    _focused = widget.focusNode.hasFocus;
    widget.focusNode.addListener(_onFocusChanged);
    // TV: arrows must not drop into the text field (it would open the keyboard).
    if (isTvUi) widget.focusNode.canRequestFocus = false;
  }

  @override
  void didUpdateWidget(_CommandSearchField oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.focusNode != widget.focusNode) {
      oldWidget.focusNode.removeListener(_onFocusChanged);
      _focused = widget.focusNode.hasFocus;
      widget.focusNode.addListener(_onFocusChanged);
    }
  }

  @override
  void dispose() {
    widget.focusNode.removeListener(_onFocusChanged);
    _tvNode.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return TvFocusable(
      focusNode: _tvNode,
      onActivate: _startTyping,
      child: _buildField(context),
    );
  }

  Widget _buildField(BuildContext context) {
    final showClear = widget.hasKeywords || widget.controller.text.isNotEmpty;
    // A quietly tinted field inside the right island; focus lights an ember ring.
    return AnimatedContainer(
      duration: const Duration(milliseconds: 140),
      // Narrower on a TV (960 dp wide): both islands must fit on one line.
      width: isTvUi ? 260 : 320,
      height: 40,
      padding: const EdgeInsets.only(left: 14, right: 8),
      decoration: BoxDecoration(
        color: _focused ? const Color(0x17FFFFFF) : const Color(0x0DFFFFFF),
        borderRadius: BorderRadius.circular(PhoenixRadius.md),
        border: Border.all(color: _focused ? const Color(0x80EF4A3C) : const Color(0x00FFFFFF)),
      ),
      child: Row(
        children: [
          Icon(
            Icons.search_rounded,
            size: 18,
            color: _focused ? PhoenixColors.textPrimary : PhoenixColors.textMuted,
          ),
          const SizedBox(width: 10),
          Expanded(
            child: TextField(
              focusNode: widget.focusNode,
              controller: widget.controller,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.body,
                fontWeight: FontWeight.w500,
                height: 1.1,
              ),
              textInputAction: TextInputAction.search,
              onChanged: (_) => setState(() {}),
              onSubmitted: widget.onSubmitted,
              decoration: InputDecoration(
                hintText: context.l10n.searchTitlesHint,
                hintStyle: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.body),
                border: InputBorder.none,
                isCollapsed: true,
                contentPadding: EdgeInsets.zero,
              ),
            ),
          ),
          if (!showClear && !_focused && !isTvUi)
            Padding(
              padding: const EdgeInsets.only(right: 4),
              child: Text(
                usesCommandKey ? shortcutLabel(context.l10n, 'F') : '${context.l10n.keyCtrl} F',
                style: const TextStyle(
                  color: PhoenixColors.textMuted,
                  fontSize: PhoenixType.micro,
                  fontWeight: FontWeight.w600,
                  letterSpacing: 0.4,
                ),
              ),
            ),
          if (showClear)
            MouseRegion(
              cursor: SystemMouseCursors.click,
              child: GestureDetector(
                onTap: widget.onClear,
                child: Tooltip(
                  message: context.l10n.clearSearch,
                  child: Container(
                    width: 26,
                    height: 26,
                    margin: const EdgeInsets.only(left: 4),
                    decoration: const BoxDecoration(shape: BoxShape.circle, color: Color(0x1AFFFFFF)),
                    child: const Icon(Icons.close_rounded, size: 14, color: PhoenixColors.textSecondary),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

