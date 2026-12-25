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

/// What a remote key does in the player on a TV (Android TV remote).
enum TvPlayerKey {
  /// OK (or the remote's play/pause key): play / pause.
  playPause,

  /// Left / Right (or rewind / fast forward): seek by [tvSeekSecs].
  seek,

  /// Up / Down with the controls hidden: show them, focus on their buttons.
  showControls,

  /// A button of the controls has the focus: the key moves between them or
  /// presses the button, as on any TV screen.
  passThrough,

  /// A held OK, Up or Down: nothing more (only seeking repeats).
  ignored,
}

/// The key's job in the TV player; [controlFocused] when a button of the
/// controls has the focus, [repeat] for a key that is held down.
TvPlayerKey tvPlayerKeyAction(LogicalKeyboardKey key, {required bool controlFocused, required bool repeat}) {
  if (key == LogicalKeyboardKey.mediaPlayPause) return repeat ? TvPlayerKey.ignored : TvPlayerKey.playPause;
  if (key == LogicalKeyboardKey.mediaFastForward || key == LogicalKeyboardKey.mediaRewind) return TvPlayerKey.seek;
  if (controlFocused) return TvPlayerKey.passThrough;
  if (tvSeekSecs(key) != null) return TvPlayerKey.seek;
  if (key == LogicalKeyboardKey.select ||
      key == LogicalKeyboardKey.enter ||
      key == LogicalKeyboardKey.numpadEnter ||
      key == LogicalKeyboardKey.gameButtonA ||
      key == LogicalKeyboardKey.space) {
    return repeat ? TvPlayerKey.ignored : TvPlayerKey.playPause;
  }
  if (key == LogicalKeyboardKey.arrowUp || key == LogicalKeyboardKey.arrowDown) {
    return repeat ? TvPlayerKey.ignored : TvPlayerKey.showControls;
  }
  return TvPlayerKey.passThrough;
}

/// Seconds a TV remote key seeks: Left / rewind back 10 s, Right / fast
/// forward ahead 10 s; `null` for any other key.
int? tvSeekSecs(LogicalKeyboardKey key) {
  if (key == LogicalKeyboardKey.arrowRight || key == LogicalKeyboardKey.mediaFastForward) return 10;
  if (key == LogicalKeyboardKey.arrowLeft || key == LogicalKeyboardKey.mediaRewind) return -10;
  return null;
}

/// Seconds one step of a held Left / Right moves on a TV: 10 s at first, 30 s
/// after 1.5 s held, 1 min after 3 s, then a minute more every 2 s up to 5 min,
/// so a long film is crossed in about 12 s.
int tvScanStepSecs(Duration held) {
  if (held < const Duration(milliseconds: 1500)) return 10;
  if (held < const Duration(seconds: 3)) return 30;
  final minutes = 1 + (held.inMilliseconds - 3000) ~/ 2000;
  return 60 * (minutes > 5 ? 5 : minutes);
}
