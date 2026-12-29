// Permanent regression tests for DesktopDownloadsScreen async mutation and
// refresh lifecycle: remove/delete, pause/resume, delayed/stale refreshes,
// error recovery, concurrent downloads, ID reuse, and disposal.

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/double_click.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/desktop_downloads_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/clicks.dart';

ManagedTorrentItem _torrent(int id, {String? infoHash, String? name, String state = 'live'}) =>
    ManagedTorrentItem(
      torrentId: id,
      infoHash: infoHash ?? '$id' * 40,
      name: name ?? 'Download $id',
      state: state,
      downloadedBytes: 100,
      totalBytes: 1000,
      downloadBps: 0,
      uploadBps: 0,
      peersLive: 1,
      peersSeen: 2,
      files: const [],
    );

class _FakeDownloadsApi implements RustLibApi {
  List<ManagedTorrentItem> items = [];
  final removeCalls = <(int id, bool deleteFiles)>[];
  final pauseCalls = <int>[];
  final resumeCalls = <int>[];

  Completer<void>? removeGate;
  Completer<void>? pauseGate;
  Completer<void>? resumeGate;
  Completer<void>? listGate;
  Object? nextRemoveError;
  Object? nextPauseError;
  Object? nextListError;
  int listCalls = 0;

  void reset([List<ManagedTorrentItem>? initial]) {
    items = initial ?? [_torrent(1), _torrent(2)];
    removeCalls.clear();
    pauseCalls.clear();
    resumeCalls.clear();
    removeGate = null;
    pauseGate = null;
    resumeGate = null;
    listGate = null;
    nextRemoveError = null;
    nextPauseError = null;
    nextListError = null;
    listCalls = 0;
  }

  @override
  Future<List<ManagedTorrentItem>> crateApiStreamListActiveTorrents() async {
    listCalls++;
    final snapshot = List<ManagedTorrentItem>.of(items);
    final err = nextListError;
    nextListError = null;
    final gate = listGate;
    if (gate != null) await gate.future;
    if (err != null) throw err;
    return snapshot;
  }

  @override
  Future<void> crateApiStreamRemoveTorrent({
    required int torrentId,
    required bool deleteFiles,
  }) async {
    removeCalls.add((torrentId, deleteFiles));
    final err = nextRemoveError;
    nextRemoveError = null;
    final gate = removeGate;
    if (gate != null) await gate.future;
    if (err != null) throw err;
    items.removeWhere((t) => t.torrentId == torrentId);
  }

  @override
  Future<void> crateApiStreamPauseTorrent({required int torrentId}) async {
    pauseCalls.add(torrentId);
    final err = nextPauseError;
    nextPauseError = null;
    final gate = pauseGate;
    if (gate != null) await gate.future;
    if (err != null) throw err;
    items = [
      for (final t in items)
        if (t.torrentId == torrentId)
          _torrent(t.torrentId, infoHash: t.infoHash, name: t.name, state: 'paused')
        else
          t,
    ];
  }

  @override
  Future<void> crateApiStreamResumeTorrent({required int torrentId}) async {
    resumeCalls.add(torrentId);
    final gate = resumeGate;
    if (gate != null) await gate.future;
    items = [
      for (final t in items)
        if (t.torrentId == torrentId)
          _torrent(t.torrentId, infoHash: t.infoHash, name: t.name)
        else
          t,
    ];
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

Future<void> _mountDownloads(WidgetTester tester, {Size size = const Size(1440, 1000)}) async {
  tester.view
    ..physicalSize = size
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      child: MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: const DesktopDownloadsScreen(),
      ),
    ),
  );
  await tester.pump(const Duration(milliseconds: 100));
}

Future<void> _unmount(WidgetTester tester) async {
  await tester.pumpWidget(const SizedBox());
  await tester.pump(const Duration(seconds: 2));
}

void main() {
  final api = _FakeDownloadsApi();
  setUpAll(() => RustLib.initMock(api: api));
  setUp(() {
    api.reset();
    debugDoubleClickTime = const Duration(milliseconds: 500);
  });
  tearDown(() => debugDoubleClickTime = null);

  testWidgets('deletion while backend operation is pending ignores duplicate Delete and Remove', (
    tester,
  ) async {
    await _mountDownloads(tester);
    api.removeGate = Completer<void>();

    final deleteSpot = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    final keepSpot = tester.getCenter(find.byIcon(Icons.close_rounded).first);

    await clickAt(tester, deleteSpot);
    await tester.pump(const Duration(milliseconds: 50));
    await clickAt(tester, deleteSpot);
    await tester.pump(const Duration(milliseconds: 50));
    await clickAt(tester, keepSpot);
    await tester.pump(const Duration(milliseconds: 600));
    await clickAt(tester, deleteSpot);

    expect(api.removeCalls, [(1, true)]);

    api.removeGate!.complete();
    await tester.pump();
    expect(find.text('Download 1'), findsNothing);
    expect(find.text('Download 2'), findsOneWidget);
    await _unmount(tester);
  });

  testWidgets('deletion completed with delayed refresh removes row immediately and blocks repeat', (
    tester,
  ) async {
    await _mountDownloads(tester);
    api.removeGate = Completer<void>();
    api.listGate = Completer<void>();

    final deleteSpot = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    await clickAt(tester, deleteSpot);
    api.removeGate!.complete();
    await tester.pump(const Duration(milliseconds: 140));

    // Row 1 is gone even though the refresh has not returned yet.
    expect(find.text('Download 1'), findsNothing);
    expect(find.text('Download 2'), findsOneWidget);
    expect(api.removeCalls, [(1, true)]);

    // A quick second click at the same spot hits row 2's ClickTarget within
    // doubleClickTime and must be swallowed by StrayClicks.
    await clickAt(tester, deleteSpot);
    expect(api.removeCalls, [(1, true)]);

    api.listGate!.complete();
    await tester.pump();
    expect(api.removeCalls, [(1, true)]);
    expect(find.text('Download 1'), findsNothing);
    expect(find.text('Download 2'), findsOneWidget);
    await _unmount(tester);
  });

  testWidgets('remove (keep files) with delayed refresh sends only one call', (tester) async {
    await _mountDownloads(tester, size: const Size(900, 1000));
    api.removeGate = Completer<void>();
    api.listGate = Completer<void>();

    final keepSpot = tester.getCenter(find.byIcon(Icons.close_rounded).first);
    await clickAt(tester, keepSpot);
    api.removeGate!.complete();
    await tester.pump(const Duration(milliseconds: 120));
    await clickAt(tester, keepSpot);

    expect(api.removeCalls, [(1, false)]);
    expect(find.text('Download 1'), findsNothing);
    api.listGate!.complete();
    await tester.pump();
    expect(api.removeCalls, [(1, false)]);
    await _unmount(tester);
  });

  testWidgets('stale refresh started before deletion does not resurrect deleted row', (
    tester,
  ) async {
    await _mountDownloads(tester);

    // Start an automatic poll that captures the pre-delete snapshot [1, 2].
    final stalePoll = Completer<void>();
    api.listGate = stalePoll;
    await tester.pump(const Duration(milliseconds: 1500));
    expect(api.listCalls, 2);

    // Delete download 1 while stalePoll is still awaiting.
    final deleteSpot = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    await clickAt(tester, deleteSpot);
    await tester.pump();
    expect(find.text('Download 1'), findsNothing);
    expect(api.removeCalls, [(1, true)]);

    // Now the stale poll resolves with the OLD snapshot [1, 2]; the follow-up
    // refresh (queued via _refreshAgain) runs with no gate and sees [2].
    api.listGate = null;
    stalePoll.complete();
    await tester.pump();
    await tester.pump();

    expect(find.text('Download 1'), findsNothing);
    expect(find.text('Download 2'), findsOneWidget);
    expect(api.listCalls, 3);
    await _unmount(tester);
  });

  testWidgets('backend deletion failure leaves row visible and allows retry', (tester) async {
    await _mountDownloads(tester);
    api.nextRemoveError = StateError('disk busy');

    final deleteSpot = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    await clickAt(tester, deleteSpot);
    await tester.pump(const Duration(milliseconds: 100));

    // Row 1 must remain visible and interactive after failure.
    expect(find.text('Download 1'), findsOneWidget);
    expect(api.removeCalls, [(1, true)]);

    // Retry succeeds cleanly.
    await tester.pump(const Duration(milliseconds: 600));
    await clickAt(tester, deleteSpot);
    await tester.pump();

    expect(api.removeCalls, [(1, true), (1, true)]);
    expect(find.text('Download 1'), findsNothing);
    await _unmount(tester);
  });

  testWidgets('refresh failure after deletion keeps row removed and recovers on next poll', (
    tester,
  ) async {
    await _mountDownloads(tester);
    api.nextListError = StateError('temporary io error');

    final deleteSpot = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    await clickAt(tester, deleteSpot);
    await tester.pump();

    expect(find.text('Download 1'), findsNothing);
    expect(find.text('Download 2'), findsOneWidget);

    // Next periodic poll succeeds and keeps list consistent.
    await tester.pump(const Duration(milliseconds: 1600));
    expect(find.text('Download 1'), findsNothing);
    expect(find.text('Download 2'), findsOneWidget);
    await _unmount(tester);
  });

  testWidgets('multiple independent downloads can be deleted concurrently', (tester) async {
    await _mountDownloads(tester);
    api.removeGate = Completer<void>();

    final delete1 = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    final delete2 = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).last);

    await clickAt(tester, delete1);
    await tester.pump(const Duration(milliseconds: 50));
    await clickAt(tester, delete2);
    await tester.pump();

    expect(api.removeCalls, [(1, true), (2, true)]);

    api.removeGate!.complete();
    await tester.pump();
    expect(find.text('Download 1'), findsNothing);
    expect(find.text('Download 2'), findsNothing);
    await _unmount(tester);
  });

  testWidgets('conflicting operations: Delete blocks Pause, Pause allows superseding Delete', (
    tester,
  ) async {
    await _mountDownloads(tester);

    // 1) Delete in flight on download 1 -> Pause must be ignored.
    api.removeGate = Completer<void>();
    final delete1 = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    final pause1 = tester.getCenter(find.byIcon(Icons.pause_rounded).first);
    await clickAt(tester, delete1);
    await tester.pump(const Duration(milliseconds: 30));
    await clickAt(tester, pause1);
    expect(api.removeCalls, [(1, true)]);
    expect(api.pauseCalls, isEmpty);
    api.removeGate!.complete();
    await tester.pump();

    // 2) After double-click settle, Pause in flight on download 2 -> Delete still
    // proceeds immediately and late Pause error does not resurrect download 2.
    await tester.pump(const Duration(milliseconds: 600));
    api.pauseGate = Completer<void>();
    api.nextPauseError = StateError('torrent already gone');
    final pause2 = tester.getCenter(find.byIcon(Icons.pause_rounded).first);
    final delete2 = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    await clickAt(tester, pause2);
    await tester.pump(const Duration(milliseconds: 30));
    await clickAt(tester, delete2);
    await tester.pump();

    expect(api.pauseCalls, [2]);
    expect(api.removeCalls, [(1, true), (2, true)]);
    expect(find.text('Download 2'), findsNothing);

    api.pauseGate!.complete();
    await tester.pump();
    expect(find.text('Download 2'), findsNothing);
    await _unmount(tester);
  });

  testWidgets('pause with delayed refresh flips state optimistically and blocks double-toggle', (
    tester,
  ) async {
    await _mountDownloads(tester);
    api.listGate = Completer<void>();

    final pauseSpot = tester.getCenter(find.byIcon(Icons.pause_rounded).first);
    await clickAt(tester, pauseSpot);
    await tester.pump(const Duration(milliseconds: 150));

    expect(api.pauseCalls, [1]);
    expect(api.resumeCalls, isEmpty);
    // Double-click at 150 ms must not immediately Resume the newly flipped button.
    await clickAt(tester, pauseSpot);
    expect(api.resumeCalls, isEmpty);

    // Deliberate click after doubleClickTime resumes cleanly.
    await tester.pump(const Duration(milliseconds: 650));
    await clickAt(tester, pauseSpot);
    expect(api.resumeCalls, [1]);

    api.listGate!.complete();
    await tester.pump();
    await _unmount(tester);
  });

  testWidgets('reused torrentId with a new infoHash is not hidden by prior deletion', (
    tester,
  ) async {
    await _mountDownloads(tester);

    // Start a refresh BEFORE deleting, so _removedAt[(1, hashA)] stays active
    // even while a new torrent reuses numeric torrentId 1 with hash B.
    final stalePoll = Completer<void>();
    api.listGate = stalePoll;
    await tester.pump(const Duration(milliseconds: 1500));

    final delete1 = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    await clickAt(tester, delete1);
    await tester.pump();
    expect(find.text('Download 1'), findsNothing);

    // Backend reuses numeric torrentId 1 for a brand-new download with hash B.
    api.items = [_torrent(1, infoHash: 'b' * 40, name: 'Fresh Reused Id'), _torrent(2)];
    api.listGate = null;
    stalePoll.complete();
    await tester.pump();
    await tester.pump();

    expect(find.text('Fresh Reused Id'), findsOneWidget);
    await _unmount(tester);
  });

  testWidgets('rapid repeated clicks and widget disposal during in-flight operations stay clean', (
    tester,
  ) async {
    await _mountDownloads(tester);
    api.removeGate = Completer<void>();
    api.listGate = Completer<void>();

    final delete1 = tester.getCenter(find.byIcon(Icons.delete_outline_rounded).first);
    for (var i = 0; i < 4; i++) {
      await clickAt(tester, delete1);
      await tester.pump(const Duration(milliseconds: 40));
    }
    expect(api.removeCalls, [(1, true)]);

    // Dispose widget while backend calls are still pending.
    await tester.pumpWidget(const SizedBox());
    api.removeGate!.complete();
    api.listGate!.complete();
    await tester.pump(const Duration(seconds: 2));

    expect(tester.takeException(), isNull);
  });
}
