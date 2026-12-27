import 'package:flutter/foundation.dart' show TargetPlatform, debugDefaultTargetPlatformOverride;
import 'package:flutter/rendering.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/desktop/desktop_shell.dart';
import 'package:phoenix/ui/desktop/window_chrome.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/live_blurs.dart';

void main() {
  /// Pumps [page] as on a Mac, which blurs like a phone: the whole screen for
  /// every copy, in every frame.
  Future<void> pumpOnMac(WidgetTester tester, Widget page) async {
    tester.view.physicalSize = const Size(1440, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: page,
        ),
      ),
    );
    await tester.pumpAndSettle();
    debugDefaultTargetPlatformOverride = null;
  }

  testWidgets('the islands of the top bar share one blur of the screen', (tester) async {
    await pumpOnMac(tester, const DesktopShell(location: '/movies', child: Text('Grid')));
    // Window buttons, tabs, tools.
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(3));
    expect(liveBlurs(tester), 1);
  });

  testWidgets('so do the islands above a movie, a series, Settings and the player', (tester) async {
    await pumpOnMac(tester, Scaffold(body: DesktopDetailTopBar(onBack: () {}, title: 'Sintel')));
    // Window buttons and Back; a test on Windows or Linux has the app's own window buttons too.
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(hasDesktopCaptionButtons ? 3 : 2));
    expect(liveBlurs(tester), 1);
  });
}
