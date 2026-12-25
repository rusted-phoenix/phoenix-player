import '../../../src/rust/api/types.dart' show StoredMediaItem, WatchProgressItem;

/// Captured completion payload ready to be persisted for one playback session. Unless it
/// [counts], it only makes the session known, see [PlaybackCompletionTracker.toAnnounce].
typedef CompletionPayload = ({String scopeKey, String sessionKey, int watchedSecs, bool counts});

/// Immutable progress + optional completion snapshot built synchronously from a
/// single playback request before any asynchronous boundary.
class PlaybackProgressSnapshot<T> {
  const PlaybackProgressSnapshot({
    required this.request,
    required this.item,
    required this.signature,
    required this.completion,
  });

  final T request;
  final WatchProgressItem item;
  final String signature;
  final CompletionPayload? completion;
}

/// Outcome of persisting a [PlaybackProgressSnapshot].
class PersistProgressResult<T> {
  const PersistProgressResult({
    required this.saved,
    required this.recordedCompletion,
    required this.snapshot,
  });

  final bool saved;
  final bool recordedCompletion;
  final PlaybackProgressSnapshot<T> snapshot;
}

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
  bool _announced = false;
  bool _recorded = false;
  String? _inFlightSessionKey;

  String? get scopeKey => _scopeKey;
  String? get sessionKey => _sessionKey;
  int get watchedSecs => _watchedSecs;
  bool get recorded => _recorded;
  bool get recordingInFlight => _inFlightSessionKey != null && _inFlightSessionKey == _sessionKey;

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
      _announced = false;
      _recorded = false;
      _inFlightSessionKey = null;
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
    _announced = false;
    _recorded = false;
    _inFlightSessionKey = null;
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
  /// credible elapsed viewing and no completion write is already in flight.
  CompletionPayload? readyToRecord({
    required int positionSecs,
    required int durationSecs,
    bool forceCompleted = false,
  }) {
    final payload = _atEnd(positionSecs, durationSecs, forceCompleted);
    return payload != null && payload.counts ? payload : null;
  }

  /// Returns a payload once per session when playback reaches >= 90% before enough was
  /// viewed to count. Saving that progress marks the title watched, and the store would take
  /// it for an earlier viewing if this one counts later on, unless it knows the session.
  CompletionPayload? toAnnounce({
    required int positionSecs,
    required int durationSecs,
    bool forceCompleted = false,
  }) {
    if (_announced) return null;
    final payload = _atEnd(positionSecs, durationSecs, forceCompleted);
    return payload != null && !payload.counts ? payload : null;
  }

  CompletionPayload? _atEnd(int positionSecs, int durationSecs, bool forceCompleted) {
    final scope = _scopeKey;
    final session = _sessionKey;
    if (_recorded || scope == null || session == null) return null;
    if (_inFlightSessionKey == session) return null;
    if (durationSecs < minDurationSecs) return null;
    if (!forceCompleted && positionSecs * 100 < durationSecs * 90) return null;
    final counts = _watchedSecs * 100 >= durationSecs * minWatchedPct;
    return (scopeKey: scope, sessionKey: session, watchedSecs: _watchedSecs, counts: counts);
  }

  /// Marks [sessionKey] as having a completion write in flight so concurrent
  /// ticks do not duplicate the call while still permitting retries on failure.
  void beginRecording(String sessionKey) {
    if (_sessionKey == sessionKey) {
      _inFlightSessionKey = sessionKey;
    }
  }

  /// Finishes the in-flight write of [completion]. On failure, leaves the session
  /// unrecorded so a later progress save can retry cleanly.
  void finishRecording(CompletionPayload completion, {required bool succeeded}) {
    if (_sessionKey != completion.sessionKey) return;
    if (_inFlightSessionKey == completion.sessionKey) {
      _inFlightSessionKey = null;
    }
    if (succeeded) {
      _announced = true;
      _recorded = completion.counts;
    }
  }

  /// Marks the current session as recorded so repeated ticks are no-ops.
  void markRecorded() {
    _inFlightSessionKey = null;
    _recorded = true;
  }
}

/// Builds a complete immutable [PlaybackProgressSnapshot] synchronously from
/// a single playback request's fields so subsequent async writes can never mix
/// metadata across an episode transition or source switch.
PlaybackProgressSnapshot<T>? buildPlaybackProgressSnapshot<T>({
  required T request,
  required String? progressKey,
  required StoredMediaItem? mediaSnapshot,
  required int? season,
  required int? episode,
  required String? infoHash,
  required String magnet,
  required int? fileIndex,
  required String sourceLabel,
  required int rawPositionSecs,
  required int durationSecs,
  required int minResumeSecs,
  required String? lastSavedSignature,
  required PlaybackCompletionTracker completionTracker,
  bool forceCompleted = false,
}) {
  if (progressKey == null || mediaSnapshot == null || durationSecs <= 0) return null;
  final pos = forceCompleted ? durationSecs : rawPositionSecs;
  // The in-flight snapshot already saves completed progress, even on a
  // counter error. A second save could mark the title watched ahead of it.
  if (completionTracker.recordingInFlight && pos * 100 >= durationSecs * 90) return null;
  if (pos < minResumeSecs && !forceCompleted) return null;
  final signature = '$progressKey|$pos|$durationSecs|$fileIndex|$magnet';
  final completion = completionTracker.readyToRecord(
        positionSecs: pos,
        durationSecs: durationSecs,
        forceCompleted: forceCompleted,
      ) ??
      completionTracker.toAnnounce(
        positionSecs: pos,
        durationSecs: durationSecs,
        forceCompleted: forceCompleted,
      );
  // Skip redundant writes only when both progress and completion are already persisted.
  if (signature == lastSavedSignature && completion == null) return null;
  final item = WatchProgressItem(
    key: progressKey,
    media: mediaSnapshot,
    season: season,
    episode: episode,
    infoHash: infoHash,
    magnet: magnet,
    fileIndex: fileIndex,
    sourceLabel: sourceLabel,
    positionSecs: pos,
    durationSecs: durationSecs,
    updatedAt: 0,
  );
  return PlaybackProgressSnapshot<T>(
    request: request,
    item: item,
    signature: signature,
    completion: completion,
  );
}

/// Executes the completion write (if any) and progress save using only the
/// immutable [snapshot] captured before the first await.
Future<PersistProgressResult<T>> persistPlaybackProgress<T>({
  required PlaybackProgressSnapshot<T> snapshot,
  required PlaybackCompletionTracker completionTracker,
  required Future<bool> Function(CompletionPayload completion, int durationSecs)? recordCompletion,
  required Future<bool> Function(WatchProgressItem item) saveProgress,
}) async {
  var recordedCompletion = false;
  final completion = snapshot.completion;
  if (completion != null && recordCompletion != null) {
    completionTracker.beginRecording(completion.sessionKey);
    var succeeded = false;
    try {
      recordedCompletion = await recordCompletion(completion, snapshot.item.durationSecs);
      succeeded = true;
    } catch (_) {
      succeeded = false;
    } finally {
      completionTracker.finishRecording(completion, succeeded: succeeded);
    }
  }
  final saved = await saveProgress(snapshot.item);
  return PersistProgressResult<T>(
    saved: saved,
    recordedCompletion: recordedCompletion,
    snapshot: snapshot,
  );
}
