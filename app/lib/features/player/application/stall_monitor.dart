/// Detects a stream that stopped getting data so the player can offer another source.
///
/// Fed once a second. A stall is reported only while the player is actually waiting
/// (still opening, or buffering), so a stream playing from its buffer is left alone.
library;

import 'package:media_kit/media_kit.dart';

/// Whether [player] waits for data, or for the video to open.
///
/// `state.buffering` alone misses a file opened at a spot nobody has yet: mpv isn't out of
/// data there, it is still on its way to that spot, and media_kit calls that playing.
Future<bool> waitsForData(Player player) async {
  final mpv = player.platform;
  if (player.state.buffering || !player.state.playing || mpv is! NativePlayer) return player.state.buffering;
  return await mpv.getProperty('core-idle', waitForInitialization: false) == 'yes';
}

/// Why a stream looks stuck.
enum StallReason {
  /// No connected peers (or metadata never arrived).
  noPeers,

  /// Peers are connected but no new data arrived.
  noData,
}

/// Counts seconds without new data and decides when to offer switching source.
class StallMonitor {
  StallMonitor({this.noDataLimitSecs = 20, this.openingLimitSecs = 30});

  /// Seconds without new bytes (while waiting) before a stall is reported.
  final int noDataLimitSecs;

  /// Seconds spent opening the torrent (metadata, first peers) before a stall is reported.
  final int openingLimitSecs;

  int _lastBytes = -1;
  int _noDataSecs = 0;
  int _openingSecs = 0;
  bool _dismissed = false;

  /// Seconds since the file last grew.
  int get noDataSecs => _noDataSecs;

  /// Seconds spent opening the current torrent.
  int get openingSecs => _openingSecs;

  /// Starts over (new stream or new source).
  void reset() {
    _lastBytes = -1;
    _noDataSecs = 0;
    _openingSecs = 0;
    _dismissed = false;
  }

  /// "Keep waiting": stay quiet until data flows again.
  void dismiss() => _dismissed = true;

  /// One second while the torrent is still being opened (no stream yet).
  StallReason? tickOpening({bool blocked = false}) {
    if (blocked) {
      _openingSecs = 0;
      return null;
    }
    _openingSecs++;
    if (_dismissed || _openingSecs < openingLimitSecs) return null;
    return StallReason.noPeers;
  }

  /// One second of an open stream.
  ///
  /// [waiting] is true while the player has no picture yet or is buffering.
  /// [blocked] (VPN kill switch holding torrents paused) never counts as a stall.
  StallReason? tick({
    required int downloaded,
    required int size,
    required int peersLive,
    required bool waiting,
    bool blocked = false,
  }) {
    if (blocked) {
      _lastBytes = downloaded;
      _noDataSecs = 0;
      return null;
    }
    if (downloaded != _lastBytes) {
      _lastBytes = downloaded;
      _noDataSecs = 0;
      _dismissed = false;
    } else {
      _noDataSecs++;
    }
    if (size > 0 && downloaded >= size) return null;
    if (!waiting || _dismissed || _noDataSecs < noDataLimitSecs) return null;
    return peersLive == 0 ? StallReason.noPeers : StallReason.noData;
  }
}
