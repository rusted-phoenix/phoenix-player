/// The desktop player's stats overlay (key I): what mpv decodes and how the torrent feeds it.
///
/// Everything comes from mpv properties and the stream progress the player already
/// polls; nothing here changes playback.
library;

import '../../../src/rust/api/types.dart' show StreamProgress;

/// mpv properties the overlay reads, once a second while it is open.
const playbackStatsProps = [
  'video-params/w',
  'video-params/h',
  'video-params/pixelformat',
  'estimated-vf-fps',
  'container-fps',
  'video-format',
  'video-codec',
  'hwdec-current',
  'frame-drop-count',
  'decoder-frame-drop-count',
  'demuxer-cache-duration',
  'paused-for-cache',
];

/// One reading of the overlay's numbers; `null` means mpv or the torrent can't tell yet.
class PlaybackStats {
  /// Creates a reading.
  const PlaybackStats({
    this.width,
    this.height,
    this.fps,
    this.codec,
    this.pixelFormat,
    this.hwdec,
    this.softwareDecoding = false,
    this.droppedFrames,
    this.decoderDroppedFrames,
    this.cacheAheadSecs,
    this.waitingForData = false,
    this.downloadBps,
    this.peersLive,
    this.peersSeen,
    this.downloadedFraction,
  });

  /// Reads mpv's raw property strings ([playbackStatsProps]) and the stream's progress.
  factory PlaybackStats.parse(Map<String, String> props, StreamProgress? progress) {
    String? text(String name) {
      final v = props[name]?.trim();
      return v == null || v.isEmpty ? null : v;
    }

    int? whole(String name) {
      final v = text(name);
      if (v == null) return null;
      return int.tryParse(v) ?? double.tryParse(v)?.round();
    }

    double? number(String name) {
      final v = text(name);
      final n = v == null ? null : double.tryParse(v);
      return n == null || n.isNaN || n.isInfinite ? null : n;
    }

    final fps = number('estimated-vf-fps') ?? number('container-fps');
    final hw = text('hwdec-current');
    final size = progress?.size.toInt() ?? 0;
    return PlaybackStats(
      width: _positive(whole('video-params/w')),
      height: _positive(whole('video-params/h')),
      fps: fps != null && fps > 0 ? fps : null,
      codec: text('video-format') ?? _shortCodec(text('video-codec')),
      pixelFormat: text('video-params/pixelformat'),
      hwdec: hw == null || hw == 'no' ? null : hw,
      softwareDecoding: hw == 'no',
      droppedFrames: whole('frame-drop-count'),
      decoderDroppedFrames: whole('decoder-frame-drop-count'),
      cacheAheadSecs: number('demuxer-cache-duration'),
      waitingForData: text('paused-for-cache') == 'yes',
      downloadBps: progress?.downloadBps,
      peersLive: progress?.peersLive,
      peersSeen: progress?.peersSeen,
      downloadedFraction:
          size > 0 ? (progress!.downloaded.toInt() / size).clamp(0.0, 1.0).toDouble() : null,
    );
  }

  /// Decoded picture size in pixels.
  final int? width;

  /// Decoded picture height in pixels.
  final int? height;

  /// Frames per second mpv measures (the file's own rate until it has measured).
  final double? fps;

  /// Short codec name, e.g. `hevc`.
  final String? codec;

  /// Decoded pixel format, e.g. `yuv420p10` (10 bit).
  final String? pixelFormat;

  /// Hardware decoder in use, e.g. `d3d11va`; `null` when decoding in software or unknown.
  final String? hwdec;

  /// mpv reported software decoding (`hwdec-current=no`).
  final bool softwareDecoding;

  /// Frames dropped at output because they were late.
  final int? droppedFrames;

  /// Frames the decoder skipped to catch up.
  final int? decoderDroppedFrames;

  /// Seconds of video demuxed ahead of the playing position.
  final double? cacheAheadSecs;

  /// Playback is paused until more data arrives.
  final bool waitingForData;

  /// Torrent download speed, bytes per second.
  final double? downloadBps;

  /// Connected peers.
  final int? peersLive;

  /// Known peers, connected or not.
  final int? peersSeen;

  /// How much of the playing file is on disk, 0 to 1.
  final double? downloadedFraction;

  static int? _positive(int? v) => v != null && v > 0 ? v : null;

  /// `h264 (H.264 / AVC / ...)` → `h264`.
  static String? _shortCodec(String? v) {
    if (v == null) return null;
    final i = v.indexOf(' (');
    return i > 0 ? v.substring(0, i) : v;
  }
}

/// Takes a [PlaybackStats] reading from mpv and the torrent engine.
class PlaybackStatsSampler {
  /// [readProperty] returns mpv's value as text and may throw; [readProgress] may return `null`.
  PlaybackStatsSampler({required this.readProperty, required this.readProgress});

  /// Reads one mpv property.
  final Future<String> Function(String name) readProperty;

  /// The playing stream's progress, `null` while there is none.
  final StreamProgress? Function() readProgress;

  /// One reading. A property mpv can't give right now counts as unknown.
  Future<PlaybackStats> sample() async {
    final values = await Future.wait(playbackStatsProps.map((p) async {
      try {
        return await readProperty(p);
      } catch (_) {
        return '';
      }
    }));
    StreamProgress? progress;
    try {
      progress = readProgress();
    } catch (_) {}
    return PlaybackStats.parse(Map.fromIterables(playbackStatsProps, values), progress);
  }
}
