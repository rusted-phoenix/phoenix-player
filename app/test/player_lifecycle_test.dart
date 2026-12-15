import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/app/serial_queue.dart';
import 'package:phoenix/features/player/application/cast_lifecycle.dart';
import 'package:phoenix/features/player/application/stream_ids.dart';

void main() {
  test('episode choice excludes non-video files', () {
    expect(isEpisodeVideo('Open film.MKV'), isTrue);
    expect(isEpisodeVideo('Open film.mkv.srt'), isFalse);
  });

  for (final next in ['3/1', '4/0']) {
    test('transfer $next and balance both opens, including shared packs', () async {
      final handles = ['3/0', next];
      final info = await acquireStream<String>(
        open: () => fail('already open'),
        current: () => true,
        release: (id) async {
          expect(handles.remove(id), isTrue);
        },
        previous: '3/0',
        preload: next,
        sharedPack: sharesTorrentWith(next, ['3/0']),
      );
      expect(handles, [next]);
      handles.remove(info);
      expect(handles, isEmpty);
    });
  }

  test('keep the pack through a failed transition, then release', () async {
    final events = <String>[];
    await expectLater(
      acquireStream<String>(
        open: () async {
          events.add('open');
          throw StateError('failed');
        },
        current: () => true,
        release: (id) async => events.add(id),
        previous: '3/0',
        sharedPack: true,
      ),
      throwsStateError,
    );
    expect(events, ['open', '3/0']);
  });

  test('close while the successor is opening releases both handles', () async {
    var current = true;
    final closed = <String>[];
    final result = await acquireStream<String>(
      open: () async {
        current = false;
        return '3/1';
      },
      current: () => current,
      release: (id) async => closed.add(id),
      previous: '3/0',
      sharedPack: true,
    );
    expect(result, isNull);
    expect(closed, ['3/0', '3/1']);
  });

  test('late cast cleanup precedes a replacement and never stops it', () async {
    final events = <String>[];
    final casts = CastLifecycle(() async => events.add('stop'));
    final old = Object();
    final next = Object();
    final pending = Completer<String>();
    var current = true;
    final start = casts.start(
      owner: old,
      current: () => current,
      load: () => pending.future,
      attach: events.add,
    );
    await Future<void>.delayed(Duration.zero);
    current = false;
    final replacement = casts.start(
      owner: next,
      current: () => true,
      load: () async => 'new',
      attach: events.add,
    );
    pending.complete('old');
    await start;
    await replacement;
    await casts.stop(old);
    expect(events, ['stop', 'new']);
    await casts.stop(next);
    expect(events, ['stop', 'new', 'stop']);
  });

  test('failed cast reports the error without attaching and allows retry', () async {
    final casts = CastLifecycle(() async => fail('nothing to stop'));
    var attached = false;
    await expectLater(
      casts.start<String>(
        owner: Object(),
        current: () => true,
        load: () async => throw StateError('failed'),
        attach: (_) => attached = true,
      ),
      throwsStateError,
    );
    expect(attached, isFalse);
    await casts.start<String>(
      owner: Object(),
      current: () => true,
      load: () async => 'success',
      attach: (_) => attached = true,
    );
    expect(attached, isTrue);
  });

  test('a failed save cannot overtake or block a later save or clear', () async {
    final queue = SerialQueue();
    final first = Completer<void>();
    final events = <String>[];
    final failure = expectLater(queue.run(() => first.future), throwsStateError);
    final retry = queue.run(() async => events.add('retry'));
    final clear = queue.run(() async => events.add('clear'));
    await Future<void>.delayed(Duration.zero);
    expect(events, isEmpty);
    first.completeError(StateError('disk'));
    await failure;
    await retry;
    await clear;
    expect(events, ['retry', 'clear']);
  });
}
