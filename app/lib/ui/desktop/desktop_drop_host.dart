import 'dart:async';

import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:window_manager/window_manager.dart';

import '../../app/shortcut_keys.dart';
import '../../app/top_route.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/downloads/application/drop_providers.dart';
import '../../features/search/presentation/search_actions.dart' show kSearchRoute;
import '../theme/phoenix_theme.dart';
import 'desktop_search_window.dart';
import 'mini_player_window.dart';
import 'desktop_shortcuts_dialog.dart';
import 'window_chrome.dart';
import '../../l10n/l10n.dart';

/// Root desktop window wrapper handling:
/// - Window-level drag-and-drop (`.torrent` files and magnet links globally,
///   subtitle files in player)
/// - Debounced window size, position & maximized-state persistence
/// - Mouse Back button (`kBackMouseButton`) navigation
/// - Global desktop keyboard shortcuts (`Esc`, `Ctrl+F` / `⌘F`, `Ctrl+,` / `⌘,`, `?`)
/// - The macOS menu bar's Settings… and Find… items ([kMacMenuChannel])
class DesktopDropHost extends ConsumerStatefulWidget {
  const DesktopDropHost({
    super.key,
    required this.router,
    required this.child,
    this.enabled,
    this.open,
    this.close = closeDesktopApp,
  });

  final GoRouter router;
  final Widget child;
  final bool? enabled;

  /// Opens what a later start of the app was asked for, other than a torrent file.
  final void Function(List<String> arguments)? open;

  /// Leaves the app.
  final VoidCallback close;

  @override
  ConsumerState<DesktopDropHost> createState() => _DesktopDropHostState();
}

/// Channel on which `macos/Runner/MainFlutterWindow.swift` reports clicks on
/// the menu bar's "Settings…" (`openSettings`) and "Find…" (`focusSearch`).
const kMacMenuChannel = MethodChannel('phoenix/menu');

class _DesktopDropHostState extends ConsumerState<DesktopDropHost> {
  bool _dragging = false;
  String? _toast;
  Timer? _toastTimer;
  Timer? _boundsSaveTimer;
  ListenerId? _windowListenerId;
  bool _shortcutsOpen = false;
  bool _keyHandlerRegistered = false;

  bool get _active => widget.enabled ?? isDesktopHost;

  @override
  void initState() {
    super.initState();
    if (_active) {
      HardwareKeyboard.instance.addHandler(_handleGlobalKey);
      _keyHandlerRegistered = true;
      _attachWindowBoundsListener();
      kMacMenuChannel.setMethodCallHandler(_handleMenuCommand);
      kOpenChannel.setMethodCallHandler(_handleOpen);
    }
  }

  /// A torrent file opened from outside is the same as one dropped onto the window.
  Future<void> _handleOpen(MethodCall call) async {
    if (call.method == 'close') return widget.close();
    final given = call.arguments;
    if (!mounted || call.method != 'open' || given is! List) return;
    final arguments = given.whereType<String>().toList();
    final torrent = parseLaunchTorrentPath(arguments);
    if (torrent == null) {
      widget.open?.call(arguments);
      return;
    }
    MiniPlayerWindow.leaveForPage();
    _openInDownloads(torrent);
  }

  /// A menu bar command: the same as its keyboard shortcut.
  Future<void> _handleMenuCommand(MethodCall call) async {
    if (!mounted) return;
    final path = topRoutePath(widget.router);
    if (path == '/player') return;
    switch (call.method) {
      case 'openSettings':
        _openSettings(path);
      case 'focusSearch':
        _toggleSearch();
    }
  }

  void _openSettings(String path) {
    if (path != '/settings') {
      unawaited(widget.router.push('/settings'));
    }
  }

  @override
  void dispose() {
    if (_keyHandlerRegistered) {
      HardwareKeyboard.instance.removeHandler(_handleGlobalKey);
      kMacMenuChannel.setMethodCallHandler(null);
      kOpenChannel.setMethodCallHandler(null);
    }
    final id = _windowListenerId;
    if (id != null) {
      try {
        WindowManager.instance.removeListener(id);
      } catch (_) {}
    }
    _boundsSaveTimer?.cancel();
    _toastTimer?.cancel();
    super.dispose();
  }

  void _attachWindowBoundsListener() {
    if (!isDesktopHost) return;
    try {
      _windowListenerId = WindowManager.instance.addListener((event) {
        if (event is WindowMovedEvent ||
            event is WindowResizedEvent ||
            event is WindowMaximizedEvent ||
            event is WindowRestoredEvent) {
          _scheduleWindowBoundsSave();
        }
      });
    } catch (_) {
      // Headless or widget test environment without native window plugin.
    }
  }

  void _scheduleWindowBoundsSave() {
    _boundsSaveTimer?.cancel();
    _boundsSaveTimer = Timer(const Duration(milliseconds: 500), () {
      if (!mounted || MiniPlayerWindow.active) return;
      try {
        final window = WindowManager.instance.getCurrent();
        if (window == null || window.isMinimized || window.isFullScreen) return;
        if (window.isMaximized) {
          ref.read(settingsProvider.notifier).setWindowBounds(maximized: true);
          return;
        }
        final pos = window.position.toOffset();
        final sz = window.size.toSize();
        final x = pos.dx.round();
        final y = pos.dy.round();
        final w = sz.width.round();
        final h = sz.height.round();
        if (w < 980 || h < 640 || x < -7680 || y < -4320) return;
        ref.read(settingsProvider.notifier).setWindowBounds(
              x: x,
              y: y,
              width: w,
              height: h,
              maximized: false,
            );
      } catch (_) {}
    });
  }

  bool _isEditingText() {
    final focusCtx = FocusManager.instance.primaryFocus?.context;
    if (focusCtx == null) return false;
    return focusCtx.widget is EditableText;
  }

  bool _popSecondaryRoute() {
    final nav = widget.router.routerDelegate.navigatorKey.currentState;
    if (nav != null && nav.canPop()) {
      unawaited(nav.maybePop());
      return true;
    }
    return false;
  }

  /// Opens the search window over the page, or closes it.
  void _toggleSearch() {
    if (isDesktopSearchOpen) return closeDesktopSearch();
    final navigator = widget.router.routerDelegate.navigatorKey.currentState;
    if (navigator == null) return;
    // Not over a dialog: it would stay open above the page the search opens.
    Route<Object?>? top;
    navigator.popUntil((route) {
      top = route;
      return true;
    });
    if (top is PopupRoute) return;
    final uri = widget.router.routerDelegate.currentConfiguration.uri;
    // From the search page: with what was searched for.
    final text = topRoutePath(widget.router) == kSearchRoute ? uri.queryParameters['q'] : null;
    unawaited(showDesktopSearch(navigator.context, text: text ?? ''));
  }

  void _toggleShortcutsDialog() {
    final nav = widget.router.routerDelegate.navigatorKey.currentState;
    final navCtx = widget.router.routerDelegate.navigatorKey.currentContext;
    if (nav == null || navCtx == null) return;
    if (_shortcutsOpen) {
      if (nav.canPop()) unawaited(nav.maybePop());
      return;
    }
    _shortcutsOpen = true;
    unawaited(
      showKeyboardShortcutsDialog(navCtx).whenComplete(() {
        _shortcutsOpen = false;
      }),
    );
  }

  bool _handleGlobalKey(KeyEvent event) {
    if (!mounted || event is! KeyDownEvent) return false;
    final path = topRoutePath(widget.router);
    final editing = _isEditingText();

    if (event.logicalKey == LogicalKeyboardKey.escape) {
      if (isDesktopSearchOpen) {
        closeDesktopSearch();
        return true;
      }
      if (editing) {
        FocusManager.instance.primaryFocus?.unfocus();
        return true;
      }
      if (path == '/player') return false;
      return _popSecondaryRoute();
    }

    if (path == '/player') return false;

    // ⌘ on macOS, Ctrl on Windows / Linux (`shortcut_keys.dart`).
    final modifier = isShortcutModifierPressed();

    if (modifier && (event.logicalKey == LogicalKeyboardKey.keyS || event.logicalKey == LogicalKeyboardKey.keyF)) {
      _toggleSearch();
      return true;
    }
    // The search window is on top of everything else.
    if (isDesktopSearchOpen) return false;
    if (modifier && event.logicalKey == LogicalKeyboardKey.comma) {
      _openSettings(path);
      return true;
    }

    if (editing) return false;

    final isQuestionMark = event.character == '?' ||
        (event.logicalKey == LogicalKeyboardKey.slash &&
            HardwareKeyboard.instance.isShiftPressed);
    if (isQuestionMark) {
      _toggleShortcutsDialog();
      return true;
    }
    return false;
  }

  void _handlePointerDown(PointerDownEvent event) {
    if ((event.buttons & kBackMouseButton) == 0) return;
    final path = topRoutePath(widget.router);
    if (path == '/player') return;
    _popSecondaryRoute();
  }

  void _showToast(String message) {
    _toastTimer?.cancel();
    if (mounted) setState(() => _toast = message);
    _toastTimer = Timer(const Duration(milliseconds: 3200), () {
      if (mounted) setState(() => _toast = null);
    });
  }

  /// Opens a `.torrent` path or magnet link in Downloads.
  void _openInDownloads(String torrent) {
    ref.read(droppedTorrentProvider.notifier).submit(torrent);
    if (topRoutePath(widget.router) != '/downloads') {
      unawaited(widget.router.push('/downloads'));
    }
  }

  void _handleDrop(DropDoneDetails details) {
    if (mounted && _dragging) setState(() => _dragging = false);
    final picked = pickDroppedFile(details.files.map((f) => f.path));
    if (picked == null) {
      // No files: a link or text, e.g. a magnet link dragged out of a browser.
      final text = details.rawText;
      if (text == null || text.trim().isEmpty) return;
      final magnet = magnetFromDroppedText(text);
      if (magnet != null) {
        _openInDownloads(magnet);
      } else {
        _showToast(context.l10n.dropUnsupported);
      }
      return;
    }

    switch (picked.kind) {
      case DroppedFileKind.torrent:
        _openInDownloads(picked.path);
      case DroppedFileKind.subtitle:
        final handler = activePlayerSubtitleDropHandler;
        if (handler != null) {
          unawaited(handler(picked.path));
        } else {
          _showToast(context.l10n.dropSubtitleNeedsVideo);
        }
      case DroppedFileKind.unsupported:
        _showToast(context.l10n.dropUnsupported);
    }
  }

  @override
  Widget build(BuildContext context) {
    if (!_active) return widget.child;

    final playerActive = activePlayerSubtitleDropHandler != null;

    return Listener(
      behavior: HitTestBehavior.translucent,
      onPointerDown: _handlePointerDown,
      child: DropTarget(
        onDragEntered: (_) {
          if (mounted && !_dragging) setState(() => _dragging = true);
        },
        onDragExited: (_) {
          if (mounted && _dragging) setState(() => _dragging = false);
        },
        onDragDone: _handleDrop,
        child: Stack(
          fit: StackFit.expand,
          children: [
            widget.child,
            if (_dragging)
              IgnorePointer(
                child: Container(
                  color: const Color(0xD9070709),
                  alignment: Alignment.center,
                  child: Container(
                    width: 420,
                    padding: const EdgeInsets.symmetric(horizontal: 28, vertical: 30),
                    decoration: BoxDecoration(
                      color: PhoenixColors.glassPopover,
                      borderRadius: BorderRadius.circular(PhoenixRadius.xxl),
                      border: Border.all(color: PhoenixColors.accent, width: 1.5),
                      boxShadow: const [
                        BoxShadow(
                          color: Color(0x66000000),
                          blurRadius: 36,
                          offset: Offset(0, 14),
                        ),
                      ],
                    ),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Container(
                          width: 52,
                          height: 52,
                          decoration: BoxDecoration(
                            color: PhoenixColors.accentTint,
                            borderRadius: BorderRadius.circular(PhoenixRadius.xl),
                            border: Border.all(color: PhoenixColors.borderAccent),
                          ),
                          child: Icon(
                            playerActive
                                ? Icons.subtitles_outlined
                                : Icons.file_download_outlined,
                            color: PhoenixColors.accent,
                            size: 26,
                          ),
                        ),
                        const SizedBox(height: 16),
                        Text(
                          playerActive
                              ? context.l10n.dropTorrentOrSubtitle
                              : context.l10n.dropTorrentToOpen,
                          textAlign: TextAlign.center,
                          style: const TextStyle(
                            color: PhoenixColors.textPrimary,
                            fontSize: PhoenixType.lead,
                            fontWeight: FontWeight.w600,
                            decoration: TextDecoration.none,
                          ),
                        ),
                        const SizedBox(height: 6),
                        Text(
                          playerActive
                              ? context.l10n.dropTorrentOrSubtitleHint
                              : context.l10n.dropTorrentToOpenHint,
                          textAlign: TextAlign.center,
                          style: const TextStyle(
                            color: PhoenixColors.textSecondary,
                            fontSize: PhoenixType.small,
                            height: 1.45,
                            fontWeight: FontWeight.w400,
                            decoration: TextDecoration.none,
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            if (_toast != null)
              Positioned(
                left: 0,
                right: 0,
                bottom: 28,
                child: IgnorePointer(
                  child: Center(
                    child: Container(
                      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
                      decoration: BoxDecoration(
                        color: PhoenixColors.glassPopover,
                        borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                        border: Border.all(color: PhoenixColors.glassRimStrong),
                        boxShadow: const [
                          BoxShadow(
                            color: Color(0x66000000),
                            blurRadius: 20,
                            offset: Offset(0, 8),
                          ),
                        ],
                      ),
                      child: Text(
                        _toast!,
                        style: const TextStyle(
                          color: PhoenixColors.textPrimary,
                          fontSize: PhoenixType.small,
                          fontWeight: FontWeight.w500,
                          decoration: TextDecoration.none,
                        ),
                      ),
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
