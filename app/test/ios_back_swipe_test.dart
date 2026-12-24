// iPhone and iPad: a drag from the left edge takes the page along with the
// finger and goes back, like in native apps. Other platforms keep their own Back.

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/recommendations/application/recommendation_editor.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_settings_screen.dart';
import 'package:phoenix/ui/desktop/window_chrome.dart' show debugDesktopHostOverride;
import 'package:phoenix/ui/mobile/mobile_details_screens.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';

import 'support/title_app.dart';

final _ios = TargetPlatformVariant.only(TargetPlatform.iOS);
final _android = TargetPlatformVariant.only(TargetPlatform.android);

/// Settings with fixed starting values, without touching the Rust store.
class _MemorySettings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings();
}

final _settings = [
  settingsProvider.overrideWith(_MemorySettings.new),
  cacheStatsProvider.overrideWith((ref) async => const CacheStatsItem(path: '/cache', sizeBytes: 2048)),
];

double _left(WidgetTester tester, Finder page) => tester.getTopLeft(page).dx;

/// Puts a finger on the left edge and moves it [distance] to the right.
Future<TestGesture> _dragFromEdge(WidgetTester tester, double distance) async {
  final finger = await tester.startGesture(const Offset(5, 500));
  // The first move only claims the drag.
  await finger.moveBy(const Offset(30, 0));
  await tester.pump();
  await finger.moveBy(Offset(distance - 30, 0));
  await tester.pump();
  return finger;
}

/// Lifts the finger after a pause, so the distance decides and not the speed.
Future<void> _letGo(WidgetTester tester, TestGesture finger) async {
  await tester.pump(const Duration(milliseconds: 300));
  await finger.up();
  await settleTitles(tester);
}

void main() {
  setUpAll(loadRealFont);

  testWidgets('the page follows the finger and Home shows underneath', variant: _ios, (tester) async {
    final router = await pumpTitleApp(tester, UiMode.mobile);
    unawaited(router.push('/movie', extra: titleMovies[0]));
    await settleTitles(tester);
    final page = find.byType(MobileMovieDetailsScreen);
    expect(_left(tester, page), 0);
    expect(find.byType(MobileHomeScreen), findsNothing);

    final finger = await _dragFromEdge(tester, 250);
    final halfway = _left(tester, page);
    expect(halfway, greaterThan(200));
    expect(find.byType(MobileHomeScreen), findsOneWidget);
    await finger.moveBy(const Offset(40, 0));
    await tester.pump();
    expect(_left(tester, page), closeTo(halfway + 40, 1));

    await _letGo(tester, finger);
    expect(titleOnScreen(tester), 'Home');
    await finishTitles(tester);
  });

  testWidgets('a short drag lets the page slide back', variant: _ios, (tester) async {
    final router = await pumpTitleApp(tester, UiMode.mobile);
    unawaited(router.push('/movie', extra: titleMovies[0]));
    await settleTitles(tester);

    final finger = await _dragFromEdge(tester, 100);
    expect(_left(tester, find.byType(MobileMovieDetailsScreen)), greaterThan(50));
    await _letGo(tester, finger);
    expect(titleOnScreen(tester), 'Sintel');
    expect(_left(tester, find.byType(MobileMovieDetailsScreen)), 0);
    await finishTitles(tester);
  });

  testWidgets('series opened from each other are swiped away one by one', variant: _ios, (tester) async {
    final router = await pumpTitleApp(tester, UiMode.mobile);
    unawaited(router.push('/show', extra: titleShows[0]));
    await settleTitles(tester);
    await tester.tap(find.widgetWithText(MobilePosterTile, 'Sister Series'));
    await settleTitles(tester);
    expect(titleOnScreen(tester), 'Sister Series');

    await _letGo(tester, await _dragFromEdge(tester, 280));
    expect(titleOnScreen(tester), 'Mini Series');
    await _letGo(tester, await _dragFromEdge(tester, 280));
    expect(titleOnScreen(tester), 'Home');
    await finishTitles(tester);
  });

  testWidgets('Settings can be swiped away', variant: _ios, (tester) async {
    debugDesktopHostOverride = false;
    addTearDown(() => debugDesktopHostOverride = null);
    final router = await pumpTitleApp(tester, UiMode.mobile, extra: _settings);
    unawaited(router.push('/settings'));
    await settleTitles(tester);
    expect(find.byType(DesktopSettingsScreen), findsOneWidget);

    await _letGo(tester, await _dragFromEdge(tester, 280));
    expect(find.byType(DesktopSettingsScreen), findsNothing);
    expect(titleOnScreen(tester), 'Home');
    await finishTitles(tester);
  });

  testWidgets('Settings stays while recommendation changes are unsaved', variant: _ios, (tester) async {
    debugDesktopHostOverride = false;
    addTearDown(() => debugDesktopHostOverride = null);
    final router = await pumpTitleApp(tester, UiMode.mobile, extra: _settings);
    // Room for the dialog's buttons, which use the wide test font.
    tester.view.physicalSize = const Size(430, 2600);
    unawaited(router.push('/settings'));
    await settleTitles(tester);
    final page = find.byType(DesktopSettingsScreen);
    final container = ProviderScope.containerOf(tester.element(page));
    container.read(recEditorDirtyProvider.notifier).setDirty(true);
    await tester.pump();

    final finger = await _dragFromEdge(tester, 280);
    expect(_left(tester, page), 0);
    await _letGo(tester, finger);
    expect(page, findsOneWidget);

    // The Back button still asks what to do with them.
    await tester.tap(find.byTooltip('Back'));
    await settleTitles(tester);
    expect(find.text('Discard unsaved changes?'), findsOneWidget);
    expect(page, findsOneWidget);
    await finishTitles(tester);
  });

  testWidgets('Android has no edge drag of its own', variant: _android, (tester) async {
    final router = await pumpTitleApp(tester, UiMode.mobile);
    unawaited(router.push('/movie', extra: titleMovies[0]));
    await settleTitles(tester);

    final finger = await _dragFromEdge(tester, 280);
    expect(_left(tester, find.byType(MobileMovieDetailsScreen)), 0);
    await _letGo(tester, finger);
    expect(titleOnScreen(tester), 'Sintel');
    await finishTitles(tester);
  });
}
