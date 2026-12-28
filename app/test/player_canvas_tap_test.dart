// Permanent regression tests for desktop player canvas tap/double-click
// disambiguation (DesktopCanvasTapController + StrayClicks / DoubleClicks).

import 'dart:async';

import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/double_click.dart';
import 'package:phoenix/app/stray_clicks.dart';
import 'package:phoenix/features/player/application/canvas_tap_controller.dart';

import 'support/clicks.dart';

const _allBoundaries = [
  100,
  150,
  200,
  230,
  239,
  240,
  241,
  250,
  300,
  350,
  375,
  400,
  425,
  450,
  490,
  500,
  550,
  650,
  800,
];

class _CanvasHarness {
  _CanvasHarness(this.tester);

  final WidgetTester tester;
  late GoRouter router;
  late DesktopCanvasTapController controller;
  int playPauseCount = 0;
  int fullScreenCount = 0;
  bool isFullScreen = false;
  bool drawerOpen = false;
  bool closing = false;
  int controlClicks = 0;
  VoidCallback? _rebuild;

  Future<void> start({int doubleClickMs = 500}) async {
    debugDoubleClickTime = Duration(milliseconds: doubleClickMs);
    controller = DesktopCanvasTapController();
    addTearDown(() {
      controller.dispose();
      debugDoubleClickTime = null;
    });
    router = GoRouter(
      observers: [StrayClicks.instance.observer()],
      routes: [
        GoRoute(
          path: '/',
          builder: (context, state) => StatefulBuilder(
            builder: (ctx, setState) {
              _rebuild = () => setState(() {});
              return Scaffold(
                body: Stack(
                  fit: StackFit.expand,
                  children: [
                    GestureDetector(
                      key: const Key('video-canvas'),
                      behavior: HitTestBehavior.opaque,
                      onTap: () {
                        if (drawerOpen) {
                          controller.cancel();
                          setState(() => drawerOpen = false);
                          return;
                        }
                        controller.handleTap(
                          canCommit: () =>
                              ctx.mounted &&
                              !closing &&
                              !drawerOpen &&
                              (ModalRoute.isCurrentOf(ctx) ?? true),
                          onSingleTap: () => playPauseCount++,
                          onDoubleTap: () {
                            controller.cancel();
                            isFullScreen = !isFullScreen;
                            fullScreenCount++;
                          },
                        );
                      },
                      child: const SizedBox.expand(),
                    ),
                    Positioned(
                      left: 20,
                      bottom: 20,
                      child: Row(
                        children: [
                          ElevatedButton(
                            key: const Key('ctrl-btn'),
                            onPressed: () => controlClicks++,
                            child: const Text('Mute'),
                          ),
                          const SizedBox(width: 12),
                          ElevatedButton(
                            key: const Key('drawer-btn'),
                            onPressed: () {
                              controller.cancel();
                              setState(() => drawerOpen = !drawerOpen);
                            },
                            child: const Text('Subtitles'),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
              );
            },
          ),
        ),
        GoRoute(
          path: '/overlay',
          builder: (_, _) => const Scaffold(body: Center(child: Text('Overlay'))),
        ),
      ],
    );
    StrayClicks.instance.watch(router);
    await tester.pumpWidget(MaterialApp.router(routerConfig: router));
    await tester.pump();
    // Advance past any initial route settle.
    await tester.pump(const Duration(seconds: 1));
  }

  Offset get center => const Offset(400, 300);

  void toggleDrawer() {
    controller.cancel();
    drawerOpen = !drawerOpen;
    _rebuild?.call();
  }

  /// Sends a sequence of canvas clicks at absolute press-down timestamps [atMs]
  /// (relative to the first click at 0 ms), using a short 35 ms hold when space
  /// allows.
  Future<void> clickSequence(
    List<int> atMs, {
    List<Offset>? positions,
    Duration hold = const Duration(milliseconds: 35),
  }) async {
    assert(atMs.isNotEmpty);
    var elapsed = 0;
    for (var i = 0; i < atMs.length; i++) {
      final wait = atMs[i] - elapsed;
      if (wait > 0) {
        await tester.pump(Duration(milliseconds: wait));
        elapsed = atMs[i];
      }
      final nextGap = i + 1 < atMs.length ? atMs[i + 1] - atMs[i] : 1000;
      final held = nextGap <= hold.inMilliseconds
          ? Duration(milliseconds: (nextGap ~/ 2).clamp(1, 20))
          : hold;
      final pos = positions == null ? center : positions[i];
      await clickAt(tester, pos, held: held);
      elapsed += held.inMilliseconds;
    }
  }

  Future<void> settle() async {
    await tester.pump(const Duration(milliseconds: 1000));
  }
}

void main() {
  group('Bug 1 regression: single-click then fast double-click enters fullscreen', () {
    for (final repro in [
      (name: '0, 400, 550 ms', seq: [0, 400, 550]),
      (name: '0, 377, 520 ms', seq: [0, 377, 520]),
      (name: '0, 424, 555 ms', seq: [0, 424, 555]),
      (name: '0, 650, 800 ms', seq: [0, 650, 800]),
    ]) {
      testWidgets('500 ms OS interval: ${repro.name} pauses once then enters fullscreen', (
        tester,
      ) async {
        final app = _CanvasHarness(tester);
        await app.start();

        await app.clickSequence(repro.seq);
        await app.settle();

        expect(app.playPauseCount, 1, reason: 'only the initial single-click should pause/resume');
        expect(app.fullScreenCount, 1, reason: 'subsequent fast double-click must toggle fullscreen');
        expect(app.isFullScreen, isTrue);
      });
    }

    for (final osMs in [200, 500, 900]) {
      final windowMs = osMs < 240 ? osMs : 240;
      final doubleGap = osMs == 200 ? 120 : 150;
      for (final secondStart in _allBoundaries.where((ms) => ms > windowMs)) {
        testWidgets(
          'OS $osMs ms: single-click then double-click at [0, $secondStart, ${secondStart + doubleGap}]',
          (tester) async {
            final app = _CanvasHarness(tester);
            await app.start(doubleClickMs: osMs);

            await app.clickSequence([0, secondStart, secondStart + doubleGap]);
            await app.settle();

            expect(app.playPauseCount, 1);
            expect(app.fullScreenCount, 1);
            expect(app.isFullScreen, isTrue);
          },
        );
      }
    }
  });

  group('standalone 2-click timing boundaries across OS intervals', () {
    for (final osMs in [200, 500, 900]) {
      final windowMs = osMs < 240 ? osMs : 240;
      for (final gap in _allBoundaries) {
        // At exact boundary `gap == windowMs`, fakeAsync fires the timer before
        // the click that follows `pump(gap)`, so the first click commits cleanly
        // and the second starts fresh; strictly below `windowMs`, double-click wins.
        final expectDouble = gap < windowMs;
        testWidgets(
          'OS $osMs ms, gap $gap ms -> ${expectDouble ? 'fullscreen (0 play/pause)' : 'two single clicks (0 fullscreen)'}',
          (tester) async {
            final app = _CanvasHarness(tester);
            await app.start(doubleClickMs: osMs);

            await app.clickSequence([0, gap]);
            await app.settle();

            if (expectDouble) {
              expect(app.fullScreenCount, 1);
              expect(app.playPauseCount, 0);
            } else {
              expect(app.fullScreenCount, 0);
              expect(app.playPauseCount, 2);
            }
          },
        );
      }
    }
  });

  group('fullscreen entry, exit, multi-click and interference edge cases', () {
    testWidgets('fullscreen entry then exit via two consecutive double-clicks (quadruple click)', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await app.clickSequence([0, 120, 240, 360]);
      await app.settle();

      expect(app.fullScreenCount, 2);
      expect(app.isFullScreen, isFalse);
      expect(app.playPauseCount, 0);
    });

    testWidgets('double-click followed by single-click enters fullscreen then pauses once', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await app.clickSequence([0, 130, 280]);
      await app.settle();

      expect(app.fullScreenCount, 1);
      expect(app.isFullScreen, isTrue);
      expect(app.playPauseCount, 1);
    });

    testWidgets('triple-click toggles fullscreen once and pauses once (no immediate exit)', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await app.clickSequence([0, 100, 200]);
      await app.settle();

      expect(app.fullScreenCount, 1);
      expect(app.isFullScreen, isTrue);
      expect(app.playPauseCount, 1);
    });

    testWidgets('moving pointer beyond kTouchSlop between clicks does not trigger fullscreen', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await app.clickSequence(
        [0, 130],
        positions: const [Offset(300, 300), Offset(520, 300)],
      );
      await app.settle();

      expect(app.fullScreenCount, 0);
      expect(app.playPauseCount, 1);
    });

    testWidgets('clicking a control between canvas clicks cancels stale tap and blocks fullscreen', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();
      final ctrl = tester.getCenter(find.byKey(const Key('ctrl-btn')));

      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await tester.pump(const Duration(milliseconds: 40));
      await clickAt(tester, ctrl, held: const Duration(milliseconds: 30));
      await tester.pump(const Duration(milliseconds: 40));
      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await app.settle();

      expect(app.controlClicks, 1);
      expect(app.fullScreenCount, 0);
      // Only the second canvas click (after the control click) commits play/pause.
      expect(app.playPauseCount, 1);
    });

    testWidgets('opening and closing drawer cancels pending tap and prevents accidental fullscreen', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();
      final drawerBtn = tester.getCenter(find.byKey(const Key('drawer-btn')));

      // Click canvas, then open drawer before 240 ms -> pending play/pause cancelled.
      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await tester.pump(const Duration(milliseconds: 50));
      await clickAt(tester, drawerBtn, held: const Duration(milliseconds: 30));
      await tester.pump();
      expect(app.drawerOpen, isTrue);

      // Click canvas twice quickly: first closes drawer, second is a fresh single click (not fullscreen).
      await tester.pump(const Duration(milliseconds: 50));
      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await tester.pump(const Duration(milliseconds: 60));
      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await app.settle();

      expect(app.drawerOpen, isFalse);
      expect(app.fullScreenCount, 0);
      expect(app.playPauseCount, 1);
    });

    testWidgets('opening an overlay route while single-tap timer is pending suppresses play/pause', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await tester.pump(const Duration(milliseconds: 50));
      unawaited(app.router.push('/overlay'));
      await tester.pump();
      await app.settle();

      expect(app.playPauseCount, 0);
      expect(app.fullScreenCount, 0);
    });

    testWidgets('cancelling on source switch or external fullscreen prevents stale play/pause', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await tester.pump(const Duration(milliseconds: 80));
      app.controller.cancel();
      await app.settle();

      expect(app.playPauseCount, 0);
      expect(app.fullScreenCount, 0);

      // Subsequent intentional double-click works cleanly.
      await app.clickSequence([0, 120]);
      await app.settle();
      expect(app.fullScreenCount, 1);
      expect(app.playPauseCount, 0);
    });

    testWidgets('closing player while single-tap timer is pending suppresses play/pause', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await tester.pump(const Duration(milliseconds: 60));
      app.closing = true;
      app.controller.cancel();
      await app.settle();

      expect(app.playPauseCount, 0);
    });

    testWidgets('losing window focus (AppLifecycleState.inactive) cancels pending tap and click pair', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await tester.pump(const Duration(milliseconds: 60));
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      await tester.pump(const Duration(milliseconds: 60));
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      // Clicking immediately on return must NOT pair with pre-blur click.
      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await app.settle();

      expect(app.fullScreenCount, 0);
      expect(app.playPauseCount, 1);
    });

    testWidgets('mouse click followed by touch tap does not trigger fullscreen', (tester) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await tester.pump(const Duration(milliseconds: 80));
      await clickAt(
        tester,
        app.center,
        kind: PointerDeviceKind.touch,
        held: const Duration(milliseconds: 30),
      );
      await app.settle();

      expect(app.fullScreenCount, 0);
      expect(app.playPauseCount, 1);
    });

    testWidgets('cancelled pointer gesture between clicks prevents accidental fullscreen', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await tester.pump(const Duration(milliseconds: 40));
      final g = await tester.startGesture(app.center, kind: PointerDeviceKind.mouse);
      await tester.pump(const Duration(milliseconds: 20));
      await g.cancel();
      await tester.pump(const Duration(milliseconds: 40));
      await clickAt(tester, app.center, held: const Duration(milliseconds: 30));
      await app.settle();

      expect(app.fullScreenCount, 0);
      expect(app.playPauseCount, 1);
    });

    testWidgets('long press-and-hold (>= 240 ms) commits single-click and retires immediately', (
      tester,
    ) async {
      final app = _CanvasHarness(tester);
      await app.start();

      await clickAt(tester, app.center, held: const Duration(milliseconds: 260));
      await tester.pump(const Duration(milliseconds: 100));
      // Subsequent fast double-click works cleanly even inside 500 ms of the long press.
      await app.clickSequence([0, 120]);
      await app.settle();

      expect(app.playPauseCount, 1);
      expect(app.fullScreenCount, 1);
      expect(app.isFullScreen, isTrue);
    });
  });
}
