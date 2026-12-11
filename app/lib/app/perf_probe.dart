import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

/// Opt-in performance log for measuring smoothness and memory on a real build.
///
/// Off unless the `PHOENIX_PERF_LOG` environment variable is set. Its value is
/// the log file path, or `1` for `phoenix_perf.log` in the system temp folder.
/// Every [interval] one line is appended with frame build/raster percentiles,
/// janky frame counts against the display's frame budget, resident memory and
/// the decoded image cache size. While a video plays, the player adds mpv's
/// own counters ([mediaStats]) and a line per seek ([event]). Costs nothing
/// when disabled.
class PerfProbe {
  PerfProbe._(this._sink, this._budgetMicros);

  /// How often a summary line is written.
  static const interval = Duration(seconds: 5);

  static PerfProbe? _active;

  /// Whether the log is being written.
  static bool get enabled => _active != null;

  /// Extra fields for each summary line from the screen playing a video
  /// (decoder, dropped and late frames), or null when nothing plays.
  static Future<String> Function()? mediaStats;

  /// Writes [text] as its own timestamped line at once (e.g. a seek's time).
  static void event(String text) => _active?._sink.writeln('${_clock()} $text');

  static String _clock() => DateTime.now().toIso8601String().substring(11, 23);

  final IOSink _sink;
  final int _budgetMicros;
  final _build = <int>[];
  final _raster = <int>[];
  int _janky = 0;
  int _sinceLastFrames = 0;

  /// Starts the probe when `PHOENIX_PERF_LOG` is set (desktop and mobile).
  static void maybeStart() {
    if (kIsWeb) return;
    final target = Platform.environment['PHOENIX_PERF_LOG'];
    if (target == null || target.isEmpty || target == '0') return;
    final path = target == '1'
        ? '${Directory.systemTemp.path}${Platform.pathSeparator}phoenix_perf.log'
        : target;
    final IOSink sink;
    try {
      sink = File(path).openWrite(mode: FileMode.append);
    } catch (e) {
      debugPrint('PerfProbe: cannot open $path: $e');
      return;
    }
    final views = WidgetsBinding.instance.platformDispatcher.views;
    final hz = views.isEmpty ? 60.0 : views.first.display.refreshRate;
    final budget = (1e6 / (hz <= 0 ? 60 : hz)).round();
    final probe = PerfProbe._(sink, budget);
    _active = probe;
    sink.writeln('# ${DateTime.now().toIso8601String()} start '
        '${Platform.operatingSystem} ${hz.toStringAsFixed(0)}Hz budget=${budget}us '
        'mode=${kReleaseMode ? 'release' : kProfileMode ? 'profile' : 'debug'}');
    SchedulerBinding.instance.addTimingsCallback(probe._onTimings);
    Stream<void>.periodic(interval).listen((_) => unawaited(probe._flush()));
  }

  void _onTimings(List<FrameTiming> timings) {
    for (final t in timings) {
      final b = t.buildDuration.inMicroseconds;
      final r = t.rasterDuration.inMicroseconds;
      _build.add(b);
      _raster.add(r);
      if (b > _budgetMicros || r > _budgetMicros) _janky++;
    }
    _sinceLastFrames += timings.length;
  }

  Future<void> _flush() async {
    final cache = PaintingBinding.instance.imageCache;
    final rssMb = ProcessInfo.currentRss >> 20;
    final maxRssMb = ProcessInfo.maxRss >> 20;
    final line = StringBuffer(DateTime.now().toIso8601String().substring(11, 19))
      ..write(' frames=$_sinceLastFrames jank=$_janky')
      ..write(' build[${_summary(_build)}]')
      ..write(' raster[${_summary(_raster)}]')
      ..write(' rss=${rssMb}MB maxRss=${maxRssMb}MB')
      ..write(' img=${cache.currentSize}/${cache.currentSizeBytes >> 20}MB'
          ' live=${cache.liveImageCount} pending=${cache.pendingImageCount}');
    _build.clear();
    _raster.clear();
    _janky = 0;
    _sinceLastFrames = 0;
    final media = mediaStats;
    if (media != null) {
      try {
        line.write(' ${await media()}');
      } catch (_) {
        // The player went away meanwhile: this line goes without.
      }
    }
    _sink.writeln(line);
  }

  /// `p50/p90/p99/max` in milliseconds, or `-` without frames.
  static String _summary(List<int> micros) {
    if (micros.isEmpty) return '-';
    final s = [...micros]..sort();
    String at(double q) =>
        (s[((s.length - 1) * q).round()] / 1000).toStringAsFixed(1);
    return '${at(.5)}/${at(.9)}/${at(.99)}/${(s.last / 1000).toStringAsFixed(1)}';
  }
}
