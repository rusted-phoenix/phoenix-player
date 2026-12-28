import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/app/render_watchdog.dart';

/// Native questions that wait for their answer, as the real one does.
int _yesAfterAWhile(String title, String body) {
  sleep(const Duration(milliseconds: 600));
  return 6;
}

int _no(String title, String body) => 7;

void main() {
  late List<bool> results;
  late int probes;
  late int deaths;

  RenderWatchdog make() => RenderWatchdog(
        probe: () async {
          probes++;
          return results.removeAt(0);
        },
        onDead: () async => deaths++,
      );

  setUp(() {
    results = [];
    probes = 0;
    deaths = 0;
  });

  test('an idle app is never probed', () async {
    final w = make();
    for (var i = 0; i < 5; i++) {
      await w.tick();
    }
    expect(probes, 0);
  });

  test('two failed probes in a row trip once, then probing stops', () async {
    final w = make();
    results = [false, false];
    w.onFrames(3);
    await w.tick();
    expect(deaths, 0, reason: 'one failure is not enough');
    // A failed probe is retried even if no new frame was reported.
    await w.tick();
    expect(deaths, 1);
    expect(w.tripped, isTrue);
    w.onFrames(10);
    await w.tick();
    expect(probes, 2);
    expect(deaths, 1);
  });

  test('a successful probe resets the failure count', () async {
    final w = make();
    results = [false, true, false, true];
    for (var i = 0; i < 4; i++) {
      w.onFrames(1);
      await w.tick();
    }
    expect(probes, 4);
    expect(deaths, 0);
    // Healthy and idle again: no further probes.
    await w.tick();
    expect(probes, 4);
  });

  testWidgets('the first frame that is never drawn is enough to ask', (tester) async {
    // What a frozen raster thread leaves: the app builds a frame, and the
    // engine never says that it was drawn.
    final w = make()..watchFrames();
    results = [false, false];
    await tester.pumpWidget(const SizedBox());
    await w.tick();
    await w.tick();
    expect(probes, 2);
    expect(deaths, 1);
  });

  test('the app goes on while it asks, so its window can still be closed', () async {
    // Asked on the thread of the window, the question ended with that thread,
    // and as a Yes: closing the window started the app again.
    var answered = false;
    final restart = askRestart('title', 'body', show: _yesAfterAWhile).whenComplete(() => answered = true);
    await Future<void>.delayed(Duration.zero);
    expect(answered, isFalse);
    expect(await restart, isTrue);
  });

  test('only a Yes restarts the app', () async {
    expect(await askRestart('title', 'body', show: _no), isFalse);
  });

  testWidgets('the GPU probe succeeds on a working engine', (tester) async {
    final ok = await tester.runAsync(probeGpu);
    expect(ok, isTrue);
  });
}
