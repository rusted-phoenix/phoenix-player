import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/player/application/dialogue_boost.dart';
import 'package:phoenix/features/player/application/player_keys.dart';
import 'package:phoenix/features/player/presentation/downloaded_parts.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_player_chrome.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart';

import 'support/focused_row.dart';

Future<void> _press(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyEvent(key);
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 300));
}

Future<void> _pumpTv(WidgetTester tester, Widget child) async {
  debugTvUiOverride = true;
  tester.view.physicalSize = const Size(1920, 1080);
  tester.view.devicePixelRatio = 2;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      localizationsDelegates: phoenixLocalizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      theme: phoenixTheme(),
      actions: tvAppActions,
      home: Scaffold(backgroundColor: Colors.black, body: child),
    ),
  );
  await tester.pump();
}

String? get _focused => FocusManager.instance.primaryFocus?.debugLabel;

void main() {
  tearDown(() => debugTvUiOverride = null);

  test('a held Left / Right takes bigger steps the longer it is held', () {
    expect(tvScanStepSecs(Duration.zero), 10);
    expect(tvScanStepSecs(const Duration(seconds: 1)), 10);
    expect(tvScanStepSecs(const Duration(seconds: 2)), 30);
    // Then 1, 2, 3 ... minutes, up to 5.
    expect(tvScanStepSecs(const Duration(seconds: 3)), 60);
    expect(tvScanStepSecs(const Duration(seconds: 5)), 120);
    expect(tvScanStepSecs(const Duration(seconds: 7)), 180);
    expect(tvScanStepSecs(const Duration(seconds: 9)), 240);
    expect(tvScanStepSecs(const Duration(seconds: 11)), 300);
    expect(tvScanStepSecs(const Duration(minutes: 1)), 300);
  });

  test('holding Right crosses a two-hour film in about 12 seconds', () {
    // Android repeats a held key every 50 ms after 400 ms; the player takes
    // one step every 200 ms of those.
    var secs = tvScanStepSecs(Duration.zero);
    var held = const Duration(milliseconds: 400);
    while (secs < 2 * 3600) {
      secs += tvScanStepSecs(held);
      held += const Duration(milliseconds: 200);
    }
    expect(held.inSeconds, inInclusiveRange(10, 13));
  });

  test('subtitle size and timing step like the panel shows them', () {
    expect(tvStepSubtitleScale(1.0, 1), 1.1);
    expect(tvStepSubtitleScale(1.0, -1), 0.9);
    expect(tvStepSubtitleScale(2.0, 1), 2.0);
    expect(tvStepSubtitleScale(0.5, -1), 0.5);
    // A size set elsewhere (desktop slider) steps to the nearest preset.
    expect(tvStepSubtitleScale(1.17, 1), 1.25);
    expect(tvStepSubtitleDelay(0, 1), 0.25);
    expect(tvStepSubtitleDelay(0.25, -1), 0);
    expect(tvStepSubtitleDelay(-0.5, -1), -0.75);
  });

  test('clock labels', () {
    expect(tvClockLabel(const Duration(seconds: 65)), '1:05');
    expect(tvClockLabel(const Duration(hours: 1, minutes: 2, seconds: 3)), '1:02:03');
  });

  group('TV player controls', () {
    late StreamController<Object?> ticks;
    late List<String> calls;
    var playing = true;

    setUp(() {
      ticks = StreamController<Object?>.broadcast();
      calls = [];
      playing = true;
    });
    tearDown(() => ticks.close());

    Widget chrome({
      bool visible = true,
      Duration? pending,
      bool next = true,
      bool other = false,
      FocusNode? tracks,
      Uint8List? pieces,
    }) => TvPlayerChrome(
      visible: visible,
      title: 'Sintel',
      read: () => TvPlaybackClock(
        position: const Duration(minutes: 3),
        duration: const Duration(minutes: 15),
        buffer: const Duration(minutes: 4),
        pieces: pieces,
        playing: playing,
      ),
      ticks: ticks.stream,
      pendingSeek: pending,
      onPlayPause: () => calls.add('playPause'),
      onScrub: (d, repeat) => calls.add('scrub $d${repeat ? ' held' : ''}'),
      onSeekRelative: (s) => calls.add('seek $s'),
      onOpenTracks: () => calls.add('tracks'),
      onInteract: () {},
      onNextEpisode: next ? () => calls.add('next') : null,
      onOtherSource: other ? () => calls.add('other') : null,
      playFocusNode: FocusNode(debugLabel: 'play'),
      tracksFocusNode: tracks,
    );

    testWidgets('the player can put the focus back on Audio & subtitles (after the panel closes)', (tester) async {
      final tracks = FocusNode(debugLabel: 'tracks');
      addTearDown(tracks.dispose);
      await _pumpTv(tester, chrome(tracks: tracks));
      tracks.requestFocus();
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.text('Audio & subtitles'), findsOneWidget);
      await _press(tester, LogicalKeyboardKey.select);
      expect(calls, ['tracks']);
      await tester.pumpWidget(const SizedBox());
    });

    testWidgets('show the title, the times and big buttons for the remote (all fit on a TV)', (tester) async {
      await _pumpTv(tester, chrome(other: true));
      expect(find.text('Sintel'), findsOneWidget);
      expect(find.text('3:00'), findsOneWidget);
      expect(find.text('−12:00'), findsOneWidget);
      expect(find.textContaining('Ends at'), findsOneWidget);
      expect(find.text('Pause'), findsOneWidget);
      // Secondary buttons are icons; each shows its name while focused.
      expect(find.text('Audio & subtitles'), findsNothing);
      expect(find.bySemanticsLabel('Audio & subtitles'), findsOneWidget);
      expect(find.bySemanticsLabel('Next episode'), findsOneWidget);
      expect(find.bySemanticsLabel('Switch source'), findsOneWidget);
      expect(tester.takeException(), isNull);
      final chromeWidget = tester.widget<TvPlayerChrome>(find.byType(TvPlayerChrome));
      chromeWidget.playFocusNode!.requestFocus();
      await tester.pump();
      for (final name in ['Audio & subtitles', 'Next episode', 'Switch source']) {
        while (find.text(name).evaluate().isEmpty) {
          await _press(tester, LogicalKeyboardKey.arrowRight);
        }
        expect(tester.takeException(), isNull, reason: '$name focused');
      }
      await tester.pumpWidget(const SizedBox());
    });

    testWidgets('Up from the buttons goes to the seek bar; there Left / Right scrub, OK plays / pauses, Down goes back',
        (tester) async {
      await _pumpTv(tester, chrome());
      final play = find.byWidgetPredicate((w) => w is TvPlayerChrome).evaluate().single.widget as TvPlayerChrome;
      play.playFocusNode!.requestFocus();
      await tester.pump();
      expect(_focused, 'play');

      await _press(tester, LogicalKeyboardKey.arrowUp);
      expect(_focused, 'tv-seek-bar');
      await _press(tester, LogicalKeyboardKey.arrowLeft);
      await _press(tester, LogicalKeyboardKey.arrowRight);
      await _press(tester, LogicalKeyboardKey.select);
      expect(calls, ['scrub -1', 'scrub 1', 'playPause']);
      // Up on the top control stays there.
      await _press(tester, LogicalKeyboardKey.arrowUp);
      expect(_focused, 'tv-seek-bar');
      await _press(tester, LogicalKeyboardKey.arrowDown);
      expect(_focused, 'play');

      // The buttons: Right walks along the row, OK presses.
      await _press(tester, LogicalKeyboardKey.arrowRight);
      await _press(tester, LogicalKeyboardKey.select);
      await _press(tester, LogicalKeyboardKey.arrowRight);
      await _press(tester, LogicalKeyboardKey.arrowRight);
      await _press(tester, LogicalKeyboardKey.select);
      await _press(tester, LogicalKeyboardKey.arrowRight);
      await _press(tester, LogicalKeyboardKey.select);
      expect(calls.sublist(3), ['seek -10', 'tracks', 'next']);
      await tester.pumpWidget(const SizedBox());
    });

    testWidgets('the seek bar shows the downloaded parts once known, under the read-ahead', (tester) async {
      await _pumpTv(tester, chrome());
      expect(find.byType(DownloadedPartsRail), findsNothing);
      await _pumpTv(tester, chrome(pieces: Uint8List.fromList([255, 0, 0, 128])));
      ticks.add(null);
      await tester.pump();
      expect(find.byType(DownloadedPartsRail), findsOneWidget);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox());
    });

    testWidgets('a seek being chosen shows where it lands', (tester) async {
      await _pumpTv(tester, chrome(pending: const Duration(minutes: 4, seconds: 30)));
      expect(find.text('4:30'), findsOneWidget);
      expect(find.text('+1:30'), findsOneWidget);
      await tester.pumpWidget(const SizedBox());
    });

    testWidgets('hidden controls can not take the focus', (tester) async {
      await _pumpTv(tester, chrome(visible: false));
      final play = find.byWidgetPredicate((w) => w is TvPlayerChrome).evaluate().single.widget as TvPlayerChrome;
      play.playFocusNode!.requestFocus();
      await tester.pump();
      expect(_focused, isNot('play'));
      await tester.pumpWidget(const SizedBox());
    });

    testWidgets('the focus leaving the controls does not keep them up (they could never hide)', (tester) async {
      var interactions = 0;
      final play = FocusNode(debugLabel: 'play');
      final other = FocusNode(debugLabel: 'player');
      addTearDown(play.dispose);
      addTearDown(other.dispose);
      await _pumpTv(
        tester,
        Stack(
          children: [
            Focus(focusNode: other, child: const SizedBox.shrink()),
            TvPlayerChrome(
              visible: true,
              title: 'Sintel',
              read: () => const TvPlaybackClock(position: Duration.zero, duration: Duration(minutes: 1), playing: true),
              ticks: ticks.stream,
              onPlayPause: () {},
              onScrub: (_, _) {},
              onSeekRelative: (_) {},
              onOpenTracks: () {},
              onInteract: () => interactions++,
              playFocusNode: play,
            ),
          ],
        ),
      );
      play.requestFocus();
      await tester.pump();
      expect(interactions, 1);
      other.requestFocus(); // what the player does when it hides the controls
      await tester.pump();
      expect(interactions, 1);
      await tester.pumpWidget(const SizedBox());
    });

    testWidgets('no Next episode button without a next episode', (tester) async {
      await _pumpTv(tester, chrome(next: false));
      expect(find.text('Next episode'), findsNothing);
      await tester.pumpWidget(const SizedBox());
    });
  });

  testWidgets('hidden controls do not rebuild on every player event', (tester) async {
    final ticks = StreamController<Object?>.broadcast();
    addTearDown(ticks.close);
    var reads = 0;
    Widget chromeWith({required bool visible}) => TvPlayerChrome(
      visible: visible,
      title: 'Sintel',
      read: () {
        reads++;
        return const TvPlaybackClock(position: Duration.zero, duration: Duration(minutes: 1), playing: true);
      },
      ticks: ticks.stream,
      onPlayPause: () {},
      onScrub: (_, _) {},
      onSeekRelative: (_) {},
      onOpenTracks: () {},
      onInteract: () {},
    );
    await _pumpTv(tester, chromeWith(visible: false));
    await tester.pump(const Duration(milliseconds: 300));
    expect(ticks.hasListener, isFalse);
    reads = 0;
    for (var i = 0; i < 10; i++) {
      ticks.add(null);
      await tester.pump();
    }
    expect(reads, 0);
    await _pumpTv(tester, chromeWith(visible: true));
    expect(ticks.hasListener, isTrue);
    reads = 0;
    ticks.add(null);
    await tester.pump();
    expect(reads, greaterThan(0));
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('inside the player the remote never lands on the player itself (an invisible full-screen stop)',
      (tester) async {
    // The player wraps everything in its own focus node for its key handling,
    // as PlayerScreen does; the D-pad search looks at the whole screen.
    debugTvUiOverride = true;
    final root = newPlayerFocusNode();
    final play = FocusNode(debugLabel: 'play');
    final ticks = StreamController<Object?>.broadcast();
    addTearDown(root.dispose);
    addTearDown(play.dispose);
    addTearDown(ticks.close);
    var panel = false;
    late StateSetter setOuter;
    await _pumpTv(
      tester,
      Focus(
        focusNode: root,
        child: StatefulBuilder(
          builder: (context, set) {
            setOuter = set;
            return Stack(
              fit: StackFit.expand,
              children: [
                TvPlayerChrome(
                  visible: !panel,
                  title: 'Sintel',
                  read: () => const TvPlaybackClock(position: Duration.zero, duration: Duration(minutes: 1), playing: true),
                  ticks: ticks.stream,
                  onPlayPause: () {},
                  onScrub: (_, _) {},
                  onSeekRelative: (_) {},
                  onOpenTracks: () {},
                  onInteract: () {},
                  playFocusNode: play,
                ),
                if (panel)
                  Positioned(
                    top: 0,
                    right: 0,
                    bottom: 0,
                    width: 400,
                    child: TvTracksPanel(
                      subtitles: [
                        TvTrackOption(title: 'Off', selected: true, onSelect: () {}),
                        TvTrackOption(title: '1 · English', selected: false, onSelect: () {}),
                      ],
                      audio: const [],
                      subScale: 1,
                      subDelaySecs: 0,
                      onChangeSubScale: (_) {},
                      onChangeSubDelay: (_) {},
                    ),
                  ),
              ],
            );
          },
        ),
      ),
    );
    play.requestFocus();
    await tester.pump();
    for (var i = 0; i < 6; i++) {
      await _press(tester, LogicalKeyboardKey.arrowRight);
    }
    expect(_focused, isNot('player'), reason: 'Right past the last button');
    play.requestFocus();
    await tester.pump();
    await _press(tester, LogicalKeyboardKey.arrowUp);
    expect(_focused, 'tv-seek-bar');

    setOuter(() => panel = true);
    await tester.pump(const Duration(milliseconds: 300));
    await _press(tester, LogicalKeyboardKey.arrowLeft);
    expect(FocusManager.instance.primaryFocus?.context?.findAncestorWidgetOfExactType<TvTracksPanel>(), isNotNull,
        reason: 'Left inside the panel');
    await tester.pumpWidget(const SizedBox());
  });

  group('TV subtitles & audio panel', () {
    testWidgets('opens on the current subtitle; OK picks; Left / Right change size and timing', (tester) async {
      final picked = <String>[];
      final scales = <double>[];
      final delays = <double>[];
      final boosts = <DialogueBoost>[];
      final audioDelays = <num>[];
      await _pumpTv(
        tester,
        Align(
          alignment: Alignment.centerRight,
          child: SizedBox(
            width: 400,
            child: TvTracksPanel(
              subtitles: [
                TvTrackOption(title: 'Off', selected: false, onSelect: () => picked.add('off')),
                TvTrackOption(title: '1 · English', selected: true, onSelect: () => picked.add('en')),
                TvTrackOption(title: '2 · German', selected: false, onSelect: () => picked.add('de')),
              ],
              audio: [TvTrackOption(title: '1 · English · 5.1', selected: true, onSelect: () => picked.add('audio'))],
              dialogueBoost: DialogueBoost.medium,
              onChangeDialogueBoost: boosts.add,
                onChangeAudioDelay: audioDelays.add,
              subScale: 1.0,
              subDelaySecs: 0,
              onChangeSubScale: scales.add,
              onChangeSubDelay: delays.add,
            ),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 300));
      expect(find.text('Audio & subtitles'), findsOneWidget);
      // The focus starts on the subtitle that is on.
      await _press(tester, LogicalKeyboardKey.select);
      expect(picked, ['en']);
      await _press(tester, LogicalKeyboardKey.arrowDown);
      await _press(tester, LogicalKeyboardKey.select);
      expect(picked, ['en', 'de']);

      // Above the subtitle list: the subtitle look, then Audio at the top.
      await _press(tester, LogicalKeyboardKey.arrowUp); // English
      await _press(tester, LogicalKeyboardKey.arrowUp); // Off
      await _press(tester, LogicalKeyboardKey.arrowUp); // Subtitle timing
      await _press(tester, LogicalKeyboardKey.arrowLeft);
      expect(delays, [-0.25]);
      await _press(tester, LogicalKeyboardKey.arrowUp); // Subtitle size
      await _press(tester, LogicalKeyboardKey.arrowRight);
      await _press(tester, LogicalKeyboardKey.arrowRight);
      expect(scales, [1.1, 1.1]);
      await _press(tester, LogicalKeyboardKey.select); // OK resets
      expect(scales.last, 1.0);
      await _press(tester, LogicalKeyboardKey.arrowUp); // Audio
      await _press(tester, LogicalKeyboardKey.select);
      expect(picked.last, 'audio');
      expect(
        tester.getTopLeft(find.text('1 · English · 5.1')).dy,
        lessThan(tester.getTopLeft(find.text('Off', skipOffstage: false)).dy),
        reason: 'Audio sits above the subtitle list',
      );
      await _press(tester, LogicalKeyboardKey.arrowUp); // Dialogue boost scrolls Off out of view.
      await _press(tester, LogicalKeyboardKey.arrowRight);
      await _press(tester, LogicalKeyboardKey.arrowLeft);
      await _press(tester, LogicalKeyboardKey.select);
      expect(boosts, [DialogueBoost.high, DialogueBoost.low, DialogueBoost.off]);
      await _press(tester, LogicalKeyboardKey.arrowUp);
      await _press(tester, LogicalKeyboardKey.arrowLeft);
      await _press(tester, LogicalKeyboardKey.arrowRight);
      await _press(tester, LogicalKeyboardKey.select);
      expect(audioDelays, [-50, 50, 0]);
      // The focus does not leave the panel.
      await _press(tester, LogicalKeyboardKey.arrowLeft);
      await _press(tester, LogicalKeyboardKey.arrowDown);
      expect(FocusManager.instance.primaryFocus?.context?.findAncestorWidgetOfExactType<TvTracksPanel>(), isNotNull);
      await tester.pumpWidget(const SizedBox());
    });

    testWidgets('every row keeps a gap to the next', (tester) async {
      // Real TV: the Audio delay and Dialogue boost cards ran into one.
      TvTrackOption track(String id, {bool selected = false}) =>
          TvTrackOption(title: id, selected: selected, onSelect: () {});
      await _pumpTv(
        tester,
        Align(
          alignment: Alignment.centerRight,
          child: SizedBox(
            width: 400,
            child: TvTracksPanel(
              subtitles: [track('Off'), track('Track 1', selected: true)],
              audio: [track('Audio 1'), track('Audio 2')],
              dialogueBoost: DialogueBoost.off,
              onChangeDialogueBoost: (_) {},
              onChangeAudioDelay: (_) {},
              subScale: 1.0,
              subDelaySecs: 0,
              onChangeSubScale: (_) {},
              onChangeSubDelay: (_) {},
            ),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 300));
      final rows = tester.widgetList<TvPanelRow>(find.byType(TvPanelRow, skipOffstage: false)).toList();
      expect(rows.length, greaterThanOrEqualTo(8));
      final rects = [
        for (final row in rows) tester.getRect(find.byWidget(row, skipOffstage: false)),
      ]..sort((a, b) => a.top.compareTo(b.top));
      for (var i = 1; i < rects.length; i++) {
        expect(rects[i].top - rects[i - 1].bottom, greaterThanOrEqualTo(6),
            reason: 'row $i touches the row above');
      }
      await tester.pumpWidget(const SizedBox());
    });

    testWidgets('the focused row is never cut off at its sides', (tester) async {
      // Real TV: Off lost its left and right edge while highlighted.
      TvTrackOption track(String id, {bool selected = false}) =>
          TvTrackOption(title: id, selected: selected, onSelect: () {});
      await _pumpTv(
        tester,
        Align(
          alignment: Alignment.centerRight,
          child: SizedBox(
            width: 400,
            child: TvTracksPanel(
              subtitles: [track('Off', selected: true), track('Track 1'), track('Track 2'), track('Track 3')],
              audio: [track('Audio 1'), track('Audio 2'), track('Audio 3')],
              dialogueBoost: DialogueBoost.off,
              onChangeDialogueBoost: (_) {},
              onChangeAudioDelay: (_) {},
              subScale: 1.0,
              subDelaySecs: 0,
              onChangeSubScale: (_) {},
              onChangeSubDelay: (_) {},
            ),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 300));
      expectFocusedRowNotCut(tester);
      // Rows still end below the panel's title and above its key hints.
      final visible = focusedRowOnScreen(tester).visible;
      expect(visible.top, greaterThanOrEqualTo(tester.getRect(find.text('Audio & subtitles')).bottom));
      expect(visible.bottom, lessThanOrEqualTo(tester.getRect(find.byType(TvKeyHints)).top));
      await tester.pumpWidget(const SizedBox());
    });

    testWidgets('a current subtitle far down the list still gets the focus', (tester) async {
      // Three audio tracks push the subtitle list below the first screen:
      // the selected row must still be built and focused, or the remote does
      // nothing until Back.
      final picked = <String>[];
      TvTrackOption track(String id, {bool selected = false}) =>
          TvTrackOption(title: id, selected: selected, onSelect: () => picked.add(id));
      await _pumpTv(
        tester,
        Align(
          alignment: Alignment.centerRight,
          child: SizedBox(
            width: 400,
            child: TvTracksPanel(
              subtitles: [track('Off'), track('Track 1'), track('Track 2'), track('Track 3', selected: true)],
              audio: [track('Audio 1'), track('Audio 2'), track('Audio 3')],
              dialogueBoost: DialogueBoost.off,
              onChangeDialogueBoost: (_) {},
              onChangeAudioDelay: (_) {},
              subScale: 1.0,
              subDelaySecs: 0,
              onChangeSubScale: (_) {},
              onChangeSubDelay: (_) {},
            ),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 300));
      expect(FocusManager.instance.primaryFocus?.context?.findAncestorWidgetOfExactType<TvTracksPanel>(), isNotNull);
      expect(tester.getRect(find.text('Track 3')).bottom, lessThanOrEqualTo(540));
      await _press(tester, LogicalKeyboardKey.select);
      expect(picked, ['Track 3']);
      await _press(tester, LogicalKeyboardKey.arrowUp);
      await _press(tester, LogicalKeyboardKey.select);
      expect(picked, ['Track 3', 'Track 2']);
      await tester.pumpWidget(const SizedBox());
    });
  });
}
