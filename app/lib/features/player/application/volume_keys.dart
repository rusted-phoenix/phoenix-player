import 'dart:async';
import 'dart:io' show Platform;

import 'package:flutter/foundation.dart' show kIsWeb, visibleForTesting;
import 'package:flutter/services.dart';

/// The Android side (`MainActivity.kt`): while a player is open it keeps the
/// hardware volume keys the system has no use for (volume up with the media
/// volume already at its maximum, volume down while the player is boosted) and
/// sends them here as `up` / `down`.
@visibleForTesting
const volumeKeysChannel = MethodChannel('app.phoenix.player/volume');

/// Android: lets the hardware volume keys reach the player's boost past 100 %.
/// Other systems give apps no such keys (iOS) or have a slider and keyboard.
class VolumeBoostKeys {
  /// [onKey] gets `true` for volume up, `false` for volume down.
  VolumeBoostKeys(this.onKey);

  final void Function(bool up) onKey;

  /// The open player the keys go to: the latest one, so a player closing
  /// after the next one opened doesn't take them away from it.
  static VolumeBoostKeys? _owner;

  /// Whether this system needs it (Android).
  static bool get supported => debugSupportedOverride ?? (!kIsWeb && Platform.isAndroid);

  /// Tests: pretend to be (or not be) on Android.
  @visibleForTesting
  static bool? debugSupportedOverride;

  bool _boosted = false;

  /// False while the video plays elsewhere (a cast): the keys stay the system's.
  bool _active = true;

  /// Starts taking the keys (a player opened).
  void attach() {
    if (!supported) return;
    _owner = this;
    volumeKeysChannel.setMethodCallHandler(_handle);
    _send();
  }

  /// Tells Android whether the player is boosted: then volume down lowers the
  /// boost before the system volume.
  void setBoosted(bool boosted) {
    if (boosted == _boosted) return;
    _boosted = boosted;
    if (identical(_owner, this)) _send();
  }

  /// Takes the keys ([active]) or leaves them to the system, e.g. while
  /// casting, when the local player is silent and the keys must work as usual.
  void setActive(bool active) {
    if (active == _active) return;
    _active = active;
    if (identical(_owner, this)) _send();
  }

  /// Gives the keys back to the system (the player closed).
  void detach() {
    if (!supported || !identical(_owner, this)) return;
    _owner = null;
    volumeKeysChannel.setMethodCallHandler(null);
    unawaited(
      volumeKeysChannel.invokeMethod<void>('set', {'active': false, 'boosted': false}).catchError((Object _) {}),
    );
  }

  void _send() {
    unawaited(
      volumeKeysChannel
          .invokeMethod<void>('set', {'active': _active, 'boosted': _boosted})
          .catchError((Object _) {}),
    );
  }

  Future<void> _handle(MethodCall call) async {
    if (!identical(_owner, this)) return;
    switch (call.method) {
      case 'up':
        onKey(true);
      case 'down':
        onKey(false);
    }
  }
}
