import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/trakt_scrobble.dart';

void main() {
  test('pausing near the end and closing still sends stop (Trakt records the play)', () {
    final t = ScrobbleTracker();
    expect(t.playingChanged(true), 'start');
    expect(t.playingChanged(false), 'pause');
    expect(t.leave(), 'stop');
    // Nothing more to say about this item.
    expect(t.leave(), isNull);
  });

  test('repeated play / pause reports are sent once each', () {
    final t = ScrobbleTracker();
    // A cast is polled every second: the same state must not resend.
    expect(t.playingChanged(true), 'start');
    expect(t.playingChanged(true), isNull);
    expect(t.playing, isTrue);
    expect(t.playingChanged(false), 'pause');
    expect(t.playingChanged(false), isNull);
    expect(t.playingChanged(true), 'start');
  });

  test('leaving an item nothing was sent for sends nothing', () {
    final t = ScrobbleTracker();
    expect(t.playingChanged(false), isNull);
    expect(t.leave(), isNull);
  });

  test('playing to the end stops, and the next item starts fresh', () {
    final t = ScrobbleTracker();
    t.playingChanged(true);
    expect(t.completed(), 'stop');
    expect(t.leave(), isNull, reason: 'already stopped');
    // Next episode in the same player.
    expect(t.playingChanged(true), 'start');
    expect(t.leave(), 'stop');
  });
}
