import 'dart:ui';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/app/smooth_wheel.dart';

PointerData _wheel(double dy, {double x = 50, double y = 50, double dx = 0}) => PointerData(
      kind: PointerDeviceKind.mouse,
      signalKind: PointerSignalKind.scroll,
      change: PointerChange.hover,
      physicalX: x,
      physicalY: y,
      scrollDeltaX: dx,
      scrollDeltaY: dy,
    );

void main() {
  group('WheelGlide', () {
    const d = Duration(milliseconds: 150);
    Duration ms(int v) => Duration(milliseconds: v);

    test('releases exactly one notch, front-loaded (ease-out)', () {
      final g = WheelGlide(d)..add(0, 100, Duration.zero);
      final half = g.step(ms(75)).dy;
      expect(half, greaterThan(50)); // ease-out: most of it early
      expect(half, lessThan(100));
      final rest = g.step(ms(200)).dy;
      expect(half + rest, closeTo(100, 1e-9));
      expect(g.active, isFalse);
      expect(g.step(ms(300)), Offset.zero);
    });

    test('a notch during a glide carries the remaining distance over', () {
      final g = WheelGlide(d)..add(0, 100, Duration.zero);
      final first = g.step(ms(30)).dy;
      g.add(0, 100, ms(30));
      final rest = g.step(ms(1000)).dy;
      expect(first + rest, closeTo(200, 1e-9));
    });

    test('reversing direction drops what was pending', () {
      final g = WheelGlide(d)..add(0, 100, Duration.zero);
      final first = g.step(ms(30)).dy;
      g.add(0, -100, ms(30));
      final rest = g.step(ms(1000)).dy;
      expect(first + rest, closeTo(first - 100, 1e-9));
    });
  });

  group('SmoothWheel', () {
    testWidgets('splits a wheel notch into per-frame steps that add up to it', (tester) async {
      final sent = <PointerData>[];
      var now = Duration.zero;
      final wheel = SmoothWheel.forTesting((p) => sent.addAll(p.data), () => now);

      final move = PointerData(kind: PointerDeviceKind.mouse, change: PointerChange.hover);
      wheel.handlePacket(PointerDataPacket(data: [move, _wheel(100)]));
      expect(sent, [move], reason: 'non-wheel data passes through at once');

      for (var i = 1; i <= 12; i++) {
        now = Duration(milliseconds: i * 16);
        await tester.pump(const Duration(milliseconds: 16));
      }
      final steps = sent.skip(1).toList();
      expect(steps.length, greaterThan(4));
      expect(steps.every((s) => s.signalKind == PointerSignalKind.scroll && s.synthesized), isTrue);
      expect(steps.fold<double>(0, (a, s) => a + s.scrollDeltaY), closeTo(100, 1e-9));
    });

    testWidgets('small deltas, non-mouse devices and suspended screens pass through', (tester) async {
      final sent = <PointerData>[];
      final wheel = SmoothWheel.forTesting((p) => sent.addAll(p.data), () => Duration.zero);

      final small = _wheel(8);
      final trackpad = PointerData(
        kind: PointerDeviceKind.trackpad,
        signalKind: PointerSignalKind.scroll,
        scrollDeltaY: 100,
      );
      wheel.handlePacket(PointerDataPacket(data: [small, trackpad]));
      expect(sent, [small, trackpad]);

      SmoothWheel.suspend();
      addTearDown(SmoothWheel.resume);
      final notch = _wheel(100);
      wheel.handlePacket(PointerDataPacket(data: [notch]));
      expect(sent.last, same(notch));
    });

    testWidgets('a list glides through intermediate offsets to exactly one notch', (tester) async {
      final controller = ScrollController();
      addTearDown(controller.dispose);
      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: ListView.builder(
          controller: controller,
          itemExtent: 50,
          itemCount: 200,
          itemBuilder: (_, i) => Text('$i'),
        ),
      ));
      var now = Duration.zero;
      final wheel = SmoothWheel.forTesting(
        tester.binding.platformDispatcher.onPointerDataPacket!,
        () => now,
      );
      final dpr = tester.view.devicePixelRatio;
      wheel.handlePacket(PointerDataPacket(data: [_wheel(100 * dpr, x: 20 * dpr, y: 20 * dpr)]));

      final offsets = <double>[];
      for (var i = 1; i <= 12; i++) {
        now = Duration(milliseconds: i * 16);
        await tester.pump(const Duration(milliseconds: 16));
        offsets.add(controller.offset);
      }
      expect(offsets.first, greaterThan(0));
      expect(offsets.first, lessThan(100), reason: 'no instant jump');
      expect(offsets.any((o) => o > 0 && o < 100), isTrue);
      expect(controller.offset, closeTo(100, 1e-6));
    });
  });
}
