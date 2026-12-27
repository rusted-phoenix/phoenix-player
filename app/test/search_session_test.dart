import 'dart:async';
import 'dart:math';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/search/application/search_page.dart';
import 'package:phoenix/features/search/application/search_session.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/discover.dart';
import 'package:phoenix/src/rust/api/search.dart';
import 'package:phoenix/src/rust/api/types.dart';

import 'support/search_backend.dart';
import 'support/tv_app.dart' show tvMovie;

class _Learned extends LibraryLearnedNotifier {
  @override
  int build() => 0;
}

class _Progress extends ContinueWatchingNotifier {
  _Progress(this.items);
  final List<WatchProgressItem> items;

  @override
  List<WatchProgressItem> build() => items;
}

class _Browse extends BrowseNotifier {
  _Browse(super.query, this.answer);
  final FutureOr<BrowsePage> Function(BrowseQuery query) answer;

  @override
  Future<BrowsePage> build() async => answer(query);
}

WatchProgressItem _watching(int i) => WatchProgressItem(
  key: 'tt900020$i',
  media: storedTitle('Watching $i', imdbId: 'tt900020$i'),
  positionSecs: 600,
  durationSecs: 3000,
  updatedAt: 100 - i,
);

/// Lets every pending answer arrive.
Future<void> _settle() => Future<void>.delayed(const Duration(milliseconds: 5));

/// Past [kSearchAskAfter], with room for a busy machine.
Future<void> _pause() => Future<void>.delayed(kSearchAskAfter + const Duration(milliseconds: 250));

void main() {
  // One feed for every read, as in the app.
  final feed = HomeFeed(
    spotlight: const [],
    topTenMovies: [for (var i = 0; i < 5; i++) tvMovie(i, prefix: 'Hot')],
    trendingShows: const [ShowItem(imdbId: 'tt9000301', title: 'Hot Show', numSeasons: 1)],
  );

  ProviderContainer app(
    FakeSearchBackend backend, {
    UiMode mode = UiMode.desktop,
    List<SearchTopic> themes = const [timeTravel, heist, superhero],
    bool history = false,
    List<WatchProgressItem> watching = const [],
    List<MovieItem> picks = const [],
    Future<List<GenreItem>>? genres,
    List<Override> extra = const [],
  }) {
    final container = ProviderContainer(
      retry: (_, _) => null,
      overrides: [
        searchBackendProvider.overrideWithValue(backend),
        uiModeProvider.overrideWithValue(mode),
        searchThemesProvider.overrideWithValue(themes),
        genresProvider.overrideWith((ref, kind) => genres ?? Future.value(const [])),
        studiosProvider.overrideWith((ref, kind) async => const []),
        hasTasteHistoryProvider.overrideWithValue(history),
        tasteSignatureProvider.overrideWithValue(''),
        libraryLearnedProvider.overrideWith(_Learned.new),
        homeFeedProvider.overrideWith((ref) async => feed),
        continueWatchingProvider.overrideWith(() => _Progress(watching)),
        recommendedMoviesProvider.overrideWith(
          (ref) async => [
            for (final m in picks) RecommendedMovie(movie: m, reason: '', reasonKind: '', reasonValues: const []),
          ],
        ),
        recommendedShowsProvider.overrideWith((ref) async => const []),
        ...extra,
      ],
    );
    addTearDown(container.dispose);
    container
      ..listen(searchProvider, (_, _) {})
      ..listen(searchSectionsProvider, (_, _) {});
    return container;
  }

  List<String> shown(ProviderContainer c) => [
    for (final s in c.read(searchSectionsProvider)) '${s.kind.name}: ${s.rows.map((r) => r.id).join(', ')}',
  ];

  group('while typing', () {
    test('what this device knows, without asking the internet', () async {
      final backend = FakeSearchBackend(
        device: (_) => foundHits(
          yours: [SearchOwnItem(media: storedTitle('Sintel'), reason: SearchOwnReason.favorite)],
          movies: [foundTitle('Sintel Two', tmdbId: 1)],
          shows: [foundTitle('Sintel Show', isMovie: false, tmdbId: 2)],
        ),
      );
      final c = app(backend);
      await _settle();
      c.read(searchProvider.notifier).setText('sin');
      await _pause();
      expect(shown(c), ['yours: own:tt9000101', 'movies: movie:1', 'shows: show:2']);
      expect(backend.deviceAsked, [('sin', 4)]);
      expect(backend.onlineAsked, isEmpty);
    });

    test('series stand first when they fit better, and a TV shows six each', () async {
      final backend = FakeSearchBackend(
        device: (_) => foundHits(
          movies: [foundTitle('A', tmdbId: 1)],
          shows: [foundTitle('B', isMovie: false, tmdbId: 2)],
          showsFirst: true,
        ),
      );
      final c = app(backend, mode: UiMode.tv);
      await _settle();
      c.read(searchProvider.notifier).setText('b');
      await _settle();
      expect(shown(c), ['shows: show:2', 'movies: movie:1']);
      expect(backend.deviceAsked, [('b', 6)]);
    });

    test('a theme alone is an answer too', () async {
      final backend = FakeSearchBackend();
      final c = app(backend);
      await _settle();
      c.read(searchProvider.notifier).setText('time travel');
      await _pause();
      expect(shown(c), ['topics: theme:time-travel']);
      expect(backend.onlineAsked, isEmpty);
    });

    test('the internet is asked once nothing fits and typing rests', () async {
      final backend = FakeSearchBackend(internet: (_) => foundHits(movies: [foundTitle('Rare', tmdbId: 7)]));
      final c = app(backend);
      await _settle();
      final search = c.read(searchProvider.notifier);
      for (final text in ['r', 'ra', 'rar', 'rare']) {
        search.setText(text);
        await _settle();
      }
      expect(backend.onlineAsked, isEmpty);
      expect(c.read(searchProvider).asking, isTrue);
      expect(shown(c), isEmpty, reason: 'not the suggestions again');
      await _pause();
      expect(backend.onlineAsked, ['rare']);
      expect(c.read(searchProvider).asking, isFalse);
      expect(shown(c), ['movies: movie:7']);

      // They stay while the next letter is looked up…
      final next = Completer<SearchHits>();
      backend.internet = (_) => next.future;
      search.setText('rare f');
      await _pause();
      expect(shown(c), ['movies: movie:7']);
      next.complete(foundHits());
      await _settle();
      // …and go when it has nothing.
      expect(shown(c), isEmpty);
    });

    test('an answer to an older text is dropped', () async {
      final slow = Completer<SearchHits>();
      final backend = FakeSearchBackend(
        device: (text) => text == 'a' ? slow.future : foundHits(movies: [foundTitle('Ab', tmdbId: 2)]),
      );
      final c = app(backend);
      await _settle();
      final search = c.read(searchProvider.notifier)..setText('a');
      await _settle();
      search.setText('ab');
      await _settle();
      slow.complete(foundHits(movies: [foundTitle('A', tmdbId: 1)]));
      await _settle();
      expect(shown(c), ['movies: movie:2']);
    });

    test('an emptied field shows the suggestions, also when an answer is late', () async {
      final slow = Completer<SearchHits>();
      final backend = FakeSearchBackend(device: (_) => slow.future);
      final c = app(backend);
      await _settle();
      final before = shown(c);
      final search = c.read(searchProvider.notifier)..setText('a');
      await _settle();
      expect(shown(c), before, reason: 'until the first answer');
      search.setText('');
      slow.complete(foundHits(movies: [foundTitle('A', tmdbId: 1)]));
      await _settle();
      expect(shown(c).last, startsWith('popularThemes'));
    });

    test('after titles from the internet and an emptied field, nothing found is nothing again', () async {
      final backend = FakeSearchBackend(internet: (_) => foundHits(movies: [foundTitle('Rare', tmdbId: 7)]));
      final c = app(backend);
      await _settle();
      final search = c.read(searchProvider.notifier)..setText('rare');
      await _pause();
      expect(shown(c), ['movies: movie:7']);
      search.setText('');
      await _settle();
      expect(shown(c).last, startsWith('popularThemes'));
      backend.internet = (_) => Completer<SearchHits>().future;
      search.setText('other');
      await _settle();
      expect(shown(c), isEmpty, reason: 'suggestions are no answer to "other"');
    });

    test('a space changes nothing', () async {
      final backend = FakeSearchBackend(device: (_) => foundHits(movies: [foundTitle('A', tmdbId: 1)]));
      final c = app(backend);
      await _settle();
      c.read(searchProvider.notifier).setText('a');
      await _settle();
      c.read(searchProvider.notifier).setText('a ');
      await _settle();
      expect(backend.deviceAsked, hasLength(1));
      expect(shown(c), ['movies: movie:1']);
    });

    test('genres that load after the first letters join in, and nothing old is asked for', () async {
      final genres = Completer<List<GenreItem>>();
      final backend = FakeSearchBackend();
      final c = app(
        backend,
        genres: genres.future,
      );
      final search = c.read(searchProvider.notifier)..setText('dram');
      genres.complete(const [GenreItem(key: 'Drama', title: 'Drama', count: 0)]);
      await _settle();
      expect(shown(c), ['topics: genre:Drama']);
      search.setText('dramx');
      await _pause();
      expect(backend.onlineAsked, ['dramx']);
    });

    test('a device or internet that fails leaves the way to the search page', () async {
      final backend = FakeSearchBackend(device: (_) => throw StateError('x'), internet: (_) => throw StateError('y'));
      final c = app(backend);
      await _settle();
      c.read(searchProvider.notifier).setText('abc');
      await _pause();
      expect(c.read(searchProvider).asking, isFalse);
      expect(shown(c), isEmpty);
    });
  });

  testWidgets('typing, deleting and clearing in any order, with answers in any order, ends at the last text', (
    tester,
  ) async {
    // PHOENIX_TEST_SEEDS=500 for more of them.
    const seeds = int.fromEnvironment('PHOENIX_TEST_SEEDS', defaultValue: 150);
    const suggestions = ['continueWatching', 'themesYouWatch', 'popularThemes', 'topPicks', 'trending'];
    for (var seed = 0; seed < seeds; seed++) {
      final random = Random(seed);
      late ProviderContainer c;
      // By the text alone, so the right end is known.
      bool fails(String text) => text.length % 5 == 4;
      List<SearchTitleItem> onDevice(String text) =>
          text.startsWith('s') && !fails(text) ? [foundTitle('Here $text', imdbId: 'here $text')] : const [];
      List<SearchTitleItem> online(String text) =>
          text.startsWith('h') && !fails(text) ? [foundTitle('Far $text', imdbId: 'far $text')] : const [];
      Future<SearchHits> answer(String text, List<SearchTitleItem> movies, int within) async {
        await Future<void>.delayed(Duration(milliseconds: random.nextInt(within)));
        if (fails(text)) throw StateError('no answer');
        return foundHits(movies: movies);
      }

      final replaced = <String>[];
      final backend = FakeSearchBackend(
        device: (text) => answer(text, onDevice(text), 200),
        internet: (text) {
          if (text != c.read(searchProvider).query) replaced.add(text);
          return answer(text, online(text), 900);
        },
      );
      c = app(backend);
      await tester.pump(const Duration(milliseconds: 10));
      final search = c.read(searchProvider.notifier);
      var text = '';
      for (var step = 0; step < 25; step++) {
        text = switch (random.nextInt(10)) {
          0 => '',
          1 || 2 when text.isNotEmpty => text.substring(0, random.nextInt(text.length)),
          3 => '$text ',
          4 => ['heist', 'hei', 'sin', 'time travel', '  '][random.nextInt(5)],
          _ => text + 'sheitx'[random.nextInt(6)],
        };
        search.setText(text);
        await tester.pump(Duration(milliseconds: random.nextInt(random.nextBool() ? 60 : 700)));
        final now = c.read(searchProvider);
        expect(now.text, text, reason: 'seed $seed');
        if (now.asking) {
          final kinds = [for (final s in c.read(searchSectionsProvider)) s.kind.name];
          expect(kinds.where(suggestions.contains), isEmpty, reason: 'seed $seed, step $step, "$text"');
        }
      }
      await tester.pump(const Duration(seconds: 3));
      final query = text.trim();
      final end = c.read(searchProvider);
      expect(end.asking, isFalse, reason: 'seed $seed');
      expect(replaced, isEmpty, reason: 'seed $seed: asked the internet for a text that was gone');
      expect(backend.deviceAsked.where((asked) => asked.$1.trim().isEmpty), isEmpty, reason: 'seed $seed');
      if (query.isEmpty) {
        expect(shown(c).last, startsWith('popularThemes'), reason: 'seed $seed');
      } else {
        final topics = [
          for (final t in matchTopics(c.read(searchTopicsProvider), query, currentL10n)) '${t.kind.name}:${t.key}',
        ];
        final here = onDevice(query);
        final movies = here.isEmpty && topics.isEmpty ? online(query) : here;
        expect(shown(c), [
          if (topics.isNotEmpty) 'topics: ${topics.join(', ')}',
          for (final m in movies) 'movies: movie:${m.imdbId}',
        ], reason: 'seed $seed, "$query"');
      }
      c.dispose();
    }
  });

  group('before typing', () {
    test('two in progress and three themes the user watches', () async {
      final backend = FakeSearchBackend(themes: ['heist', 'gone', 'superhero', 'time-travel']);
      final c = app(backend, history: true, watching: [for (var i = 0; i < 4; i++) _watching(i)]);
      expect(shown(c), ['continueWatching: resume:tt9000200, resume:tt9000201'], reason: 'themes are still learned');
      await _settle();
      expect(shown(c).last, 'themesYouWatch: theme:heist, theme:superhero, theme:time-travel');
      expect(shown(c), hasLength(2));
    });

    test('without a history: what is popular', () async {
      final c = app(FakeSearchBackend());
      await _settle();
      expect(shown(c), [
        'trending: movie:${feed.topTenMovies[0].imdbId}, show:tt9000301, movie:${feed.topTenMovies[1].imdbId}',
        'popularThemes: theme:time-travel, theme:heist, theme:superhero',
      ]);
    });

    test('a history without themes: popular ones', () async {
      final c = app(FakeSearchBackend(), history: true);
      await _settle();
      expect(shown(c), ['popularThemes: theme:time-travel, theme:heist, theme:superhero']);
    });

    test('without themes (Legacy): the top picks', () async {
      final picks = [for (var i = 0; i < 5; i++) tvMovie(i, prefix: 'Pick')];
      final c = app(FakeSearchBackend(), themes: const [], history: true, picks: picks);
      await _settle();
      expect(shown(c), ['topPicks: ${picks.take(3).map((m) => 'movie:${m.imdbId}').join(', ')}']);
      final none = app(FakeSearchBackend(), themes: const []);
      await _settle();
      expect(shown(none).single, startsWith('trending: '));
    });
  });

  group('the search page', () {
    late bool moviesFail;
    late bool showsFail;
    Override browse() => browseProvider.overrideWith2(
      (q) => _Browse(q, (q) {
        if (q.kind == BrowseKind.movies ? moviesFail : showsFail) throw Exception('offline');
        return BrowsePage(items: q.kind == BrowseKind.movies ? [tvMovie(1)] : const [], nextPage: null);
      }),
    );
    final backend = FakeSearchBackend(
      device: (_) => foundHits(
        yours: [SearchOwnItem(media: storedTitle('Mine', isMovie: false), reason: SearchOwnReason.watched)],
        movies: [foundTitle('Known', tmdbId: 1)],
        shows: [foundTitle('Known Show', isMovie: false, tmdbId: 2)],
      ),
    );

    test('both kinds together', () async {
      moviesFail = showsFail = false;
      final c = app(backend, extra: [browse()])..listen(searchPageProvider('x'), (_, _) {});
      expect(c.read(searchPageProvider('x')).loading, isTrue);
      await _settle();
      final page = c.read(searchPageProvider('x'));
      expect(page.titles[BrowseKind.movies], hasLength(1));
      expect(page.isEmpty, isFalse);
      expect(page.error, isNull);
      expect(page.known, isEmpty);
    });

    test('a kind that fails shows what this device knows of it', () async {
      moviesFail = false;
      showsFail = true;
      final c = app(backend, extra: [browse()])..listen(searchPageProvider('x'), (_, _) {});
      await _settle();
      final page = c.read(searchPageProvider('x'));
      expect(page.error, isNotNull);
      expect(page.titles.keys, [BrowseKind.movies]);
      expect([for (final r in page.known) r.id], ['own:tt9000101', 'show:2']);
    });

    test('without the internet: everything this device knows', () async {
      moviesFail = showsFail = true;
      final c = app(backend, extra: [browse()])..listen(searchPageProvider('x'), (_, _) {});
      await _settle();
      final page = c.read(searchPageProvider('x'));
      expect([for (final r in page.known) r.id], ['own:tt9000101', 'movie:1', 'show:2']);
      expect(backend.deviceAsked.last, ('x', 20));
    });
  });
}
