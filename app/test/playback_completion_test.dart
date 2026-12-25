import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/playback_completion.dart';
import 'package:phoenix/features/player/presentation/player_screen.dart' show PlayRequest;
import 'package:phoenix/src/rust/api/types.dart' show SourceItem, StoredMediaItem, WatchProgressItem;

PlayRequest _episodeRequest({
  required int season,
  required int episode,
  required String hash,
  required String quality,
  int fileIndex = 0,
}) =>
    PlayRequest(
      title: 'Test Show S0${season}E0$episode',
      imdbId: 'tt0000200',
      season: season,
      episode: episode,
      fileIndex: fileIndex,
      source: SourceItem(
        title: 'Show $quality S0${season}E0$episode',
        quality: quality,
        height: quality == '4K' ? 2160 : 1080,
        seeds: 50,
        peers: 10,
        sizeBytes: 1000000000,
        magnet: 'magnet:?xt=urn:btih:$hash',
        provider: 'fixture.example.test',
        fileIndex: fileIndex,
      ),
      mediaSnapshot: const StoredMediaItem(
        imdbId: 'tt0000200',
        isMovie: false,
        title: 'Test Show',
        numSeasons: 1,
        addedAt: 1000,
      ),
    );

PlaybackProgressSnapshot<PlayRequest>? _snapshotFor(
  PlayRequest req, {
  required int rawPositionSecs,
  required int durationSecs,
  required PlaybackCompletionTracker tracker,
  int? chosenFileIndex,
  String? lastSavedSignature,
  bool forceCompleted = false,
}) =>
    buildPlaybackProgressSnapshot<PlayRequest>(
      request: req,
      progressKey: req.progressKey,
      mediaSnapshot: req.mediaSnapshot,
      season: req.season,
      episode: req.episode,
      infoHash: req.infoHash,
      magnet: req.source.magnet,
      fileIndex: chosenFileIndex ?? req.fileIndex ?? req.source.fileIndex,
      sourceLabel: req.source.quality,
      rawPositionSecs: rawPositionSecs,
      durationSecs: durationSecs,
      minResumeSecs: 2,
      lastSavedSignature: lastSavedSignature,
      completionTracker: tracker,
      forceCompleted: forceCompleted,
    );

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

  test('a viewing is made known before it marks the title watched, and counts later', () async {
    final tracker = PlaybackCompletionTracker(nextSessionId: () => 's1');
    final request = _episodeRequest(season: 1, episode: 1, hash: 'a' * 40, quality: '1080p');
    tracker.beginOrContinue('tt0000200:S01E01');
    final calls = <String>[];
    Future<void> watchTo(int from, int to) async {
      for (var pos = from; pos <= to; pos++) {
        tracker.onPositionSample(positionSecs: pos, playing: true);
      }
      final snapshot = _snapshotFor(request, rawPositionSecs: to, durationSecs: 100, tracker: tracker);
      await persistPlaybackProgress(
        snapshot: snapshot!,
        completionTracker: tracker,
        recordCompletion: (completion, _) async {
          calls.add('${completion.sessionKey} viewed ${completion.watchedSecs}');
          return completion.watchedSecs >= 35;
        },
        saveProgress: (item) async {
          calls.add('saved ${item.positionSecs}');
          return true;
        },
      );
    }

    await watchTo(0, 20);
    await watchTo(80, 91); // The save marks the title watched.
    await watchTo(92, 93);
    expect(tracker.recorded, isFalse);
    await watchTo(94, 98);
    expect(tracker.recorded, isTrue);
    await watchTo(99, 100);
    expect(calls, [
      'saved 20',
      's1 viewed 31', 'saved 91',
      'saved 93',
      's1 viewed 38', 'saved 98',
      'saved 100',
    ]);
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

  test('R1: delayed completion with immediate Next saves only episode 1 and preserves episode 2 resume', () async {
    var seq = 0;
    final tracker = PlaybackCompletionTracker(nextSessionId: () => 's${++seq}');
    final ep1 = _episodeRequest(season: 1, episode: 1, hash: 'a111111111111111111111111111111111111111', quality: '1080p', fileIndex: 1);
    final ep2 = _episodeRequest(season: 1, episode: 2, hash: 'b222222222222222222222222222222222222222', quality: '4K', fileIndex: 2);

    // Preexisting resume point on episode 2 that must not be cleared or marked watched.
    final storedResume = <String, int>{'tt0000200:S01E02': 600};
    final watchedEpisodes = <String>{};
    final savedItems = <WatchProgressItem>[];
    final completionGate = Completer<bool>();

    var active = ep1;
    tracker.beginOrContinue(active.progressKey);
    for (var pos = 0; pos <= 95; pos++) {
      tracker.onPositionSample(positionSecs: pos, playing: true);
    }

    // Build snapshot synchronously before transitioning `_active` to ep2.
    final snap = _snapshotFor(
      active,
      rawPositionSecs: 95,
      durationSecs: 100,
      chosenFileIndex: 1,
      tracker: tracker,
    );
    expect(snap, isNotNull);

    final saveFuture = persistPlaybackProgress(
      snapshot: snap!,
      completionTracker: tracker,
      recordCompletion: (_, _) => completionGate.future,
      saveProgress: (item) async {
        savedItems.add(item);
        if (item.positionSecs * 100 >= item.durationSecs * 90) {
          final epKey = '${item.media.imdbId}:S0${item.season}E0${item.episode}';
          watchedEpisodes.add(epKey);
          storedResume.remove(epKey);
        }
        return true;
      },
    );

    // Immediately switch `_active` to episode 2 while completion write is still in flight.
    active = ep2;
    tracker.beginOrContinue(active.progressKey);
    expect(tracker.sessionKey, 's2');

    // Now finish episode 1's completion write.
    completionGate.complete(true);
    final result = await saveFuture;

    expect(result.saved, isTrue);
    expect(result.recordedCompletion, isTrue);
    expect(savedItems, hasLength(1));
    final saved = savedItems.single;
    expect(saved.key, ep1.progressKey);
    expect(saved.season, 1);
    expect(saved.episode, 1);
    expect(saved.infoHash, ep1.infoHash);
    expect(saved.magnet, ep1.source.magnet);
    expect(saved.fileIndex, 1);
    expect(watchedEpisodes, {'tt0000200:S01E01'});
    expect(storedResume['tt0000200:S01E02'], 600, reason: 'ep2 resume point must remain intact');
    // Episode 2's fresh session must not be marked recorded by ep1's completion finishing.
    expect(tracker.recorded, isFalse);
  });

  test('R1: failed completion write stays retryable while concurrent ticks stay idempotent', () async {
    var seq = 0;
    final tracker = PlaybackCompletionTracker(nextSessionId: () => 's${++seq}');
    final ep1 = _episodeRequest(season: 1, episode: 1, hash: 'a111111111111111111111111111111111111111', quality: '1080p');
    tracker.beginOrContinue(ep1.progressKey);
    for (var pos = 0; pos <= 95; pos++) {
      tracker.onPositionSample(positionSecs: pos, playing: true);
    }

    var calls = 0;
    final firstGate = Completer<bool>();
    final snap1 = _snapshotFor(
      ep1,
      rawPositionSecs: 95,
      durationSecs: 100,
      chosenFileIndex: 0,
      tracker: tracker,
    )!;

    final firstFuture = persistPlaybackProgress(
      snapshot: snap1,
      completionTracker: tracker,
      recordCompletion: (_, _) {
        calls++;
        return firstGate.future;
      },
      saveProgress: (_) async => true,
    );

    // While first completion write is in flight, a concurrent tick must NOT fire a duplicate.
    final concurrent = _snapshotFor(
      ep1,
      rawPositionSecs: 96,
      durationSecs: 100,
      chosenFileIndex: 0,
      tracker: tracker,
    );
    expect(concurrent, isNull, reason: 'a progress-only save must not overtake the completion write');
    expect(calls, 1);

    // Fail the first persistence call; progress still saves, and completion stays retryable.
    firstGate.completeError(StateError('disk busy'));
    final res1 = await firstFuture;
    expect(res1.saved, isTrue);
    expect(res1.recordedCompletion, isFalse);
    expect(tracker.recorded, isFalse);

    // Even at the exact same position (signature == lastSaved), retry fires and succeeds once.
    final retrySnap = _snapshotFor(
      ep1,
      rawPositionSecs: 95,
      durationSecs: 100,
      chosenFileIndex: 0,
      lastSavedSignature: snap1.signature,
      tracker: tracker,
    );
    expect(retrySnap, isNotNull);
    expect(retrySnap!.completion, isNotNull);

    final res2 = await persistPlaybackProgress(
      snapshot: retrySnap,
      completionTracker: tracker,
      recordCompletion: (_, _) async {
        calls++;
        return true;
      },
      saveProgress: (_) async => true,
    );
    expect(res2.recordedCompletion, isTrue);
    expect(tracker.recorded, isTrue);
    expect(calls, 2);

    // After success, repeated completion ticks at the same or later second are no-ops.
    expect(
      _snapshotFor(
        ep1,
        rawPositionSecs: 95,
        durationSecs: 100,
        chosenFileIndex: 0,
        lastSavedSignature: snap1.signature,
        tracker: tracker,
      ),
      isNull,
    );
    final later = _snapshotFor(
      ep1,
      rawPositionSecs: 98,
      durationSecs: 100,
      chosenFileIndex: 0,
      lastSavedSignature: snap1.signature,
      tracker: tracker,
    );
    expect(later?.completion, isNull);
  });
}
