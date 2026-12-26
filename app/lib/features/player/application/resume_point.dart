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
import 'track_labels.dart' show MpvTrackFacts;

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

/// What it means that the player came to an end.
enum VideoEnd {
  /// The video was played to its end.
  playedOut,

  /// Its stream broke off: open the file again where it stopped, to wait there.
  brokeOff,

  /// It broke off again at once at the same spot: open it again, but paused.
  stuck,
}

/// Tells the end of a video from a stream that broke off.
///
/// mpv reports the same for both. A stream breaks off when nobody has had the rest of the
/// torrent for minutes; that must not count as watched, nor lose the place. One per file.
class VideoEndCheck {
  static const _atOnce = Duration(minutes: 1);

  int? _brokeAt;
  DateTime? _brokeWhen;

  /// The player came to an end at [positionSecs]. A [complete] file is all on the disk; it
  /// ends where it ends, even if it claimed to be longer.
  VideoEnd check({required int positionSecs, required int durationSecs, required bool complete, DateTime? now}) {
    if (complete || durationSecs <= 0 || positionSecs * 100 >= durationSecs * 90) return VideoEnd.playedOut;
    final time = now ?? DateTime.now();
    final before = _brokeAt, when = _brokeWhen;
    _brokeAt = positionSecs;
    _brokeWhen = time;
    final again = before != null && (positionSecs - before).abs() <= 2 && time.difference(when!) < _atOnce;
    return again ? VideoEnd.stuck : VideoEnd.brokeOff;
  }
}

/// Notices that the player gave up on a file before it was open: nobody had its beginning
/// for minutes. Fed once a second while the player has no video.
class GaveUpCheck {
  /// Not again every second when what is there is no use to the player.
  static const _seconds = 5;

  int? _had;
  int _waited = 0;

  /// Whether to open the file again: the player is [idle], and more than back then is
  /// [downloaded].
  bool openAgain({required bool idle, required int downloaded}) {
    if (!idle) {
      _had = null;
      return false;
    }
    if (_had == null) _waited = 0;
    final had = _had ??= downloaded;
    if (++_waited < _seconds || downloaded <= had) return false;
    _had = null;
    return true;
  }
}

/// Opens the file at [url] at [start], where a [ResumePoint] said.
///
/// mpv pauses at the end of a file. Not before the spot is checked, though: whether the
/// viewer paused meanwhile couldn't be told from that. Call [pauseAtEnd] afterwards.
Future<void> openToResume(Player player, String url, Duration? start, {bool play = true}) async {
  await pauseAtEnd(player, start == null);
  await player.open(Media(url, start: start), play: play);
}

/// Selects the tracks that were selected [before] the same file was opened again. mpv goes
/// back to its own choice, for the audio too, once a subtitle file had been loaded.
Future<void> reselectTracks(Player player, MpvTrackFacts before, {String? title, String? language}) async {
  final audio = before.selectedAudioId, subtitle = before.selectedSubId;
  final file = before.externalSubFiles[subtitle];
  if (audio != null) await player.setAudioTrack(AudioTrack(audio, null, null));
  await player.setSubtitleTrack(switch (subtitle) {
    null => SubtitleTrack.no(),
    _ when file != null => SubtitleTrack.uri(file, title: title, language: language),
    _ => SubtitleTrack(subtitle, null, null),
  });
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
