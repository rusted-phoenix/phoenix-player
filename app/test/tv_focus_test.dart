import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_keyboard.dart';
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

  testWidgets('on TV, moving onto a text field opens no keyboard; OK opens the app keyboard and the remote types', (
    tester,
  ) async {
    // TVs whose keyboard ignores the remote once a Flutter field opened it left no
    // way to type: the TV types with the app's keyboard.
    debugTvUiOverride = true;
    addTearDown(() => debugTvUiOverride = null);
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    final submitted = <String>[];
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        actions: tvAppActions,
        home: Material(
          child: Column(
            children: [
              TvFocusable(autofocus: true, onActivate: () {}, child: const Text('above')),
              PhoenixTextField(controller: controller, hintText: 'URL', onSubmitted: submitted.add),
            ],
          ),
        ),
      ),
    );
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.pump();
    expect(FocusManager.instance.primaryFocus?.debugLabel, 'text-field-box');
    expect(find.byType(TvKeyboard), findsNothing);

    await tester.sendKeyEvent(LogicalKeyboardKey.select);
    await tester.pumpAndSettle();
    expect(find.byType(TvKeyboard), findsOneWidget);
    expect(tester.testTextInput.isVisible, isFalse);

    // The remote starts on "a": OK, Right + OK ("b"), Down + OK ("o").
    for (final key in [
      LogicalKeyboardKey.select,
      LogicalKeyboardKey.arrowRight,
      LogicalKeyboardKey.select,
      LogicalKeyboardKey.arrowDown,
      LogicalKeyboardKey.select,
    ]) {
      await tester.sendKeyEvent(key);
      await tester.pump();
    }
    expect(controller.text, 'qws');

    // Back closes it, keeps the text and puts the remote back on the field.
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.byType(TvKeyboard), findsNothing);
    expect(controller.text, 'qws');
    expect(FocusManager.instance.primaryFocus?.debugLabel, 'text-field-box');
    expect(submitted, isEmpty);

    // Done submits.
    await tester.sendKeyEvent(LogicalKeyboardKey.select);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Done'));
    await tester.pumpAndSettle();
    expect(find.byType(TvKeyboard), findsNothing);
    expect(submitted, ['qws']);
  });

  group('on TV, typing with the remote', () {
    // Whether the TV's keyboard is up, as Android reports it.
    bool? keyboardShown = true;
    final original = tvKeyboardShown;
    setUp(() {
      debugTvUiOverride = true;
      keyboardShown = true;
      tvKeyboardShown = () async => keyboardShown;
    });
    tearDown(() {
      debugTvUiOverride = null;
      tvKeyboardShown = original;
    });

    Future<void> press(WidgetTester tester, LogicalKeyboardKey key) async {
      // The remote's Back (logical goBack); the test simulator needs a physical key
      // with an Android scan code, which Browser Back lacks.
      await tester.sendKeyEvent(
        key,
        physicalKey: key == LogicalKeyboardKey.goBack ? PhysicalKeyboardKey.escape : null,
      );
      await tester.pump();
      await tester.pump();
    }

    /// OK on the focused field, then the app keyboard's "TV keyboard" key.
    Future<void> useTvKeyboard(WidgetTester tester) async {
      await tester.sendKeyEvent(LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      await tester.tap(find.byIcon(Icons.keyboard_alt_outlined));
      await tester.pumpAndSettle();
      expect(find.byType(TvKeyboard), findsNothing);
      expect(tester.testTextInput.isVisible, isTrue);
    }

    Future<TextEditingController> pumpField(WidgetTester tester) async {
      final controller = TextEditingController();
      addTearDown(controller.dispose);
      await tester.pumpWidget(
        MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          actions: tvAppActions,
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
      await press(tester, LogicalKeyboardKey.arrowDown);
      expect(FocusManager.instance.primaryFocus?.debugLabel, 'text-field-box');
      await useTvKeyboard(tester);
      return controller;
    }

    testWidgets('arrows that reach the app never close the open keyboard', (tester) async {
      // Some TV keyboards move their highlight on the key release and let the
      // press through: closing on it left no way to type.
      await pumpField(tester);
      for (final key in [
        LogicalKeyboardKey.arrowDown,
        LogicalKeyboardKey.arrowUp,
        LogicalKeyboardKey.arrowLeft,
        LogicalKeyboardKey.arrowRight,
      ]) {
        await press(tester, key);
        expect(tester.testTextInput.isVisible, isTrue, reason: '$key');
        expect(FocusManager.instance.primaryFocus?.debugLabel, isNot('text-field-box'), reason: '$key');
      }
    });

    testWidgets('once the keyboard is closed, the same press leaves the field and moves on', (tester) async {
      await pumpField(tester);
      keyboardShown = false; // Back or Done closed it; the field still has the focus.
      await press(tester, LogicalKeyboardKey.arrowUp);
      expect(tester.testTextInput.isVisible, isFalse);
      expect(FocusManager.instance.primaryFocus?.debugLabel, isNot('text-field-box'));
      expect(find.text('above'), findsOneWidget);
      // Down comes back onto the field as a button, keyboard closed.
      await press(tester, LogicalKeyboardKey.arrowDown);
      expect(FocusManager.instance.primaryFocus?.debugLabel, 'text-field-box');
      expect(tester.testTextInput.isVisible, isFalse);
    });

    testWidgets('a keyboard that cannot say whether it is up keeps the remote; Back then ends typing', (tester) async {
      await pumpField(tester);
      keyboardShown = null; // Before Android 11.
      await press(tester, LogicalKeyboardKey.arrowDown);
      expect(tester.testTextInput.isVisible, isTrue);
      // Back reaches the app only when the keyboard is already closed.
      await press(tester, LogicalKeyboardKey.goBack);
      expect(tester.testTextInput.isVisible, isFalse);
      expect(FocusManager.instance.primaryFocus?.debugLabel, 'text-field-box');
      // The field is a button again: Up moves on.
      await press(tester, LogicalKeyboardKey.arrowUp);
      expect(FocusManager.instance.primaryFocus?.debugLabel, isNot('text-field-box'));
    });

    testWidgets('the search field keeps the open keyboard on Down too', (tester) async {
      await tester.pumpWidget(
        MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          actions: tvAppActions,
          home: const Material(child: ProviderScope(child: TvSearchScreen(query: ''))),
        ),
      );
      await tester.pump();
      FocusManager.instance.rootScope.descendants.firstWhere((n) => n.debugLabel == 'tv-search-box').requestFocus();
      await tester.pump();
      await useTvKeyboard(tester);
      expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-search-field');
      await press(tester, LogicalKeyboardKey.arrowDown);
      expect(tester.testTextInput.isVisible, isTrue);
      expect(FocusManager.instance.primaryFocus?.debugLabel, 'tv-search-field');
      keyboardShown = false;
      await press(tester, LogicalKeyboardKey.arrowDown);
      expect(tester.testTextInput.isVisible, isFalse);
      expect(FocusManager.instance.primaryFocus?.debugLabel, isNot('tv-search-field'));
    });
  });

  testWidgets('on TV, the search field is not a stop for the remote until OK', (tester) async {
    debugTvUiOverride = true;
    addTearDown(() => debugTvUiOverride = null);
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: const Material(child: ProviderScope(child: TvSearchScreen(query: ''))),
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

    // OK opens the app's keyboard, not the text field.
    await tester.sendKeyEvent(LogicalKeyboardKey.select);
    await tester.pumpAndSettle();
    expect(find.byType(TvKeyboard), findsOneWidget);
    expect(FocusManager.instance.primaryFocus?.debugLabel, isNot('tv-search-field'));
    expect(tester.testTextInput.isVisible, isFalse);
  });
}

