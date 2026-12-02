import 'package:flutter/foundation.dart' show TargetPlatform, debugDefaultTargetPlatformOverride;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/ui/desktop/window_chrome.dart';
import 'package:phoenix/ui/theme/phoenix_controls.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

Future<void> _pump(WidgetTester tester, Widget island) {
  return tester.pumpWidget(
    MaterialApp(
      theme: phoenixTheme(),
      home: Scaffold(body: Align(alignment: Alignment.topLeft, child: island)),
    ),
  );
}

void main() {
  tearDown(() => debugDefaultTargetPlatformOverride = null);

  testWidgets('macOS: the traffic lights get a glass island as tall as the others', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    await _pump(tester, const MacTrafficLightIsland());
    final island = tester.getSize(find.byType(PhoenixIsland));
    // Same width the native window centres the buttons in (MainFlutterWindow.swift).
    expect(island, const Size(kMacTrafficLightIslandWidth, PhoenixMetrics.islandHeight));
    debugDefaultTargetPlatformOverride = null;
  });

  testWidgets('no island when hidden or off macOS', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    await _pump(tester, const MacTrafficLightIsland(visible: false));
    expect(find.byType(PhoenixIsland), findsNothing);

    debugDefaultTargetPlatformOverride = TargetPlatform.windows;
    await _pump(tester, const MacTrafficLightIsland());
    expect(find.byType(PhoenixIsland), findsNothing);
    debugDefaultTargetPlatformOverride = null;
  });
}
