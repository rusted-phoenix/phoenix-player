import 'package:flutter/services.dart' show LogicalKeyboardKey;
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/cast_clock.dart';
import 'package:phoenix/features/player/application/player_keys.dart';

void main() {
  test('seek keys jump 10 s, 1 min with Shift, 10 min with Ctrl', () {
    int? secs(LogicalKeyboardKey k, {bool ctrl = false, bool shift = false}) =>
        seekKeySecs(k, ctrl: ctrl, shift: shift);
    expect(secs(LogicalKeyboardKey.arrowRight), 10);
    expect(secs(LogicalKeyboardKey.arrowLeft), -10);
    expect(secs(LogicalKeyboardKey.arrowRight, shift: true), 60);
    expect(secs(LogicalKeyboardKey.arrowLeft, ctrl: true), -600);
    expect(secs(LogicalKeyboardKey.space), isNull);
  });

  test('while casting, keys drive the TV and never the paused local player', () {
    expect(remoteKeyAction(LogicalKeyboardKey.space), RemoteKey.playPause);
    expect(remoteKeyAction(LogicalKeyboardKey.arrowLeft), RemoteKey.seek);
    expect(remoteKeyAction(LogicalKeyboardKey.arrowRight), RemoteKey.seek);
    expect(remoteKeyAction(LogicalKeyboardKey.escape), RemoteKey.asUsual);
    expect(remoteKeyAction(LogicalKeyboardKey.keyF), RemoteKey.asUsual);
    // Volume, mute, speed, subtitle toggle / delay, crop: local-only, swallowed.
    for (final k in [
      LogicalKeyboardKey.arrowUp,
      LogicalKeyboardKey.arrowDown,
      LogicalKeyboardKey.keyM,
      LogicalKeyboardKey.keyJ,
      LogicalKeyboardKey.keyL,
      LogicalKeyboardKey.keyV,
      LogicalKeyboardKey.keyG,
      LogicalKeyboardKey.keyC,
    ]) {
      expect(remoteKeyAction(k), RemoteKey.ignored, reason: k.debugName);
    }
  });

  test('a relative seek on the TV counts from where it has got to, not where casting began', () {
    final clock = CastClock()..start(600); // cast from 10:00
    for (var i = 0; i < 1200; i++) {
      clock.tick(playing: true); // 20 minutes on the TV
    }
    for (var i = 0; i < 300; i++) {
      clock.tick(playing: false); // paused 5 minutes: no time passes
    }
    expect(clock.seekTarget(10), 1810);
    clock.start(clock.seekTarget(-60));
    expect(clock.positionSecs, 1740);
    expect((CastClock()..start(5)).seekTarget(-30), 0);
  });
}
