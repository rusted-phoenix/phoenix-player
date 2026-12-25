/// Where a video that was stopped midway goes on.
///
/// The player opens the file right there instead of at the beginning, so nothing is
/// downloaded for the opening and it doesn't flash up. The saved spot can lie outside the
/// file, though: another cut of the film is shorter. A player opened behind the end claims
/// that position and then that it played to the end, which would mark the title watched.
/// So until the duration has shown that the spot is fine, or playback is back at the
/// beginning, neither is believed ([trusts]).
library;

import '../../browse/application/library_providers.dart' show kMinResumeSecs;

/// Closer to the end than this, a video starts over.
const Duration kResumeEndMargin = Duration(seconds: 15);

/// What to do once the duration of a resumed video is known.
enum ResumeCheck {
  /// It wasn't resumed, or this was checked already.
  nothing,

  /// The saved spot is inside the video.
  resumed,

  /// It isn't: go back to the beginning.
  startOver,
}

/// The resume point of the file the player has open.
class ResumePoint {
  Duration? _unchecked;
  Duration? _startingOver;

  /// Where the file was opened while that is still to be checked, else zero.
  Duration get openedAt => _unchecked ?? Duration.zero;

  /// A file is opened to go on at [secs]. Returns where to open it, `null` = at the start.
  Duration? open(int? secs) {
    _startingOver = null;
    return _unchecked = secs != null && secs >= kMinResumeSecs ? Duration(seconds: secs) : null;
  }

  /// The player reported the [duration] of the file.
  ResumeCheck check(Duration duration) {
    final at = _unchecked;
    if (at == null || duration <= Duration.zero) return ResumeCheck.nothing;
    _unchecked = null;
    if (duration > at + kResumeEndMargin) return ResumeCheck.resumed;
    _startingOver = duration;
    return ResumeCheck.startOver;
  }

  /// Whether [position] is where the user is, not a spot outside the file.
  bool trusts(Duration position) {
    if (_startingOver case final duration?) {
      // Back at the beginning. Zero is also what the player says while it has no position.
      final back = position > Duration.zero && position < duration ~/ 2;
      if (back) _startingOver = null;
      return back;
    }
    return _unchecked == null;
  }
}
