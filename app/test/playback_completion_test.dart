import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/playback_completion.dart';

void main() {
  test('counts one credible completion and ignores repeated ticks', () {
    var seq = 0;
    final tracker = PlaybackCompletionTracker(nextSessionId: () => 's${++seq}');
    tracker.beginOrContinue('tt0000101');
    for (var pos = 0; pos <= 95; pos++) {
      tracker.onPositionSample(positionSecs: pos, playing: true);
    }
    final ready = tracker.readyToRecord(positionSecs: 95, durationSecs: 100);
    expect(ready, isNotNull);
    expect(ready!.scopeKey, 'tt0000101');
    expect(ready.sessionKey, 's1');
    expect(ready.watchedSecs, 95);

    tracker.markRecorded();
    // Repeated ticks after 90% do not trigger again.
    tracker.onPositionSample(positionSecs: 96, playing: true);
    expect(tracker.readyToRecord(positionSecs: 96, durationSecs: 100), isNull);
  });

  test('seek to end and reopen at credits never count as credible replays', () {
    final tracker = PlaybackCompletionTracker(nextSessionId: () => 's1');
    tracker.beginOrContinue('tt0000101');
    // Watch 3 seconds, then seek straight to 92s and play to 96s.
    for (var pos = 0; pos <= 3; pos++) {
      tracker.onPositionSample(positionSecs: pos, playing: true);
    }
    for (var pos = 92; pos <= 96; pos++) {
      tracker.onPositionSample(positionSecs: pos, playing: true);
    }
    expect(tracker.watchedSecs, 7);
    expect(tracker.readyToRecord(positionSecs: 96, durationSecs: 100), isNull);

    // Reopen at credits (90s -> 100s).
    final credits = PlaybackCompletionTracker(nextSessionId: () => 's2');
    credits.beginOrContinue('tt0000101');
    for (var pos = 90; pos <= 100; pos++) {
      credits.onPositionSample(positionSecs: pos, playing: true);
    }
    expect(credits.readyToRecord(positionSecs: 100, durationSecs: 100, forceCompleted: true), isNull);
  });

  test('source switch and cast handoff keep the same session; next episode starts a new one', () {
    var seq = 0;
    final tracker = PlaybackCompletionTracker(nextSessionId: () => 's${++seq}');
    tracker.beginOrContinue('tt0000200:S01E01');
    for (var pos = 0; pos <= 25; pos++) {
      tracker.onPositionSample(positionSecs: pos, playing: true);
    }
    // Swap source for the same episode: keeps session s1 and accumulated 25s.
    tracker.beginOrContinue('tt0000200:S01E01');
    expect(tracker.sessionKey, 's1');
    // Resume from 25s over external player / cast handoff.
    tracker.onExternalSample(positionSecs: 25, wallDeltaSecs: 0, playing: true);
    for (var t = 1; t <= 14; t++) {
      tracker.onExternalSample(positionSecs: 25 + t * 5, wallDeltaSecs: 5, playing: true);
    }
    final ep1 = tracker.readyToRecord(positionSecs: 95, durationSecs: 100);
    expect(ep1, isNotNull);
    expect(ep1!.sessionKey, 's1');
    tracker.markRecorded();

    // Switching to S01E02 starts a fresh session s2 with 0 watched seconds.
    tracker.beginOrContinue('tt0000200:S01E02');
    expect(tracker.sessionKey, 's2');
    expect(tracker.watchedSecs, 0);
    expect(tracker.recorded, isFalse);
  });
}
