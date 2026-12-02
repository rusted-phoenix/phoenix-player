import 'dart:math' as math;

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../desktop/desktop_wallpaper.dart' show shellWallpaperProvider, wallpaperKeyFor;
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';
import 'mobile_widgets.dart' show MobileAndroidNavScrim;
import '../../l10n/l10n.dart';

/// Height of the floating tab dock.
const double kMobileDockHeight = 64;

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
class MobileLiquidGlassShell extends ConsumerWidget {
  const MobileLiquidGlassShell({super.key, required this.location, required this.child});

  final String location;
  final Widget child;

  static const _tabs = [
    (path: '/home', label: _tabHome, icon: Icons.auto_awesome_rounded),
    (path: '/movies', label: _tabMovies, icon: Icons.movie_rounded),
    (path: '/shows', label: _tabSeries, icon: Icons.live_tv_rounded),
    // Library = Favorites (heart on details) + Watched (eye), so not a bookmark icon.
    (path: '/favorites', label: _tabLibrary, icon: Icons.video_library_rounded),
  ];

  int get _index {
    if (location.startsWith('/watched')) return 3;
    final i = _tabs.indexWhere((t) => location.startsWith(t.path));
    return i < 0 ? 0 : i;
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final active = _index;
    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      // Keep the floating tab dock anchored behind the soft keyboard rather
      // than riding up above it (matches native Android/iOS bottom nav bars).
      resizeToAvoidBottomInset: false,
      body: PhoenixWallpaper(
        imageUrl: ref.watch(shellWallpaperProvider(mobileWallpaperKeyFor(location))),
        child: Stack(
          fit: StackFit.expand,
          children: [
            child,
            // Fade strictly below the dock behind Android's system nav bar so
            // posters still shine through the frosted dock.
            const Positioned(
              left: 0,
              right: 0,
              bottom: 0,
              child: MobileAndroidNavScrim(extraHeight: 18),
            ),
            Positioned(
              left: 18,
              right: 18,
              bottom: mobileDockBottom(context),
              child: _LiquidGlassDock(
                tabs: _tabs,
                activeIndex: active,
                onSelect: (i) => context.go(_tabs[i].path),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _LiquidGlassDock extends StatelessWidget {
  const _LiquidGlassDock({required this.tabs, required this.activeIndex, required this.onSelect});

  final List<({String path, String Function(AppLocalizations) label, IconData icon})> tabs;
  final int activeIndex;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    // The shared frost (saturated blur, quiet rim): the dock is small, so its
    // live blur is cheap even while the page scrolls beneath it.
    return PhoenixFrost(
      radius: PhoenixRadius.pill,
      sigma: 28,
      child: SizedBox(
        height: kMobileDockHeight,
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
    required this.onTap,
  });

  final IconData icon;
  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return GestureDetector(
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
            Icon(
              icon,
              size: 21,
              color: selected ? PhoenixColors.accent : Colors.white.withValues(alpha: 0.78),
            ),
            const SizedBox(height: 2),
            Text(
              label,
              style: TextStyle(
                color: selected ? PhoenixColors.accent : Colors.white.withValues(alpha: 0.78),
                fontSize: PhoenixType.micro,
                fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

String _tabHome(AppLocalizations l) => l.navHome;
String _tabMovies(AppLocalizations l) => l.navMovies;
String _tabSeries(AppLocalizations l) => l.navSeries;
String _tabLibrary(AppLocalizations l) => l.library;
