import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/resume_point.dart';

const _film = Duration(minutes: 30);

void main() {
  test('a video goes on where it was stopped', () {
    final resume = ResumePoint();
    expect(resume.open(900), const Duration(minutes: 15));
    expect(resume.trusts(const Duration(minutes: 15)), isFalse, reason: 'the length is not known yet');
    expect(resume.openedAt, const Duration(minutes: 15));
    expect(resume.check(_film), ResumeCheck.resumed);
    expect(resume.trusts(const Duration(minutes: 15)), isTrue);
    expect(resume.check(_film), ResumeCheck.nothing, reason: 'the duration is reported more than once');
  });

  test('nothing to resume opens at the start', () {
    final resume = ResumePoint();
    for (final secs in [null, 0, 1]) {
      expect(resume.open(secs), isNull);
      expect(resume.trusts(Duration.zero), isTrue);
      expect(resume.check(_film), ResumeCheck.nothing);
    }
  });

  test('a shorter cut starts over and its false end is not believed', () {
    // What mpv reports for a file opened behind its end: first the spot itself, then the end.
    for (final secs in [5000, 1800, 1790]) {
      final resume = ResumePoint();
      resume.open(secs);
      expect(resume.trusts(Duration(seconds: secs)), isFalse);
      expect(resume.check(_film), ResumeCheck.startOver);
      expect(resume.trusts(Duration(seconds: secs)), isFalse);
      expect(resume.trusts(_film), isFalse);
      expect(resume.trusts(Duration.zero), isFalse, reason: 'no position yet');
      // Playing from the beginning: from now on everything counts, the real end too.
      expect(resume.trusts(const Duration(milliseconds: 40)), isTrue);
      expect(resume.trusts(_film), isTrue);
    }
  });

  test('a clip of a few seconds starts over too', () {
    final resume = ResumePoint();
    resume.open(9);
    expect(resume.check(const Duration(seconds: 10)), ResumeCheck.startOver);
    expect(resume.trusts(const Duration(seconds: 10)), isFalse);
    expect(resume.trusts(const Duration(milliseconds: 40)), isTrue);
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
    expect(resume.trusts(_film), isTrue);
  });
}
