/// Where a video that was stopped midway goes on.
///
/// The player opens the file right there instead of at the beginning, so nothing is
/// downloaded for the opening and it doesn't flash up. The saved spot can lie outside the
/// file, though: another cut of the film is shorter. A player opened behind the end claims
/// that position and then that it played to the end, which would mark the title watched.
/// So until the duration has shown that the spot is fine, or the file is open again at its
/// beginning, neither is believed ([ResumePoint.trusted]).
library;

import 'package:media_kit/media_kit.dart';

import '../../browse/application/library_providers.dart' show kMinResumeSecs;

/// Closer to the end than this, a video starts over.
const Duration kResumeEndMargin = Duration(seconds: 15);

/// What to do once the duration of a resumed video is known.
enum ResumeCheck {
  /// It wasn't resumed, or this was checked already.
  nothing,

  /// The saved spot is inside the video.
  resumed,

  /// It isn't: go back to the beginning ([openAtStart]).
  startOver,
}

/// The resume point of the file the player has open.
class ResumePoint {
  Duration? _unchecked;
  bool _startingOver = false;

  /// Where the file was opened while that is still to be checked, else zero.
  Duration get openedAt => _unchecked ?? Duration.zero;

  /// The file is being opened again at its beginning.
  bool get startingOver => _startingOver;

  /// Whether the player's position is where the user is, not a spot outside the file.
  bool get trusted => _unchecked == null && !_startingOver;

  /// A file is opened to go on at [secs]. Returns where to open it, `null` = at the start.
  Duration? open(int? secs) {
    _startingOver = false;
    return _unchecked = secs != null && secs >= kMinResumeSecs ? Duration(seconds: secs) : null;
  }

  /// The player reported the [duration] of the file.
  ResumeCheck check(Duration duration) {
    final at = _unchecked;
    if (at == null || duration <= Duration.zero) return ResumeCheck.nothing;
    _unchecked = null;
    if (duration > at + kResumeEndMargin) return ResumeCheck.resumed;
    _startingOver = true;
    return ResumeCheck.startOver;
  }

  /// Starts over by letting [reopen] open the file at its beginning.
  Future<void> startOver(Future<void> Function() reopen) async {
    try {
      await reopen();
    } finally {
      _startingOver = false;
    }
  }
}

/// Opens the file at [url] at [start], where a [ResumePoint] said.
///
/// mpv pauses at the end of a file. Not before the spot is checked, though: whether the
/// viewer paused meanwhile couldn't be told from that. Call [pauseAtEnd] afterwards.
Future<void> openToResume(Player player, String url, Duration? start) async {
  await pauseAtEnd(player, start == null);
  await player.open(Media(url, start: start));
}

/// Whether [player] pauses at the end of a file.
Future<void> pauseAtEnd(Player player, bool pause) async {
  final mpv = player.platform;
  if (mpv is NativePlayer) await mpv.setProperty('keep-open-pause', pause ? 'yes' : 'no');
}

/// Opens the file at [url], which [openToResume] opened behind its end, at the beginning.
///
/// Seeking there isn't enough: at the end media_kit forgets the audio and subtitle tracks.
Future<void> openAtStart(Player player, String url) async {
  final mpv = player.platform;
  // media_kit calls a player at the end paused.
  final paused = mpv is NativePlayer ? await mpv.getProperty('pause') == 'yes' : !player.state.playing;
  await pauseAtEnd(player, true);
  await player.open(Media(url), play: !paused);
}
