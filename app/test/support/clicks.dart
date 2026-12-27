// Clicks as a hand makes them, for tests of what the second one of a double-click hits.

import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';

/// How long a button stays down.
const kHeld = Duration(milliseconds: 60);

/// One click.
Future<void> clickAt(
  WidgetTester tester,
  Offset at, {
  PointerDeviceKind kind = PointerDeviceKind.mouse,
  int buttons = kPrimaryButton,
  Duration held = kHeld,
}) async {
  final hand = await tester.createGesture(kind: kind, buttons: buttons);
  await hand.down(at);
  await tester.pump(held);
  await hand.up();
  await tester.pump();
  await hand.removePointer();
}

/// [times] clicks at [at], each [gap] milliseconds after the one before, from press to press.
/// Frames run in between, as in the app. Every next one is [drift] further.
Future<void> clicksAt(
  WidgetTester tester,
  Offset at, {
  required int gap,
  int times = 2,
  PointerDeviceKind kind = PointerDeviceKind.mouse,
  Offset drift = Offset.zero,
}) async {
  for (var i = 0; i < times; i++) {
    if (i > 0) await _wait(tester, gap - kHeld.inMilliseconds);
    await clickAt(tester, at + drift * i.toDouble(), kind: kind);
  }
}

Future<void> _wait(WidgetTester tester, int ms) async {
  for (var left = ms; left > 0; left -= 10) {
    await tester.pump(Duration(milliseconds: left < 10 ? left : 10));
  }
}
