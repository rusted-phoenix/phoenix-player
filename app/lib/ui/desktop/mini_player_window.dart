import 'dart:io' show Platform;

import 'package:material_ui/material_ui.dart';
import 'package:window_manager/window_manager.dart';

/// The main window already has a hidden title bar. Temporarily change only its
/// geometry and level, leaving the Flutter view and native video surface alive.
class MiniPlayerWindow {
  static MiniPlayerWindow? _owner;
  static bool get active => _owner != null;

  bool get showing => _owner == this;
  VoidCallback? _restore;

  void enter() {
    if (active) return;
    final window = WindowManager.instance.getCurrent();
    if (window == null) return;
    final fullscreen = window.isFullScreen;
    // macOS leaves its full-screen Space asynchronously. Enter from windowed mode there.
    if (fullscreen && Platform.isMacOS) return;
    _owner = this;
    try {
      if (fullscreen) window.isFullScreen = false;
      final maximized = window.isMaximized;
      if (maximized) window.unmaximize();
      final size = window.size;
      final position = window.position;
      final minimum = window.minimumSize;
      final top = window.isAlwaysOnTop;
      final buttons = Platform.isMacOS && window.isWindowControlButtonsVisible;
      _restore = () {
        window.isAlwaysOnTop = top;
        if (buttons) window.isWindowControlButtonsVisible = true;
        if (window.isMaximized) window.unmaximize();
        window.minimumSize = minimum;
        window.setSize(size, false);
        window.position = position;
        if (maximized) window.maximize();
      };
      if (buttons) window.isWindowControlButtonsVisible = false;
      window.minimumSize = const Size(320, 180).toNative();
      window.setSize(const Size(480, 270).toNative(), false);
      window.isAlwaysOnTop = true;
      _wasFullscreen = fullscreen;
    } catch (_) {
      leave();
      rethrow;
    }
  }

  /// Makes the window whole again for a page that opens over the player.
  static void leaveForPage() => _owner?.leave(closing: true);

  bool _wasFullscreen = false;

  void drag() {
    if (showing) WindowManager.instance.getCurrent()?.startDragging();
  }

  void leave({bool closing = false}) {
    if (!showing) return;
    try {
      _restore?.call();
      if (_wasFullscreen && !closing) WindowManager.instance.getCurrent()?.isFullScreen = true;
    } finally {
      _restore = null;
      _owner = null;
      _wasFullscreen = false;
    }
  }
}
