import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_search_screen.dart';

void main() {
  group('pickTvFocusTarget', () {
    test('Down from a button reaches the lone button below, not the rail under it', () {
      // Details page: Trailer, then "Configure sources" off to the right, then
      // the More Like This rail straight below Trailer.
      const trailer = Rect.fromLTWH(250, 600, 60, 30);
      const configure = Rect.fromLTWH(450, 680, 90, 30);
      const railCard = Rect.fromLTWH(230, 1100, 100, 150);
      expect(pickTvFocusTarget(trailer, [railCard, configure], TraversalDirection.down), 1);
    });

    test('Down prefers what lines up with the focus over a nearer row off to the side', () {
      // Top bar tab above the Spotlight hero (lined up) and a mini card (to the right).
      const homeTab = Rect.fromLTWH(60, 30, 50, 30);
      const hero = Rect.fromLTWH(20, 100, 600, 300);
      const mini = Rect.fromLTWH(640, 90, 150, 140);
      expect(pickTvFocusTarget(homeTab, [mini, hero], TraversalDirection.down), 1);
    });

    test('Right stays in the row and takes the nearest card', () {
      const card = Rect.fromLTWH(0, 0, 100, 150);
      const next = Rect.fromLTWH(110, 0, 100, 150);
      const after = Rect.fromLTWH(220, 0, 100, 150);
      const below = Rect.fromLTWH(120, 170, 100, 150);
      expect(pickTvFocusTarget(card, [after, below, next], TraversalDirection.right), 2);
    });

    test('Up and Left ignore what lies the other way', () {
      const from = Rect.fromLTWH(200, 200, 100, 100);
      const right = Rect.fromLTWH(320, 200, 100, 100);
      const below = Rect.fromLTWH(200, 320, 100, 100);
      expect(pickTvFocusTarget(from, [right, below], TraversalDirection.up), isNull);
      expect(pickTvFocusTarget(from, [right, below], TraversalDirection.left), isNull);
      expect(pickTvFocusTarget(from, const [], TraversalDirection.down), isNull);
    });

    test('Right skips a button above that only pokes out past the list', () {
      // Show page: an episode row, the Play chevron above it sticking out a
      // little to the right, and the episode panel's Watched pill beside it.
      const episodeRow = Rect.fromLTWH(20, 800, 260, 48);
      const chevron = Rect.fromLTWH(262, 430, 32, 36);
      const watchedPill = Rect.fromLTWH(1000, 880, 90, 24);
      expect(pickTvFocusTarget(episodeRow, [chevron, watchedPill], TraversalDirection.right), 1);
    });

    test('Right at the end of the top bar does not dive into a rail off screen', () {
      const screen = Rect.fromLTWH(0, 0, 960, 540);
      const settingsButton = Rect.fromLTWH(900, 20, 36, 36);
      const offscreenCard = Rect.fromLTWH(1500, 300, 110, 160);
      const nextRailCard = Rect.fromLTWH(1000, 20, 110, 36); // same row: still reachable
      expect(pickTvFocusTarget(settingsButton, [offscreenCard], TraversalDirection.right, screen: screen), isNull);
      expect(
        pickTvFocusTarget(settingsButton, [offscreenCard, nextRailCard], TraversalDirection.right, screen: screen),
        1,
      );
    });

    test('Among lined-up rects the closer one wins', () {
      const from = Rect.fromLTWH(100, 0, 100, 40);
      const near = Rect.fromLTWH(100, 60, 100, 40);
      const far = Rect.fromLTWH(100, 200, 100, 40);
      expect(pickTvFocusTarget(from, [far, near], TraversalDirection.down), 1);
    });
  });

  group('TvFocusable', () {
    tearDown(() => debugTvUiOverride = null);

    testWidgets('off TV it adds no focus node', (tester) async {
      debugTvUiOverride = false;
      await tester.pumpWidget(
        MaterialApp(home: TvFocusable(onActivate: () {}, child: const Text('x'))),
      );
      expect(find.byType(FocusableActionDetector), findsNothing);
    });

    testWidgets('on TV, OK (select) activates it', (tester) async {
      debugTvUiOverride = true;
      var taps = 0;
      await tester.pumpWidget(
        MaterialApp(
          home: TvFocusable(autofocus: true, onActivate: () => taps++, child: const Text('x')),
        ),
      );
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.select);
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      expect(taps, 2);
    });

    testWidgets('on TV, autofocus waits until the control becomes usable', (tester) async {
      debugTvUiOverride = true;
      var taps = 0;
      Widget page(VoidCallback? onActivate) => MaterialApp(
            home: TvFocusable(autofocus: true, onActivate: onActivate, child: const Text('Watch now')),
          );
      await tester.pumpWidget(page(null));
      await tester.pump();
      await tester.pumpWidget(page(() => taps++));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.select);
      expect(taps, 1);
    });

    testWidgets('on TV, a held OK activates once, not on every key repeat', (tester) async {
      debugTvUiOverride = true;
      var taps = 0;
      await tester.pumpWidget(
        MaterialApp(home: TvFocusable(autofocus: true, onActivate: () => taps++, child: const Text('Play'))),
      );
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.select);
      for (var i = 0; i < 5; i++) {
        await tester.sendKeyRepeatEvent(LogicalKeyboardKey.select);
      }
      await tester.sendKeyUpEvent(LogicalKeyboardKey.select);
      expect(taps, 1);
    });

    testWidgets('on TV, holding OK calls onLongActivate instead of onActivate', (tester) async {
      debugTvUiOverride = true;
      var taps = 0;
      var holds = 0;
      await tester.pumpWidget(
        MaterialApp(
          home: TvFocusable(
            autofocus: true,
            onActivate: () => taps++,
            onLongActivate: () => holds++,
            child: const Text('card'),
          ),
        ),
      );
      await tester.pump();

      // A short press activates on release.
      await tester.sendKeyDownEvent(LogicalKeyboardKey.select);
      expect(taps, 0);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.select);
      expect((taps, holds), (1, 0));

      // Held past the hold time: the long action, and no activation on release.
      await tester.sendKeyDownEvent(LogicalKeyboardKey.select);
      await tester.pump(kTvHoldDuration + const Duration(milliseconds: 50));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.select);
      expect((taps, holds), (1, 1));

      // The remote's own key repeat counts as a hold too.
      await tester.sendKeyDownEvent(LogicalKeyboardKey.select);
      await tester.sendKeyRepeatEvent(LogicalKeyboardKey.select);
      await tester.sendKeyRepeatEvent(LogicalKeyboardKey.select);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.select);
      expect((taps, holds), (1, 2));
    });
  });

  testWidgets('a page covered by another one in the same navigator offers no D-pad targets', (tester) async {
    // A tab's search page covers its Home page, which stays laid out under it.
    final navKey = GlobalKey<NavigatorState>();
    final under = FocusNode(debugLabel: 'under');
    final top = FocusNode(debugLabel: 'top');
    addTearDown(under.dispose);
    addTearDown(top.dispose);
    await tester.pumpWidget(
      MaterialApp(
        home: Navigator(
          key: navKey,
          onGenerateRoute: (_) => MaterialPageRoute<void>(
            builder: (_) => Focus(focusNode: under, child: const SizedBox(width: 50, height: 50)),
          ),
        ),
      ),
    );
    unawaited(
      navKey.currentState!.push(
        MaterialPageRoute<void>(builder: (_) => Focus(focusNode: top, child: const SizedBox(width: 50, height: 50))),
      ),
    );
    await tester.pumpAndSettle();

    final candidates = tvFocusCandidates(FocusManager.instance.rootScope);
    expect(candidates, contains(top));
    expect(candidates, isNot(contains(under)));
  });

  testWidgets('on TV, moving onto a text field does not open the keyboard; OK does', (tester) async {
    debugTvUiOverride = true;
    addTearDown(() => debugTvUiOverride = null);
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(
      MaterialApp(
        home: Material(
          child: Column(
            children: [
              TvFocusable(autofocus: true, onActivate: () {}, child: const Text('above')),
              PhoenixTextField(controller: controller, hintText: 'URL'),
            ],
          ),
        ),
      ),
    );
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.pump();
    expect(FocusManager.instance.primaryFocus?.debugLabel, 'text-field-box');
    expect(tester.testTextInput.isVisible, isFalse);

    await tester.sendKeyEvent(LogicalKeyboardKey.select);
    await tester.pump();
    expect(tester.testTextInput.isVisible, isTrue);

    // Up while typing stops typing and moves on.
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pump();
    expect(tester.testTextInput.isVisible, isFalse);
  });

  testWidgets('on TV, the search field is not a stop for the remote until OK', (tester) async {
    debugTvUiOverride = true;
    addTearDown(() => debugTvUiOverride = null);
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: const Material(child: TvSearchScreen(query: '')),
      ),
    );
    await tester.pump();
    // Rebuilds (focus changes) must not make the text field focusable.
    final box = FocusManager.instance.rootScope.descendants.firstWhere((n) => n.debugLabel == 'tv-search-box');
    box.requestFocus();
    await tester.pump();
    final candidates = tvFocusCandidates(FocusManager.instance.rootScope);
    expect(candidates.map((n) => n.debugLabel), isNot(contains('tv-search-field')));
    expect(tester.testTextInput.isVisible, isFalse);

    await tester.sendKeyEvent(LogicalKeyboardKey.select);
    await tester.pump();
    expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-search-field');
    expect(tester.testTextInput.isVisible, isTrue);
  });
}

