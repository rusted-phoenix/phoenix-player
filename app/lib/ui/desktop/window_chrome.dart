import 'dart:io' show Platform;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';
import 'package:window_manager/window_manager.dart';

import '../../src/rust/api/store.dart' as store;
import '../mobile/mobile_widgets.dart' show MobilePageTitle, MobileRoundButton;
import '../theme/phoenix_glass.dart';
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

bool get isDesktopHost =>
    !kIsWeb && (Platform.isWindows || Platform.isMacOS || Platform.isLinux);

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
      // does this too). The UI leaves room for them (`macOsTrafficLightInset`).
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

/// Wraps a desktop header region so dragging empty space moves the native
/// window and double-clicking toggles maximize/restore.
class DesktopWindowDragArea extends StatelessWidget {
  const DesktopWindowDragArea({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    if (!isDesktopHost) return child;
    return DragToMoveArea(child: child);
  }
}

/// Left inset reserved for macOS traffic-light buttons when `TitleBarStyle.hidden`
/// places them seamlessly inside our top navigation bar.
double get macOsTrafficLightInset => (!kIsWeb && Platform.isMacOS) ? 76.0 : 0.0;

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
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    Widget button = MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: PhoenixGlass(
          tone: GlassTone.island,
          radius: PhoenixRadius.lg,
          blur: true,
          shadow: false,
          padding: const EdgeInsets.all(_islandInset),
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 110),
            height: PhoenixMetrics.controlHeight,
            padding: const EdgeInsets.only(left: 8, right: 14),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(PhoenixRadius.md),
              color: _hovered ? const Color(0x14FFFFFF) : const Color(0x00FFFFFF),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                const Icon(Icons.chevron_left_rounded, size: 22, color: PhoenixColors.textPrimary),
                const SizedBox(width: 4),
                Text(
                  widget.label ?? context.l10n.back,
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.body,
                    fontWeight: FontWeight.w600,
                    height: 1,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
    if (widget.tooltip != null) button = Tooltip(message: widget.tooltip!, child: button);
    return button;
  }
}

/// Gap between an island's rim and its 40 px controls (island = 52 px).
const double _islandInset = (PhoenixMetrics.islandHeight - PhoenixMetrics.controlHeight) / 2;

/// The window buttons (minimise, maximise, close) in their glass island; the
/// same on every screen. Nothing on macOS or phones.
class DesktopWindowIsland extends StatelessWidget {
  const DesktopWindowIsland({super.key});

  @override
  Widget build(BuildContext context) {
    if (!hasDesktopCaptionButtons) return const SizedBox.shrink();
    return const PhoenixGlass(
      tone: GlassTone.island,
      radius: PhoenixRadius.lg,
      blur: true,
      shadow: false,
      padding: EdgeInsets.all(_islandInset),
      child: DesktopWindowButtons(compact: true),
    );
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
    this.backLabel,
    this.backTooltip,
    this.trailing = const [],
    this.showWindowButtons = true,
  });

  final VoidCallback onBack;
  final String? title;

  /// Back control label (defaults to the translated "Back").
  final String? backLabel;

  /// Optional hint on the Back control.
  final String? backTooltip;

  /// Extra items before the window buttons (e.g. the player's Next episode).
  final List<Widget> trailing;

  /// Off where the window buttons would be in the way (fullscreen player).
  final bool showWindowButtons;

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
            MobileRoundButton(
              icon: Icons.chevron_left_rounded,
              tooltip: backLabel,
              onTap: onBack,
            ),
            if (title != null) ...[
              const SizedBox(width: 14),
              Expanded(child: MobilePageTitle(title!)),
            ],
          ],
        ),
      );
    }
    return SizedBox(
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
              SizedBox(width: macOsTrafficLightInset),
              PhoenixBackButton(onTap: onBack, label: backLabel, tooltip: backTooltip),
              const SizedBox(width: 16),
              Expanded(
                child: title == null
                    ? const SizedBox.shrink()
                    : Text(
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
              for (final t in trailing) ...[t, const SizedBox(width: 10)],
              if (showWindowButtons) const DesktopWindowIsland(),
            ],
          ),
        ),
      ),
    );
  }
}

/// A full-screen page outside the shell tabs (Settings, Downloads): the
/// screen's wallpaper, the shared [DesktopDetailTopBar], then [child].
class DesktopSubpage extends StatelessWidget {
  const DesktopSubpage({super.key, required this.title, required this.onBack, required this.child, this.overlay});

  final String title;
  final VoidCallback onBack;
  final Widget child;

  /// Drawn over everything (e.g. the Android navigation-bar scrim).
  final Widget? overlay;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      body: PhoenixWallpaper(
        child: Stack(
          fit: StackFit.expand,
          children: [
            Column(
              children: [
                DesktopDetailTopBar(title: title, onBack: onBack),
                Expanded(child: child),
              ],
            ),
            ?overlay,
          ],
        ),
      ),
    );
  }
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

    return Row(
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
          onTap: () => _window?.close(),
        ),
      ],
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
  });

  final _CaptionGlyph kind;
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
    final bg = _hovered
        ? (widget.isClose ? const Color(0xFFC42B1C) : const Color(0x16FFFFFF))
        : Colors.transparent;
    final fg = _hovered ? Colors.white : const Color(0xFFB4B8C2);

    return Tooltip(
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
