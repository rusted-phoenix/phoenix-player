import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/recommendations/application/recommendation_editor.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';

const _film = MovieItem(
  imdbId: 'tt0000002',
  title: 'Second Film',
  synopsis: '',
  genres: [],
  sources: [],
  cast: [],
  directors: [],
);

/// Lookups that fail until [failures] is used up.
class _Api implements RustLibApi {
  int failures = 0;
  int calls = 0;

  T _answer<T>(T value) {
    calls++;
    if (failures-- > 0) throw AnyhowException('operation timed out');
    return value;
  }

  @override
  Future<MovieCollectionItem?> crateApiCatalogMovieCollection({required String imdbId}) async =>
      _answer(const MovieCollectionItem(name: 'Films', movies: [_film]));

  @override
  Future<List<MovieItem>> crateApiCatalogSimilarMovies({required String imdbId}) async => _answer(const [_film]);

  @override
  Future<List<ShowItem>> crateApiCatalogSimilarShows({required String imdbId}) async => _answer(const []);

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

class _NoHidden extends RecommendationFeedback {
  @override
  Set<String> build() => const {};
}

void main() {
  final api = _Api();
  setUpAll(() => RustLib.initMock(api: api));

  ProviderContainer open() {
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        tasteSignatureProvider.overrideWithValue(''),
        recommendationFeedbackProvider.overrideWith(_NoHidden.new),
      ],
    );
    addTearDown(container.dispose);
    return container;
  }

  testWidgets('a Home revision alone does not refetch More Like This', (tester) async {
    api
      ..failures = 0
      ..calls = 0;
    final container = open();
    final movies = container.listen(similarMoviesProvider('tt0000001'), (_, _) {});
    final shows = container.listen(similarShowsProvider('tt0000003'), (_, _) {});
    await tester.pump();
    expect(api.calls, 2);
    container.read(recommendationPreferencesRevisionProvider.notifier).bump();
    await tester.pump();
    expect(api.calls, 2);
    movies.close();
    shows.close();
    await tester.pump(const Duration(minutes: 1));
  });

  // The first request after a TV wakes up can be lost with its connection.
  testWidgets('a collection that failed to load comes up while the page is open', (tester) async {
    api
      ..failures = 1
      ..calls = 0;
    final page = open().listen(movieCollectionProvider('tt0000001'), (_, _) {});
    await tester.pump();
    expect(page.read().value, isNull);
    await tester.pump(const Duration(seconds: 3));
    await tester.pump();
    expect(page.read().value?.name, 'Films');
    page.close();
    await tester.pump(const Duration(minutes: 6));
  });

  testWidgets('More like this that failed to load comes up while the page is open', (tester) async {
    api
      ..failures = 2
      ..calls = 0;
    final page = open().listen(similarMoviesProvider('tt0000001'), (_, _) {});
    await tester.pump();
    expect(page.read().value, isNull);
    await tester.pump(const Duration(seconds: 3));
    await tester.pump(const Duration(seconds: 6));
    await tester.pump();
    expect(page.read().value, [_film]);
    page.close();
    await tester.pump(const Duration(minutes: 1));
  });

  testWidgets('a source that stays down is not asked forever, and asked again on the next visit', (tester) async {
    api
      ..failures = 1000
      ..calls = 0;
    final container = open();
    final page = container.listen(movieCollectionProvider('tt0000001'), (_, _) {});
    for (var i = 0; i < 60; i++) {
      await tester.pump(const Duration(seconds: 1));
    }
    expect(api.calls, 4);
    expect(page.read().isLoading, isFalse);
    page.close();
    await tester.pump(const Duration(seconds: 1));

    api.failures = 0;
    final again = container.listen(movieCollectionProvider('tt0000001'), (_, _) {});
    await tester.pump();
    await tester.pump();
    expect(again.read().value?.name, 'Films');
    again.close();
    await tester.pump(const Duration(minutes: 6));
  });
}
