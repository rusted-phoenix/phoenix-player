/// Where a TV cast (DLNA / Chromecast) has got to.
///
/// The TV is asked for its position every two seconds (and some DLNA TVs
/// never answer), while the player ticks every second. So the clock takes each
/// new report as the truth and counts the seconds in between itself; with no
/// reports at all it is an estimate: where casting started, plus the seconds it
/// has been playing, plus the user's seeks.
library;

/// Playback position on a cast device, fed once a second.
class CastClock {
  double _secs = 0;
  int? _lastReport;

  /// Position in seconds.
  double get positionSecs => _secs;

  /// Playback (re)starts at [secs]: casting began, or a seek landed.
  void start(double secs) {
    _lastReport = null;
    _secs = secs < 0 ? 0 : secs;
  }

  /// One second passed; it counts only while the device plays.
  void tick({required bool playing}) {
    if (playing) _secs += 1;
  }

  /// One second passed and the device last reported [reportedSecs] (`null`:
  /// it doesn't report). A new report replaces the count; a repeated one is
  /// only interpolated across two normal poll intervals.
  void sync(int? reportedSecs, {required bool playing}) {
    if (reportedSecs != null && reportedSecs != _lastReport) {
      start(reportedSecs.toDouble());
      _lastReport = reportedSecs;
    } else if (reportedSecs == null || _secs < reportedSecs + 4) {
      tick(playing: playing);
    }
  }

  /// Where a relative seek by [deltaSecs] lands (not before 0, at most a day).
  double seekTarget(double deltaSecs) => (_secs + deltaSecs).clamp(0.0, 86400.0);
}
