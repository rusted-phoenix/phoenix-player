/// Which Trakt scrobble the player should send as playback changes, for one
/// movie or episode at a time.
///
/// Trakt keeps a paused item as a resume point and records a play only on a
/// `stop` at 80 % or more. So once anything was sent for an item, leaving it
/// (closing, next episode) must send `stop`, whether it is playing or paused at
/// that moment; a paused item left without a stop never counts as watched.
class ScrobbleTracker {
  bool _playing = false;
  bool _open = false;

  /// A `start` was the last thing sent: Trakt shows the item as being watched.
  bool get playing => _playing;

  /// Playback started or stopped playing (the player here, or the TV while
  /// casting): `start` / `pause` to send, or null when Trakt already knows.
  String? playingChanged(bool playing) {
    if (playing && !_playing) return _sent('start');
    if (!playing && _playing) return _sent('pause');
    return null;
  }

  /// Leaving the item (close, next episode): `stop` when
  /// anything was sent for it, else null.
  String? leave() => _open ? _sent('stop') : null;

  /// The item played to its end: always `stop` (Trakt records the play).
  String completed() => _sent('stop');

  String _sent(String action) {
    _playing = action == 'start';
    _open = action != 'stop';
    return action;
  }
}
