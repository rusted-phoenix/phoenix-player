import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:media_kit/media_kit.dart';
import 'package:phoenix/app/app.dart';
import 'package:phoenix/features/player/application/player_timing.dart';
import 'package:phoenix/features/player/application/series_tracks.dart';
import 'package:phoenix/features/player/presentation/player_screen.dart';
import 'package:phoenix/l10n/l10n.dart';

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
    final series = SeriesTracks(null, audio: 'ger');
    expect(series.pickAudio([AudioTrack.auto(), en]), isNull);
    expect(series.pickAudio([en, de]), de);
    expect(series.pickAudio([de, en]), isNull);
    final manual = SeriesTracks(null, audio: 'de')..selectAudio(en);
    expect(manual.pickAudio([de, en]), isNull);
  });

  test('explicit Off overrides global defaults and films never look up series choices', () {
    expect(SeriesTracks(null, subtitles: 'off').preferredSubtitle('it'), isNull);
    expect(SeriesTracks(null, subtitles: 'de').preferredSubtitle('it'), 'de');
    expect(SeriesTracks.load('tt42', null, null).preferredSubtitle('it'), 'it');
    expect(SeriesTracks.load(null, 1, 1).id, isNull);
    expect(trackLanguage(' und '), isNull);
    expect(trackLanguage(' DEU '), 'deu');
    expect(trackLanguage('personal.srt'), isNull);
  });

  test('launch request needs both episode coordinates', () {
    const args = ['--play', 'fixture.torrent', '--imdb', 'tt42', '--season', '1'];
    expect(parseLaunchPlayRequest(args)!.season, isNull);
    final request = parseLaunchPlayRequest([...args, '--episode', '2'])!;
    expect((request.imdbId, request.season, request.episode), ('tt42', 1, 2));
  });

  testWidgets('narrow audio slider and reset in every locale', (tester) async {
    final changes = <num>[];
    for (final locale in AppLocalizations.supportedLocales) {
      await tester.pumpWidget(MaterialApp(
        locale: locale,
        supportedLocales: AppLocalizations.supportedLocales,
        localizationsDelegates: phoenixLocalizationsDelegates,
        home: Scaffold(body: SizedBox(width: 224, child: PanelAudioDelay(milliseconds: -2000, onChange: changes.add))),
      ));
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
