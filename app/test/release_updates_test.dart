import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/release.dart';
import 'package:phoenix/src/rust/api/types.dart';

final _today = DateTime(2026, 12, 24, 15, 30);

ReleaseItem _on(int year, int month, int day, {int revision = 0}) => ReleaseItem(
  date: '$year-${'$month'.padLeft(2, '0')}-${'$day'.padLeft(2, '0')}',
  inTheMaking: false,
  outFrom: calendarDay(DateTime(year, month, day)),
  revision: revision,
);

ReleaseItem _in(int year, {int revision = 0}) =>
    ReleaseItem(inTheMaking: false, outFrom: calendarDay(DateTime(year)), revision: revision);

MovieItem _movie(String id, {ReleaseItem? release, int? year = 2026}) => MovieItem(
  imdbId: id,
  title: id,
  year: year,
  release: release,
  synopsis: '',
  genres: const [],
  directors: const [],
  cast: const [],
  sources: const [],
);

void main() {
  late ProviderContainer container;
  late FreshReleases fresh;

  setUp(() {
    container = ProviderContainer(overrides: [clockProvider.overrideWithValue(() => _today)]);
    fresh = container.read(freshReleasesProvider.notifier);
  });
  tearDown(() => container.dispose());

  group('the newest answer counts', () {
    const id = 'tt1';
    ReleaseItem? shown(ReleaseItem? listed) =>
        fresh.resolve(id, listed, container.read(freshReleasesProvider)[id]);
    Future<void> hear(ReleaseItem? listed) {
      fresh.hear((id: id, listed: listed), calendarDay(_today));
      return Future<void>.value();
    }

    test('a page that took its day from a list follows the next list', () async {
      final first = _on(2026, 12, 1, revision: 2);
      fresh.note(_movie(id, release: first), listed: first);
      for (final next in [_on(2027, 3, 5, revision: 3), _on(2026, 12, 18, revision: 4), _on(2027, 1, 1, revision: 5)]) {
        await hear(next);
        expect(shown(first), next);
        expect(shown(next), next);
        // The page is still open with what it was given.
        fresh.note(_movie(id, release: first), listed: first);
        expect(shown(first), next);
      }
    });

    test('in whatever order answers arrive', () async {
      final answers = [
        _in(2027, revision: 2),
        _on(2027, 3, 5, revision: 3),
        _on(2026, 12, 18, revision: 4),
        const ReleaseItem(inTheMaking: true, outFrom: 0x7fffffff, revision: 1),
      ];
      for (final first in answers) {
        for (final second in answers) {
          for (final paged in [true, false]) {
            container.invalidate(freshReleasesProvider);
            fresh = container.read(freshReleasesProvider.notifier);
            await hear(first);
            paged ? fresh.note(_movie(id, release: second), listed: first) : await hear(second);
            final newest = first.revision > second.revision ? first : second;
            for (final own in [null, first, second]) {
              expect(shown(own), newest, reason: '$first, $second, $own, $paged');
            }
          }
        }
      }
    });

    test('also when it says the movie is long out', () async {
      await hear(_in(2027, revision: 2));
      expect(shown(null), _in(2027, revision: 2));
      await hear(_on(2026, 2, 6, revision: 3));
      expect(shown(_in(2027, revision: 2)), _on(2026, 2, 6, revision: 3));
      // Nothing was said about this one before, so there is nothing to put right.
      fresh.hear((id: 'tt2', listed: _on(2026, 2, 6, revision: 3)), calendarDay(_today));
      await Future<void>.value();
      expect(container.read(freshReleasesProvider).keys, [id]);
    });
  });

  group('what Rust learns by itself', () {
    late List<Completer<ReleaseNewsItem>> waits;
    late List<int> seen;

    /// An app that waits for news; each [tell] answers it once.
    ProviderContainer listening() {
      waits = [];
      seen = [];
      final c = ProviderContainer(
        overrides: [
          clockProvider.overrideWithValue(() => _today),
          releaseNewsProvider.overrideWithValue((from) {
            seen.add(from);
            waits.add(Completer());
            return waits.last.future;
          }),
        ],
      );
      addTearDown(c.dispose);
      return c;
    }

    Future<void> tell(Map<String, ReleaseItem> news, int number) async {
      waits.last.complete(
        ReleaseNewsItem(
          seen: number,
          movies: [for (final MapEntry(key: id, value: r) in news.entries) MovieReleaseNews(imdbId: id, release: r)],
        ),
      );
      for (var i = 0; i < 4; i++) {
        await Future<void>.delayed(Duration.zero);
      }
    }

    testWidgets('reaches a poster on screen, both ways', (tester) async {
      final c = listening();
      final built = <String, int>{};
      ReleaseItem? shown;
      Widget poster(String id, ReleaseItem? listed) => Consumer(
        builder: (context, ref, _) {
          built[id] = (built[id] ?? 0) + 1;
          final release = watchRelease(ref, (id: id, listed: listed));
          if (id == 'tt1') shown = release;
          return const SizedBox();
        },
      );
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: c,
          child: Column(children: [poster('tt1', _in(2026, revision: 1)), poster('tt2', _in(2026, revision: 1))]),
        ),
      );
      final today = calendarDay(_today);
      expect(isUpcoming(shown, today), isFalse);

      Future<void> hears(ReleaseItem release) async {
        await tester.runAsync(() => tell({'tt1': release}, release.revision));
        await tester.pump();
      }

      await hears(_on(2027, 3, 5, revision: 7));
      expect(shown, _on(2027, 3, 5, revision: 7));
      await hears(_on(2026, 12, 18, revision: 9));
      expect(shown, _on(2026, 12, 18, revision: 9));
      await hears(const ReleaseItem(inTheMaking: true, outFrom: 1 << 30, revision: 11));
      expect(isUpcoming(shown, today), isTrue);
      // Nothing is known about it any more: that is an answer, too.
      await hears(const ReleaseItem(inTheMaking: false, outFrom: 0, revision: 12));
      expect(isUpcoming(shown, today), isFalse);

      expect(built['tt2'], 1, reason: 'the others have nothing to do');
      expect(seen, [0, 7, 9, 11, 12], reason: 'it goes on from what it knows');
      await tester.pumpWidget(const SizedBox());
      c.dispose();
    });

    test('ends with the app, and with an error', () async {
      final c = listening();
      c.read(freshReleasesProvider);
      expect(waits, hasLength(1));
      c.dispose();
      await tell({'tt1': _on(2027, 3, 5, revision: 7)}, 7);
      expect(waits, hasLength(1));

      final other = listening()..read(freshReleasesProvider);
      waits.last.completeError(StateError('closed'));
      await Future<void>.delayed(Duration.zero);
      expect(waits, hasLength(1));
      expect(other.read(freshReleasesProvider), isEmpty);
    });
  });
}
