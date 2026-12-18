import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/backup_source.dart';
import 'package:phoenix/src/rust/api/types.dart';

const _hashA = 'a111111111111111111111111111111111111111';
const _hashB = 'b222222222222222222222222222222222222222';

SourceItem _source(String hash, String quality) => SourceItem(
      magnet: 'magnet:?xt=urn:btih:$hash',
      quality: quality,
      height: int.parse(quality.replaceAll('p', '')),
      seeds: 20,
      peers: 5,
    );

/// Fake bridge: each opened stream gets its own warm-up the test finishes by hand.
class _Bridge {
  _Bridge({this.known = const {}, this.next = const []});

  /// Sources handed out, in order, when a backup failed and asks for the next one.
  final List<SourceItem> next;
  final states = <BackupState>[];

  final Set<String> known;
  final opened = <String>[];
  final stopped = <(String, bool)>[];
  final marks = <(String, bool)>[];
  final warms = <String, Completer<bool>>{};
  final fractions = <double>[];
  bool failOpen = false;
  var _next = 0;
  int changes = 0;
  final failed = <SourceItem>[];

  late final BackupSource backup = BackupSource(
    open: (s) async {
      if (failOpen) throw Exception('no peers');
      final id = '${_next++}/0';
      opened.add(id);
      return StreamInfo(id: id, url: 'http://127.0.0.1:1/$id', fileName: 'Sintel.mkv', fileSize: 1000);
    },
    warm: (id, fraction, secs) {
      fractions.add(fraction);
      return (warms[id] = Completer<bool>()).future;
    },
    stop: (id, delete) async {
      stopped.add((id, delete));
      // Stopping a torrent ends its reads.
      final w = warms[id];
      if (w != null && !w.isCompleted) w.complete(false);
    },
    mark: (id, backup) async => marks.add((id, backup)),
    knownTorrents: () async => known,
    onChanged: () {
      changes++;
      states.add(backup.state);
    },
    onFailed: failed.add,
    nextSource: () => failed.length <= next.length ? next[failed.length - 1] : null,
  );
}

void main() {
  final sd = _source(_hashA, '720p');
  final hd = _source(_hashB, '1080p');

  test('a backup is ready only after the parts the player needs arrived', () async {
    final b = _Bridge();
    final prepared = b.backup.prepare(sd, 0.4);
    await pumpEventQueue();
    expect(b.backup.state, BackupState.warming);
    expect(b.backup.take(), isNull, reason: 'not ready yet');
    expect(b.fractions, [0.4]);

    b.warms['0/0']!.complete(true);
    await prepared;
    expect(b.backup.state, BackupState.ready);
    final (source, info) = b.backup.take()!;
    expect(source, sd);
    expect(info.id, '0/0');
    // The player owns that stream now: the backup doesn't stop it.
    expect(b.backup.state, BackupState.idle);
    expect(b.stopped, isEmpty);
  });

  test('dropping a backup deletes what it downloaded', () async {
    final b = _Bridge();
    unawaited(b.backup.prepare(sd, 0));
    await pumpEventQueue();
    await b.backup.drop();
    expect(b.stopped, [('0/0', true)]);
    expect(b.backup.state, BackupState.idle);
    expect(b.failed, isEmpty, reason: 'dropped on purpose, not failed');
  });

  test('a torrent the app already had keeps its data when its backup is dropped', () async {
    final b = _Bridge(known: {_hashA});
    unawaited(b.backup.prepare(sd, 0));
    await pumpEventQueue();
    await b.backup.drop();
    expect(b.stopped, [('0/0', false)]);
  });

  test('a backup that cannot warm in time is closed and reported', () async {
    final b = _Bridge();
    final prepared = b.backup.prepare(sd, 0);
    await pumpEventQueue();
    b.warms['0/0']!.complete(false);
    await prepared;
    expect(b.stopped, [('0/0', true)]);
    expect(b.failed, [sd]);
    expect(b.backup.state, BackupState.idle);

    b.failOpen = true;
    await b.backup.prepare(hd, 0);
    expect(b.failed, [sd, hd]);
  });

  test('a failed backup moves straight on to the next source without going idle', () async {
    // When the stalled stream couldn't even open, the player has no timer running:
    // the backup itself must try the next source, or a pressed Switch waits forever.
    final b = _Bridge(next: [hd]);
    final prepared = b.backup.prepare(sd, 0.3);
    await pumpEventQueue();
    b.warms['0/0']!.complete(false);
    await prepared;
    await pumpEventQueue();
    expect(b.failed, [sd]);
    expect(b.backup.source, hd);
    expect(b.backup.state, BackupState.warming);
    expect(b.opened, ['0/0', '1/0']);
    expect(b.fractions, [0.3, 0.3], reason: 'the next one warms at the same position');
    expect(b.states, isNot(contains(BackupState.idle)), reason: 'no idle step in between');

    // That one fails too and nothing is left: now the backup ends.
    b.warms['1/0']!.complete(false);
    await pumpEventQueue();
    expect(b.failed, [sd, hd]);
    expect(b.backup.state, BackupState.idle);
    expect(b.states.last, BackupState.idle);
  });

  test('preparing the same source again keeps it; another one replaces it', () async {
    final b = _Bridge();
    unawaited(b.backup.prepare(sd, 0));
    await pumpEventQueue();
    await b.backup.prepare(sd, 0.5);
    expect(b.opened, ['0/0']);

    unawaited(b.backup.prepare(hd, 0.5));
    await pumpEventQueue();
    expect(b.stopped, [('0/0', true)]);
    expect(b.opened, ['0/0', '1/0']);
    expect(b.backup.source, hd);
  });

  test('a backup dropped while its torrent was still opening is closed when it opens', () async {
    final opening = Completer<StreamInfo>();
    final stopped = <(String, bool)>[];
    final backup = BackupSource(
      open: (_) => opening.future,
      warm: (_, _, _) async => true,
      stop: (id, delete) async => stopped.add((id, delete)),
      mark: (_, _) async {},
      knownTorrents: () async => const {},
      onChanged: () {},
      onFailed: (_) {},
    );
    final prepared = backup.prepare(sd, 0);
    await pumpEventQueue();
    await backup.drop();
    opening.complete(const StreamInfo(id: '7/0', url: 'u', fileName: 'f', fileSize: 1));
    await prepared;
    expect(stopped, [('7/0', true)]);
    expect(backup.state, BackupState.idle);
  });

  test('a new backup torrent is marked until the player takes it', () async {
    final b = _Bridge();
    final prepared = b.backup.prepare(sd, 0);
    await pumpEventQueue();
    // Marked before warming: if the app closes now, the next start deletes it.
    expect(b.marks, [('0/0', true)]);
    b.warms['0/0']!.complete(true);
    await prepared;
    b.backup.take();
    await pumpEventQueue();
    expect(b.marks, [('0/0', true), ('0/0', false)]);
  });

  test('a torrent the app already had is never marked as a backup', () async {
    final b = _Bridge(known: {_hashA});
    final prepared = b.backup.prepare(sd, 0);
    await pumpEventQueue();
    b.warms['0/0']!.complete(true);
    await prepared;
    b.backup.take();
    await pumpEventQueue();
    expect(b.marks, isEmpty);
  });

  test('smooth playback for 15 s in a row counts as recovered', () {
    final r = RecoveryCounter();
    for (var i = 0; i < 14; i++) {
      expect(r.tick(playing: true), isFalse);
    }
    expect(r.tick(playing: false), isFalse, reason: 'buffering starts over');
    for (var i = 0; i < 14; i++) {
      r.tick(playing: true);
    }
    expect(r.tick(playing: true), isTrue);
  });
}
