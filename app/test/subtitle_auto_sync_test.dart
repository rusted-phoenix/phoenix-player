import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:media_kit/media_kit.dart' show SubtitleTrack;
import 'package:phoenix/features/player/application/subtitle_selection.dart';
import 'package:phoenix/features/player/application/subtitle_sync.dart';
import 'package:phoenix/features/player/application/track_labels.dart';
import 'package:phoenix/features/player/presentation/player_screen.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/subtitles.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_player_chrome.dart';

SubtitleSyncResult result(SubtitleSyncStatus status, {double delay = 0, double speed = 1}) =>
    SubtitleSyncResult(status: status, delaySecs: delay, speed: speed);

void main() {
  test('the delay keeps TV quarter steps: lowering it no longer sticks at +0.5 s', () {
    // Snapped to half seconds, 0.5 - 0.25 rounded back up to 0.5.
    expect(snapSubDelay(0.25), 0.25);
    expect(snapSubDelay(tvStepSubtitleDelay(0.5, -1)), 0.25);
    expect(snapSubDelay(-0.75), -0.75);
    expect(snapSubDelay(3.2749), 3.27);
    expect(snapSubDelay(0.1 + 0.2), 0.3);
  });

  test('delays show one decimal, or two when they need them', () {
    expect(formatSubDelay(0), '0.0');
    expect(formatSubDelay(1.5), '+1.5');
    expect(formatSubDelay(-0.25), '-0.25');
    expect(formatSubDelay(3.27), '+3.27');
  });

  test('only a better timing changes it; the message says what happened', () {
    final l = lookupAppLocalizations(const Locale('en'));
    const now = (delay: 1.0, speed: 1.0);
    final better = result(SubtitleSyncStatus.improved, delay: -2.344, speed: 25 / 23.976);
    expect(timingAfterSync(now, better), (delay: -2.34, speed: 25 / 23.976));
    expect(subtitleSyncMessage(l, better), l.osdSubtitlesSyncedRate('-2.34'));
    expect(subtitleSyncMessage(l, result(SubtitleSyncStatus.improved, delay: 4)), l.osdSubtitlesSynced('+4.0'));
    for (final status in SubtitleSyncStatus.values.where((s) => s != SubtitleSyncStatus.improved)) {
      final r = result(status, delay: 9);
      expect(timingAfterSync(now, r), now, reason: '$status');
      if (status == SubtitleSyncStatus.cancelled) {
        expect(subtitleSyncMessage(l, r), isNull, reason: 'a stopped sync says nothing');
      } else {
        expect(subtitleSyncMessage(l, r), isNotEmpty, reason: '$status');
      }
    }
    expect(subtitleSyncMessage(l, result(SubtitleSyncStatus.needsDownload)), l.osdSubtitleSyncNeedsDownload);
    expect(mpvSubSpeed(25 / 23.976), '1.042709');
  });

  test('sync reads the subtitle file on this device, never an embedded track or a web address', () {
    const facts = MpvTrackFacts(
      externalSubIds: {'3', '4'},
      externalSubFiles: {'3': r'C:\Subs\Sintel.en.srt', '4': 'https://subs.example.test/a.srt'},
      selectedSubId: '3',
    );
    final embedded = SubtitleTrack('2', 'English', 'en');
    expect(activeSubtitleFile(embedded, facts), r'C:\Subs\Sintel.en.srt');
    expect(activeSubtitleFile(embedded, const MpvTrackFacts(selectedSubId: '2')), isNull);
    expect(
      activeSubtitleFile(
        embedded,
        const MpvTrackFacts(selectedSubId: '4', externalSubFiles: {'4': 'https://subs.example.test/a.srt'}),
      ),
      isNull,
    );
    // Just loaded by path: media_kit still names the track by it.
    expect(
      activeSubtitleFile(SubtitleTrack.uri('/data/subs/Sintel.srt'), const MpvTrackFacts()),
      '/data/subs/Sintel.srt',
    );
    expect(
      activeSubtitleFile(SubtitleTrack.uri('file:///data/subs/Big%20Buck.srt'), const MpvTrackFacts()),
      Uri.file('/data/subs/Big Buck.srt').toFilePath(),
      reason: 'a path in this system form',
    );
    expect(activeSubtitleFile(SubtitleTrack.no(), const MpvTrackFacts()), isNull);
  });

  Future<void> pumpTab(WidgetTester tester, SubtitleAutoSync autoSync) => tester.pumpWidget(
    MaterialApp(
      localizationsDelegates: phoenixLocalizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      theme: phoenixTheme(),
      home: Scaffold(
        body: SizedBox(
          width: 356,
          height: 600,
          child: SyncAndStyleTab(
            delaySecs: 3.27,
            scale: 1,
            onChangeDelay: (_) {},
            onChangeScale: (_) {},
            autoSync: autoSync,
          ),
        ),
      ),
    ),
  );

  testWidgets('the Sync tab offers automatic sync, shows it working, then Undo', (tester) async {
    final l = lookupAppLocalizations(const Locale('en'));
    var synced = 0;
    var undone = 0;
    await pumpTab(tester, SubtitleAutoSync(onSync: () => synced++));
    expect(find.text('+3.27s'), findsOneWidget);
    expect(find.text(l.subtitleAutoSyncUndo), findsNothing);
    await tester.tap(find.text(l.subtitleAutoSync));
    expect(synced, 1);

    await pumpTab(tester, const SubtitleAutoSync(busy: true));
    await tester.tap(find.text(l.subtitleAutoSyncBusy));
    expect(synced, 1, reason: 'no second sync while one runs');

    await pumpTab(tester, SubtitleAutoSync(onSync: () => synced++, onUndo: () => undone++));
    await tester.tap(find.text(l.subtitleAutoSyncUndo));
    expect(undone, 1);

    // An embedded subtitle: no button, but Undo of an earlier sync stays.
    await pumpTab(tester, SubtitleAutoSync(onUndo: () => undone++));
    expect(find.text(l.subtitleAutoSync), findsNothing);
    expect(find.text(l.subtitleAutoSyncUndo), findsOneWidget);
    await pumpTab(tester, SubtitleAutoSync.unavailable);
    expect(find.text(l.subtitleAutoSync), findsNothing);
    expect(find.text(l.subtitleAutoSyncHint), findsNothing);
  });
}
