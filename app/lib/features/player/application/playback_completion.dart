/// Tracks credible viewing within a single playback session so repeat completions
/// are counted once per genuine rewatch and never inflated by seeks, repeated
/// progress ticks, source swaps, cast handoffs, or reopening at credits.
class PlaybackCompletionTracker {
  PlaybackCompletionTracker({String Function()? nextSessionId})
      : _nextSessionId = nextSessionId ?? _defaultSessionId;

  static int _seq = 0;
  static String _defaultSessionId() =>
      'ps-${DateTime.now().microsecondsSinceEpoch}-${++_seq}';

  /// Minimum runtime (seconds) eligible for credible completion tracking.
  static const int minDurationSecs = 10;

  /// Minimum percentage of runtime that must actually elapse while playing.
  static const int minWatchedPct = 35;

  final String Function() _nextSessionId;
  String? _scopeKey;
  String? _sessionKey;
  int _watchedSecs = 0;
  int? _lastPos;
  bool _recorded = false;

  String? get scopeKey => _scopeKey;
  String? get sessionKey => _sessionKey;
  int get watchedSecs => _watchedSecs;
  bool get recorded => _recorded;

  /// Starts a new session when [scopeKey] changes (new title or next episode),
  /// or preserves the existing session across source switches and cast handoffs
  /// for the same [scopeKey].
  void beginOrContinue(String? scopeKey) {
    final normalized = scopeKey?.trim();
    if (normalized == null || normalized.isEmpty) {
      _scopeKey = null;
      _sessionKey = null;
      _watchedSecs = 0;
      _lastPos = null;
      _recorded = false;
      return;
    }
    if (normalized == _scopeKey && _sessionKey != null) {
      // Source swap or cast handoff: keep session & elapsed time, drop position anchor.
      _lastPos = null;
      return;
    }
    _scopeKey = normalized;
    _sessionKey = _nextSessionId();
    _watchedSecs = 0;
    _lastPos = null;
    _recorded = false;
  }

  /// Records a built-in player position tick (typically every ~1 s).
  /// Jumps larger than [maxContinuousDeltaSecs] (seeks, initial resume seek)
  /// are never counted as elapsed viewing.
  void onPositionSample({
    required int positionSecs,
    required bool playing,
    int maxContinuousDeltaSecs = 4,
  }) {
    if (_scopeKey == null || positionSecs < 0) return;
    final prev = _lastPos;
    _lastPos = positionSecs;
    if (!playing || prev == null) return;
    final delta = positionSecs - prev;
    if (delta > 0 && delta <= maxContinuousDeltaSecs) {
      _watchedSecs += delta;
    }
  }

  /// Records an external-player or cast-telemetry sample where polls may be
  /// spaced several seconds apart. Bounds credited viewing by wall-clock delta
  /// so seeks never inflate [watchedSecs].
  void onExternalSample({
    required int positionSecs,
    required int wallDeltaSecs,
    required bool playing,
  }) {
    if (_scopeKey == null || positionSecs < 0) return;
    final prev = _lastPos;
    _lastPos = positionSecs;
    if (!playing || prev == null || wallDeltaSecs <= 0) return;
    final delta = positionSecs - prev;
    final maxAllowed = wallDeltaSecs * 2 + 2;
    if (delta > 0 && delta <= maxAllowed) {
      _watchedSecs += delta < wallDeltaSecs * 2 ? delta : wallDeltaSecs * 2;
    }
  }

  /// Returns a completion payload `(scopeKey, sessionKey, watchedSecs)` once
  /// per session when playback reaches >= 90% (or [forceCompleted]) after
  /// credible elapsed viewing.
  ({String scopeKey, String sessionKey, int watchedSecs})? readyToRecord({
    required int positionSecs,
    required int durationSecs,
    bool forceCompleted = false,
  }) {
    final scope = _scopeKey;
    final session = _sessionKey;
    if (_recorded || scope == null || session == null) return null;
    if (durationSecs < minDurationSecs) return null;
    final reachedEnd = forceCompleted || positionSecs * 100 >= durationSecs * 90;
    if (!reachedEnd) return null;
    if (_watchedSecs * 100 < durationSecs * minWatchedPct) return null;
    return (scopeKey: scope, sessionKey: session, watchedSecs: _watchedSecs);
  }

  /// Marks the current session as recorded so repeated ticks are no-ops.
  void markRecorded() {
    _recorded = true;
  }
}
