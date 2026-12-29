// The player's cards and its Audio & subtitles panel in every language, on small phones and with
// large text: nothing may be cut off or leave the screen.

import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/player/application/backup_source.dart';
import 'package:phoenix/features/player/application/dialogue_boost.dart';
import 'package:phoenix/features/player/application/stall_monitor.dart';
import 'package:phoenix/features/player/application/subtitle_sync.dart';
import 'package:phoenix/features/player/presentation/player_screen.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/text_check.dart';
import 'support/title_app.dart' show loadRealFont;

const _source = SourceItem(
  magnet: 'magnet:?xt=urn:btih:1111111111111111111111111111111111111111',
  quality: '2160p',
  height: 2160,
  seeds: 1234,
  peers: 12,
  sizeBytes: 24 * 1024 * 1024 * 1024,
  title: 'Sintel 2160p',
  provider: 'Example',
);

StallCard _stall({
  StallReason reason = StallReason.noPeers,
  bool failed = false,
  bool noSpace = false,
  SourceItem? fallback = _source,
  BackupState backup = BackupState.idle,
  bool switching = false,
}) => StallCard(
  reason: reason,
  opening: false,
  failed: failed,
  noSpace: noSpace,
  noDataSecs: 45,
  fallback: fallback,
  backup: backup,
  switching: switching,
  onSwitch: (_) {},
  onDismiss: () {},
);

CastSessionItem _cast(String kind) => CastSessionItem(
  device: CastDeviceItem(id: '1', name: 'Living Room TV', kind: kind, address: '192.0.2.1', model: 'TV'),
  mediaUrl: 'http://127.0.0.1/1',
  title: 'Sintel',
  converting: true,
  playing: true,
  positionSecs: 2723,
  durationSecs: 9000,
);

void main() {
  setUpAll(loadRealFont);

  final things = <String, Widget Function()>{
    'no peers': _stall,
    'no data': () => _stall(reason: StallReason.noData, backup: BackupState.warming),
    'no other source': () => _stall(fallback: null),
    'no space': () => _stall(noSpace: true, fallback: null),
    'could not open': () => _stall(failed: true, backup: BackupState.ready),
    'switching': () => _stall(backup: BackupState.warming, switching: true),
    'up next': () => UpNextCard(title: 'Sintel', downloadedPct: .4, onPlayNow: () {}, onDismiss: () {}),
    'panel': () => SizedBox(
      width: 288,
      child: Material(
        color: Colors.black,
        child: ListView(
          children: [
            PanelTabs(selected: 0, onSelect: (_) {}, onClose: () {}),
            PanelDialogueBoost(level: DialogueBoost.values.first, onChange: null),
            PanelAudioDelay(milliseconds: -1500, onChange: (_) {}),
            SyncAndStyleTab(
              delaySecs: -1.5,
              scale: 1,
              autoSync: SubtitleAutoSync(onSync: () {}, onUndo: () {}),
              onChangeDelay: (_) {},
              onChangeScale: (_) {},
            ),
          ],
        ),
      ),
    ),
    for (final kind in ['chromecast', 'external'])
      'cast to $kind': () => CastRemoteOverlay(
        topClearance: 66,
        session: _cast(kind),
        progressListenable: ValueNotifier(
          const StreamProgress(
            state: 'live',
            downloaded: 100,
            size: 1000,
            downloadBps: 4980000,
            uploadBps: 0,
            peersLive: 25,
            peersSeen: 90,
          ),
        ),
        onOpenSubtitles: () {},
        onTogglePlayPause: () {},
        onSeekRelative: (_) {},
        onDisconnect: () {},
      ),
  };

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('$locale: every text of the player can be read whole on a phone', (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
      addTearDown(tester.view.reset);
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      tester.view.devicePixelRatio = 1;
      tester.platformDispatcher.localesTestValue = [locale];
      final problems = <String>[];
      for (final MapEntry(key: name, value: thing) in things.entries) {
        final widget = thing();
        await tester.pumpWidget(
          MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: Scaffold(
              body: Stack(
                children: [
                  if (widget is StallCard || widget is UpNextCard)
                    PlayerCorner(right: widget is UpNextCard, bottom: 28, child: widget)
                  else
                    Positioned.fill(child: Center(child: widget)),
                ],
              ),
            ),
          ),
        );
        problems.addAll(await textProblemsOnPhones(tester, name, height: 1400));
      }
      await tester.pumpWidget(const SizedBox());
      debugDefaultTargetPlatformOverride = null;
      expect(problems.join('\n'), isEmpty);
    });
  }
}
