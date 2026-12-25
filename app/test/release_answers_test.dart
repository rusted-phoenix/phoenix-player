import 'dart:convert';
import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/release.dart';
import 'package:phoenix/src/rust/api/types.dart';

/// Rust's answers about one movie as it hears more and more (written and checked
/// by `releases.rs` in `phoenix-catalog`). Whatever order they reach the app in,
/// and whichever of them a poster was made from, it has to show what Rust says
/// in the end: otherwise a badge and the suggestions would disagree.
void main() {
  final file = File('test/fixtures/release_answers.json');
  final fixture = jsonDecode(file.readAsStringSync()) as Map<String, dynamic>;
  final today = calendarDay(DateTime.parse(fixture['today'] as String));

  ReleaseItem? release(Object? json) => json == null
      ? null
      : ReleaseItem(
          date: (json as Map<String, dynamic>)['date'] as String?,
          inTheMaking: json['in_the_making'] as bool,
          outFrom: json['out_from'] as int,
          revision: json['revision'] as int,
        );

  MovieItem page(ReleaseItem? release) => MovieItem(
    imdbId: 'tt1',
    title: '',
    release: release,
    synopsis: '',
    genres: const [],
    directors: const [],
    cast: const [],
    sources: const [],
  );

  Iterable<List<T>> orders<T>(List<T> all) sync* {
    if (all.isEmpty) yield const [];
    for (var i = 0; i < all.length; i++) {
      for (final rest in orders([...all]..removeAt(i))) {
        yield [all[i], ...rest];
      }
    }
  }

  /// What a badge tells: whether the movie is upcoming, and from which day.
  (bool, DateTime?) badge(ReleaseItem? release) {
    final upcoming = isUpcoming(release, today);
    return (upcoming, upcoming ? releaseDate(release!) : null);
  }

  for (final json in (fixture['cases'] as List).cast<Map<String, dynamic>>()) {
    test(json['case'] as String, () async {
      final answers = (json['answers'] as List).map(release).toList();
      for (final order in orders(answers)) {
        // Every answer from a poster or from the movie's page.
        for (var pages = 0; pages < 1 << order.length; pages++) {
          final container = ProviderContainer();
          final fresh = container.read(freshReleasesProvider.notifier);
          for (final (i, answer) in order.indexed) {
            if (pages >> i & 1 == 1) {
              fresh.note(page(answer), listed: order.first);
            } else {
              fresh.hear((id: 'tt1', listed: answer), today);
              await Future<void>.value();
            }
          }
          for (final own in answers) {
            final shown = fresh.of(page(own));
            expect(badge(shown), badge(answers.last), reason: 'arrived $order, pages $pages, poster of $own');
          }
          container.dispose();
        }
      }
    });
  }
}
