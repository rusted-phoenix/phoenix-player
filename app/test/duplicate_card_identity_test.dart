// Cards with the same title and missing or identical artwork are still distinct
// titles. Removing or marking one on a double-click must never affect the next
// title that slides into its place, across all timing boundaries and system
// double-click intervals.

import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/double_click.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';

import 'support/clicks.dart';
import 'support/title_app.dart';

typedef _EntrySpec = ({String id, bool isMovie, String title, int year, String? poster});

List<_EntrySpec> _specs = const [];
bool _watchedToo = false;

class _TestLibrary extends LibraryNotifier {
  @override
  LibraryState build() {
    final all = {
      for (final s in _specs)
        s.id: LibraryEntry.fromStored(
          StoredMediaItem(
            imdbId: s.id,
            isMovie: s.isMovie,
            title: s.title,
            year: s.year,
            poster: s.poster,
            numSeasons: s.isMovie ? 0 : 2,
            addedAt: 1,
          ),
        ),
    };
    return LibraryState(favorites: all, watched: _watchedToo ? all : const {});
  }
}

class _NothingWatching extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

class _SameTitleBrowse extends BrowseNotifier {
  _SameTitleBrowse(super.query);

  @override
  Future<BrowsePage> build() async => const BrowsePage(
    items: [
      MovieItem(
        imdbId: 'tt9300001',
        title: 'Open Skies',
        year: 1995,
        synopsis: '',
        genres: [],
        directors: [],
        cast: [],
        sources: [],
      ),
      MovieItem(
        imdbId: 'tt9300002',
        title: 'Open Skies',
        year: 2024,
        synopsis: '',
        genres: [],
        directors: [],
        cast: [],
        sources: [],
      ),
    ],
    nextPage: null,
  );

  @override
  Future<void> loadMore() async {}
}

const _twinsNoArt = <_EntrySpec>[
  (id: 'tt9300001', isMovie: true, title: 'Open Skies', year: 1995, poster: null),
  (id: 'tt9300002', isMovie: true, title: 'Open Skies', year: 2010, poster: null),
  (id: 'tt9300003', isMovie: true, title: 'Open Skies', year: 2024, poster: null),
];

const _twinsSameArt = <_EntrySpec>[
  (
    id: 'tt9300011',
    isMovie: true,
    title: 'Solaris',
    year: 1972,
    poster: 'https://art.example.test/shared.jpg',
  ),
  (
    id: 'tt9300012',
    isMovie: true,
    title: 'Solaris',
    year: 2002,
    poster: 'https://art.example.test/shared.jpg',
  ),
  (
    id: 'tt9300013',
    isMovie: true,
    title: 'Solaris',
    year: 2025,
    poster: 'https://art.example.test/shared.jpg',
  ),
];

const _movieAndShowSameMeta = <_EntrySpec>[
  (id: 'tt9300021', isMovie: true, title: 'Fargo', year: 1996, poster: null),
  (id: 'tt9300022', isMovie: false, title: 'Fargo', year: 2014, poster: null),
  (id: 'tt9300023', isMovie: true, title: 'Fargo', year: 2020, poster: null),
];

/// All required timing boundaries (ms) for a 500 ms system double-click interval.
const _boundaries = [50, 100, 120, 200, 300, 350, 400, 450, 490, 500, 550, 650];

void main() {
  setUp(() {
    debugDoubleClickTime = const Duration(milliseconds: 500);
    _specs = _twinsNoArt;
    _watchedToo = false;
  });
  tearDown(() => debugDoubleClickTime = null);

  Future<ProviderContainer> openAt(
    WidgetTester tester,
    String path, {
    int doubleClickMs = 500,
    List<Override> extra = const [],
  }) async {
    debugDoubleClickTime = Duration(milliseconds: doubleClickMs);
    final router = await pumpTitleApp(
      tester,
      UiMode.desktop,
      watching: _NothingWatching.new,
      extra: <Override>[libraryProvider.overrideWith(_TestLibrary.new), ...extra],
    );
    if (path != '/home') {
      router.go(path);
      await settleTitles(tester);
    }
    return ProviderScope.containerOf(tester.element(find.byType(Navigator).first));
  }

  /// First [icon] below [heading] (reading order).
  Offset firstIconBelow(WidgetTester tester, String heading, IconData icon) {
    final from = tester.getBottomLeft(find.text(heading).first).dy;
    return find
        .byIcon(icon)
        .evaluate()
        .map((e) => tester.getCenter(find.byWidget(e.widget)))
        .where((at) => at.dy > from)
        .reduce((a, b) => a.dy < b.dy || (a.dy == b.dy && a.dx < b.dx) ? a : b);
  }

  group('same-name titles without artwork across timing boundaries', () {
    for (final gap in _boundaries) {
      testWidgets('Favorites removes one inside 500 ms and two outside, $gap ms', (tester) async {
        final app = await openAt(tester, '/favorites');
        final spot = firstIconBelow(tester, 'Favorites (3)', Icons.favorite_rounded);
        final held = gap <= 60 ? const Duration(milliseconds: 20) : kHeld;
        await clickAt(tester, spot, held: held);
        await tester.pump(Duration(milliseconds: gap - held.inMilliseconds));
        await clickAt(tester, spot, held: held);
        expect(
          app.read(libraryProvider).favorites,
          hasLength(gap > 500 ? 1 : 2),
          reason: '$gap ms with 500 ms system interval',
        );
        await finishTitles(tester);
      });
    }

    for (final gap in [120, 300, 400, 450, 500, 550]) {
      testWidgets('Watched removes one inside 500 ms and two outside, $gap ms', (tester) async {
        _watchedToo = true;
        final app = await openAt(tester, '/watched');
        await clicksAt(tester, firstIconBelow(tester, 'Watched (3)', Icons.visibility_rounded), gap: gap);
        expect(app.read(libraryProvider).watched, hasLength(gap > 500 ? 1 : 2));
        await finishTitles(tester);
      });

      testWidgets('Rediscover marks one inside 500 ms and two outside, $gap ms', (tester) async {
        final app = await openAt(tester, '/home');
        await clicksAt(tester, firstIconBelow(tester, 'Rediscover', Icons.visibility_outlined), gap: gap);
        expect(app.read(libraryProvider).watched, hasLength(gap > 500 ? 2 : 1));
        await finishTitles(tester);
      });
    }
  });

  group('other identical metadata cases', () {
    testWidgets('remakes with identical title and identical poster URL', (tester) async {
      _specs = _twinsSameArt;
      final app = await openAt(tester, '/favorites');
      await clicksAt(tester, firstIconBelow(tester, 'Favorites (3)', Icons.favorite_rounded), gap: 400);
      expect(app.read(libraryProvider).favorites, hasLength(2));
      await finishTitles(tester);
    });

    testWidgets('movie and series with identical title and missing poster', (tester) async {
      _specs = _movieAndShowSameMeta;
      final app = await openAt(tester, '/favorites');
      await clicksAt(tester, firstIconBelow(tester, 'Favorites (3)', Icons.favorite_rounded), gap: 400);
      expect(app.read(libraryProvider).favorites, hasLength(2));
      await finishTitles(tester);
    });

    testWidgets('triple and quadruple rapid clicks still remove only one title', (tester) async {
      final app = await openAt(tester, '/favorites');
      await clicksAt(
        tester,
        firstIconBelow(tester, 'Favorites (3)', Icons.favorite_rounded),
        gap: 200,
        times: 4,
      );
      expect(app.read(libraryProvider).favorites, hasLength(2));
      await finishTitles(tester);
    });
  });

  group('configured system double-click intervals', () {
    testWidgets('respects slow 900 ms system interval at 800 ms', (tester) async {
      final app = await openAt(tester, '/favorites', doubleClickMs: 900);
      await clicksAt(tester, firstIconBelow(tester, 'Favorites (3)', Icons.favorite_rounded), gap: 800);
      expect(app.read(libraryProvider).favorites, hasLength(2));
      await finishTitles(tester);
    });

    testWidgets('respects fast 200 ms system interval: blocks 180 ms, allows 250 ms', (tester) async {
      final app = await openAt(tester, '/favorites', doubleClickMs: 200);
      await clicksAt(tester, firstIconBelow(tester, 'Favorites (3)', Icons.favorite_rounded), gap: 180);
      expect(app.read(libraryProvider).favorites, hasLength(2));
      await tester.pump(const Duration(milliseconds: 250));
      await clickAt(tester, firstIconBelow(tester, 'Favorites (2)', Icons.favorite_rounded));
      expect(app.read(libraryProvider).favorites, hasLength(1));
      await finishTitles(tester);
    });
  });

  group('positive controls', () {
    testWidgets('single click removes one, and clicking the replacement after the interval removes it', (
      tester,
    ) async {
      final app = await openAt(tester, '/favorites');
      final spot = firstIconBelow(tester, 'Favorites (3)', Icons.favorite_rounded);
      await clickAt(tester, spot);
      expect(app.read(libraryProvider).favorites, hasLength(2));
      await tester.pump(const Duration(milliseconds: 550));
      await clickAt(tester, spot);
      expect(app.read(libraryProvider).favorites, hasLength(1));
      await finishTitles(tester);
    });

    testWidgets('clicking a different card works immediately with no cooldown', (tester) async {
      final app = await openAt(tester, '/favorites');
      final from = tester.getBottomLeft(find.text('Favorites (3)').first).dy;
      final hearts =
          find
              .byIcon(Icons.favorite_rounded)
              .evaluate()
              .map((e) => tester.getCenter(find.byWidget(e.widget)))
              .where((at) => at.dy > from)
              .toList()
            ..sort((a, b) => a.dx.compareTo(b.dx));
      expect(hearts.length, greaterThanOrEqualTo(2));
      await clickAt(tester, hearts[0]);
      await tester.pump(const Duration(milliseconds: 50));
      // Card 2 moved to slot 0, card 3 moved to slot 1 (at hearts[1]).
      await clickAt(tester, hearts[1]);
      expect(app.read(libraryProvider).favorites, hasLength(1));
      await finishTitles(tester);
    });

    testWidgets('rapid toggle on a card that stays in place still toggles both ways', (tester) async {
      final app = await openAt(
        tester,
        '/movies',
        extra: <Override>[
          browseProvider.overrideWith2(_SameTitleBrowse.new),
          yearsProvider.overrideWith((ref, kind) async => const []),
          genresProvider.overrideWith((ref, kind) async => const []),
          studiosProvider.overrideWith((ref, kind) async => const []),
        ],
      );
      final spot = firstIconBelow(tester, 'Movies', Icons.favorite_rounded);
      expect(app.read(libraryProvider).isFavorite('tt9300001'), isTrue);
      await clicksAt(tester, spot, gap: 200);
      // Same card stayed in place: click 1 removed favorite, click 2 added it back.
      expect(app.read(libraryProvider).isFavorite('tt9300001'), isTrue);
      await finishTitles(tester);
    });
  });
}
