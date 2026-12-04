import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/keep_awake.dart';

void main() {
  test('the screen stays on while playing here or casting to a TV', () {
    expect(playerKeepsAwake(playingHere: true, castingToDevice: false), isTrue);
    // A cast pauses the local player: the screen must still stay on.
    expect(playerKeepsAwake(playingHere: false, castingToDevice: true), isTrue);
    expect(playerKeepsAwake(playingHere: false, castingToDevice: false), isFalse);
  });

  test('tells the system only when the keep-awake changes', () async {
    final calls = <bool>[];
    final keep = KeepAwake(apply: (on) async => calls.add(on));
    keep.set(true);
    keep.set(true);
    keep.set(false);
    keep.set(false);
    keep.set(true);
    await Future<void>.delayed(Duration.zero);
    expect(calls, [true, false, true]);
    expect(keep.isOn, isTrue);
  });

  test('a platform without a keep-awake is not an error', () async {
    final keep = KeepAwake(apply: (on) async => throw UnsupportedError('none'));
    keep.set(true);
    await Future<void>.delayed(Duration.zero);
    expect(keep.isOn, isTrue);
  });
}
