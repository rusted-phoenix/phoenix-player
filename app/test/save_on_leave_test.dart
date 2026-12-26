import 'dart:async';
import 'dart:ui' show AppExitResponse;

import 'package:flutter/widgets.dart' show AppLifecycleState;
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/save_on_leave.dart';

void main() {
  testWidgets('closing the app waits until the position is saved', (tester) async {
    final written = Completer<void>();
    var saves = 0;
    final saver = SaveOnLeave(() {
      saves++;
      return written.future;
    });
    AppExitResponse? answer;
    unawaited(tester.binding.handleRequestAppExit().then((a) => answer = a));
    await tester.pump(const Duration(milliseconds: 500));
    expect(saves, 1);
    expect(answer, isNull);
    written.complete();
    await tester.pump();
    expect(answer, AppExitResponse.exit);

    saver.dispose();
    await tester.binding.handleRequestAppExit();
    expect(saves, 1);
  });

  testWidgets('a save that hangs or fails does not keep the app open', (tester) async {
    for (final save in <Future<void> Function()>[() => Completer<void>().future, () async => throw StateError('disk')]) {
      final saver = SaveOnLeave(save);
      AppExitResponse? answer;
      unawaited(tester.binding.handleRequestAppExit().then((a) => answer = a));
      await tester.pump(SaveOnLeave.limit);
      expect(answer, AppExitResponse.exit);
      saver.dispose();
    }
  });

  testWidgets('a phone saves when the app leaves the screen', (tester) async {
    var saves = 0;
    final saver = SaveOnLeave(() async => saves++);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    expect(saves, 0, reason: 'a call or the notification shade only covers it');
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    expect(saves, 1);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.paused);
    expect(saves, 1);
    saver.dispose();
    for (final s in [AppLifecycleState.hidden, AppLifecycleState.inactive, AppLifecycleState.resumed]) {
      tester.binding.handleAppLifecycleStateChanged(s);
    }
  });
}
