import 'package:flutter_test/flutter_test.dart';
import 'package:media_kit/media_kit.dart' show SubtitleTrack;
import 'package:phoenix/features/player/application/subtitle_selection.dart';
import 'package:phoenix/features/player/application/track_labels.dart';

void main() {
  // mpv's view: 1 is muxed into the video, 2 an OpenSubtitles download, 3 a file
  // the user dropped, 4 a sidecar file mpv found next to the video (no title).
  final embedded = SubtitleTrack('1', 'English', 'eng');
  final online = SubtitleTrack('2', 'Sintel.2010.720p', 'en');
  final dropped = SubtitleTrack('3', 'sintel.de.srt', null);
  final sidecar = SubtitleTrack('4', null, 'fr');
  const onlinePath = r'C:\Users\x\AppData\Local\phoenix\subtitles\123_en_00ff.srt';
  const droppedPath = r'D:\Movies\Sintel\sintel.de.srt';
  const sidecarPath = r'D:\Movies\Sintel\Sintel.fr.srt';
  const facts = MpvTrackFacts(
    externalSubIds: {'2', '3', '4'},
    externalSubFiles: {'2': onlinePath, '3': droppedPath, '4': sidecarPath},
    selectedSubId: '3',
  );
  final tracks = [embedded, online, dropped, sidecar];
  final onlineKeys = {subtitlePathKey(onlinePath)};

  test('files from this computer get their own list; embedded and downloaded ones do not', () {
    final locals = localSubtitleTracks(tracks, facts, onlineKeys);
    expect(locals.map((l) => l.track.id), ['3', '4']);
    expect(locals.map((l) => l.label), ['sintel.de.srt', 'Sintel.fr.srt']);
    expect(locals.first.path, droppedPath);
  });

  test('a file loaded twice is listed once', () {
    final again = SubtitleTrack('5', 'sintel.de.srt', null);
    const twice = MpvTrackFacts(
      externalSubIds: {'3', '5'},
      externalSubFiles: {'3': droppedPath, '5': 'd:/movies/sintel/SINTEL.DE.SRT'},
    );
    expect(localSubtitleTracks([dropped, again], twice, const {}).map((l) => l.track.id), ['3']);
  });

  test('the local file on screen is found by its file, whichever track shows it', () {
    final locals = localSubtitleTracks(tracks, facts, onlineKeys);
    final active = activeSubtitleFileKey(SubtitleTrack('3', null, null), facts);
    expect(isActiveLocalSubtitle(locals[0], active, '3'), isTrue);
    expect(isActiveLocalSubtitle(locals[1], active, '3'), isFalse);
    // Just loaded by path, before mpv's track list caught up.
    const fresh = MpvTrackFacts(externalSubIds: {'3'}, externalSubFiles: {'3': droppedPath});
    final byPath = activeSubtitleFileKey(SubtitleTrack.uri(droppedPath), fresh);
    expect(isActiveLocalSubtitle(locals[0], byPath, droppedPath), isTrue);
    // Embedded or off: no local file is ticked.
    const onEmbedded = MpvTrackFacts(externalSubIds: {'3'}, externalSubFiles: {'3': droppedPath}, selectedSubId: '1');
    expect(activeSubtitleFileKey(embedded, onEmbedded), isNull);
    expect(activeSubtitleFileKey(SubtitleTrack.no(), const MpvTrackFacts()), isNull);
  });

  test('loading a file again reuses the track mpv already has', () {
    expect(loadedSubtitleTrackId(facts, 'd:/MOVIES/Sintel/sintel.de.srt'), '3');
    expect(loadedSubtitleTrackId(facts, 'file:///D:/Movies/Sintel/sintel.de.srt'), '3');
    expect(loadedSubtitleTrackId(facts, r'D:\Movies\Other\sintel.de.srt'), isNull);
  });

  test('a TV gets the local file the player shows, not the last downloaded one', () {
    final r = castSubtitleSource(
      current: SubtitleTrack('4', null, 'fr'),
      allSubtitleTracks: tracks,
      externalSubIds: facts.externalSubIds,
      externalSubFiles: facts.externalSubFiles,
      externalPath: onlinePath,
      externalLanguage: 'en',
    );
    expect(r.path, sidecarPath);
    expect(r.language, 'fr');
  });

  test('only the latest subtitle pick takes effect', () {
    final gate = SubtitlePickGate();
    final slowDownload = gate.begin(); // the user picks an online subtitle
    final next = gate.begin(); // ...then another one before it finished
    expect(gate.isLatest(slowDownload), isFalse, reason: 'the first download must not replace the second pick');
    expect(gate.isLatest(next), isTrue);
    // The automatic pick yields to any pick the user makes meanwhile.
    final auto = gate.current;
    gate.begin();
    expect(gate.isLatest(auto), isFalse);
  });
}
