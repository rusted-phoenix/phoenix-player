import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/player/presentation/player_screen.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/title_app.dart' show loadRealFont;

void main() {
  setUpAll(loadRealFont);

  const session = CastSessionItem(
    device: CastDeviceItem(
      id: 'chromecast:tv',
      name: 'Living Room TV',
      kind: 'chromecast',
      address: '192.168.1.50:8009',
    ),
    mediaUrl: 'http://192.168.1.7:8000/film.mp4',
    title: 'Sintel',
    playing: true,
    positionSecs: 600,
    durationSecs: 888,
    converting: false,
  );
  final progress = ValueNotifier<StreamProgress?>(
    const StreamProgress(
      state: 'live',
      downloaded: 0,
      size: 1000,
      downloadBps: 498000,
      uploadBps: 0,
      peersLive: 5,
      peersSeen: 9,
    ),
  );

  for (final (name, size) in [
    ('a phone on its side', const Size(780, 360)),
    ('a phone held upright', const Size(390, 780)),
    ('a desktop window', const Size(1280, 800)),
  ]) {
    testWidgets('the cast remote stays below the top bar and fits: $name', (tester) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      const topBar = 66.0;
      await tester.pumpWidget(
        MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: Scaffold(
            body: CastRemoteOverlay(
              topClearance: topBar,
              session: session,
              progressListenable: progress,
              onTogglePlayPause: () {},
              onSeekRelative: (_) {},
              onDisconnect: () {},
              onOpenSubtitles: () {},
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      final title = tester.getRect(find.text('Casting to Living Room TV'));
      final stop = tester.getRect(find.text('Stop casting'));
      expect(title.top, greaterThan(topBar), reason: 'under the Back pill and status');
      expect(stop.bottom, lessThan(size.height), reason: 'the whole remote on screen');
    });
  }
}
