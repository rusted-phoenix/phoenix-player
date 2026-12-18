/// When the player asks the engine to slow other torrents down (ADR 0053).
library;

/// Seconds of smooth playback after which other torrents get their speed back.
const int kPrioritySteadySecs = 10;

/// What to tell the engine this second.
enum PriorityAction {
  /// Keep what plays at full speed (renews the engine's few-second hold).
  hold,

  /// Give the other torrents their speed back now.
  release,

  /// Nothing to change.
  none,
}

/// Holds priority from the first second of buffering (or opening) until playback has
/// been smooth for [steadySecs] in a row.
class PriorityHold {
  PriorityHold({this.steadySecs = kPrioritySteadySecs});

  final int steadySecs;
  bool _holding = false;
  int _steady = 0;

  /// Whether other torrents are being slowed down.
  bool get holding => _holding;

  /// One second. [waiting]: the player is buffering or the stream is still opening.
  /// [allowed]: false while casting (the cast device's buffering isn't seen here).
  PriorityAction tick({required bool waiting, bool allowed = true}) {
    if (!allowed) return reset();
    if (waiting) {
      _holding = true;
      _steady = 0;
      return PriorityAction.hold;
    }
    if (!_holding) return PriorityAction.none;
    if (++_steady >= steadySecs) return reset();
    return PriorityAction.hold;
  }

  /// Stops holding (the player closes or switches to casting).
  PriorityAction reset() {
    final was = _holding;
    _holding = false;
    _steady = 0;
    return was ? PriorityAction.release : PriorityAction.none;
  }
}
