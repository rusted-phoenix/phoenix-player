import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/accounts/application/accounts_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/search/presentation/search_actions.dart' show kSearchRoute;
import '../../l10n/l10n.dart';
import '../desktop/desktop_browse_screen.dart' show warmUpBrowsePosters;
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';
import 'tv_movie_screen.dart' show kTvPosterDecodeWidth;
import 'tv_theme.dart';

/// Holds the tab pages of the TV shell. Like the default indexed stack, but
/// the hidden tabs are also left out of focus, so the remote never moves onto
/// a card of a tab that is not on screen.
Widget tvBranchContainer(BuildContext context, StatefulNavigationShell navigationShell, List<Widget> children) {
  final current = navigationShell.currentIndex;
  return IndexedStack(
    index: current,
    children: [
      for (var i = 0; i < children.length; i++)
        ExcludeFocus(
          excluding: i != current,
          child: Offstage(
            offstage: i != current,
            child: TickerMode(enabled: i == current, child: children[i]),
          ),
        ),
    ],
  );
}

/// The Android TV shell: a side rail of icons on the left (Search, the five
/// tabs and Settings) and the tab page beside it. Like phones, the TV has no
/// Downloads page.
///
/// The rail is out of the remote's way until Left is pressed at the left edge
/// of the page: then it opens with labels over a dimmed page. Right or Back
/// closes it and puts the focus back where it was on the page. Back on a tab
/// other than Home goes to Home; Back on Home leaves the app.
class TvShell extends ConsumerStatefulWidget {
  const TvShell({
    super.key,
    required this.location,
    required this.child,
    required this.onSelectBranch,
  });

  final String location;
  final Widget child;
  final ValueChanged<int> onSelectBranch;

  @override
  ConsumerState<TvShell> createState() => _TvShellState();
}

/// Lets a TV page open the side rail itself, when it handles the D-pad on its
/// own (TV Home's rows).
class TvShellScope extends InheritedWidget {
  const TvShellScope({super.key, required this.openRail, required super.child});

  /// Opens the rail and moves the focus onto the current page's button.
  final VoidCallback openRail;

  /// The nearest shell, or null outside the TV shell (widget tests).
  static TvShellScope? maybeOf(BuildContext context) => context.getInheritedWidgetOfExactType<TvShellScope>();

  @override
  bool updateShouldNotify(TvShellScope old) => false;
}

enum _RailItem { search, home, movies, series, favorites, watched, settings }

class _TvShellState extends ConsumerState<TvShell> {
  bool _railOpen = false;
  final _contentNode = FocusNode(debugLabel: 'tv-content', canRequestFocus: false, skipTraversal: true);
  final _railNodes = {for (final item in _RailItem.values) item: FocusNode(debugLabel: 'tv-rail-${item.name}')};

  /// The control that last had focus on each page, to come back to it.
  final _lastContentFocus = <String, FocusNode>{};
  Timer? _warmUpTimer;

  @override
  void initState() {
    super.initState();
    FocusManager.instance.addListener(_trackFocus);
    unawaited(_scheduleBrowseWarmUp());
  }

  @override
  void didUpdateWidget(TvShell old) {
    super.didUpdateWidget(old);
    // A page that leads to another tab itself ("Browse movies"): the control
    // that had the focus stays behind. (The rail does this when it closes.)
    if (old.location != widget.location) _focusContent();
  }

  @override
  void dispose() {
    FocusManager.instance.removeListener(_trackFocus);
    _warmUpTimer?.cancel();
    _contentNode.dispose();
    for (final n in _railNodes.values) {
      n.dispose();
    }
    super.dispose();
  }

  /// Once Home has its data, warm the Movies and Series posters (as on desktop).
  Future<void> _scheduleBrowseWarmUp() async {
    try {
      await ref.read(homeFeedProvider.future);
    } catch (_) {
      // Home failed to load; the browse tabs will show their own error.
    }
    if (!mounted) return;
    _warmUpTimer = Timer(const Duration(milliseconds: 1500), () {
      if (mounted) unawaited(warmUpBrowsePosters(context, ref, decodeWidth: kTvPosterDecodeWidth));
    });
  }

  void _trackFocus() {
    final primary = FocusManager.instance.primaryFocus;
    if (primary == null || primary is FocusScopeNode) return;
    if (primary.ancestors.contains(_contentNode)) _lastContentFocus[widget.location] = primary;
  }

  _RailItem? get _activeItem {
    final l = widget.location;
    if (l == kSearchRoute) return _RailItem.search;
    if (l == '/home') return _RailItem.home;
    if (l.startsWith('/movies')) return _RailItem.movies;
    if (l.startsWith('/shows')) return _RailItem.series;
    if (l.startsWith('/favorites')) return _RailItem.favorites;
    if (l.startsWith('/watched')) return _RailItem.watched;
    return null;
  }

  void _openRail() {
    if (_railOpen) return;
    setState(() => _railOpen = true);
    final target = _railNodes[_activeItem ?? _RailItem.home]!;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _railOpen) target.requestFocus();
    });
  }

  void _closeRail() {
    if (!_railOpen) return;
    setState(() => _railOpen = false);
    _focusContent();
  }

  /// Puts the focus back on the page: where it was, else its top-left control.
  /// Tries for a few frames, as a page that was just opened builds first.
  void _focusContent([int framesLeft = 6]) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _railOpen) return;
      final primary = FocusManager.instance.primaryFocus;
      // (A control on the page we just left still counts as focused for a
      // moment; it can no longer take focus, though.)
      if (primary != null &&
          primary is! FocusScopeNode &&
          primary.canRequestFocus &&
          primary.ancestors.contains(_contentNode)) {
        return;
      }
      final last = _lastContentFocus[widget.location];
      if (last != null && last.context != null && last.context!.mounted && last.canRequestFocus) {
        last.requestFocus();
        return;
      }
      final screen = Offset.zero & MediaQuery.sizeOf(context);
      final candidates = [
        for (final n in tvFocusCandidates(_contentNode))
          if (n.rect.overlaps(screen)) n,
      ];
      if (candidates.isEmpty) {
        if (framesLeft > 0) _focusContent(framesLeft - 1);
        return;
      }
      // The control nearest the page's top-left corner (the first filter
      // rather than a menu at the top right).
      final corner = _contentNode.rect.topLeft;
      double distance(FocusNode n) => (n.rect.topLeft - corner).distance;
      candidates.sort((a, b) => distance(a).compareTo(distance(b)));
      candidates.first.requestFocus();
    });
  }

  /// Left at the left edge of the page opens the rail.
  KeyEventResult _onContentKey(FocusNode node, KeyEvent event) {
    if (event is KeyUpEvent || event.logicalKey != LogicalKeyboardKey.arrowLeft) return KeyEventResult.ignored;
    final primary = FocusManager.instance.primaryFocus;
    if (primary == null) return KeyEventResult.ignored;
    if (primary is! FocusScopeNode) {
      final others = tvFocusCandidates(_contentNode, except: primary);
      final target = pickTvFocusTarget(
        primary.rect,
        [for (final n in others) n.rect],
        TraversalDirection.left,
        screen: Offset.zero & MediaQuery.sizeOf(context),
      );
      if (target != null) return KeyEventResult.ignored;
    }
    _openRail();
    return KeyEventResult.handled;
  }

  KeyEventResult _onRailKey(FocusNode node, KeyEvent event) {
    if (event is KeyUpEvent) return KeyEventResult.ignored;
    final key = event.logicalKey;
    if (key == LogicalKeyboardKey.arrowRight) {
      _closeRail();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.arrowLeft) return KeyEventResult.handled;
    if (key == LogicalKeyboardKey.arrowUp || key == LogicalKeyboardKey.arrowDown) {
      final items = _RailItem.values;
      final current = items.indexWhere((i) => _railNodes[i]!.hasPrimaryFocus);
      if (current < 0) return KeyEventResult.ignored;
      final next = current + (key == LogicalKeyboardKey.arrowDown ? 1 : -1);
      if (next >= 0 && next < items.length) _railNodes[items[next]]!.requestFocus();
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  Future<void> _activate(_RailItem item) async {
    switch (item) {
      case _RailItem.search:
        context.go(kSearchRoute);
      case _RailItem.home:
        widget.onSelectBranch(0);
      case _RailItem.movies:
        widget.onSelectBranch(1);
      case _RailItem.series:
        widget.onSelectBranch(2);
      case _RailItem.favorites:
        widget.onSelectBranch(3);
      case _RailItem.watched:
        widget.onSelectBranch(4);
      case _RailItem.settings:
        setState(() => _railOpen = false);
        await context.push('/settings');
        if (mounted) _focusContent();
        return;
    }
    if (!mounted) return;
    setState(() => _railOpen = false);
    _focusContent();
  }

  void _onBack() {
    if (_railOpen) {
      _closeRail();
    } else if (widget.location != '/home') {
      widget.onSelectBranch(0);
      _focusContent();
    } else {
      unawaited(SystemNavigator.pop());
    }
  }

  @override
  Widget build(BuildContext context) {
    // Background Trakt sync while the app runs (never throws).
    ref.watch(traktAutoSyncProvider);
    ref.watch(savedReleasesProvider);
    final active = _activeItem;

    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) _onBack();
      },
      child: Scaffold(
        backgroundColor: PhoenixColors.bg,
        body: PhoenixWallpaper(
          // No imageUrl: no blurred artwork behind the TV pages (user decision
          // 2026-12-04), only the plain tinted glow, like Home and the details
          // pages, which show their own sharp artwork. Browse grids still ask
          // for one; it is ignored here.
          child: Stack(
            children: [
              Positioned.fill(
                left: TvMetrics.railWidth,
                child: ExcludeFocus(
                  excluding: _railOpen,
                  child: Focus(
                    focusNode: _contentNode,
                    onKeyEvent: _onContentKey,
                    child: TvShellScope(
                      openRail: _openRail,
                      child: ShellPageInset(top: TvMetrics.safeTop + 6, child: widget.child),
                    ),
                  ),
                ),
              ),
              // The page dims while the rail is open.
              Positioned.fill(
                child: IgnorePointer(
                  child: AnimatedOpacity(
                    opacity: _railOpen ? 1 : 0,
                    duration: const Duration(milliseconds: 160),
                    child: const DecoratedBox(
                      decoration: BoxDecoration(
                        gradient: LinearGradient(
                          stops: [0.0, 0.26, 0.6, 1.0],
                          colors: [Color(0xF7070709), Color(0xE6070709), Color(0x8C070709), Color(0x66070709)],
                        ),
                      ),
                    ),
                  ),
                ),
              ),
              Positioned(
                left: 0,
                top: 0,
                bottom: 0,
                child: ExcludeFocus(
                  excluding: !_railOpen,
                  child: Focus(
                    canRequestFocus: false,
                    skipTraversal: true,
                    onKeyEvent: _onRailKey,
                    child: _Rail(
                      open: _railOpen,
                      active: active,
                      nodes: _railNodes,
                      onActivate: (item) => unawaited(_activate(item)),
                      onTapClosed: _openRail,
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

class _Rail extends StatelessWidget {
  const _Rail({
    required this.open,
    required this.active,
    required this.nodes,
    required this.onActivate,
    required this.onTapClosed,
  });

  final bool open;
  final _RailItem? active;
  final Map<_RailItem, FocusNode> nodes;
  final ValueChanged<_RailItem> onActivate;

  /// A tap on the closed rail (mouse or touch) opens it.
  final VoidCallback onTapClosed;

  static (IconData, String) _look(AppLocalizations l, _RailItem item) => switch (item) {
    _RailItem.search => (Icons.search_rounded, l.searchEyebrow),
    _RailItem.home => (Icons.home_rounded, l.navHome),
    _RailItem.movies => (Icons.movie_outlined, l.navMovies),
    _RailItem.series => (Icons.tv_rounded, l.navSeries),
    _RailItem.favorites => (Icons.favorite_border_rounded, l.navFavorites),
    _RailItem.watched => (Icons.check_circle_outline_rounded, l.navWatched),
    _RailItem.settings => (Icons.tune_rounded, l.settings),
  };

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    Widget item(_RailItem i) {
      final (icon, label) = _look(l, i);
      return _RailButton(
        icon: icon,
        label: label,
        open: open,
        active: i == active,
        focusNode: nodes[i]!,
        onActivate: () => onActivate(i),
      );
    }

    return GestureDetector(
      behavior: HitTestBehavior.translucent,
      onTap: open ? null : onTapClosed,
      child: SizedBox(
        width: open ? TvMetrics.railOpenWidth : TvMetrics.railWidth,
        child: Padding(
          padding: EdgeInsets.fromLTRB(
            open ? TvMetrics.railOpenInset : 0,
            TvMetrics.safeTop,
            open ? 20 : 0,
            TvMetrics.safeBottom,
          ),
          child: Column(
            crossAxisAlignment: open ? CrossAxisAlignment.stretch : CrossAxisAlignment.center,
            children: [
              Align(
                alignment: open ? Alignment.centerLeft : Alignment.center,
                child: const SizedBox(
                  width: TvMetrics.railItemSize,
                  height: TvMetrics.railItemSize,
                  child: Center(child: PhoenixMark(size: 30)),
                ),
              ),
              const SizedBox(height: 28),
              for (final i in _RailItem.values.take(6)) ...[item(i), const SizedBox(height: 6)],
              const Spacer(),
              item(_RailItem.settings),
            ],
          ),
        ),
      ),
    );
  }
}

class _RailButton extends StatefulWidget {
  const _RailButton({
    required this.icon,
    required this.label,
    required this.open,
    required this.active,
    required this.focusNode,
    required this.onActivate,
  });

  final IconData icon;
  final String label;
  final bool open;
  final bool active;
  final FocusNode focusNode;
  final VoidCallback onActivate;

  @override
  State<_RailButton> createState() => _RailButtonState();
}

class _RailButtonState extends State<_RailButton> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final focused = _focused && widget.open;
    final fg = focused
        ? PhoenixColors.ctaPrimaryOn
        : widget.active
            ? PhoenixColors.textPrimary
            : widget.open
                ? TvColors.railLabel
                : TvColors.railIcon;
    final bg = focused
        ? PhoenixColors.ctaPrimary
        : widget.active
            ? TvColors.railActive
            : const Color(0x00000000);

    final button = AnimatedScale(
      scale: focused ? 1.06 : 1,
      alignment: Alignment.centerLeft,
      duration: const Duration(milliseconds: 120),
      child: Container(
        width: widget.open ? null : TvMetrics.railItemSize,
        height: TvMetrics.railItemSize,
        decoration: BoxDecoration(
          color: bg,
          borderRadius: BorderRadius.circular(PhoenixRadius.md),
          boxShadow: focused ? const [BoxShadow(color: Color(0x99000000), blurRadius: 24, offset: Offset(0, 10))] : null,
        ),
        child: Row(
          mainAxisSize: widget.open ? MainAxisSize.max : MainAxisSize.min,
          children: [
            SizedBox(
              width: TvMetrics.railItemSize,
              child: Icon(widget.icon, size: 20, color: fg),
            ),
            if (widget.open)
              Expanded(
                child: Text(
                  widget.label,
                  maxLines: 1,
                  softWrap: false,
                  overflow: TextOverflow.fade,
                  style: TextStyle(
                    color: fg,
                    fontSize: PhoenixType.lead,
                    fontWeight: focused ? FontWeight.w700 : FontWeight.w500,
                  ),
                ),
              ),
          ],
        ),
      ),
    );

    return Semantics(
      button: true,
      selected: widget.active,
      label: widget.label,
      child: GestureDetector(
        onTap: widget.onActivate,
        child: Stack(
          clipBehavior: Clip.none,
          children: [
            TvFocusable(
              focusNode: widget.focusNode,
              ring: false,
              scrollIntoView: false,
              onActivate: widget.onActivate,
              onFocusChange: (f) => setState(() => _focused = f),
              child: button,
            ),
            // Red marks the page you are on.
            if (widget.active)
              Positioned(
                left: widget.open ? -12 : -10,
                top: (TvMetrics.railItemSize - 14) / 2,
                child: Container(
                  width: 3,
                  height: 14,
                  decoration: BoxDecoration(
                    color: PhoenixColors.accent,
                    borderRadius: BorderRadius.circular(PhoenixRadius.xs),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}
