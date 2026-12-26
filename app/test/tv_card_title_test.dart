import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/theme/phoenix_poster_marks.dart';

import 'support/title_app.dart';
import 'support/tv_app.dart';

const _title = 'A Long Title That Needs Every Line It Can Get on a Card';

const _movie = MovieItem(
  imdbId: 'tt9200001',
  title: _title,
  year: 2019,
  synopsis: '',
  runtimeMinutes: 90,
  genres: ['Drama'],
  directors: [],
  cast: [],
  sources: [],
);

class _Library extends LibraryNotifier {
  _Library(this.initial);

  final LibraryState initial;

  @override
  LibraryState build() => initial;
}

/// A card without a picture shows its title there; the marks don't cover it.
void _expectReadable(WidgetTester tester) {
  final marks = tester.getRect(find.byType(PosterStateMarks));
  final titles = find.text(_title).evaluate().map((e) => tester.getRect(find.byWidget(e.widget)));
  // The page's header names the title as well: the card's is the one above the marks.
  final onCard = titles.where((r) => r.left < marks.right && r.right > marks.left && (r.center.dy - marks.center.dy).abs() < 150);
  expect(onCard, hasLength(1));
  expect(onCard.single.overlaps(marks), isFalse, reason: 'title $onCard, marks $marks');
  final badge = find.byType(PosterWatchedBadge);
  if (badge.evaluate().isNotEmpty) expect(onCard.single.overlaps(tester.getRect(badge)), isFalse);
}

void main() {
  final entry = LibraryEntry.movie(_movie);
  for (final (state, library) in [
    ('favorite', libraryOf(favorites: [entry])),
    ('watched', libraryOf(watched: [entry])),
  ]) {
    testWidgets('a $state title without a picture can be read in the lists', (tester) async {
      await pumpTvApp(tester, path: state == 'favorite' ? '/favorites' : '/watched', library: library);
      _expectReadable(tester);
      await finishTv(tester);
    });

    testWidgets('a $state title without a picture can be read on Home', (tester) async {
      await pumpTitleApp(
        tester,
        UiMode.tv,
        feed: const HomeFeed(spotlight: [], topTenMovies: [_movie], trendingShows: []),
        extra: [libraryProvider.overrideWith(() => _Library(library))],
      );
      await settleTv(tester);
      await pressTv(tester, remoteDown);
      _expectReadable(tester);
      await finishTv(tester);
    });
  }
}
