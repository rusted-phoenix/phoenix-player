import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/pick_activity.dart';
import 'package:phoenix/features/browse/presentation/visible_pick.dart';

void main() {
  testWidgets('only settled visible cards count, once, in a batch', (
    tester,
  ) async {
    final calls = <List<String>>[];
    final activity = PickActivity(
      record: ({required shown, required opened}) async {
        calls.add(shown);
      },
    );
    final ctrl = ScrollController();
    addTearDown(ctrl.dispose);
    await tester.pumpWidget(
      MaterialApp(
        home: Center(
          child: SizedBox(
            width: 240,
            height: 100,
            child: ListView.builder(
              controller: ctrl,
              scrollDirection: Axis.horizontal,
              itemExtent: 100,
              itemCount: 8,
              itemBuilder: (_, i) => VisiblePick(
                id: 'tt$i',
                activity: activity,
                child: const ColoredBox(color: Colors.red),
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pump(const Duration(milliseconds: 1050));
    await tester.pump(const Duration(milliseconds: 550));
    expect(calls, [
      ['tt0', 'tt1'],
    ]);
    ctrl.jumpTo(200);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    ctrl.jumpTo(400);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 1050));
    await tester.pump(const Duration(milliseconds: 550));
    expect(calls.last, ['tt4', 'tt5']);
    ctrl.jumpTo(0);
    await tester.pumpAndSettle();
    await tester.pump(const Duration(seconds: 2));
    expect(calls.length, 2);
    await activity.discard();
  });

  testWidgets(
    'an open counts independently and reset cancels pending activity',
    (tester) async {
      final calls = <List<String>>[];
      final activity = PickActivity(
        record: ({required shown, required opened}) async {
          calls.add([...shown, ...opened]);
        },
      );
      activity.note('tt1');
      activity.note('tt1', opened: true);
      activity.note('tt1', opened: true);
      await tester.pump(const Duration(seconds: 1));
      expect(calls, [
        ['tt1', 'tt1'],
      ]);
      activity.note('tt2');
      await activity.discard();
      await tester.pump(const Duration(seconds: 1));
      expect(calls.length, 1);
    },
  );

  testWidgets('discard drops queued pre-reset flushes and advances generation', (tester) async {
    final gate = Completer<void>();
    final recorded = <List<String>>[];
    var callNum = 0;
    final activity = PickActivity(
      record: ({required shown, required opened}) async {
        callNum++;
        if (callNum == 1) {
          await gate.future;
        }
        recorded.add(shown);
      },
    );
    final genBefore = activity.generation;
    activity.note('tt10');
    await tester.pump(const Duration(milliseconds: 550)); // starts first flush (blocked on gate)
    activity.note('tt20');
    await tester.pump(const Duration(milliseconds: 550)); // queues second flush behind gate

    // Discard while flush 1 is in flight and flush 2 is queued behind it.
    final discarding = activity.discard();
    expect(activity.generation, greaterThan(genBefore));
    gate.complete();
    await discarding;

    // Flush 1 finished before discard could cancel it, but queued Flush 2 MUST be dropped.
    expect(recorded, [
      ['tt10'],
    ]);
  });
}
