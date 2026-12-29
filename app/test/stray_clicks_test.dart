// Which clicks a page that just opened doesn't get, on a small app of three pages.

import 'dart:async';
import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/double_click.dart';
import 'package:phoenix/app/stray_clicks.dart';

import 'support/clicks.dart';

/// Where the poster is on the first page and the button on the second.
const _spot = Offset(200, 200);
const _elsewhere = Offset(600, 200);

class _App {
  final pressed = <String>[];
  final focus = FocusNode();

  /// What a click on the poster does.
  late void Function() open = () => unawaited(router.push('/title'));

  /// How long the title's page takes to build, on a slow device.
  var slow = Duration.zero;
  late WidgetTester tester;

  Widget _page(String name, VoidCallback onSpot) => Scaffold(
    body: SingleChildScrollView(
      child: Stack(
        children: [
          const SizedBox(width: 800, height: 2000),
          for (final (at, what, onTap) in [(_spot, '$name spot', onSpot), (_elsewhere, '$name elsewhere', () {})])
            Positioned(
              left: at.dx - 60,
              top: at.dy - 40,
              width: 120,
              height: 80,
              child: TextButton(
                focusNode: name == 'title' && at == _elsewhere ? focus : null,
                onPressed: () {
                  pressed.add(what);
                  onTap();
                },
                onLongPress: () => pressed.add('$what held'),
                child: Text(what),
              ),
            ),
        ],
      ),
    ),
  );

  late final router = GoRouter(
    observers: [StrayClicks.instance.observer()],
    routes: [
      StatefulShellRoute.indexedStack(
        builder: (_, _, shell) => shell,
        branches: [
          StatefulShellBranch(
            routes: [GoRoute(path: '/', builder: (_, _) => _page('home', () => open()))],
          ),
          StatefulShellBranch(
            routes: [GoRoute(path: '/tab', builder: (_, _) => _page('tab', () {}))],
          ),
        ],
      ),
      GoRoute(
        path: '/title',
        pageBuilder: (_, _) {
          if (slow > Duration.zero) (tester.binding as AutomatedTestWidgetsFlutterBinding).elapseBlocking(slow);
          return NoTransitionPage(child: _page('title', () {}));
        },
      ),
    ],
  );

  Future<void> start(WidgetTester tester, {int doubleClick = 500}) async {
    this.tester = tester;
    debugDoubleClickTime = Duration(milliseconds: doubleClick);
    addTearDown(() => debugDoubleClickTime = null);
    addTearDown(focus.dispose);
    addTearDown(router.dispose);
    StrayClicks.instance.watch(router);
    await tester.pumpWidget(MaterialApp.router(routerConfig: router));
    await tester.pumpAndSettle();
  }
}

void main() {
  late _App app;
  setUp(() => app = _App());

  for (final gap in [100, 200, 300, 325, 350, 400, 450, 490, 500, 550, 700]) {
    testWidgets('a double-click opens the page and nothing else, $gap ms', (tester) async {
      await app.start(tester);
      await clicksAt(tester, _spot, gap: gap);
      expect(app.pressed, ['home spot', if (gap > 500) 'title spot']);
    });
  }

  testWidgets('a hand that trembles', (tester) async {
    await app.start(tester);
    await clicksAt(tester, _spot, gap: 400, drift: const Offset(9, -7), times: 3);
    expect(app.pressed, ['home spot']);
  });

  testWidgets('a click in another place works at once', (tester) async {
    await app.start(tester);
    await clickAt(tester, _spot);
    await tester.pump(const Duration(milliseconds: 20));
    await clickAt(tester, _elsewhere);
    expect(app.pressed, ['home spot', 'title elsewhere']);
  });

  testWidgets('two buttons of a mouse are no double-click', (tester) async {
    await app.start(tester);
    await clickAt(tester, _spot, buttons: kSecondaryButton);
    unawaited(app.router.push('/title'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 510));
    await clickAt(tester, _spot);
    expect(app.pressed, ['title spot']);
  });

  testWidgets('the keyboard and screen readers work at once', (tester) async {
    final semantics = tester.ensureSemantics();
    await app.start(tester);
    await clickAt(tester, _spot);
    await tester.pump(const Duration(milliseconds: 50));
    app.focus.requestFocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    tester.semantics.tap(find.semantics.byLabel('title spot'));
    expect(app.pressed, ['home spot', 'title elsewhere', 'title spot']);
    await tester.pump(const Duration(seconds: 1));
    semantics.dispose();
  });

  testWidgets('scrolling and holding from the same place work at once', (tester) async {
    await app.start(tester, doubleClick: 300);
    await clickAt(tester, _spot, kind: PointerDeviceKind.touch);
    await tester.pump(const Duration(milliseconds: 100));
    await tester.dragFrom(_spot, const Offset(0, -150));
    await tester.pump();
    expect(tester.getCenter(find.text('title spot')).dy, lessThan(_spot.dy - 100));
    expect(app.pressed, ['home spot']);

    app.router.pop();
    await tester.pumpAndSettle();
    await tester.pump(const Duration(seconds: 1));
    await clickAt(tester, _spot, kind: PointerDeviceKind.touch);
    await tester.pump(const Duration(milliseconds: 100));
    await clickAt(tester, _spot, kind: PointerDeviceKind.touch, held: const Duration(milliseconds: 600));
    expect(app.pressed, ['home spot', 'home spot', 'title spot held']);
  });

  testWidgets('a finger counts from when it was lifted', (tester) async {
    await app.start(tester, doubleClick: 300);
    await clickAt(tester, _spot, kind: PointerDeviceKind.touch, held: const Duration(milliseconds: 200));
    await tester.pump(const Duration(milliseconds: 250));
    await clickAt(tester, _spot + const Offset(20, 15), kind: PointerDeviceKind.touch);
    expect(app.pressed, ['home spot']);
  });

  testWidgets('a tab that was changed to counts as a page', (tester) async {
    await app.start(tester);
    app.open = () => app.router.go('/tab');
    await clicksAt(tester, _spot, gap: 400);
    expect(app.pressed, ['home spot']);
    await tester.pump(const Duration(milliseconds: 600));
    await clickAt(tester, _spot);
    expect(app.pressed, ['home spot', 'tab spot']);
  });

  testWidgets('a finger hops along the tabs as quickly as it can', (tester) async {
    await app.start(tester, doubleClick: 300);
    app.open = () => app.router.go('/tab');
    await clickAt(tester, _spot - const Offset(35, 0), kind: PointerDeviceKind.touch);
    await tester.pump(const Duration(milliseconds: 90));
    await clickAt(tester, _spot + const Offset(25, 0), kind: PointerDeviceKind.touch);
    expect(app.pressed, ['home spot', 'tab spot']);
  });

  testWidgets('a dialog that opened under the pointer stays open', (tester) async {
    await app.start(tester);
    app.open = () => unawaited(
      showDialog<void>(
        context: tester.element(find.text('home spot')),
        builder: (_) => const AlertDialog(content: Text('dialog')),
      ),
    );
    await clicksAt(tester, _spot, gap: 400);
    await tester.pumpAndSettle();
    expect(find.text('dialog'), findsOneWidget);
    await tester.pump(const Duration(milliseconds: 600));
    await clicksAt(tester, _spot, gap: 400);
    await tester.pumpAndSettle();
    expect(find.text('dialog'), findsNothing);
    expect(app.pressed, ['home spot'], reason: 'the second click was for the dialog');
  });

  testWidgets('on the way back the page below gets no click', (tester) async {
    await app.start(tester);
    unawaited(app.router.push('/title'));
    await tester.pumpAndSettle();
    await tester.pump(const Duration(seconds: 1));
    final back = await tester.createGesture(kind: PointerDeviceKind.mouse);
    await back.down(_spot);
    await tester.pump(kHeld);
    await back.up();
    app.router.pop();
    await tester.pump(const Duration(milliseconds: 200));
    await clickAt(tester, _spot);
    expect(app.pressed, ['title spot']);
  });

  testWidgets('two clicks waiting on a busy device open one page', (tester) async {
    await app.start(tester);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    // No frame in between: the first page is still there for the second click.
    for (var i = 0; i < 2; i++) {
      await mouse.down(_spot);
      await mouse.up();
    }
    await tester.pumpAndSettle();
    expect(app.pressed, ['home spot']);
    expect(app.router.routerDelegate.currentConfiguration.matches, hasLength(2));
  });

  group('a page that takes long to build', () {
    /// Presses as the system tells of them: [at] is its own time of the event.
    Future<void> press(WidgetTester tester, Offset place, Duration at, {int pointer = 1}) async {
      tester.binding.handlePointerEvent(PointerDownEvent(pointer: pointer, position: place, timeStamp: at));
      tester.binding.handlePointerEvent(
        PointerUpEvent(pointer: pointer, position: place, timeStamp: at + const Duration(milliseconds: 1)),
      );
      await tester.pump();
    }

    const up = Duration(hours: 5);

    for (final (name, place) in [('there', _spot), ('elsewhere', _elsewhere)]) {
      testWidgets('gets no click made before it could be seen, $name', (tester) async {
        await app.start(tester, doubleClick: 300);
        app.slow = const Duration(milliseconds: 900);
        await press(tester, _spot, up);
        // Made 700 ms after the first one, handled once the page is there.
        await press(tester, place, up + const Duration(milliseconds: 700), pointer: 2);
        expect(app.pressed, ['home spot']);
        await tester.pump(const Duration(milliseconds: 400));
        await press(tester, _elsewhere, up + const Duration(milliseconds: 1300), pointer: 3);
        expect(app.pressed, ['home spot', 'title elsewhere']);
      });
    }

    testWidgets('gets no second click of a double-click handled late', (tester) async {
      await app.start(tester, doubleClick: 300);
      await press(tester, _spot, up);
      await tester.pump(const Duration(milliseconds: 600));
      // 200 ms after the first one, told of 600 ms after it.
      await press(tester, _spot, up + const Duration(milliseconds: 200), pointer: 2);
      expect(app.pressed, ['home spot']);
    });
  });

  testWidgets('a page that came up by itself gets no click at once', (tester) async {
    await app.start(tester);
    for (final (wait, count) in [(100, 0), (450, 0), (520, 1)]) {
      unawaited(app.router.push('/title'));
      await tester.pump();
      await tester.pump(Duration(milliseconds: wait));
      app.pressed.clear();
      await clickAt(tester, _elsewhere);
      expect(app.pressed, hasLength(count), reason: '$wait ms');
      app.router.pop();
      await tester.pumpAndSettle();
      await tester.pump(const Duration(seconds: 1));
    }
  });

  testWidgets('a row tells a double-click from two clicks, at once', (tester) async {
    debugDoubleClickTime = const Duration(milliseconds: 500);
    addTearDown(() => debugDoubleClickTime = null);
    final done = <String>[];
    final clicks = DoubleClicks();
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: () => done.add(clicks.isSecond ? 'play' : 'pick'),
          child: const SizedBox.expand(),
        ),
      ),
    );
    for (final gap in [100, 200, 300, 325, 350, 400, 450, 490, 500, 550, 700]) {
      done.clear();
      await clicksAt(tester, _spot, gap: gap);
      expect(done, gap > 500 ? ['pick', 'pick'] : ['pick', 'play'], reason: '$gap ms');
      await tester.pump(const Duration(seconds: 1));
    }
    done.clear();
    await clicksAt(tester, _spot, gap: 200, times: 4);
    expect(done, ['pick', 'play', 'pick', 'play']);
  });

  test('the time of this computer', () {
    final time = doubleClickTime.inMilliseconds;
    // What the settings of Windows and macOS allow.
    expect(time, inInclusiveRange(100, 5000));
    if (!Platform.isWindows && !Platform.isMacOS) expect(time, 500);
  });
}
