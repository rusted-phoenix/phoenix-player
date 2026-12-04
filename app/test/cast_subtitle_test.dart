import 'package:flutter_test/flutter_test.dart';
import 'package:media_kit/media_kit.dart' show SubtitleTrack;
import 'package:phoenix/features/player/application/subtitle_selection.dart';

void main() {
  final english = SubtitleTrack('1', 'English', 'eng');
  final loaded = SubtitleTrack('2', 'sintel.en.srt', 'en');
  final tracks = [english, loaded];

  ({String? path, String? language, SubtitleTrack? embedded}) pick(
    SubtitleTrack current, {
    String? selected,
    String? path = '/subs/sintel.en.srt',
  }) =>
      castSubtitleSource(
        current: current,
        allSubtitleTracks: tracks,
        externalSubIds: {'2'},
        selectedSubId: selected,
        externalPath: path,
        externalLanguage: 'en',
      );

  test('the TV gets the subtitle file the player shows', () {
    final byPath = pick(SubtitleTrack.uri('/subs/sintel.en.srt', language: 'en'));
    expect(byPath.path, '/subs/sintel.en.srt');
    expect(byPath.language, 'en');
    // Once mpv renumbers the loaded file it is an external track id.
    expect(pick(loaded).path, '/subs/sintel.en.srt');
    expect(pick(SubtitleTrack.auto(), selected: '2').path, '/subs/sintel.en.srt');
  });

  test('an embedded track is named so the caller can send an online one in its language', () {
    final r = pick(english);
    expect(r.path, isNull);
    expect(r.embedded, english);
    expect(r.language, 'eng');
    expect(pick(SubtitleTrack.auto(), selected: '1').embedded, english);
  });

  test('subtitles off, or nothing chosen yet, sends none', () {
    for (final r in [
      pick(SubtitleTrack.no()),
      pick(SubtitleTrack.auto()),
      pick(SubtitleTrack.auto(), selected: 'no'),
      pick(loaded, path: null),
    ]) {
      expect(r.path, isNull);
      expect(r.embedded, isNull);
    }
  });
}
