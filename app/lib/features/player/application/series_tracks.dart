import 'package:media_kit/media_kit.dart';

import '../../../src/rust/api/store.dart' as store;
import 'subtitle_selection.dart';
import 'track_labels.dart';

/// Missing language metadata is often marked "und" in a container.
String? trackLanguage(String? language) {
  final tag = language?.trim().toLowerCase();
  if (tag == null || tag == 'und' || tag == 'off' || !RegExp(r'^[a-z]{2,3}(-[a-z0-9]{2,8})*$').hasMatch(tag)) {
    return null;
  }
  return tag;
}

String? _title(String? title) {
  final key = title?.trim().replaceAll(RegExp(r'\s+'), ' ').toLowerCase();
  return key == null || key.isEmpty ? null : key;
}

/// Count only real tracks of this kind, in the order shown in the player.
/// The id is used to identify a click in this file only.
typedef _Option<T> = ({T track, String id, store.SeriesTrackItem choice});

List<_Option<AudioTrack>> _audioOptions(List<AudioTrack> tracks) {
  final options = <_Option<AudioTrack>>[];
  for (final t in tracks) {
    if (t.id == 'auto' || t.id == 'no' || t.uri) continue;
    options.add((
      track: t,
      id: t.id,
      choice: store.SeriesTrackItem(
        language: trackLanguage(t.language),
        title: _title(t.title),
        number: options.length + 1,
      ),
    ));
  }
  return options;
}

List<_Option<SubtitleTrack>> _subtitleOptions(List<SubtitleTrack> tracks, Set<String> external) {
  final options = <_Option<SubtitleTrack>>[];
  for (final t in tracks) {
    if (t.uri || t.data || !isEmbeddedSubtitleTrack(t, external)) continue;
    options.add((
      track: t,
      id: t.id,
      choice: store.SeriesTrackItem(
        language: trackLanguage(t.language),
        title: _title(t.title),
        number: options.length + 1,
      ),
    ));
  }
  return options;
}

store.SeriesTrackItem? audioChoice(AudioTrack selected, List<AudioTrack> tracks) =>
    _audioOptions(tracks).where((o) => o.id == selected.id).firstOrNull?.choice;

store.SeriesTrackItem? subtitleChoice(SubtitleTrack selected, List<SubtitleTrack> tracks, Set<String> external) {
  if (selected.id == 'no') return const store.SeriesTrackItem(language: 'off');
  return _subtitleOptions(tracks, external).where((o) => o.id == selected.id).firstOrNull?.choice;
}

T? _match<T>(store.SeriesTrackItem saved, List<_Option<T>> options) {
  final language = saved.language;
  final title = _title(saved.title);
  T? byLanguage;
  T? byTitle;
  T? byNumber;
  for (final option in options) {
    final (:track, :choice, id: _) = option;
    final sameTitle = title != null && title == choice.title;
    if (language != null && subtitleLangMatches(choice.language, language)) {
      if (sameTitle) return track;
      if (byLanguage == null || (byLanguage is SubtitleTrack && isForcedSubtitleTrack(byLanguage))) {
        byLanguage = track;
      }
      continue;
    }
    // A known, different language is stronger evidence than a matching position.
    if (language != null && choice.language != null) continue;
    if (sameTitle) byTitle ??= track;
    if (choice.number == saved.number && (title == null || choice.title == null)) byNumber = track;
  }
  return byLanguage ?? byTitle ?? byNumber;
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
  final store.SeriesTrackItem? audio;
  final store.SeriesTrackItem? subtitles;
  bool _audioSettled = false;

  bool get subtitlesOff => subtitles?.language == 'off';

  String? preferredSubtitle(String? fallback) => subtitlesOff ? null : subtitles?.language ?? fallback;

  AudioTrack? pickAudio(List<AudioTrack> tracks) {
    final preferred = audio;
    if (_audioSettled || preferred == null) return null;
    final track = _match(preferred, _audioOptions(tracks));
    if (track != null) _audioSettled = true;
    return track;
  }

  SubtitleTrack? pickSubtitle(List<SubtitleTrack> tracks, Set<String> external, String? fallback) {
    if (subtitlesOff) return null;
    final saved = subtitles;
    if (saved != null) {
      final match = _match(saved, _subtitleOptions(tracks, external));
      if (match != null) return match;
    }
    if (fallback == null || fallback.isEmpty) return null;
    return pickEmbeddedSubtitle(tracks, external, fallback);
  }

  void selectAudio(AudioTrack track, List<AudioTrack> tracks) {
    _audioSettled = true;
    _save(audio: audioChoice(track, tracks));
  }

  void selectSubtitle(SubtitleTrack track, List<SubtitleTrack> tracks, Set<String> external) =>
      _save(subtitles: subtitleChoice(track, tracks, external));

  void selectOnlineSubtitle(String? language) {
    final tag = trackLanguage(language);
    if (tag != null) _save(subtitles: store.SeriesTrackItem(language: tag));
  }

  void _save({store.SeriesTrackItem? audio, store.SeriesTrackItem? subtitles}) {
    final series = id;
    if (series == null || (audio == null && subtitles == null)) return;
    try {
      store.rememberTracks(id: series, audio: audio, subtitles: subtitles);
    } catch (_) {
      // A read-only store must not prevent switching tracks during playback.
    }
  }
}
