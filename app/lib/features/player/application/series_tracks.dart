import 'package:media_kit/media_kit.dart';

import '../../../src/rust/api/store.dart' as store;
import 'track_labels.dart';

/// Only persist language tags. Titles may contain filenames or personal text.
String? trackLanguage(String? language) {
  final tag = language?.trim().toLowerCase();
  if (tag == null || tag == 'und' || tag == 'off' || !RegExp(r'^[a-z]{2,3}(-[a-z0-9]{2,8})*$').hasMatch(tag)) {
    return null;
  }
  return tag;
}

/// A new instance for each file. Never reuse numeric track IDs across episodes.
class SeriesTracks {
  SeriesTracks(this.id, {this.audio, this.subtitles});

  factory SeriesTracks.load(String? id, int? season, int? episode) {
    if (id == null || id.isEmpty || season == null || episode == null) return SeriesTracks(null);
    try {
      final (audio, subtitles) = store.seriesTracks(id: id);
      return SeriesTracks(id, audio: audio, subtitles: subtitles);
    } catch (_) {
      return SeriesTracks(id);
    }
  }

  final String? id;
  final String? audio;
  final String? subtitles;
  bool _audioSettled = false;

  bool get subtitlesOff => subtitles == 'off';

  String? preferredSubtitle(String? fallback) => subtitlesOff ? null : subtitles ?? fallback;

  AudioTrack? pickAudio(List<AudioTrack> tracks) {
    final preferred = audio;
    if (_audioSettled || preferred == null) return null;
    for (final track in tracks) {
      if (track.id != 'auto' && track.id != 'no' && subtitleLangMatches(track.language, preferred)) {
        _audioSettled = true;
        return track;
      }
    }
    return null;
  }

  void selectAudio(AudioTrack track) {
    _audioSettled = true;
    _save(audio: trackLanguage(track.language));
  }

  void selectSubtitle(String? language, {bool off = false}) =>
      _save(subtitles: off ? 'off' : trackLanguage(language));

  void _save({String? audio, String? subtitles}) {
    final series = id;
    if (series == null || (audio == null && subtitles == null)) return;
    try {
      store.rememberTracks(id: series, audio: audio, subtitles: subtitles);
    } catch (_) {
      // A read-only store must not prevent switching tracks during playback.
    }
  }
}
