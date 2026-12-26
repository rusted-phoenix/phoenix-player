// A video whose saved spot lies behind its end, in the real libmpv: skipped where there is
// none (it comes with a build of the Windows app).

import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:media_kit/media_kit.dart';
import 'package:phoenix/features/player/application/resume_point.dart';

/// 60 seconds of silence.
File _clip(Directory dir) {
  const rate = 8000, bytes = rate * 60;
  final head = BytesBuilder();
  void u32(int v) => head.add(Uint8List(4)..buffer.asByteData().setUint32(0, v, Endian.little));
  void u16(int v) => head.add(Uint8List(2)..buffer.asByteData().setUint16(0, v, Endian.little));
  head.add('RIFF'.codeUnits);
  u32(36 + bytes);
  head.add('WAVEfmt '.codeUnits);
  u32(16);
  u16(1); // PCM
  u16(1); // mono
  u32(rate);
  u32(rate);
  u16(1);
  u16(8);
  head.add('data'.codeUnits);
  u32(bytes);
  head.add(Uint8List(bytes)..fillRange(0, bytes, 128));
  return File('${dir.path}/silence.wav')..writeAsBytesSync(head.takeBytes());
}

String? _libmpv() => [
  for (final build in ['Release', 'Debug']) '${Directory.current.path}/build/windows/x64/runner/$build/libmpv-2.dll',
].where((path) => File(path).existsSync()).firstOrNull;

void main() {
  final mpv = _libmpv();
  late Directory dir;
  late String clip;
  setUpAll(() {
    if (mpv == null) return;
    // In debug builds media_kit reads the address of its players from this file, for hot
    // restarts. One left by an older process with the same id crashes this one.
    final old = File('${Directory.systemTemp.path}/com.alexmercerind.media_kit.NativeReferenceHolder.$pid');
    if (old.existsSync()) old.deleteSync();
    MediaKit.ensureInitialized(libmpv: mpv);
    dir = Directory.systemTemp.createTempSync('phoenix-start-over');
    clip = _clip(dir).path;
  });
  tearDownAll(() {
    if (mpv != null) dir.deleteSync(recursive: true);
  });

  Future<Player> newPlayer() async {
    final player = Player();
    addTearDown(player.dispose);
    await (player.platform! as NativePlayer).setProperty('ao', 'null');
    return player;
  }

  /// Waits until [condition] holds, but not for long.
  Future<void> until(FutureOr<bool> Function() condition) async {
    for (var i = 0; i < 250 && !await condition(); i++) {
      await Future<void>.delayed(const Duration(milliseconds: 20));
    }
  }

  // How long it takes until the app reacts: the player is at the end long before 150 ms.
  for (final late in const [Duration.zero, Duration(milliseconds: 150)]) {
    for (final paused in const [false, true]) {
      test('starts over ${late.inMilliseconds} ms after the duration is known, paused: $paused', () async {
        final player = await newPlayer();
        final resume = ResumePoint();
        var started = 0;
        final sub = player.stream.duration.listen((duration) async {
          if (resume.check(duration) != ResumeCheck.startOver) return;
          started++;
          await Future<void>.delayed(late);
          await resume.startOver(() => openAtStart(player, clip));
        });
        addTearDown(sub.cancel);
        final ends = <bool>[];
        final completed = player.stream.completed.listen((end) {
          if (end && resume.trusted) ends.add(end);
        });
        addTearDown(completed.cancel);

        await openToResume(player, clip, resume.open(500));
        if (paused) await player.pause();
        await until(() => started > 0 && resume.trusted && player.state.duration > Duration.zero);
        await until(() => paused || player.state.position > Duration.zero);
        expect(started, 1);
        expect(resume.trusted, isTrue);
        expect(ends, isEmpty, reason: 'it was not watched');
        expect(player.state.playing, !paused);
        expect(player.state.position, lessThan(const Duration(seconds: 2)));
        expect(player.state.position > Duration.zero, !paused);
        await until(() => player.state.tracks.audio.length > 2);
        expect(player.state.tracks.audio, hasLength(3), reason: 'auto, none and the one there is');

        // The viewer's first jump counts, wherever it goes.
        await player.seek(const Duration(seconds: 42));
        await until(() => player.state.position > const Duration(seconds: 41));
        expect(resume.trusted, isTrue);
        expect(player.state.position.inSeconds, inInclusiveRange(41, 45));

        // At the real end it stops as ever.
        if (paused) return;
        await player.seek(const Duration(milliseconds: 59800));
        await until(() => player.state.completed);
        expect(ends, [true]);
        Future<bool> stopped() async => await (player.platform! as NativePlayer).getProperty('pause') == 'yes';
        await until(stopped);
        expect(await stopped(), isTrue);
      }, skip: mpv == null ? 'needs libmpv' : false);
    }
  }
}
