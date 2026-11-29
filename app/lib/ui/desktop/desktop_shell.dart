import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/accounts/application/accounts_providers.dart';
import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../src/rust/api/types.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';
import 'desktop_wallpaper.dart';
import 'desktop_browse_screen.dart' show warmUpBrowsePosters;
import 'desktop_shortcuts_dialog.dart';
import 'window_chrome.dart';
import '../../l10n/l10n.dart';

/// Route of the combined movies + series search results (desktop).
const kSearchRoute = '/home/search';

/// Active callback set by [DesktopShell] so `Ctrl+F` focuses the catalog search bar.
VoidCallback? activeDesktopSearchFocusHandler;

/// Architectural 48px seamless desktop shell: minimal brand mark, refined text
/// navigation with amber hairline indicator, ghost Genre/Sort menus, compact
/// command-style search field, hairline settings trigger, and native Win11
/// caption controls (or macOS left traffic-light inset).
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
    _searchCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    // One Trakt sync per launch when an account is connected (never throws).
    ref.watch(traktStartupSyncProvider);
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
        embers: widget.location == '/home',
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
    this.onSelectBranch,
  });

  final String location;
  final BrowseKind? activeKind;
  final TextEditingController searchCtrl;
  final FocusNode searchFocus;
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
            PhoenixMetrics.pageGutter + macOsTrafficLightInset,
            PhoenixMetrics.shellBarTop,
            PhoenixMetrics.pageGutter,
            0,
          ),
          child: SizedBox(
            height: PhoenixMetrics.islandHeight,
            child: Row(
              children: [
                PhoenixGlass(
                  tone: GlassTone.island,
                  radius: PhoenixRadius.lg,
                  shadow: false,
                  blur: true,
                  padding: const EdgeInsets.all(_islandInset),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      _BrandTile(
                        onTap: () => onSelectBranch != null ? onSelectBranch!(0) : context.go('/home'),
                      ),
                      const SizedBox(width: 6),
                      for (var i = 0; i < _tabs.length; i++)
                        _NavTab(
                          label: _tabs[i].label(context.l10n),
                          active: !onSearch &&
                              (location == _tabs[i].path || location.startsWith('${_tabs[i].path}/')),
                          onTap: () => onSelectBranch != null ? onSelectBranch!(i) : context.go(_tabs[i].path),
                        ),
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
                      _HeaderIconTrigger(
                        icon: Icons.keyboard_alt_outlined,
                        tooltip: context.l10n.shellShortcutsTooltip,
                        active: false,
                        onTap: () => unawaited(showKeyboardShortcutsDialog(context)),
                      ),
                      _HeaderIconTrigger(
                        icon: Icons.downloading_rounded,
                        tooltip: context.l10n.shellDownloadsTooltip,
                        active: location == '/downloads',
                        onTap: () => context.push('/downloads'),
                      ),
                      _HeaderIconTrigger(
                        icon: Icons.tune_rounded,
                        tooltip: context.l10n.shellSettingsTooltip,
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

/// The Phoenix flame on a small ember-tinted tile (goes Home).
class _BrandTile extends StatelessWidget {
  const _BrandTile({required this.onTap});

  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: context.l10n.navHome,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: onTap,
          child: Container(
            width: 40,
            height: 40,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(PhoenixRadius.md),
              gradient: const RadialGradient(
                center: Alignment(0, -0.4),
                colors: [Color(0x59FF8A6E), Color(0x1FEF4A3C)],
              ),
              border: Border.all(color: const Color(0x40FF8A6E)),
            ),
            child: const PhoenixMark(size: 22),
          ),
        ),
      ),
    );
  }
}

class _NavTab extends StatefulWidget {
  const _NavTab({required this.label, required this.active, required this.onTap});

  final String label;
  final bool active;
  final VoidCallback onTap;

  @override
  State<_NavTab> createState() => _NavTabState();
}

class _NavTabState extends State<_NavTab> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final active = widget.active;
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 150),
          height: 40,
          padding: const EdgeInsets.symmetric(horizontal: 14),
          alignment: Alignment.center,
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(PhoenixRadius.md),
            color: active
                ? const Color(0x1FFFFFFF)
                : _hovered
                    ? const Color(0x0DFFFFFF)
                    : const Color(0x00FFFFFF),
          ),
          child: Text(
            widget.label,
            style: TextStyle(
              color: active
                  ? Colors.white
                  : _hovered
                      ? PhoenixColors.textPrimary
                      : PhoenixColors.textSecondary,
              fontSize: PhoenixType.body,
              fontWeight: active ? FontWeight.w600 : FontWeight.w500,
              letterSpacing: -0.1,
            ),
          ),
        ),
      ),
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
  const BrowseSortMenu({super.key, required this.selected, required this.onSelected});

  final SortBy selected;
  final ValueChanged<SortBy> onSelected;

  @override
  Widget build(BuildContext context) {
    return PopupMenuButton<SortBy>(
      tooltip: context.l10n.sortBy,
      offset: const Offset(0, 38),
      initialValue: selected,
      onSelected: onSelected,
      itemBuilder: (_) => [
        for (final s in SortBy.values)
          PopupMenuItem(
            value: s,
            height: 36,
            child: Text(
              sortLabel(context.l10n, s),
              style: TextStyle(
                fontSize: PhoenixType.body,
                color: selected == s ? PhoenixColors.accent : PhoenixColors.textPrimary,
                fontWeight: selected == s ? FontWeight.w600 : FontWeight.w400,
              ),
            ),
          ),
      ],
      child: _GhostDropdownLabel(prefix: context.l10n.sort, value: sortLabel(context.l10n, selected)),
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

  void _onFocusChanged() {
    if (mounted) setState(() => _focused = widget.focusNode.hasFocus);
  }

  @override
  void initState() {
    super.initState();
    _focused = widget.focusNode.hasFocus;
    widget.focusNode.addListener(_onFocusChanged);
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
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final showClear = widget.hasKeywords || widget.controller.text.isNotEmpty;
    // A quietly tinted field inside the right island; focus lights an ember ring.
    return AnimatedContainer(
      duration: const Duration(milliseconds: 140),
      width: 320,
      height: 40,
      padding: const EdgeInsets.only(left: 14, right: 8),
      decoration: BoxDecoration(
        color: _focused ? const Color(0x17FFFFFF) : const Color(0x0DFFFFFF),
        borderRadius: BorderRadius.circular(PhoenixRadius.md),
        border: Border.all(color: _focused ? const Color(0x80EF4A3C) : const Color(0x00FFFFFF)),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.center,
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
          if (!showClear && !_focused)
            Padding(
              padding: const EdgeInsets.only(right: 4),
              child: Text(
                '${context.l10n.keyCtrl} F',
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

class _HeaderIconTrigger extends StatefulWidget {
  const _HeaderIconTrigger({
    required this.icon,
    required this.tooltip,
    required this.active,
    required this.onTap,
  });

  final IconData icon;
  final String tooltip;
  final bool active;
  final VoidCallback onTap;

  @override
  State<_HeaderIconTrigger> createState() => _HeaderIconTriggerState();
}

class _HeaderIconTriggerState extends State<_HeaderIconTrigger> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: widget.tooltip,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 110),
            width: 40,
            height: 40,
            decoration: BoxDecoration(
              color: _hovered || widget.active ? const Color(0x12FFFFFF) : Colors.transparent,
              borderRadius: BorderRadius.circular(PhoenixRadius.md),
            ),
            child: Icon(
              widget.icon,
              size: 18,
              color: widget.active || _hovered ? PhoenixColors.textPrimary : PhoenixColors.textMuted,
            ),
          ),
        ),
      ),
    );
  }
}
