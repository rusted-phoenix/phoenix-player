/// What the player's keyboard shortcuts do, locally and while casting.
library;

import 'package:flutter/services.dart' show LogicalKeyboardKey;

/// Seconds a seek key jumps: ←/→ 10 s, with Shift 1 min, with Ctrl/⌘ 10 min.
/// `null` for any other key.
int? seekKeySecs(LogicalKeyboardKey key, {required bool ctrl, required bool shift}) {
  final step = ctrl ? 600 : (shift ? 60 : 10);
  if (key == LogicalKeyboardKey.arrowRight) return step;
  if (key == LogicalKeyboardKey.arrowLeft) return -step;
  return null;
}

/// What a key does while the video plays on a TV or in an external player.
enum RemoteKey {
  /// Play / pause the cast device.
  playPause,

  /// Seek the cast device (see [seekKeySecs]).
  seek,

  /// Handled as usual (fullscreen, close).
  asUsual,

  /// Swallowed: it would only change the built-in player, which sits paused
  /// under the remote (Space would start it again, playing next to the TV).
  ignored,
}

/// The key's job during a cast or external-player session.
RemoteKey remoteKeyAction(LogicalKeyboardKey key) {
  if (key == LogicalKeyboardKey.space) return RemoteKey.playPause;
  if (key == LogicalKeyboardKey.arrowLeft || key == LogicalKeyboardKey.arrowRight) {
    return RemoteKey.seek;
  }
  if (key == LogicalKeyboardKey.keyF || key == LogicalKeyboardKey.escape) {
    return RemoteKey.asUsual;
  }
  return RemoteKey.ignored;
}
