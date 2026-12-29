import 'dart:math';

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/mobile/mobile_glass_header.dart';
import 'package:phoenix/ui/mobile/mobile_widgets.dart';

import 'support/live_blurs.dart';
import 'support/title_app.dart';

/// Many favorites, nothing watched.
class _Library extends LibraryNotifier {
  @override
  LibraryState build() => LibraryState(
    favorites: {
      for (var i = 0; i < 40; i++)
        'tt91000$i': LibraryEntry.movie(
          MovieItem(
            imdbId: 'tt91000$i',
            title: 'Film $i',
            year: 2010,
            synopsis: '',
            genres: const [],
            directors: const [],
            cast: const [],
            sources: const [],
          ),
        ),
    },
  );
}

void main() {
  Future<void> pumpPage(WidgetTester tester, {int items = 60, bool ticking = true, bool still = false}) =>
      tester.pumpWidget(
        MaterialApp(
          home: MediaQuery(
            data: MediaQueryData(disableAnimations: still),
            child: TickerMode(
              enabled: ticking,
              child: Scaffold(
                body: MobileGlassHeaderPage(
                  header: Row(
                    children: [
                      for (var i = 0; i < 4; i++)
                        MobileRoundButton(icon: Icons.favorite_rounded, tooltip: '$i', onTap: () {}),
                    ],
                  ),
                  body: (context, height) => items == 0
                      ? const Text('Nothing here')
                      : ListView.builder(
                          padding: EdgeInsets.only(top: height),
                          itemExtent: 100,
                          itemCount: items,
                          itemBuilder: (_, i) => Text('$i'),
                        ),
                ),
              ),
            ),
          ),
        ),
      );

  ScrollPosition list(WidgetTester tester) =>
      tester.state<ScrollableState>(find.byType(Scrollable)).position;

  double frost(WidgetTester tester) => tester
      .widget<FadeTransition>(
        find.descendant(of: find.byType(MobileGlassHeaderPage), matching: find.byType(FadeTransition)),
      )
      .opacity
      .value;

  /// The buttons blur for themselves exactly as long as the frost isn't fully there.
  void expectNoBlurTwice(WidgetTester tester, String when) {
    final shown = frost(tester);
    final frosts = (shown * 255).round() == 0 ? 0 : 1, buttons = shown == 1 ? 0 : 4;
    expect(
      tester.layers.whereType<BackdropFilterLayer>().length,
      frosts + buttons,
      reason: '$when: frost at $shown, list at ${list(tester).pixels}',
    );
  }

  testWidgets('while a phone page scrolls, only its header blurs, not each button on it too', (tester) async {
    await pumpPage(tester);
    await tester.pumpAndSettle();
    // At the top there is no frost behind the buttons: they are glass
    // themselves, but all of them from one copy.
    expect(liveBlurs(tester), 1);
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(4));

    await tester.drag(find.byType(ListView), const Offset(0, -300));
    await tester.pumpAndSettle();
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(1));

    await tester.drag(find.byType(ListView), const Offset(0, 600));
    await tester.pumpAndSettle();
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(4));
  });

  testWidgets('the buttons stay glass until the header is frosted, and are again as it clears', (tester) async {
    await pumpPage(tester);
    await tester.pumpAndSettle();
    tester.state<ScrollableState>(find.byType(Scrollable)).position.jumpTo(300);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 90));
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(5), reason: 'the frost is only half there');
    expect(liveBlurs(tester), 2);
    await tester.pump(const Duration(milliseconds: 120));
    await tester.pump();
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(1));

    tester.state<ScrollableState>(find.byType(Scrollable)).position.jumpTo(0);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 90));
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(5), reason: 'the frost is going');
  });

  testWidgets('to the top and back within a frame leaves no blur on the frost', (tester) async {
    await pumpPage(tester);
    await tester.pumpAndSettle();
    list(tester).jumpTo(200);
    await tester.pumpAndSettle();
    expectNoBlurTwice(tester, 'scrolled');

    list(tester)
      ..jumpTo(0)
      ..jumpTo(50);
    await tester.pump();
    expectNoBlurTwice(tester, 'the same frame');
    expect(frost(tester), 1);
    await tester.pumpAndSettle();
    expectNoBlurTwice(tester, 'at rest');
  });

  testWidgets('a finger that crosses the top and comes back leaves none either', (tester) async {
    await pumpPage(tester);
    await tester.pumpAndSettle();
    list(tester).jumpTo(38);
    await tester.pumpAndSettle();
    final finger = await tester.startGesture(const Offset(180, 270));
    await finger.moveBy(const Offset(0, 30));
    await tester.pump(const Duration(milliseconds: 20));
    // A touch screen reports more often than the display draws.
    await finger.moveBy(const Offset(0, 9));
    expect(list(tester).pixels, lessThanOrEqualTo(0));
    await finger.moveBy(const Offset(0, -9));
    expect(list(tester).pixels, greaterThan(1));
    await tester.pump(const Duration(milliseconds: 12));
    expectNoBlurTwice(tester, 'touched');
    await finger.moveBy(const Offset(0, -15));
    await tester.pump(const Duration(milliseconds: 120));
    await finger.up();
    await tester.pumpAndSettle();
    expectNoBlurTwice(tester, 'let go');
  }, variant: TargetPlatformVariant.only(TargetPlatform.iOS));

  testWidgets('a list that leaves the top as the frost is gone keeps the glass of the buttons', (tester) async {
    await pumpPage(tester);
    await tester.pumpAndSettle();
    list(tester).jumpTo(200);
    await tester.pumpAndSettle();
    list(tester).jumpTo(0);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 170));
    // Before the next frame, in which the fade ends.
    list(tester).jumpTo(50);
    await tester.pump(const Duration(milliseconds: 20));
    expectNoBlurTwice(tester, 'the fade out ends');
    for (var i = 0; i < 15; i++) {
      await tester.pump(const Duration(milliseconds: 16));
      expectNoBlurTwice(tester, 'frame $i of the fade in');
    }
    expect(frost(tester), 1);
  });

  for (final platform in [TargetPlatform.iOS, TargetPlatform.android]) {
    for (final still in [false, true]) {
      testWidgets('no blur twice, however the list moves${still ? ', without animations' : ''}', (tester) async {
        tester.platformDispatcher.accessibilityFeaturesTestValue =
            FakeAccessibilityFeatures(disableAnimations: still);
        addTearDown(tester.platformDispatcher.clearAccessibilityFeaturesTestValue);
        final random = Random(210);
        var ticking = true;
        await pumpPage(tester, still: still);
        await tester.pumpAndSettle();
        for (var step = 0; step < 600; step++) {
          for (var i = random.nextInt(4); i > 0; i--) {
            switch (random.nextInt(8)) {
              case 0:
                list(tester).jumpTo(0);
              case 1:
                list(tester).jumpTo(random.nextInt(300).toDouble());
              case 2:
                list(tester).animateTo(0, duration: const Duration(milliseconds: 120), curve: Curves.easeOut).ignore();
              case 3:
                list(tester).animateTo(90, duration: const Duration(milliseconds: 60), curve: Curves.easeOut).ignore();
              case 4:
                // A flick that runs into the top.
                await tester.fling(find.byType(ListView), const Offset(0, 120), 1500);
              case 5:
                // Another tab, or a page opens over this one, and back.
                ticking = !ticking;
                await pumpPage(tester, ticking: ticking, still: still);
              case 6:
                tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
                tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
              case 7:
                list(tester).jumpTo(list(tester).pixels == 0 ? 1 : 0);
            }
          }
          await tester.pump(Duration(milliseconds: random.nextInt(60)));
          if (ticking) expectNoBlurTwice(tester, 'step $step');
        }
        await pumpPage(tester, still: still);
        await tester.pumpAndSettle();
        expectNoBlurTwice(tester, 'at rest');
        expect(frost(tester), list(tester).pixels > 0.5 ? 1 : 0);
      }, variant: TargetPlatformVariant.only(platform));
    }
  }

  testWidgets('a list that gets shorter or goes away leaves no frost behind', (tester) async {
    for (final items in [3, 0]) {
      await pumpPage(tester);
      await tester.pumpAndSettle();
      list(tester).jumpTo(200);
      await tester.pumpAndSettle();
      expect(frost(tester), 1);
      await pumpPage(tester, items: items);
      await tester.pumpAndSettle();
      expect(frost(tester), 0, reason: '$items items');
      expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(4));
    }
  });

  group('the real pages', () {
    setUpAll(loadRealFont);
    setUp(
      () => TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel('plugins.flutter.io/path_provider'),
        (_) async => '.',
      ),
    );

    /// The page's own list, of the page on top.
    ScrollPosition page(WidgetTester tester) => tester
        .stateList<ScrollableState>(find.byType(Scrollable).hitTestable())
        .map((s) => s.position)
        .firstWhere((p) => p.axis == Axis.vertical);

    for (final impeller in [false, true]) {
      final kind = impeller ? ', and copies the screen for none' : '';
      testWidgets('Home keeps its blurs few over tabs, title pages and the background$kind', (tester) async {
        if (impeller) redrawBlurs();
        final router = await pumpTitleApp(
          tester,
          UiMode.mobile,
          feed: HomeFeed(spotlight: [titleMovies.first], topTenMovies: titleMovies, trendingShows: titleShows),
          rows: titleMovies,
        );
        tester.view.devicePixelRatio = 3;
        tester.view.physicalSize = const Size(1179, 2556);
        await settleTitles(tester);
        Future<void> expectBlurs(int count, String when, {int buttons = 0}) async {
          await settleTitles(tester);
          // A single real backdrop filter makes Impeller copy and blur the whole
          // screen. Buttons of a header share a copy but are drawn one by one.
          expect(liveBlurs(tester), impeller ? 0 : count, reason: when);
          if (impeller) expect(redrawnBlurs(tester), count + max(0, buttons - 1), reason: when);
        }

        await expectBlurs(3, buttons: 2, 'header buttons, Details in the hero, dock');
        page(tester)
          ..jumpTo(790)
          ..jumpTo(0)
          ..jumpTo(100);
        await expectBlurs(3, 'header, Details, dock');
        page(tester)
          ..jumpTo(0)
          ..jumpTo(790);
        await expectBlurs(2, 'header and dock, past the hero');

        router.push('/movie', extra: titleMovies.first).ignore();
        await expectBlurs(1, buttons: 4, 'the buttons over a movie');
        page(tester)
          ..jumpTo(100)
          ..jumpTo(0)
          ..jumpTo(100);
        await expectBlurs(1, 'the header over a movie');
        router.pop();
        await expectBlurs(2, 'back on Home');

        router.go('/favorites');
        await settleTitles(tester);
        router.go('/home');
        await expectBlurs(2, 'back from another tab');
        expect(page(tester).pixels, 790);

        tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
        tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
        tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
        page(tester).jumpTo(0);
        tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
        tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
        tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
        await expectBlurs(3, buttons: 2, 'back from the background, at the top');
        await finishTitles(tester);
      }, variant: TargetPlatformVariant.mobile());
    }

    testWidgets('glass blurs no glass that does not show in it, also while a page opens over Home', (tester) async {
      redrawBlurs();
      final router = await pumpTitleApp(
        tester,
        UiMode.mobile,
        feed: HomeFeed(spotlight: [titleMovies.first], topTenMovies: titleMovies, trendingShows: titleShows),
        rows: titleMovies,
      );
      tester.view.devicePixelRatio = 3;
      tester.view.physicalSize = const Size(1179, 2556);
      tester.view.padding = tester.view.viewPadding = const FakeViewPadding(top: 90, bottom: 60);
      await settleTitles(tester);
      expect(blursDrawn(tester), redrawnBlurs(tester), reason: 'the dock is far from the hero');

      final onHome = redrawnBlurs(tester);
      var both = 0;
      Future<void> through(String when) async {
        for (var ms = 0; ms < 700; ms += 16) {
          await tester.pump(const Duration(milliseconds: 16));
          if (redrawnBlurs(tester) <= onHome) continue;
          both++;
          expect(blursDrawn(tester), redrawnBlurs(tester), reason: '$when, after $ms ms');
        }
      }

      router.push('/movie', extra: titleMovies.first).ignore();
      await through('opens');
      router.pop();
      await through('closes');
      expect(both, greaterThan(10));
      await finishTitles(tester);
    }, variant: TargetPlatformVariant.mobile());

    testWidgets('an empty list after a long one has a clear header', (tester) async {
      final router = await pumpTitleApp(
        tester,
        UiMode.mobile,
        extra: [libraryProvider.overrideWith(_Library.new)],
      );
      tester.view.physicalSize = const Size(393, 852);
      router.go('/favorites');
      await settleTitles(tester);
      final top = tester.layers.whereType<BackdropFilterLayer>().length;
      page(tester).jumpTo(400);
      await settleTitles(tester);
      expect(frost(tester), 1);
      await tester.tap(find.text('Watched'));
      await settleTitles(tester);
      expect(frost(tester), 0);
      expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(top));
      await finishTitles(tester);
    });
  });
}
