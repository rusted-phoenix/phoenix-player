import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/bandwidth_priority.dart';

void main() {
  test('buffering holds priority until 10 s of smooth playback', () {
    final p = PriorityHold();
    expect(p.tick(waiting: false), PriorityAction.none, reason: 'smooth from the start');
    expect(p.tick(waiting: true), PriorityAction.hold);
    for (var i = 0; i < 9; i++) {
      expect(p.tick(waiting: false), PriorityAction.hold, reason: 'keeps the hold alive');
    }
    expect(p.tick(waiting: false), PriorityAction.release);
    expect(p.holding, isFalse);
    expect(p.tick(waiting: false), PriorityAction.none);
  });

  test('buffering again starts the steady count over', () {
    final p = PriorityHold(steadySecs: 3);
    p.tick(waiting: true);
    p.tick(waiting: false);
    p.tick(waiting: false);
    expect(p.tick(waiting: true), PriorityAction.hold);
    expect(p.tick(waiting: false), PriorityAction.hold);
    expect(p.tick(waiting: false), PriorityAction.hold);
    expect(p.tick(waiting: false), PriorityAction.release);
  });

  test('casting or closing releases at once, and only once', () {
    final p = PriorityHold();
    p.tick(waiting: true);
    expect(p.tick(waiting: true, allowed: false), PriorityAction.release);
    expect(p.tick(waiting: true, allowed: false), PriorityAction.none);
    p.tick(waiting: true);
    expect(p.reset(), PriorityAction.release);
    expect(p.reset(), PriorityAction.none);
  });
}
