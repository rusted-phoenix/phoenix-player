import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/shortcut_keys.dart';
import '../../features/accounts/application/accounts_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/search/presentation/search_actions.dart' show kSearchRoute;
import '../../src/rust/api/types.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_menu.dart';
import '../theme/phoenix_controls.dart';
import '../theme/phoenix_theme.dart';
import 'desktop_wallpaper.dart';
import 'desktop_browse_screen.dart' show warmUpBrowsePosters;
import 'desktop_search_window.dart';
import 'desktop_shortcuts_dialog.dart';
import 'window_chrome.dart';
import '../../l10n/l10n.dart';

/// Architectural 48px seamless desktop shell: minimal brand mark, refined text
/// navigation with amber hairline indicator, the search button, hairline
/// settings trigger, and native Win11 caption controls (or the macOS traffic lights in their own island).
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
  /// TV: the remote starts on the Home tab.
  final _homeTabFocus = FocusNode(debugLabel: 'tv-home-tab');
  Timer? _warmUpTimer;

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

  @override
  void initState() {
    super.initState();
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
    _homeTabFocus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    // Background Trakt sync while the app runs (never throws).
    ref.watch(traktAutoSyncProvider);
    ref.watch(savedReleasesProvider);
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
              // One line of a fixed height that has to fit the smallest window,
              // with the window's own buttons at its end.
              child: MediaQuery.withClampedTextScaling(
                maxScaleFactor: 1.5,
                // One blur of the screen for all islands, not one for each.
                child: BackdropGroup(
                  child: _TopNavBar(
                    location: widget.location,
                    query: widget.query,
                    homeTabFocus: _homeTabFocus,
                    onSelectBranch: widget.onSelectBranch,
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _TopNavBar extends StatelessWidget {
  const _TopNavBar({
    required this.location,
    required this.query,
    required this.homeTabFocus,
    this.onSelectBranch,
  });

  final String location;
  final String? query;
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
  Widget build(BuildContext context) {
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
                      PhoenixIconButton(
                        icon: Icons.search_rounded,
                        tooltip: context.l10n.searchTooltip(shortcutLabel(context.l10n, 'S')),
                        active: onSearch,
                        onTap: () => unawaited(showDesktopSearch(context, text: onSearch ? query ?? '' : '')),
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
  });

  /// The menu, in order.
  final List<StudioItem> studios;
  final String? selected;
  final ValueChanged<String?> onSelected;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final name = studioNameOf(selected, studios);
    // A closed menu answers null, so All studios travels as ''.
    return PhoenixMenuButton<String>(
      tooltip: l.sortStudio,
      selected: selected ?? '',
      onSelected: (k) => onSelected(k.isEmpty ? null : k),
      items: [
        PhoenixMenuItem(value: '', label: l.filterAllStudios),
        for (final s in studios) PhoenixMenuItem(value: s.key, label: s.name),
      ],
      child: _GhostDropdownLabel(prefix: l.sortStudio, value: name ?? l.filterAllStudios),
    );
  }
}

/// The theme that filters the page, picked in the search. A click removes it.
class BrowseThemeChip extends StatelessWidget {
  const BrowseThemeChip({super.key, required this.label, required this.onRemove});

  final String label;
  final VoidCallback onRemove;

  @override
  Widget build(BuildContext context) => Tooltip(
    message: context.l10n.removeTheme,
    child: GestureDetector(
      onTap: onRemove,
      child: _GhostDropdownLabel(value: label, icon: Icons.close_rounded),
    ),
  );
}

class _GhostDropdownLabel extends StatefulWidget {
  const _GhostDropdownLabel({this.prefix, required this.value, this.icon = Icons.keyboard_arrow_down_rounded});

  final String? prefix;
  final String value;

  /// After the value.
  final IconData icon;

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
                if (widget.prefix != null)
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
                Icon(widget.icon, color: PhoenixColors.textSecondary, size: 16),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
