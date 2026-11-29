import 'dart:io' show Platform;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';
import 'package:window_manager/window_manager.dart';

import '../../src/rust/api/store.dart' as store;
import '../mobile/mobile_widgets.dart' show MobilePageTitle, MobileRoundButton;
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

/// Full-width 48px seamless header strip for full-screen detail & settings views:
/// puts the `Back` control cleanly on the LEFT (never next to window close!)
/// and native Windows/Linux caption controls flush on the right.
class DesktopDetailTopBar extends StatelessWidget {
  const DesktopDetailTopBar({
    super.key,
    required this.onBack,
    this.title,
    this.backLabel,
    this.centredWidth,
  });

  final VoidCallback onBack;
  final String? title;

  /// When the page centres its content at this width, Back and the title move
  /// in to line up with it (the window buttons stay at the window's edge).
  final double? centredWidth;

  /// Back control label (defaults to the translated "Back").
  final String? backLabel;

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
    // Same line as the shell's top bar: a rounded glass Back pill on the page
    // gutter, the title beside it, window buttons in a small glass island.
    final centred = centredWidth;
    return SizedBox(
      height: 14 + PhoenixMetrics.islandHeight,
      child: DesktopWindowDragArea(
        child: LayoutBuilder(
          builder: (context, c) {
            final inset = centred == null ? 0.0 : ((c.maxWidth - centred) / 2).clamp(0.0, double.infinity);
            return Padding(
          padding: EdgeInsets.fromLTRB(
            PhoenixMetrics.pageGutter + macOsTrafficLightInset,
            14,
            PhoenixMetrics.pageGutter,
            0,
          ),
          child: Row(
            children: [
              SizedBox(width: (inset - macOsTrafficLightInset).clamp(0.0, double.infinity)),
              _BackPillButton(label: backLabel, onTap: onBack),
              if (title != null) ...[
                const SizedBox(width: 14),
                Text(
                  title!,
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.title,
                    fontWeight: FontWeight.w700,
                    letterSpacing: -0.3,
                  ),
                ),
              ],
              const Spacer(),
              if (hasDesktopCaptionButtons)
                // Real blur: page content scrolls under these small surfaces.
                ClipRRect(
                  borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                  child: BackdropFilter(
                    filter: ui.ImageFilter.blur(sigmaX: 18, sigmaY: 18),
                    child: Container(
                      height: PhoenixMetrics.islandHeight,
                      padding: const EdgeInsets.symmetric(horizontal: 6),
                      decoration: BoxDecoration(
                        color: PhoenixColors.glassIsland,
                        borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                        border: Border.all(color: PhoenixColors.glassRim),
                      ),
                      child: const Center(child: DesktopWindowButtons(compact: true)),
                    ),
                  ),
                ),
            ],
          ),
            );
          },
        ),
      ),
    );
  }
}

class _BackPillButton extends StatefulWidget {
  const _BackPillButton({required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  State<_BackPillButton> createState() => _BackPillButtonState();
}

class _BackPillButtonState extends State<_BackPillButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: ClipRRect(
          borderRadius: BorderRadius.circular(PhoenixRadius.pill),
          child: BackdropFilter(
            filter: ui.ImageFilter.blur(sigmaX: 18, sigmaY: 18),
            child: AnimatedContainer(
          duration: const Duration(milliseconds: 120),
          height: 40,
          padding: const EdgeInsets.only(left: 12, right: 16),
          decoration: BoxDecoration(
            color: _hovered ? const Color(0xB3181A20) : PhoenixColors.glassIsland,
            borderRadius: BorderRadius.circular(PhoenixRadius.pill),
            border: Border.all(
              color: _hovered ? const Color(0x40FFFFFF) : PhoenixColors.glassRim,
            ),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(
                Icons.chevron_left_rounded,
                size: 20,
                color: _hovered ? Colors.white : PhoenixColors.textPrimary,
              ),
              const SizedBox(width: 4),
              Text(
                widget.label,
                style: TextStyle(
                  color: _hovered ? Colors.white : PhoenixColors.textPrimary,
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
