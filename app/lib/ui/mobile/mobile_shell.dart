import 'dart:math' as math;

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform;
import 'package:flutter/rendering.dart' show ScrollDirection;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../desktop/desktop_wallpaper.dart' show shellWallpaperProvider, wallpaperKeyFor;
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';
import 'mobile_search_screen.dart' show searchTabTapsProvider;
import 'mobile_widgets.dart' show MobileAndroidNavScrim;
import '../../features/accounts/application/accounts_providers.dart' show traktAutoSyncProvider;
import '../../features/browse/application/library_providers.dart' show savedReleasesProvider;
import '../../features/search/presentation/search_actions.dart' show kSearchRoute;
import '../../l10n/l10n.dart';

/// Height of the floating tab dock.
const double kMobileDockHeight = 64;

/// Height of the dock while folded to icons (page scrolling down).
const double kMobileDockCompactHeight = 50;

/// Gap between the screen's bottom edge and the dock.
///
/// iOS: the bottom inset (~34 pt) is the home-indicator area, mostly empty
/// margin; native tab bars sit just above the indicator, so the dock uses
/// part of it. Android: the inset is the navigation bar (gesture handle or
/// three buttons), which the dock must clear completely.
double mobileDockBottom(BuildContext context) {
  final inset = MediaQuery.viewPaddingOf(context).bottom;
  if (defaultTargetPlatform == TargetPlatform.iOS) {
    return inset > 0 ? math.max(inset - 16, 10) : 14;
  }
  return inset + 14;
}

/// Bottom padding for scrolling tab content, so its end clears the dock.
double mobileDockClearance(BuildContext context) =>
    mobileDockBottom(context) + kMobileDockHeight + 34;

/// Wallpaper key of a phone tab: Favorites and Watched are one Library tab.
String mobileWallpaperKeyFor(String location) =>
    location.startsWith('/watched') ? '/favorites' : wallpaperKeyFor(location);

/// iOS-first Liquid Glass mobile shell: edge-to-edge content over the tab's
/// blurred artwork wallpaper (set by each tab with `SetShellWallpaper`),
/// beneath a floating frosted tab dock (used on iOS and Android).
///
/// Like iOS 26 tab bars, the dock folds into a smaller icons-only capsule while
/// the page is scrolled down (more of the page shows) and unfolds when it is
/// scrolled back up, reaches its top, or the tab changes.
class MobileLiquidGlassShell extends ConsumerStatefulWidget {
  const MobileLiquidGlassShell({super.key, required this.location, required this.child});

  final String location;
  final Widget child;

  static const _tabs = [
    (path: '/home', label: _tabHome, icon: Icons.auto_awesome_rounded),
    (path: '/movies', label: _tabMovies, icon: Icons.movie_rounded),
    (path: '/shows', label: _tabSeries, icon: Icons.live_tv_rounded),
    (path: kSearchRoute, label: _tabSearch, icon: Icons.search_rounded),
    // Library = Favorites (heart on details) + Watched (eye), so not a bookmark icon.
    (path: '/favorites', label: _tabLibrary, icon: Icons.video_library_rounded),
  ];

  @override
  ConsumerState<MobileLiquidGlassShell> createState() => _MobileLiquidGlassShellState();
}

class _MobileLiquidGlassShellState extends ConsumerState<MobileLiquidGlassShell> {
  /// Dock folded to icons. A notifier, so scrolling rebuilds only the dock.
  final _compact = ValueNotifier<bool>(false);

  @override
  void didUpdateWidget(MobileLiquidGlassShell old) {
    super.didUpdateWidget(old);
    if (old.location != widget.location) _compact.value = false;
  }

  @override
  void dispose() {
    _compact.dispose();
    super.dispose();
  }

  bool _onScroll(ScrollNotification n) {
    // The page's vertical scrolling only, never the horizontal rails in it.
    if (n.metrics.axis != Axis.vertical) return false;
    // The direction comes first: a drag down from the very top reports its
    // direction while the page is still at offset 0.
    if (n is UserScrollNotification) {
      if (n.direction == ScrollDirection.reverse) _compact.value = true;
      if (n.direction == ScrollDirection.forward) _compact.value = false;
    } else if (n is ScrollUpdateNotification && n.metrics.pixels <= n.metrics.minScrollExtent) {
      _compact.value = false;
    }
    return false;
  }

  int get _index {
    final location = widget.location;
    final path = location.startsWith('/watched') ? '/favorites' : location;
    final i = MobileLiquidGlassShell._tabs.indexWhere((t) => path.startsWith(t.path));
    return i < 0 ? 0 : i;
  }

  @override
  Widget build(BuildContext context) {
    // Background Trakt sync while the app runs (never throws).
    ref.watch(traktAutoSyncProvider);
    ref.watch(savedReleasesProvider);
    final active = _index;
    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      // Keep the floating tab dock anchored behind the soft keyboard rather
      // than riding up above it (matches native Android/iOS bottom nav bars).
      resizeToAvoidBottomInset: false,
      body: PhoenixWallpaper(
        imageUrl: ref.watch(shellWallpaperProvider(mobileWallpaperKeyFor(widget.location))),
        child: Stack(
          fit: StackFit.expand,
          children: [
            NotificationListener<ScrollNotification>(
              onNotification: _onScroll,
              child: widget.child,
            ),
            // Fade strictly below the dock behind Android's system nav bar so
            // posters still shine through the frosted dock.
            const Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              child: MobileAndroidNavScrim(extraHeight: 18),
            ),
            ValueListenableBuilder<bool>(
              valueListenable: _compact,
              builder: (context, compact, _) => AnimatedPositioned(
                duration: _dockMotion,
                curve: Curves.easeOutCubic,
                left: compact ? 64 : 18,
                right: compact ? 64 : 18,
                bottom: mobileDockBottom(context),
                child: _LiquidGlassDock(
                  tabs: MobileLiquidGlassShell._tabs,
                  activeIndex: active,
                  compact: compact,
                  onSelect: (i) {
                    final path = MobileLiquidGlassShell._tabs[i].path;
                    context.go(path);
                    // A second tap on Search starts a new one.
                    if (i == active && path == kSearchRoute) ref.read(searchTabTapsProvider.notifier).add();
                  },
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// How fast the dock folds and unfolds.
const _dockMotion = Duration(milliseconds: 260);

class _LiquidGlassDock extends StatelessWidget {
  const _LiquidGlassDock({
    required this.tabs,
    required this.activeIndex,
    required this.compact,
    required this.onSelect,
  });

  final List<({String path, String Function(AppLocalizations) label, IconData icon})> tabs;
  final int activeIndex;
  final bool compact;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    // The shared frost (saturated blur, quiet rim). Its live blur is one of the
    // two that run while a page scrolls (the other: the header's).
    return PhoenixFrost(
      radius: PhoenixRadius.pill,
      sigma: 28,
      child: AnimatedContainer(
        duration: _dockMotion,
        curve: Curves.easeOutCubic,
        height: compact ? kMobileDockCompactHeight : kMobileDockHeight,
        child: Padding(
          padding: const EdgeInsets.all(5),
          child: Row(
            children: [
              for (var i = 0; i < tabs.length; i++)
                Expanded(
                  child: _LiquidGlassTab(
                    icon: tabs[i].icon,
                    label: tabs[i].label(context.l10n),
                    selected: i == activeIndex,
                    compact: compact,
                    onTap: () => onSelect(i),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

class _LiquidGlassTab extends StatelessWidget {
  const _LiquidGlassTab({
    required this.icon,
    required this.label,
    required this.selected,
    required this.compact,
    required this.onTap,
  });

  final IconData icon;
  final String label;
  final bool selected;

  /// Icon only (the dock is folded); the label stays in the semantics.
  final bool compact;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final ink = selected ? PhoenixColors.accent : Colors.white.withValues(alpha: 0.78);
    return Semantics(
      button: true,
      selected: selected,
      label: label,
      excludeSemantics: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 200),
          curve: Curves.easeOutCubic,
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(PhoenixRadius.pill),
            color: selected ? PhoenixColors.accentTint : Colors.transparent,
            border: Border.all(color: selected ? PhoenixColors.borderAccent : Colors.transparent),
          ),
          child: Column(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              Icon(icon, size: 21, color: ink),
              // The label folds away with the dock, and never takes more than
              // the room under the icon (large text, or a dock still unfolding).
              Flexible(
                child: AnimatedSize(
                  duration: _dockMotion,
                  curve: Curves.easeOutCubic,
                  child: compact
                      ? const SizedBox(width: double.infinity)
                      : Padding(
                          padding: const EdgeInsets.only(top: 2),
                          // Five tabs on a narrow phone: a long name ("Bibliothèque")
                          // gets a little smaller rather than cut.
                          child: FittedBox(
                            fit: BoxFit.scaleDown,
                            child: Text(
                              label,
                              maxLines: 1,
                              style: TextStyle(
                                color: ink,
                                fontSize: PhoenixType.micro,
                                fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
                              ),
                            ),
                          ),
                        ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

String _tabHome(AppLocalizations l) => l.navHome;
String _tabMovies(AppLocalizations l) => l.navMovies;
String _tabSeries(AppLocalizations l) => l.navSeries;
String _tabSearch(AppLocalizations l) => l.searchEyebrow;
String _tabLibrary(AppLocalizations l) => l.library;
