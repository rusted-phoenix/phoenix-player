import 'dart:async';

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/widgets.dart' show AppLifecycleListener, VoidCallback;

import '../../../app/double_click.dart';
import '../../../app/stray_clicks.dart';

/// Disambiguates desktop video-canvas single clicks (play/pause) from
/// double-clicks (fullscreen) without stalling single clicks for a long OS
/// double-click interval and without letting a committed single click consume
/// the first click of a subsequent intentional double-click.
class DesktopCanvasTapController {
  DesktopCanvasTapController({this.target = 'player-canvas'}) {
    _lifecycle = AppLifecycleListener(
      onInactive: cancel,
      onHide: cancel,
      onPause: cancel,
    );
  }

  /// Responsive upper bound for waiting before committing a single-click
  /// play/pause. Bounded below by the OS [doubleClickTime] when shorter.
  static const singleTapDelay = Duration(milliseconds: 240);

  final Object target;
  final _clicks = DoubleClicks();
  late final AppLifecycleListener _lifecycle;
  Timer? _timer;
  bool _disposed = false;

  /// Active window in which a second compatible click pairs with the first:
  /// `min(singleTapDelay, doubleClickTime)`.
  Duration get tapWindow {
    final sys = doubleClickTime;
    return sys < singleTapDelay ? sys : singleTapDelay;
  }

  /// Handles a tap on the desktop video canvas.
  void handleTap({
    required bool Function() canCommit,
    required VoidCallback onSingleTap,
    required VoidCallback onDoubleTap,
  }) {
    if (_disposed) return;
    final window = tapWindow;
    final press = StrayClicks.instance.press;
    if (_clicks.isSecondOn(target, maxGap: window)) {
      _timer?.cancel();
      _timer = null;
      onDoubleTap();
      return;
    }
    _timer?.cancel();
    _timer = null;
    final Duration remaining;
    if (press != null && press.kind != PointerDeviceKind.touch) {
      final elapsed = StrayClicks.instance.elapsedSince(press);
      remaining = elapsed < window ? window - elapsed : Duration.zero;
    } else {
      remaining = window;
    }
    if (remaining == Duration.zero) {
      if (!canCommit()) return;
      if (press != null && !identical(StrayClicks.instance.press, press)) return;
      _clicks.clear(target, onlyIfFirst: press);
      onSingleTap();
      return;
    }
    _timer = Timer(remaining, () {
      _timer = null;
      if (_disposed || !canCommit()) return;
      if (press != null && !identical(StrayClicks.instance.press, press)) return;
      // Retire the committed single-click so it can never pair with a later click.
      _clicks.clear(target, onlyIfFirst: press);
      onSingleTap();
    });
  }

  /// Cancels any pending single-tap commit and retires any pending first click
  /// (used on fullscreen/drawer/mini/source/keyboard/overlay/focus transitions).
  void cancel() {
    _timer?.cancel();
    _timer = null;
    _clicks.clear(target);
  }

  void dispose() {
    _disposed = true;
    cancel();
    _lifecycle.dispose();
  }
}
