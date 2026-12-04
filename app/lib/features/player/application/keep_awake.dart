import 'dart:async';

import 'package:wakelock_plus/wakelock_plus.dart';

/// Whether the player keeps the screen on: while a video plays here, and for the whole
/// of a cast to a TV. On phones the app is the TV's server (torrent and conversion), and
/// a phone that locks itself suspends it, which ends the cast.
bool playerKeepsAwake({required bool playingHere, required bool castingToDevice}) =>
    playingHere || castingToDevice;

/// Turns the screen's keep-awake on and off, telling the system only on a change.
///
/// The player owns it alone (its `Video` has media_kit's own keep-awake off): media_kit
/// lets the screen sleep as soon as the local player pauses, which it does when a cast
/// starts.
class KeepAwake {
  /// [apply] defaults to the system keep-awake; tests pass their own.
  KeepAwake({Future<void> Function(bool on)? apply})
      : _apply = apply ?? ((on) => WakelockPlus.toggle(enable: on));

  final Future<void> Function(bool on) _apply;
  bool _on = false;

  /// Whether the screen is kept on now.
  bool get isOn => _on;

  /// Keeps the screen on (`true`) or lets it sleep again.
  void set(bool on) {
    if (on == _on) return;
    _on = on;
    // A platform without a keep-awake just sleeps as before.
    unawaited(_apply(on).catchError((Object _) {}));
  }
}
