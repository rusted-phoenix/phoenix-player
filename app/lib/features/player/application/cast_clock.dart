/// Where a TV cast (DLNA / Chromecast) has got to.
///
/// Those devices don't report their position back to the app, so it is
/// estimated: where casting started, plus the seconds it has been playing,
/// plus the user's seeks. Buffering on the TV makes it run slightly ahead.
library;

/// Estimated playback position on a cast device, fed once a second.
class CastClock {
  double _secs = 0;

  /// Estimated position in seconds.
  double get positionSecs => _secs;

  /// Playback (re)starts at [secs]: casting began, or a seek landed.
  void start(double secs) => _secs = secs < 0 ? 0 : secs;

  /// One second passed; it counts only while the device plays.
  void tick({required bool playing}) {
    if (playing) _secs += 1;
  }

  /// Where a relative seek by [deltaSecs] lands (not before 0, at most a day).
  double seekTarget(double deltaSecs) => (_secs + deltaSecs).clamp(0.0, 86400.0);
}
