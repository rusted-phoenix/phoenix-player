import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:media_kit/media_kit.dart';
import 'package:phoenix/app/app.dart';
import 'package:phoenix/features/player/application/player_timing.dart';
import 'package:phoenix/features/player/application/series_tracks.dart';
import 'package:phoenix/features/player/presentation/player_screen.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/store.dart' show SeriesTrackItem;

void main() {
  test('audio timing snaps symmetrically and stays within two seconds', () {
    expect([-5010, -74, -24, 0, 27, 87, 3500].map(snapAudioDelay), [-2000, -50, 0, 0, 50, 100, 2000]);
    expect([-50, 0, 50].map(signedDelay), ['-50', '0', '+50']);
  });

  test('finish time follows seeks, fractional speed and midnight', () {
    final now = DateTime(2026, 12, 16, 23, 45);
    const duration = Duration(minutes: 90);
    expect(playbackEndsAt(now, Duration.zero, Duration.zero, 1), isNull);
    expect(playbackEndsAt(now, const Duration(minutes: 60), duration, 1.5), DateTime(2026, 12, 17, 0, 5));
    expect(playbackEndsAt(now, const Duration(minutes: 85), duration, .5), now.add(const Duration(minutes: 10)));
    expect(playbackEndsAt(now, const Duration(minutes: 91), duration, 1), now);
  });

  test('reordered and late audio matches once, manual picks win', () {
    const en = AudioTrack('1', null, 'eng');
    const de = AudioTrack('2', null, 'deu');
    final series = SeriesTracks(null, audio: const SeriesTrackItem(language: 'ger'));
    expect(series.pickAudio([AudioTrack.auto(), en]), isNull);
    expect(series.pickAudio([en, de]), de);
    expect(series.pickAudio([de, en]), isNull);
    final manual = SeriesTracks(null, audio: const SeriesTrackItem(language: 'de'))..selectAudio(en, [en, de]);
    expect(manual.pickAudio([de, en]), isNull);
  });

  test('explicit Off overrides global defaults and films never look up series choices', () {
    expect(SeriesTracks(null, subtitles: const SeriesTrackItem(language: 'off')).preferredSubtitle('it'), isNull);
    expect(SeriesTracks(null, subtitles: const SeriesTrackItem(language: 'de')).preferredSubtitle('it'), 'de');
    expect(SeriesTracks.load('tt42', null, null).preferredSubtitle('it'), 'it');
    expect(SeriesTracks.load(null, 1, 1).id, isNull);
    expect(trackLanguage(' und '), isNull);
    expect(trackLanguage(' DEU '), 'deu');
    expect(trackLanguage('personal.srt'), isNull);
  });

  test('untagged choices follow position, ignoring special IDs, external files and changed mpv IDs', () {
    const a1 = AudioTrack('4', null, null);
    const a2 = AudioTrack('8', '  ', 'und');
    const s1 = SubtitleTrack('7', null, 'und');
    const local = SubtitleTrack('9', 'local.srt', null);
    const s2 = SubtitleTrack('11', null, null);
    final audio = audioChoice(a2, [AudioTrack.auto(), AudioTrack.no(), a1, a2]);
    final subs = [SubtitleTrack.auto(), SubtitleTrack.no(), local, s1, s2];
    final subtitles = subtitleChoice(s2, subs, {'9'});
    expect(audio, const SeriesTrackItem(number: 2));
    expect(subtitles, const SeriesTrackItem(number: 2));
    expect(subtitleChoice(local, subs, {'9'}), isNull);
    final series = SeriesTracks(null, audio: audio, subtitles: subtitles);
    expect(series.pickAudio([a1]), isNull);
    expect(series.pickSubtitle([local, s1], {'9'}, null), isNull);
    const otherAudio = AudioTrack('19', null, null);
    const otherSub = SubtitleTrack('22', null, null);
    expect(series.pickAudio([a1, otherAudio]), otherAudio);
    expect(series.pickSubtitle([s1, local, otherSub], {'9'}, null), otherSub);
  });

  test('title beats position and language beats title for both kinds', () {
    const a = AudioTrack('4', '  Director   MIX ', null);
    const s = SubtitleTrack('7', 'Director mix', null);
    const en = AudioTrack('8', 'Original', 'eng');
    const enSub = SubtitleTrack('9', 'Full', 'eng');
    const titled = SeriesTrackItem(title: 'director mix', number: 2);
    final byTitle = SeriesTracks(null, audio: titled, subtitles: titled);
    expect(byTitle.pickAudio([a, en]), a);
    expect(byTitle.pickSubtitle([s, enSub], {}, 'en'), s);
    const tagged = SeriesTrackItem(language: 'en', title: 'director mix', number: 1);
    final byLanguage = SeriesTracks(null, audio: tagged, subtitles: tagged);
    expect(byLanguage.pickAudio([a, en]), en);
    expect(byLanguage.pickSubtitle([s, enSub], {}, 'en'), enSub);
  });

  test('explicit Off and conflicting languages cannot be overridden by track number', () {
    const saved = SeriesTrackItem(language: 'de', number: 1);
    final series = SeriesTracks(null, audio: saved, subtitles: saved);
    expect(series.pickAudio([const AudioTrack('1', null, 'eng')]), isNull);
    const eng = SubtitleTrack('1', null, 'eng');
    expect(series.pickSubtitle([eng], {}, 'de'), isNull);
    final off = SeriesTracks(null, subtitles: subtitleChoice(SubtitleTrack.no(), [eng], {}));
    expect(off.pickSubtitle([eng], {}, 'en'), isNull);
  });

  test('launch request needs both episode coordinates', () {
    const args = ['--play', 'fixture.torrent', '--imdb', 'tt42', '--season', '1'];
    expect(parseLaunchPlayRequest(args)!.season, isNull);
    expect(parseLaunchPlayRequest(args)!.mediaSnapshot!.isMovie, isTrue);
    expect(parseLaunchPlayRequest(args.take(2).toList())!.mediaSnapshot, isNull);
    final request = parseLaunchPlayRequest([...args, '--episode', '2'])!;
    expect((request.imdbId, request.season, request.episode), ('tt42', 1, 2));
    expect(request.mediaSnapshot!.imdbId, 'tt42');
    expect(request.mediaSnapshot!.isMovie, isFalse);
  });

  testWidgets('narrow audio slider and reset in every locale', (tester) async {
    final changes = <num>[];
    for (final locale in AppLocalizations.supportedLocales) {
      await tester.pumpWidget(
        MaterialApp(
          locale: locale,
          supportedLocales: AppLocalizations.supportedLocales,
          localizationsDelegates: phoenixLocalizationsDelegates,
          home: Scaffold(
            body: SizedBox(width: 224, child: PanelAudioDelay(milliseconds: -2000, onChange: changes.add)),
          ),
        ),
      );
      await tester.pumpAndSettle();
      changes.clear();
      await tester.tapAt(tester.getCenter(find.byType(Slider)) + const Offset(45, 0));
      await tester.pumpAndSettle();
      expect(changes.last, greaterThan(0));
      await tester.tap(find.byIcon(Icons.refresh_rounded));
      expect(changes.last, 0);
      expect(tester.takeException(), isNull);
    }
  });
}
