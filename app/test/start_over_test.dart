// A video whose saved spot lies behind its end, in the real libmpv: skipped where there is
// none (it comes with a build of the Windows app). And one whose stream breaks off midway.

import 'dart:async';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:media_kit/media_kit.dart';
import 'package:phoenix/features/player/application/resume_point.dart';
import 'package:phoenix/features/player/application/stall_monitor.dart';
import 'package:phoenix/features/player/application/track_labels.dart';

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

  test('goes on where the stream broke off once the rest is there', () async {
    final file = File(clip).readAsBytesSync();
    // The first 20 of the 60 seconds; then the connection ends.
    const some = 44 + 8000 * 20;
    var all = false;
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() => server.close(force: true));
    server.listen((request) async {
      final range = RegExp(r'bytes=(\d+)-').firstMatch(request.headers.value('range') ?? '');
      final from = int.parse(range?.group(1) ?? '0');
      final response = request.response
        ..statusCode = HttpStatus.partialContent
        ..headers.contentType = ContentType('audio', 'wav')
        ..headers.set('Accept-Ranges', 'bytes')
        ..headers.set('Content-Range', 'bytes $from-${file.length - 1}/${file.length}')
        ..contentLength = file.length - from;
      final to = all ? file.length : some;
      if (from < to) response.add(Uint8List.sublistView(file, from, to));
      try {
        await response.close();
      } catch (_) {
        // Less than announced: that is the break.
      }
    });
    final url = 'http://127.0.0.1:${server.port}/silence.wav';
    final player = await newPlayer();
    // Give up at the first break instead of trying again for a while.
    await (player.platform! as NativePlayer).setProperty('stream-lavf-o', 'reconnect=0');
    final resume = ResumePoint();
    final sub = player.stream.duration.listen(resume.check);
    addTearDown(sub.cancel);

    await openToResume(player, url, resume.open(15));
    await until(() => player.state.completed);
    expect(player.state.completed, isTrue, reason: 'mpv calls that an end');
    final at = player.state.position.inSeconds;
    expect(at, inInclusiveRange(18, 20));
    expect(
      VideoEndCheck().check(positionSecs: at, durationSecs: player.state.duration.inSeconds, complete: false),
      VideoEnd.brokeOff,
    );

    all = true;
    await openToResume(player, url, resume.open(at));
    await until(() => resume.trusted && player.state.position.inSeconds > at);
    expect(player.state.playing, isTrue);
    expect(player.state.completed, isFalse);
    expect(player.state.position.inSeconds, inInclusiveRange(at, at + 5));
  }, skip: mpv == null ? 'needs libmpv' : false);

  test('waits when it opens a file where there is nothing yet', () async {
    final file = File(clip).readAsBytesSync();
    const some = 44 + 8000 * 20;
    final missing = Completer<void>();
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() => server.close(force: true));
    server.listen((request) async {
      final range = RegExp(r'bytes=(\d+)-').firstMatch(request.headers.value('range') ?? '');
      final from = int.parse(range?.group(1) ?? '0');
      final response = request.response
        ..bufferOutput = false
        ..statusCode = HttpStatus.partialContent
        ..headers.contentType = ContentType('audio', 'wav')
        ..headers.set('Accept-Ranges', 'bytes')
        ..headers.set('Content-Range', 'bytes $from-${file.length - 1}/${file.length}')
        ..contentLength = file.length - from;
      try {
        if (from < some) response.add(Uint8List.sublistView(file, from, some));
        await missing.future;
        response.add(Uint8List.sublistView(file, from < some ? some : from));
        await response.close();
      } catch (_) {
        // The player went elsewhere.
      }
    });
    final player = await newPlayer();
    await openToResume(player, 'http://127.0.0.1:${server.port}/silence.wav', const Duration(seconds: 40));
    await until(() => player.state.duration > Duration.zero);
    await Future<void>.delayed(const Duration(milliseconds: 300));
    expect(player.state.playing, isTrue);
    expect(player.state.buffering, isFalse, reason: 'media_kit does not notice');
    expect(await waitsForData(player), isTrue);
    await player.pause();
    expect(await waitsForData(player), isFalse, reason: 'paused');
    await player.play();
    missing.complete();
    await until(() => player.state.position.inSeconds > 40);
    expect(player.state.position.inSeconds, greaterThan(40));
    expect(await waitsForData(player), isFalse);
  }, skip: mpv == null ? 'needs libmpv' : false);

  test('opens a file it gave up on once there is data', () async {
    var there = false;
    final file = File(clip).readAsBytesSync();
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() => server.close(force: true));
    server.listen((request) {
      request.response.contentLength = file.length;
      if (there) request.response.add(file);
      unawaited(request.response.close().then((_) {}, onError: (_) {}));
    });
    final player = await newPlayer();
    final native = player.platform! as NativePlayer;
    await native.setProperty('stream-lavf-o', 'reconnect=0');
    final gaveUp = GaveUpCheck();
    Future<bool> openAgain(int downloaded) async =>
        gaveUp.openAgain(idle: await native.getProperty('idle-active') == 'yes', downloaded: downloaded);

    await openToResume(player, 'http://127.0.0.1:${server.port}/silence.wav', null);
    await until(() async => await native.getProperty('idle-active') == 'yes');
    expect(player.state.playing, isTrue, reason: 'nothing tells the app');
    expect([for (var i = 0; i < 10; i++) await openAgain(0)], everyElement(isFalse));
    there = true;
    expect(await openAgain(1), isTrue);
    await openToResume(player, 'http://127.0.0.1:${server.port}/silence.wav', null);
    await until(() => player.state.position > Duration.zero);
    expect(player.state.position, greaterThan(Duration.zero));
    expect(await openAgain(2), isFalse);
  }, skip: mpv == null ? 'needs libmpv' : false);

  test('a subtitle file is shown again when the video is opened again', () async {
    final subtitle = File('${dir.path}/words.srt')..writeAsStringSync('1\n00:00:01,000 --> 00:01:00,000\nWords\n');
    final player = await newPlayer();
    final native = player.platform! as NativePlayer;
    await openToResume(player, clip, const Duration(seconds: 15));
    await until(() => player.state.duration > Duration.zero);
    await player.setSubtitleTrack(SubtitleTrack.uri(subtitle.path));
    expect(await native.getProperty('current-tracks/sub/external-filename'), subtitle.path);

    Future<void> openAgain() async {
      await openToResume(player, clip, const Duration(seconds: 20));
      await until(() => player.state.duration > Duration.zero);
    }

    await openAgain();
    expect(await native.getProperty('track-list/count'), '1', reason: 'mpv forgets it');
    final before = MpvTrackFacts(
      externalSubIds: const {'1'},
      externalSubFiles: {'1': subtitle.path},
      selectedAudioId: '1',
      selectedSubId: '1',
    );
    await reselectTracks(player, before);
    expect(await native.getProperty('current-tracks/sub/external-filename'), subtitle.path);
    expect(await native.getProperty('aid'), '1');

    await openAgain();
    await reselectTracks(player, const MpvTrackFacts(selectedAudioId: '1'));
    expect(await native.getProperty('sid'), 'no');
  }, skip: mpv == null ? 'needs libmpv' : false);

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
