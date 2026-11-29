import 'dart:ui';

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

/// Smooth mouse-wheel scrolling for desktop platforms whose wheel scrolls in
/// steps (Windows, Linux).
///
/// Flutter applies each wheel notch as one instant jump (100 px on Windows),
/// so a grid moves in visible steps. macOS trackpads and Magic Mice send many
/// small deltas with OS momentum, which is why the same UI feels fluid there.
///
/// [install] wraps the pointer data entry point: every wheel notch from a
/// mouse is turned into a short ease-out glide of small scroll events, one per
/// frame, that add up to exactly the original distance. Notches that arrive
/// during a glide extend it, so spinning the wheel scrolls continuously. It
/// works for every scroll view without per-widget changes. Small deltas
/// (high-resolution wheels, touchpads) pass through untouched.
class SmoothWheel {
  SmoothWheel._(this._forward, [Duration Function()? now]) : _now = now;

  /// How long one notch takes to glide.
  static const glideDuration = Duration(milliseconds: 150);

  /// Wheel deltas smaller than this (physical px) pass through unchanged.
  static const minNotchPhysical = 24.0;

  static int _suspended = 0;

  /// Bypasses smoothing while > 0 (screens that want raw wheel notches, like
  /// the player's wheel volume). Pair every [suspend] with a [resume].
  static void suspend() => _suspended++;

  /// Ends one [suspend].
  static void resume() {
    if (_suspended > 0) _suspended--;
  }

  /// Installs the smoother on Windows and Linux. No-op elsewhere or when
  /// called twice.
  static void install() {
    if (_installed || kIsWeb) return;
    if (defaultTargetPlatform != TargetPlatform.windows &&
        defaultTargetPlatform != TargetPlatform.linux) {
      return;
    }
    final dispatcher = WidgetsBinding.instance.platformDispatcher;
    final forward = dispatcher.onPointerDataPacket;
    if (forward == null) return;
    final wheel = SmoothWheel._(forward);
    dispatcher.onPointerDataPacket = wheel.handlePacket;
    _installed = true;
  }

  static bool _installed = false;

  /// Creates a smoother that forwards to [forward]; for tests.
  @visibleForTesting
  factory SmoothWheel.forTesting(PointerDataPacketCallback forward, Duration Function() now) =>
      SmoothWheel._(forward, now);

  final PointerDataPacketCallback _forward;
  final _clock = Stopwatch();
  final Duration Function()? _now;
  Duration _clockStart = Duration.zero;

  Duration get _elapsed => _now == null ? _clock.elapsed : _now() - _clockStart;
  final _glide = WheelGlide(glideDuration);
  PointerData? _template;
  bool _frameScheduled = false;

  /// Entry point replacing `PlatformDispatcher.onPointerDataPacket`.
  void handlePacket(PointerDataPacket packet) {
    if (_suspended > 0) {
      _forward(packet);
      return;
    }
    List<PointerData>? passThrough;
    for (var i = 0; i < packet.data.length; i++) {
      final d = packet.data[i];
      if (_isWheelNotch(d)) {
        passThrough ??= packet.data.sublist(0, i);
        _startOrExtend(d);
      } else {
        passThrough?.add(d);
      }
    }
    if (passThrough == null) {
      _forward(packet);
    } else if (passThrough.isNotEmpty) {
      _forward(PointerDataPacket(data: passThrough));
    }
  }

  static bool _isWheelNotch(PointerData d) =>
      d.signalKind == PointerSignalKind.scroll &&
      d.kind == PointerDeviceKind.mouse &&
      (d.scrollDeltaX.abs() >= minNotchPhysical || d.scrollDeltaY.abs() >= minNotchPhysical);

  void _startOrExtend(PointerData d) {
    final template = _template;
    if (template != null && (template.viewId != d.viewId || template.device != d.device)) {
      _flush();
    }
    _template = d;
    if (!_clock.isRunning) {
      _clock.start();
      _clockStart = _now?.call() ?? Duration.zero;
    }
    _glide.add(d.scrollDeltaX, d.scrollDeltaY, _elapsed);
    _scheduleFrame();
  }

  void _scheduleFrame() {
    if (_frameScheduled) return;
    _frameScheduled = true;
    SchedulerBinding.instance.scheduleFrameCallback((_) {
      _frameScheduled = false;
      _emit(_glide.step(_elapsed));
      if (_glide.active) {
        _scheduleFrame();
      } else {
        _clock
          ..stop()
          ..reset();
        _glide.reset();
      }
    });
    SchedulerBinding.instance.scheduleFrame();
  }

  /// Sends whatever is left of the current glide at once.
  void _flush() {
    _emit(_glide.finish());
  }

  void _emit(Offset delta) {
    final t = _template;
    if (t == null || delta == Offset.zero) return;
    _forward(PointerDataPacket(data: [
      PointerData(
        viewId: t.viewId,
        embedderId: t.embedderId,
        timeStamp: t.timeStamp + _elapsed,
        change: t.change,
        kind: t.kind,
        signalKind: PointerSignalKind.scroll,
        device: t.device,
        pointerIdentifier: t.pointerIdentifier,
        physicalX: t.physicalX,
        physicalY: t.physicalY,
        buttons: t.buttons,
        synthesized: true,
        scrollDeltaX: delta.dx,
        scrollDeltaY: delta.dy,
      ),
    ]));
  }
}

/// Pure glide math for [SmoothWheel]: how much of the pending wheel distance
/// to release at a given time (ease-out cubic over [duration]).
class WheelGlide {
  /// Creates a glide that releases each push over [duration].
  WheelGlide(this.duration);

  /// Time over which pending distance is released.
  final Duration duration;

  Offset _total = Offset.zero;
  Offset _released = Offset.zero;
  Duration _start = Duration.zero;
  bool _active = false;

  /// Whether distance is still pending.
  bool get active => _active;

  /// Adds a notch of ([dx], [dy]) at [now]. Pending distance in the same
  /// direction carries over (the glide restarts from the current point, so
  /// fast spinning keeps moving); a reversal drops it.
  void add(double dx, double dy, Duration now) {
    final remaining = _active ? _total - _released : Offset.zero;
    final sameDirection = remaining.dx * dx >= 0 && remaining.dy * dy >= 0;
    _total = (sameDirection ? remaining : Offset.zero) + Offset(dx, dy);
    _released = Offset.zero;
    _start = now;
    _active = true;
  }

  /// Distance to release at [now] since the previous step.
  Offset step(Duration now) {
    if (!_active) return Offset.zero;
    final t = ((now - _start).inMicroseconds / duration.inMicroseconds).clamp(0.0, 1.0);
    if (t >= 1.0) return finish();
    final eased = 1 - (1 - t) * (1 - t) * (1 - t);
    final target = _total * eased;
    final delta = target - _released;
    _released = target;
    return delta;
  }

  /// Releases everything still pending and ends the glide.
  Offset finish() {
    if (!_active) return Offset.zero;
    final rest = _total - _released;
    reset();
    return rest;
  }

  /// Drops any pending distance.
  void reset() {
    _total = Offset.zero;
    _released = Offset.zero;
    _active = false;
  }
}
