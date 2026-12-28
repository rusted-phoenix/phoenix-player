import 'dart:io' show Platform;

import 'dart:async';
import 'dart:ui' show AppExitType;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:nativeapi/nativeapi.dart' as na show DisplayManager;
import 'package:window_manager/window_manager.dart';

import '../../app/stray_clicks.dart';
import '../../src/rust/api/store.dart' as store;
import '../mobile/mobile_glass_header.dart';
import '../mobile/mobile_widgets.dart'
    show MobileBackButton, MobilePageTitle, MobileRoundButton, kMobilePagePadding, kMobileTopBarHeight;
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_controls.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_theme.dart';
import '../../l10n/l10n.dart';

/// Validated desktop window bounds ready to restore on startup.
typedef WindowBounds = ({double? x, double? y, double width, double height, bool maximized});

/// Validates saved desktop window geometry so corrupted, minimized (`-32000`),
/// or undersized dimensions never open off-screen or unusable.
WindowBounds? sanitizeWindowBounds({
  int? x,
  int? y,
  int? width,
  int? height,
  bool maximized = false,
}) {
  final hasSize =
      width != null && height != null && width >= 980 && height >= 640 && width <= 7680 && height <= 4320;
  if (!hasSize) {
    return maximized ? (x: null, y: null, width: 1360, height: 840, maximized: true) : null;
  }
  final validPos =
      x != null && y != null && x > -7680 && x < 7680 && y > -4320 && y < 4320;
  return (
    x: validPos ? x.toDouble() : null,
    y: validPos ? y.toDouble() : null,
    width: width.toDouble(),
    height: height.toDouble(),
    maximized: maximized,
  );
}

/// Restores the last saved desktop window size, position, and maximized state
/// from `phoenix-store`. Call after `initApp()`. Safe no-op on mobile/tests.
void restoreDesktopWindowBounds() {
  if (!isDesktopHost) return;
  try {
    final window = WindowManager.instance.getCurrent();
    if (window == null) return;
    final s = store.getSettings();
    final b = sanitizeWindowBounds(
      x: s.windowX,
      y: s.windowY,
      width: s.windowWidth,
      height: s.windowHeight,
      maximized: s.windowMaximized,
    );
    if (b == null) return;
    window.setSize(Size(b.width, b.height).toNative(), false);
    if (b.x != null && b.y != null) {
      window.position = Offset(b.x!, b.y!).toNative();
    } else {
      window.center();
    }
    if (b.maximized && !window.isMaximized) {
      window.maximize();
    }
  } catch (_) {}
}

/// Whether the app draws its own minimize / maximize / close buttons
/// (Windows and Linux; macOS keeps its traffic lights).
bool get hasDesktopCaptionButtons => !kIsWeb && (Platform.isWindows || Platform.isLinux);

/// Tests: force the desktop (true) or phone (false) layout of shared screens.
/// Null = the real platform.
@visibleForTesting
bool? debugDesktopHostOverride;

bool get isDesktopHost =>
    debugDesktopHostOverride ??
    (!kIsWeb && (Platform.isWindows || Platform.isMacOS || Platform.isLinux));

/// Returns whether the native desktop window is currently in fullscreen mode.
bool isDesktopFullScreen() {
  if (!isDesktopHost) return false;
  try {
    return WindowManager.instance.getCurrent()?.isFullScreen ?? false;
  } catch (_) {
    return false;
  }
}

/// Toggles native desktop fullscreen mode. Safe no-op on mobile or tests.
void setDesktopFullScreen(bool enabled) {
  if (!isDesktopHost) return;
  try {
    final window = WindowManager.instance.getCurrent();
    if (window != null && window.isFullScreen != enabled) {
      window.isFullScreen = enabled;
    }
  } catch (_) {}
}

/// Between the app and its Windows window (`windows/runner/flutter_window.cpp`).
/// The window hands over what a later start of the app was asked to `open`, its
/// arguments, and has the app `close` itself when the window is closed from outside,
/// as with Alt+F4. The app tells the window that it is `closing`.
const kOpenChannel = MethodChannel('phoenix/open');

/// Leaves the app, like Alt+F4. Not with [Window.close]: on Windows it
/// destroys the window, and the engine with it, while that call is still
/// running, and Flutter aborts the process.
void closeDesktopApp() {
  // From here on a start of the app waits for this one to end instead of handing
  // over to it. Only Windows listens.
  unawaited(kOpenChannel.invokeMethod<void>('closing').catchError((_) {}));
  unawaited(ServicesBinding.instance.exitApplication(AppExitType.cancelable));
}

/// Configures the native desktop window for a seamless hidden-titlebar frame
/// on Windows, macOS, and Linux. Safe no-op on mobile and inside widget tests.
Future<void> configureDesktopWindow() async {
  if (!isDesktopHost) return;
  try {
    final window = WindowManager.instance.getCurrent();
    if (window == null) return;
    window.title = 'Phoenix Player';
    window.titleBarStyle = TitleBarStyle.hidden;
    if (Platform.isMacOS) {
      // `hidden` also hides the traffic lights (close / minimize / zoom) unless
      // they are turned back on (window_manager's own setTitleBarStyle helper
      // does this too). The UI draws their island (`MacTrafficLightIsland`).
      // Windows / Linux draw their own caption buttons (`DesktopWindowButtons`),
      // so native ones stay off there.
      window.isWindowControlButtonsVisible = true;
    }
    if (Window.isContentUnderTitleBarSupported()) {
      window.setContentUnderTitleBar(true);
    }
    if (Window.isCornerPreferenceSupported()) {
      window.setCornerPreference(WindowCornerPreference.round);
    }
    window.minimumSize = const Size(980, 640).toNative();
    if (!window.isVisible) {
      window.center();
      window.show();
    }
  } catch (_) {
    // Running headless or before native window registration.
  }
}

/// Wraps a desktop header region so dragging it moves the native window and
/// double-clicking its empty space toggles maximize/restore.
///
/// The double click is only heard behind [child]: around it, every click on
/// one of its buttons would wait 300 ms for a second one.
class DesktopWindowDragArea extends StatelessWidget {
  const DesktopWindowDragArea({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    if (!isDesktopHost) return child;
    return GestureDetector(
      behavior: HitTestBehavior.translucent,
      onPanStart: (_) => WindowManager.instance.getCurrent()?.startDragging(),
      child: Stack(
        fit: StackFit.passthrough,
        children: [
          // Not const: the compiler refuses this constructor there.
          // ignore: prefer_const_constructors, prefer_const_literals_to_create_immutables
          Positioned.fill(child: DragToMoveArea(child: const SizedBox.expand())),
          child,
        ],
      ),
    );
  }
}

/// Width of [MacTrafficLightIsland]. `macos/Runner/MainFlutterWindow.swift`
/// centres the native close / minimize / zoom buttons in a box of this width
/// on the page gutter (keep both values equal); the buttons take 54-62 pt
/// depending on the macOS version.
const double kMacTrafficLightIslandWidth = 96;

/// Gap after [MacTrafficLightIsland], as between the other top-bar islands.
const double _macTrafficLightIslandGap = 10;

/// The macOS traffic lights in a glass island of their own, the counterpart of
/// the Windows [DesktopWindowIsland]: the island is drawn here and the native
/// buttons are placed over its middle by the window (`MainFlutterWindow.swift`).
/// Includes the gap to the next island. Nothing on other platforms, when
/// [visible] is false, or in full screen (macOS hides the buttons there).
class MacTrafficLightIsland extends StatefulWidget {
  const MacTrafficLightIsland({super.key, this.visible = true});

  final bool visible;

  @override
  State<MacTrafficLightIsland> createState() => _MacTrafficLightIslandState();
}

class _MacTrafficLightIslandState extends State<MacTrafficLightIsland> {
  // [defaultTargetPlatform] is macOS exactly on a Mac, and tests can override it.
  static bool get _isMac => !kIsWeb && defaultTargetPlatform == TargetPlatform.macOS;

  ListenerId? _listenerId;
  bool _fullScreen = false;

  @override
  void initState() {
    super.initState();
    if (!_isMac) return;
    _fullScreen = isDesktopFullScreen();
    try {
      _listenerId = WindowManager.instance.addListener((event) {
        if (event is WindowEnteredFullScreenEvent || event is WindowExitedFullScreenEvent) {
          final fs = isDesktopFullScreen();
          if (mounted && fs != _fullScreen) setState(() => _fullScreen = fs);
        }
      });
    } catch (_) {}
  }

  @override
  void dispose() {
    final id = _listenerId;
    if (id != null) {
      try {
        WindowManager.instance.removeListener(id);
      } catch (_) {}
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (!_isMac || !widget.visible || _fullScreen) return const SizedBox.shrink();
    return const Padding(
      padding: EdgeInsets.only(right: _macTrafficLightIslandGap),
      child: PhoenixIsland(
        children: [
          SizedBox(
            width: kMacTrafficLightIslandWidth - 2 * kIslandInset,
            height: PhoenixMetrics.controlHeight,
          ),
        ],
      ),
    );
  }
}

/// The app's Back control, the same everywhere (detail pages, Settings,
/// Downloads, the player): a glass island the size of the shell's top-bar
/// islands, always at the top-left on the page gutter.
class PhoenixBackButton extends StatefulWidget {
  const PhoenixBackButton({super.key, required this.onTap, this.label, this.tooltip});

  final VoidCallback onTap;

  /// Defaults to the translated "Back".
  final String? label;

  /// Optional hint, e.g. "Back (Esc)".
  final String? tooltip;

  @override
  State<PhoenixBackButton> createState() => _PhoenixBackButtonState();
}

class _PhoenixBackButtonState extends State<PhoenixBackButton> {
  @override
  Widget build(BuildContext context) {
    // The whole island is the button, not only the label inside it.
    return ClickTarget.back(
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: PhoenixIsland(
          children: [
            PhoenixTextButton(
              icon: Icons.chevron_left_rounded,
              label: widget.label ?? context.l10n.back,
              tooltip: widget.tooltip,
              onTap: widget.onTap,
            ),
          ],
        ),
      ),
    );
  }
}


/// The window buttons (minimise, maximise, close) in their glass island; the
/// same on every screen. Nothing on macOS or phones.
class DesktopWindowIsland extends StatelessWidget {
  const DesktopWindowIsland({super.key});

  @override
  Widget build(BuildContext context) {
    if (!hasDesktopCaptionButtons) return const SizedBox.shrink();
    return const PhoenixIsland(children: [DesktopWindowButtons(compact: true)]);
  }
}

/// The page bar of every screen that is not a shell tab (detail pages,
/// Settings, Downloads, the player): [PhoenixBackButton] at the top-left of
/// the page gutter, the [title] beside it, optional [trailing] items, and the
/// [DesktopWindowIsland] at the top-right. Same height and position as the
/// shell's top bar.
class DesktopDetailTopBar extends StatelessWidget {
  const DesktopDetailTopBar({
    super.key,
    required this.onBack,
    this.title,
    this.wholeTitle = false,
    this.backLabel,
    this.backTooltip,
    this.trailing = const [],
    this.showWindowButtons = true,
  });

  final VoidCallback onBack;
  final String? title;

  /// Without enough room the [title] gets smaller (the name of a page of the app) instead of ending
  /// in dots (the title of a film, of any length).
  final bool wholeTitle;

  /// Back control label (defaults to the translated "Back").
  final String? backLabel;

  /// Optional hint on the Back control.
  final String? backTooltip;

  /// Extra items before the window buttons (e.g. the player's Next episode).
  final List<Widget> trailing;

  /// Off where the window buttons would be in the way (fullscreen player).
  final bool showWindowButtons;

  Widget _wholeOrDots(Text title) =>
      wholeTitle ? FittedBox(fit: BoxFit.scaleDown, alignment: Alignment.centerLeft, child: title) : title;

  @override
  Widget build(BuildContext context) {
    final backLabel = this.backLabel ?? context.l10n.back;
    if (!isDesktopHost) {
      // Phones: edge-to-edge, so sit below the status bar / notch, and use the
      // same round back button + page title as the other phone screens.
      return Padding(
        padding: EdgeInsets.fromLTRB(
          16,
          MediaQuery.viewPaddingOf(context).top + 8,
          16,
          10,
        ),
        child: Row(
          children: [
            // TV: the remote's Back key does this, and a button up here would
            // only be one more stop for the D-pad.
            if (!isTvUi)
              ClickTarget.back(
                child: MobileRoundButton(
                  icon: Icons.chevron_left_rounded,
                  tooltip: backLabel,
                  onTap: onBack,
                ),
              ),
            if (title != null) ...[
              if (!isTvUi) const SizedBox(width: 14),
              Expanded(child: MobilePageTitle(title!)),
            ],
          ],
        ),
      );
    }
    // One blur of the screen for all islands, not one for each.
    return BackdropGroup(
      child: SizedBox(
        height: PhoenixMetrics.shellBarExtent,
        child: DesktopWindowDragArea(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(
              PhoenixMetrics.pageGutter,
              PhoenixMetrics.shellBarTop,
              PhoenixMetrics.pageGutter,
              0,
            ),
            child: Row(
              children: [
                MacTrafficLightIsland(visible: showWindowButtons),
                PhoenixBackButton(onTap: onBack, label: backLabel, tooltip: backTooltip),
                const SizedBox(width: 16),
                Expanded(
                  child: title == null
                      ? const SizedBox.shrink()
                      // Part of the title bar: a double click goes through it.
                      : IgnorePointer(
                          // Large text is higher than the bar: over its edge instead of cut there.
                          child: OverflowBox(
                            maxHeight: double.infinity,
                            alignment: Alignment.centerLeft,
                            child: _wholeOrDots(
                              Text(
                                title!,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                  color: PhoenixColors.textPrimary,
                                  fontSize: PhoenixType.title,
                                  fontWeight: FontWeight.w700,
                                  letterSpacing: -0.3,
                                  // Readable over artwork and video too.
                                  shadows: [Shadow(color: Color(0x99000000), blurRadius: 10)],
                                ),
                              ),
                            ),
                          ),
                        ),
                ),
                if (title != null) const SizedBox(width: 16),
                for (final t in trailing) ...[t, const SizedBox(width: 10)],
                if (showWindowButtons) const DesktopWindowIsland(),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// A full-screen page outside the shell tabs (Settings, Downloads): the
/// screen's wallpaper, the shared [DesktopDetailTopBar], then [child].
///
/// Phones: the page scrolls under a pinned top bar that frosts over it, like
/// the tabs and details pages ([MobileGlassHeaderPage]). [child] then starts
/// [topInsetOf] below the top of the screen.
class DesktopSubpage extends StatelessWidget {
  const DesktopSubpage({super.key, required this.title, required this.onBack, required this.child, this.overlay});

  final String title;
  final VoidCallback onBack;
  final Widget child;

  /// Drawn over everything (e.g. the Android navigation-bar scrim).
  final Widget? overlay;

  /// How far [child]'s content must start below its top edge: the phone top
  /// bar it scrolls under (status bar included), 0 on desktop.
  static double topInsetOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<_SubpageTopInset>()?.height ?? 0;

  @override
  Widget build(BuildContext context) {
    final Widget page;
    if (isDesktopHost) {
      page = Column(
        children: [
          DesktopDetailTopBar(title: title, wholeTitle: true, onBack: onBack),
          Expanded(child: child),
        ],
      );
    } else {
      page = MobileGlassHeaderPage(
        header: SizedBox(
          height: kMobileTopBarHeight,
          child: Padding(
            // Same place and margins as the other phone top bars.
            padding: const EdgeInsets.fromLTRB(kMobilePagePadding, 12, kMobilePagePadding, 4),
            child: Row(
              children: [
                MobileBackButton(onTap: onBack),
                const SizedBox(width: 14),
                Expanded(child: MobilePageTitle(title)),
              ],
            ),
          ),
        ),
        body: (context, headerHeight) => _SubpageTopInset(height: headerHeight, child: child),
      );
    }
    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      body: PhoenixWallpaper(
        child: Stack(
          fit: StackFit.expand,
          children: [
            page,
            ?overlay,
          ],
        ),
      ),
    );
  }
}

class _SubpageTopInset extends InheritedWidget {
  const _SubpageTopInset({required this.height, required super.child});

  final double height;

  @override
  bool updateShouldNotify(_SubpageTopInset old) => old.height != height;
}

/// Precision-drawn native Windows 11 caption buttons (1px crisp hairline glyphs,
/// full-height 46×48 hit targets, Win 11 Snap Layouts via [MaximizeButtonArea],
/// exact `#C42B1C` close hover). Renders nothing on macOS or mobile.
class DesktopWindowButtons extends StatefulWidget {
  const DesktopWindowButtons({super.key, this.compact = false});

  /// Rounded 40x40 buttons that sit inside a top-bar island (redesign),
  /// instead of the flush 46x48 Windows strip.
  final bool compact;

  @override
  State<DesktopWindowButtons> createState() => _DesktopWindowButtonsState();
}

class _DesktopWindowButtonsState extends State<DesktopWindowButtons> {
  ListenerId? _listenerId;
  bool _maximized = false;

  /// Windows 11 takes the maximize button's area for its snap layouts, so the
  /// app gets no pointer events there (no hover, no tooltip). While the pointer
  /// is around these buttons, the cursor position is polled instead.
  Timer? _poll;
  bool _pointerInRow = false;
  bool _maxHovered = false;
  int _idleTicks = 0;
  final _maxTooltip = GlobalKey<TooltipState>();

  void _startPolling() {
    _idleTicks = 0;
    _poll ??= Timer.periodic(const Duration(milliseconds: 30), (_) => _checkMaxHover());
  }

  void _checkMaxHover() {
    final w = _window;
    var inside = false;
    if (w != null) {
      try {
        final cursor = na.DisplayManager.instance.getCursorPosition();
        final content = w.contentBounds;
        final max = w.maximizeButtonBounds;
        final x = cursor.x - content.x;
        final y = cursor.y - content.y;
        inside = max.width > 0 && x >= max.x && x < max.x + max.width && y >= max.y && y < max.y + max.height;
      } catch (_) {}
    }
    if (inside != _maxHovered && mounted) {
      setState(() => _maxHovered = inside);
      if (inside) {
        _maxTooltip.currentState?.ensureTooltipVisible();
      } else {
        Tooltip.dismissAllToolTips();
      }
    }
    // Stop once the pointer has left both the buttons and the maximize area.
    if (!inside && !_pointerInRow && ++_idleTicks > 10) {
      _poll?.cancel();
      _poll = null;
    }
  }

  Window? get _window {
    if (!isDesktopHost) return null;
    try {
      return WindowManager.instance.getCurrent();
    } catch (_) {
      return null;
    }
  }

  @override
  void initState() {
    super.initState();
    if (!kIsWeb && (Platform.isWindows || Platform.isLinux)) {
      try {
        _maximized = _window?.isMaximized ?? false;
        _listenerId = WindowManager.instance.addListener((event) {
          if (event is WindowMaximizedEvent || event is WindowRestoredEvent) {
            final next = _window?.isMaximized ?? false;
            if (next != _maximized && mounted) {
              setState(() => _maximized = next);
            }
          }
        });
      } catch (_) {}
    }
  }

  @override
  void dispose() {
    _poll?.cancel();
    final id = _listenerId;
    if (id != null) {
      try {
        WindowManager.instance.removeListener(id);
      } catch (_) {}
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (kIsWeb || Platform.isMacOS || Platform.isIOS || Platform.isAndroid) {
      return const SizedBox.shrink();
    }

    return MouseRegion(
      onEnter: (_) {
        _pointerInRow = true;
        _startPolling();
      },
      onExit: (_) {
        // Also fires when the pointer moves onto the maximize button, which
        // Windows takes over: keep polling a moment to catch that.
        _pointerInRow = false;
        _startPolling();
      },
      child: Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        _WinCaptionButton(
          kind: _CaptionGlyph.minimize,
          tooltip: context.l10n.windowMinimize,
          compact: widget.compact,
          onTap: () => _window?.minimize(),
        ),
        MaximizeButtonArea(
          child: _WinCaptionButton(
            kind: _maximized ? _CaptionGlyph.restore : _CaptionGlyph.maximize,
            tooltip: _maximized ? context.l10n.windowRestore : context.l10n.windowMaximize,
            tooltipKey: _maxTooltip,
            externalHover: _maxHovered,
            compact: widget.compact,
            onTap: () {
              final w = _window;
              if (w == null) return;
              if (w.isMaximized) {
                w.unmaximize();
              } else {
                w.maximize();
              }
            },
          ),
        ),
        _WinCaptionButton(
          kind: _CaptionGlyph.close,
          tooltip: context.l10n.close,
          isClose: true,
          compact: widget.compact,
          onTap: closeDesktopApp,
        ),
      ],
      ),
    );
  }
}

enum _CaptionGlyph { minimize, maximize, restore, close }

class _WinCaptionButton extends StatefulWidget {
  const _WinCaptionButton({
    required this.kind,
    required this.tooltip,
    required this.onTap,
    this.isClose = false,
    this.compact = false,
    this.externalHover = false,
    this.tooltipKey,
  });

  final _CaptionGlyph kind;

  /// Hovered according to the cursor position (see the maximize button).
  final bool externalHover;
  final GlobalKey<TooltipState>? tooltipKey;
  final String tooltip;
  final VoidCallback onTap;
  final bool isClose;
  final bool compact;

  @override
  State<_WinCaptionButton> createState() => _WinCaptionButtonState();
}

class _WinCaptionButtonState extends State<_WinCaptionButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final hovered = _hovered || widget.externalHover;
    final bg = hovered
        ? (widget.isClose ? const Color(0xFFC42B1C) : const Color(0x16FFFFFF))
        : Colors.transparent;
    final fg = hovered ? Colors.white : const Color(0xFFB4B8C2);

    return Tooltip(
      key: widget.tooltipKey,
      message: widget.tooltip,
      waitDuration: const Duration(milliseconds: 600),
      child: MouseRegion(
        cursor: SystemMouseCursors.basic,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 90),
            width: widget.compact ? 40 : 46,
            height: widget.compact ? 40 : 48,
            decoration: BoxDecoration(
              color: bg,
              borderRadius: widget.compact ? BorderRadius.circular(PhoenixRadius.md) : null,
            ),
            child: Center(
              child: CustomPaint(
                size: const Size(10, 10),
                painter: _WinGlyphPainter(kind: widget.kind, color: fg),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Exact 1.0px Windows 11 Segoe Fluent caption geometry.
class _WinGlyphPainter extends CustomPainter {
  const _WinGlyphPainter({required this.kind, required this.color});

  final _CaptionGlyph kind;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final p = Paint()
      ..color = color
      ..strokeWidth = 1.05
      ..style = PaintingStyle.stroke
      ..isAntiAlias = true;

    switch (kind) {
      case _CaptionGlyph.minimize:
        canvas.drawLine(Offset(0, size.height * 0.5), Offset(size.width, size.height * 0.5), p);
      case _CaptionGlyph.maximize:
        canvas.drawRRect(
          RRect.fromRectAndRadius(
            Rect.fromLTWH(0.5, 0.5, size.width - 1, size.height - 1),
            const Radius.circular(1.2),
          ),
          p,
        );
      case _CaptionGlyph.restore:
        // Front square
        canvas.drawRRect(
          RRect.fromRectAndRadius(
            Rect.fromLTWH(0.5, 2.5, size.width - 3, size.height - 3),
            const Radius.circular(1.0),
          ),
          p,
        );
        // Back offset top & right edges
        final back = Path()
          ..moveTo(2.5, 2.5)
          ..lineTo(2.5, 0.5)
          ..lineTo(size.width - 0.5, 0.5)
          ..lineTo(size.width - 0.5, size.height - 2.5)
          ..lineTo(size.width - 2.5, size.height - 2.5);
        canvas.drawPath(back, p);
      case _CaptionGlyph.close:
        canvas.drawLine(const Offset(0.5, 0.5), Offset(size.width - 0.5, size.height - 0.5), p);
        canvas.drawLine(Offset(size.width - 0.5, 0.5), Offset(0.5, size.height - 0.5), p);
    }
  }

  @override
  bool shouldRepaint(_WinGlyphPainter old) => old.kind != kind || old.color != color;
}
