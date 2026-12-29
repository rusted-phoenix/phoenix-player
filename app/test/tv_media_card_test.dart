import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/desktop/desktop_media_card.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

void main() {
  tearDown(() => debugTvUiOverride = null);

  Future<List<String>> pumpCard(WidgetTester tester, {required bool tv}) async {
    debugTvUiOverride = tv;
    tester.view.physicalSize = const Size(1920, 1080);
    tester.view.devicePixelRatio = 2;
    addTearDown(tester.view.reset);
    final calls = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        actions: tvAppActions,
        home: Scaffold(
          body: Center(
            child: SizedBox(
              width: 180,
              height: 330,
              child: DesktopMediaCard(
                id: ('movie', 'tt0000001'),
                title: 'Sintel',
                subtitle: '2010',
                poster: null,
                rating: null,
                isFavorite: false,
                isWatched: true,
                onTap: () => calls.add('open'),
                onToggleFavorite: () => calls.add('favorite'),
                onToggleWatched: () => calls.add('watched'),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pump();
    if (tv) {
      final inCard = find.descendant(of: find.byType(TiltCard3D), matching: find.byType(LayoutBuilder)).first;
      Focus.of(tester.element(inCard)).requestFocus();
      await tester.pump();
    }
    return calls;
  }

  Future<void> holdOk(WidgetTester tester) async {
    await tester.sendKeyDownEvent(LogicalKeyboardKey.select);
    await tester.pump(kTvHoldDuration + const Duration(milliseconds: 50));
    await tester.sendKeyUpEvent(LogicalKeyboardKey.select);
    await tester.pump(const Duration(milliseconds: 400));
  }

  testWidgets('on TV, holding OK on a grid card offers favorite and watched', (tester) async {
    final calls = await pumpCard(tester, tv: true);
    await holdOk(tester);
    expect(find.text('Details'), findsOneWidget);
    expect(find.text('Add to Favorites'), findsOneWidget);
    expect(find.text('Mark unwatched'), findsOneWidget);
    expect(calls, isEmpty);

    // Details has the focus; Down to Add to Favorites, OK.
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.pump(const Duration(milliseconds: 300));
    await tester.sendKeyEvent(LogicalKeyboardKey.select);
    await tester.pump(const Duration(milliseconds: 400));
    expect(calls, ['favorite']);
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Add to Favorites'), findsNothing);

    // A short OK still opens the title.
    final inCard = find.descendant(of: find.byType(TiltCard3D), matching: find.byType(LayoutBuilder)).first;
    Focus.of(tester.element(inCard)).requestFocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.select);
    expect(calls, ['favorite', 'open']);
  });

  testWidgets('off TV the card has no hold action (mouse and touch keep the heart and eye)', (tester) async {
    await pumpCard(tester, tv: false);
    expect(tester.widget<TiltCard3D>(find.byType(TiltCard3D)).onLongActivate, isNull);
  });
}
