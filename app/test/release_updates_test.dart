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

/// Suggestions as Rust gives them: the first [length] films that are out by what
/// it knows ([news]) at the moment it is asked, each with that knowledge. An
/// answer can take until [hold] is completed.
class _Rust {
  _Rust(this.films, {this.length = 3});

  final List<String> films;
  final int length;
  final news = <String, ReleaseItem>{};
  var asked = 0;
  Completer<void>? hold;

  Future<List<MovieItem>> row() async {
    asked++;
    final today = calendarDay(_today);
    final out = films.where((id) => !isUpcoming(news[id], today)).take(length);
    final answer = [for (final id in out) _movie(id, release: news[id] ?? _in(2026, revision: 1))];
    await hold?.future;
    return answer;
  }
}

void main() {
  late ProviderContainer container;
  late FreshReleases fresh;
  late _Rust rust;
  final row = FutureProvider<List<MovieItem>>((ref) => loadReleased(ref, rust.row, (m) => m));

  setUp(() {
    container = ProviderContainer(overrides: [clockProvider.overrideWithValue(() => _today)]);
    fresh = container.read(freshReleasesProvider.notifier);
    rust = _Rust([for (var i = 1; i <= 9; i++) 'tt$i']);
  });
  tearDown(() => container.dispose());

  List<String> ids(List<MovieItem> movies) => [for (final m in movies) m.imdbId];

  /// Rust hears about [id] and the page or list that asked tells the app.
  void learn(String id, ReleaseItem release) {
    rust.news[id] = release;
    fresh.note(_movie(id, release: release));
  }

  Future<List<String>> settled() async {
    for (var i = 0; i < 4; i++) {
      await container.pump();
    }
    return ids(await container.read(row.future));
  }

  group('a row of suggestions', () {
    test('has no upcoming movie, whenever its date is learned', () async {
      for (final when in ['before', 'during', 'just before the end', 'after']) {
        container.invalidate(freshReleasesProvider);
        rust = _Rust(rust.films)..hold = Completer();
        final seen = <List<String>>[];
        final sub = container.listen(row, (_, next) {
          if (next is AsyncData<List<MovieItem>>) seen.add(ids(next.value));
        });
        container.invalidate(row);
        if (when == 'before') learn('tt1', _on(2027, 3, 5, revision: 2));
        final first = container.read(row.future);
        await Future<void>.value();
        if (when == 'during') learn('tt1', _on(2027, 3, 5, revision: 2));
        await Future<void>.delayed(Duration.zero);
        if (when == 'just before the end') learn('tt1', _on(2027, 3, 5, revision: 2));
        rust.hold!.complete();
        await first;
        if (when == 'after') learn('tt1', _on(2027, 3, 5, revision: 2));
        expect(await settled(), ['tt2', 'tt3', 'tt4'], reason: when);
        expect(rust.asked, lessThanOrEqualTo(2), reason: when);
        if (when != 'after') {
          expect(seen, everyElement(isNot(contains('tt1'))), reason: '$when: never shown');
        }
        expect(seen, everyElement(isNotEmpty), reason: when);
        sub.close();
      }
    });

    test('takes several news at once, and those that come while it asks again', () async {
      container.listen(row, (_, _) {});
      rust.hold = Completer();
      final first = container.read(row.future);
      learn('tt1', _on(2027, 3, 5, revision: 2));
      learn('tt3', _on(2027, 1, 14, revision: 3));
      final again = Completer<void>();
      final held = rust.hold!;
      rust.hold = again;
      held.complete();
      await Future<void>.delayed(Duration.zero);
      expect(rust.asked, 2);
      learn('tt4', _in(2028, revision: 4));
      rust.hold = null;
      again.complete();
      expect(ids(await first), ['tt2', 'tt5', 'tt6']);
      expect(rust.asked, 3);
      expect(await settled(), ['tt2', 'tt5', 'tt6']);
      expect(rust.asked, 3, reason: 'nothing left to ask');
    });

    test('goes without a movie that stays, and is not asked for on and on', () async {
      container.listen(row, (_, _) {});
      // Rust never hears of it.
      fresh.note(_movie('tt1', release: _on(2027, 3, 5, revision: 7)));
      expect(await settled(), ['tt2', 'tt3']);
      expect(rust.asked, 3);
      await settled();
      expect(rust.asked, 3);
    });

    test('keeps what it has when asking again fails', () async {
      var asked = 0;
      final failing = FutureProvider<List<MovieItem>>(
        (ref) => loadReleased(ref, () async {
          if (++asked > 1) throw StateError('offline');
          return [_movie('tt1'), _movie('tt2')];
        }, (m) => m),
      );
      fresh.note(_movie('tt1', release: _on(2027, 3, 5, revision: 2)));
      container.listen(failing, (_, _) {});
      expect(ids(await container.read(failing.future)), ['tt2']);
      expect(asked, 2);
    });

    test('is empty when nothing is out, without asking on and on', () async {
      rust = _Rust(['tt1', 'tt2'], length: 2);
      container.listen(row, (_, _) {});
      await container.read(row.future);
      learn('tt1', _on(2027, 3, 5, revision: 2));
      learn('tt2', _on(2027, 3, 5, revision: 3));
      expect(await settled(), isEmpty);
      expect(rust.asked, 2);
    });

    test('gets a movie back once Rust hears that it is out after all', () async {
      container.listen(row, (_, _) {});
      learn('tt1', _in(2027, revision: 2));
      expect(await settled(), ['tt2', 'tt3', 'tt4']);
      learn('tt1', _on(2026, 12, 18, revision: 3));
      container.invalidate(row);
      expect(await settled(), ['tt1', 'tt2', 'tt3']);
      // A poster built from an old answer takes nothing back.
      fresh.hear((id: 'tt1', listed: _in(2027, revision: 2)), calendarDay(_today));
      expect(await settled(), ['tt1', 'tt2', 'tt3']);
    });

    test('that nobody waits for any more changes nothing', () async {
      final page = FutureProvider.autoDispose<List<MovieItem>>((ref) => loadReleased(ref, rust.row, (m) => m));
      rust.hold = Completer();
      final sub = container.listen(page, (_, _) {});
      learn('tt1', _on(2027, 3, 5, revision: 2));
      sub.close();
      await container.pump();
      rust.hold!.complete();
      for (var i = 0; i < 4; i++) {
        await container.pump();
      }
      expect(rust.asked, 1);
      // Opened again.
      container.listen(page, (_, _) {});
      expect(ids(await container.read(page.future)), ['tt2', 'tt3', 'tt4']);
      expect(rust.asked, 2);
    });

    test('that started earlier never replaces a newer one', () async {
      container.listen(row, (_, _) {});
      final slow = rust.hold = Completer();
      unawaited(container.read(row.future));
      await Future<void>.value();
      learn('tt1', _on(2027, 3, 5, revision: 2));
      rust.hold = null;
      container.invalidate(row);
      expect(await settled(), ['tt2', 'tt3', 'tt4']);
      slow.complete();
      expect(await settled(), ['tt2', 'tt3', 'tt4']);
      expect(rust.asked, 2);
    });
  });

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

    test('makes a row leave the movie out, once', () async {
      final c = listening();
      c.listen(row, (_, _) {});
      expect(ids(await c.read(row.future)), ['tt1', 'tt2', 'tt3']);
      rust.news['tt2'] = _on(2027, 3, 5, revision: 7);
      await tell(rust.news, 7);
      expect(ids(await c.read(row.future)), ['tt1', 'tt3', 'tt4']);
      expect(rust.asked, 2);
      rust.news['tt2'] = _on(2027, 6, 4, revision: 8);
      await tell(rust.news, 8);
      expect(ids(await c.read(row.future)), ['tt1', 'tt3', 'tt4']);
      expect(rust.asked, 2, reason: 'it is not in the row any more');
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
