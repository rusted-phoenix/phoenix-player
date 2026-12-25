import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/resume_point.dart';

const _film = Duration(minutes: 30);

void main() {
  test('a video goes on where it was stopped', () {
    final resume = ResumePoint();
    expect(resume.open(900), const Duration(minutes: 15));
    expect(resume.trusted, isFalse, reason: 'the length is not known yet');
    expect(resume.openedAt, const Duration(minutes: 15));
    expect(resume.check(_film), ResumeCheck.resumed);
    expect(resume.trusted, isTrue);
    expect(resume.check(_film), ResumeCheck.nothing, reason: 'the duration is reported more than once');
  });

  test('nothing to resume opens at the start', () {
    final resume = ResumePoint();
    for (final secs in [null, 0, 1]) {
      expect(resume.open(secs), isNull);
      expect(resume.trusted, isTrue);
      expect(resume.check(_film), ResumeCheck.nothing);
    }
  });

  test('a shorter cut starts over and its false end is not believed', () async {
    for (final secs in [5000, 1800, 1790]) {
      final resume = ResumePoint();
      resume.open(secs);
      expect(resume.check(_film), ResumeCheck.startOver);
      expect(resume.trusted, isFalse);
      final opened = Completer<void>();
      final done = resume.startOver(() => opened.future);
      expect(resume.trusted, isFalse, reason: 'the player still tells the false end');
      expect(resume.startingOver, isTrue);
      expect(resume.check(_film), ResumeCheck.nothing, reason: 'it starts over once');
      opened.complete();
      await done;
      // From here on every position counts, wherever the viewer jumps first.
      expect(resume.trusted, isTrue);
      expect(resume.startingOver, isFalse);
    }
  });

  test('a clip of a few seconds starts over too', () {
    final resume = ResumePoint();
    resume.open(9);
    expect(resume.check(const Duration(seconds: 10)), ResumeCheck.startOver);
  });

  test('a file that cannot be opened again is believed all the same', () async {
    final resume = ResumePoint();
    resume.open(5000);
    resume.check(_film);
    await expectLater(resume.startOver(() async => throw StateError('gone')), throwsStateError);
    expect(resume.trusted, isTrue);
  });

  test('another file opened meanwhile keeps its own resume point', () async {
    final resume = ResumePoint();
    resume.open(5000);
    resume.check(_film);
    final opened = Completer<void>();
    final done = resume.startOver(() => opened.future);
    resume.open(900);
    opened.complete();
    await done;
    expect(resume.trusted, isFalse);
    expect(resume.check(_film), ResumeCheck.resumed);
  });

  test('a duration of zero says nothing', () {
    final resume = ResumePoint();
    resume.open(900);
    expect(resume.check(Duration.zero), ResumeCheck.nothing);
    expect(resume.check(_film), ResumeCheck.resumed);
  });

  test('the next file starts clean', () {
    final resume = ResumePoint();
    resume.open(5000);
    resume.check(_film);
    resume.open(null);
    expect(resume.trusted, isTrue);
  });
}
