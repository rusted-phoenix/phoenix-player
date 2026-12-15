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

  test('the TV position follows what the TV reports, counting on between its reports', () {
    final clock = CastClock()..start(600);
    clock.sync(600, playing: true); // the start position, as the session began
    expect(clock.positionSecs, 600);
    // The TV took 20 s to load, then reports every two seconds.
    clock.sync(582, playing: true);
    expect(clock.positionSecs, 582, reason: 'the TV is the truth, not the estimate');
    clock.sync(582, playing: true); // same old report: a second passed meanwhile
    expect(clock.positionSecs, 583);
    clock.sync(584, playing: true);
    expect(clock.positionSecs, 584);
    // Paused on the TV's own remote: it keeps reporting the same second.
    clock
      ..sync(900, playing: false)
      ..sync(900, playing: false)
      ..sync(900, playing: false);
    expect(clock.positionSecs, 900);
    // A TV that never reports: plain estimate.
    final silent = CastClock()..start(60);
    for (var i = 0; i < 30; i++) {
      silent.sync(null, playing: true);
    }
    expect(silent.positionSecs, 90);
  });

  test('a stale cast cannot finish a movie and a fresh report recovers', () {
    final clock = CastClock();
    for (var i = 0; i < 602; i++) {
      clock.sync(4800, playing: true);
    }
    expect(clock.positionSecs, 4804);
    clock.sync(4820, playing: true);
    expect(clock.positionSecs, 4820);
    clock.sync(null, playing: false);
    expect(clock.positionSecs, 4820);
  });

  group('TV remote in the player', () {
    TvPlayerKey action(LogicalKeyboardKey k, {bool control = false, bool repeat = false}) =>
        tvPlayerKeyAction(k, controlFocused: control, repeat: repeat);

    test('with the controls hidden OK pauses, Left/Right seek, Up/Down show the controls', () {
      expect(action(LogicalKeyboardKey.select), TvPlayerKey.playPause);
      expect(action(LogicalKeyboardKey.enter), TvPlayerKey.playPause);
      expect(action(LogicalKeyboardKey.arrowLeft), TvPlayerKey.seek);
      expect(action(LogicalKeyboardKey.arrowRight), TvPlayerKey.seek);
      expect(action(LogicalKeyboardKey.arrowUp), TvPlayerKey.showControls);
      expect(action(LogicalKeyboardKey.arrowDown), TvPlayerKey.showControls);
      expect(tvSeekSecs(LogicalKeyboardKey.arrowLeft), -10);
      expect(tvSeekSecs(LogicalKeyboardKey.mediaFastForward), 10);
    });

    test('held keys: seeking scans, OK and Up/Down do not repeat', () {
      expect(action(LogicalKeyboardKey.arrowRight, repeat: true), TvPlayerKey.seek);
      expect(action(LogicalKeyboardKey.select, repeat: true), TvPlayerKey.ignored);
      expect(action(LogicalKeyboardKey.arrowDown, repeat: true), TvPlayerKey.ignored);
    });

    test('with a button focused the arrows and OK are left to the buttons', () {
      for (final k in [
        LogicalKeyboardKey.arrowLeft,
        LogicalKeyboardKey.arrowRight,
        LogicalKeyboardKey.arrowUp,
        LogicalKeyboardKey.arrowDown,
        LogicalKeyboardKey.select,
      ]) {
        expect(action(k, control: true), TvPlayerKey.passThrough, reason: k.debugName);
      }
      // The remote's media keys work anywhere.
      expect(action(LogicalKeyboardKey.mediaPlayPause, control: true), TvPlayerKey.playPause);
      expect(action(LogicalKeyboardKey.mediaRewind, control: true), TvPlayerKey.seek);
    });
  });
}
