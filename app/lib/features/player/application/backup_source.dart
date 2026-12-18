/// A backup torrent warmed up in the background while the playing one stalls, so
/// Switch source can swap to something known to play (ADR 0052).
library;

import 'dart:async';

import '../../../src/rust/api/types.dart' show SourceItem, StreamInfo;
import 'source_fallback.dart' show sourceKey;

/// Where the backup is.
enum BackupState {
  /// No backup.
  idle,

  /// Adding the torrent (metadata, first peers).
  opening,

  /// Fetching the parts the player reads first.
  warming,

  /// Those parts are on disk: switching now plays at once.
  ready,
}

/// Seconds a backup gets to fetch what the player needs before the next one is tried.
const int kBackupWarmSecs = 45;

/// Owns at most one backup stream. The stream calls come in as functions so the
/// player passes the Rust bridge and tests pass fakes.
class BackupSource {
  BackupSource({
    required this.open,
    required this.warm,
    required this.stop,
    required this.mark,
    required this.knownTorrents,
    required this.onChanged,
    required this.onFailed,
    this.nextSource,
    this.warmSecs = kBackupWarmSecs,
  });

  /// Opens a stream of [SourceItem] without making room on the disk.
  final Future<StreamInfo> Function(SourceItem source) open;

  /// Fetches the parts of stream `id` a player reads first; `true` when they arrived.
  final Future<bool> Function(String id, double positionFraction, int timeoutSecs) warm;

  /// Stops stream `id`, deleting its data when `deleteFiles`.
  final Future<void> Function(String id, bool deleteFiles) stop;

  /// Marks stream `id`'s torrent as an unclaimed backup (deleted at the next start if
  /// the app closes first) or clears the mark. Only torrents the backup brought in.
  final Future<void> Function(String id, bool backup) mark;

  /// Info-hashes of the torrents the engine already has (Downloads, kept caches).
  final Future<Set<String>> Function() knownTorrents;

  /// The state or the backup changed (redraw the stall card).
  final void Function() onChanged;

  /// [source] couldn't be opened or warmed in time and was dropped: don't offer it again.
  final void Function(SourceItem source) onFailed;

  /// The source to try next once a backup failed (asked after [onFailed]), `null`
  /// when none is left. The backup moves on to it at once: the player has no timer
  /// running when the stalled stream couldn't even open.
  final SourceItem? Function()? nextSource;

  final int warmSecs;

  BackupState _state = BackupState.idle;
  SourceItem? _source;
  StreamInfo? _info;
  bool _hadTorrent = false;
  double _fraction = 0;
  int _generation = 0;

  BackupState get state => _state;

  /// The source being warmed or ready, `null` when idle.
  SourceItem? get source => _source;

  /// The backup's stream id once its torrent is open, `null` before that.
  String? get streamId => _info?.id;

  /// Whether a backup is open or on its way.
  bool get active => _state != BackupState.idle;

  /// Starts warming [alt] at [positionFraction] (0..1) of its file. Nothing happens
  /// when [alt] is already the backup; another backup is dropped first.
  Future<void> prepare(SourceItem alt, double positionFraction) async {
    if (active && _source != null && sourceKey(_source!) == sourceKey(alt)) return;
    await drop();
    await _begin(alt, positionFraction);
  }

  /// Opens and warms [alt]; the state goes to opening right away (no idle step).
  Future<void> _begin(SourceItem alt, double positionFraction) async {
    final generation = ++_generation;
    _source = alt;
    _fraction = positionFraction;
    _set(BackupState.opening);
    final bool hadTorrent;
    final StreamInfo info;
    try {
      final known = await knownTorrents();
      if (generation != _generation) return;
      hadTorrent = known.contains(sourceKey(alt));
      info = await open(alt);
    } catch (_) {
      if (generation == _generation) _fail(alt);
      return;
    }
    if (generation != _generation) {
      // Dropped while opening: close it now (the bridge call couldn't be cancelled).
      await _release(info, hadTorrent);
      return;
    }
    _info = info;
    _hadTorrent = hadTorrent;
    if (!hadTorrent) await _mark(info.id, true);
    if (generation != _generation) return;
    _set(BackupState.warming);
    bool ok;
    try {
      ok = await warm(info.id, positionFraction.isFinite ? positionFraction.clamp(0.0, 1.0) : 0.0,
          warmSecs);
    } catch (_) {
      ok = false;
    }
    if (generation != _generation) return;
    if (ok) {
      _set(BackupState.ready);
    } else {
      _info = null;
      await _release(info, hadTorrent);
      if (generation == _generation) _fail(alt);
    }
  }

  /// Hands the ready backup over to the player, which now owns its stream.
  /// `null` (and nothing changes) unless it is ready.
  (SourceItem, StreamInfo)? take() {
    final source = _source;
    final info = _info;
    if (_state != BackupState.ready || source == null || info == null) return null;
    // An ordinary stream now: kept or deleted like any other when it closes.
    if (!_hadTorrent) unawaited(_mark(info.id, false));
    _generation++;
    _source = null;
    _info = null;
    _set(BackupState.idle);
    return (source, info);
  }

  /// Closes the backup. Data it downloaded is deleted; a torrent the engine already
  /// had before (a kept download or cache) keeps its data.
  Future<void> drop() async {
    if (!active) return;
    _generation++;
    final info = _info;
    final hadTorrent = _hadTorrent;
    _source = null;
    _info = null;
    _set(BackupState.idle);
    if (info != null) await _release(info, hadTorrent);
  }

  Future<void> _mark(String id, bool backup) async {
    try {
      await mark(id, backup);
    } catch (_) {}
  }

  Future<void> _release(StreamInfo info, bool hadTorrent) async {
    try {
      await stop(info.id, !hadTorrent);
    } catch (_) {}
  }

  /// [alt] failed: reports it and moves on to the next source, or goes idle when
  /// none is left (only then do listeners see the backup end).
  void _fail(SourceItem alt) {
    _source = null;
    _info = null;
    onFailed(alt);
    final next = nextSource?.call();
    if (next != null && sourceKey(next) != sourceKey(alt)) {
      unawaited(_begin(next, _fraction));
      return;
    }
    _set(BackupState.idle);
  }

  void _set(BackupState next) {
    _state = next;
    onChanged();
  }
}

/// Counts seconds of smooth playback; a stalled stream that plays this long again
/// has recovered, and its backup is no longer needed.
class RecoveryCounter {
  RecoveryCounter({this.recoveredAfterSecs = 15});

  final int recoveredAfterSecs;
  int _secs = 0;

  /// One second: [playing] is true while the picture moves without buffering.
  /// Returns true once playback has been smooth for [recoveredAfterSecs] in a row.
  bool tick({required bool playing}) {
    _secs = playing ? _secs + 1 : 0;
    return _secs >= recoveredAfterSecs;
  }

  void reset() => _secs = 0;
}
