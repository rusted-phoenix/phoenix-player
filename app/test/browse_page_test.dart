import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/recommendations/application/recommendation_editor.dart';
import 'package:phoenix/src/rust/api/types.dart';

MovieItem movie(String id) => MovieItem(
  imdbId: id,
  title: 'Open film',
  synopsis: '',
  genres: const [],
  directors: const [],
  cast: const [],
  sources: const [],
);

ShowItem showItem(String id, [String? title]) => ShowItem(
  imdbId: id,
  title: title ?? 'Show $id',
  synopsis: '',
  numSeasons: 1,
);

const BrowseQuery _showsBrowse = (
  kind: BrowseKind.shows,
  keywords: '',
  sort: SortBy.popular,
  genre: null,
  year: null,
  studio: null,
  theme: null,
);

const BrowseQuery _moviesBrowse = (
  kind: BrowseKind.movies,
  keywords: '',
  sort: SortBy.popular,
  genre: null,
  year: null,
  studio: null,
  theme: null,
);

void main() {
  test('overlap preserves order and a repeated page ends infinite scroll', () {
    final page = BrowsePage(items: [movie('tt1')], nextPage: 2);
    final more = page.append(2, [movie('tt1'), movie('tt2'), movie('tt2')], 3);
    expect(more.items.cast<MovieItem>().map((m) => m.imdbId), ['tt1', 'tt2']);
    expect(more.nextPage, 3);
    final end = more.append(3, [movie('tt2'), movie('tt1')], 4);
    expect(end.items, same(more.items));
    expect(end.hasMore, isFalse);
    expect(page.append(2, [movie('tt3')], 2).hasMore, isFalse);
    expect(page.append(2, const [], 3).hasMore, isFalse);
  });

  test('overlap plus hidden anime bridges forward within scan cap and pauses at cap for manual load more', () async {
    final requested = <int>[];
    var failPage6Once = true;
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        browseFetchProvider.overrideWithValue((q, page) async {
          requested.add(page);
          return switch (page) {
            1 => (items: [showItem('tt1')], nextPage: 2, filteredOut: 0, scannedPages: 1),
            // Page 2 has only an already-seen item plus hidden anime: should auto-bridge to page 3.
            2 => (items: [showItem('tt1')], nextPage: 3, filteredOut: 5, scannedPages: 1),
            3 => (items: [showItem('tt2')], nextPage: 4, filteredOut: 1, scannedPages: 1),
            // Rust hit its 3-page scan cap on pages 4..6 and returned empty with cursor 6.
            4 => (items: const <Object>[], nextPage: 6, filteredOut: 30, scannedPages: 3),
            6 when failPage6Once => (() {
              failPage6Once = false;
              throw StateError('transient failure');
            })(),
            6 => (items: [showItem('tt3')], nextPage: null, filteredOut: 0, scannedPages: 1),
            _ => (items: const <Object>[], nextPage: null, filteredOut: 0, scannedPages: 1),
          };
        }),
      ],
    );
    addTearDown(container.dispose);

    final first = await container.read(browseProvider(_showsBrowse).future);
    expect(first.items.cast<ShowItem>().map((s) => s.imdbId), ['tt1']);
    expect(first.pausedAfterFiltered, isFalse);

    // Bridges overlap+hidden page 2 to visible page 3 in one loadMore.
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    final bridged = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(bridged.items.cast<ShowItem>().map((s) => s.imdbId), ['tt1', 'tt2']);
    expect(bridged.nextPage, 4);
    expect(bridged.pausedAfterFiltered, isFalse);

    // Hits 3-page scan cap: pauses auto-scroll while keeping nextPage = 6.
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    final paused = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(paused.items.cast<ShowItem>().map((s) => s.imdbId), ['tt1', 'tt2']);
    expect(paused.nextPage, 6);
    expect(paused.pausedAfterFiltered, isTrue);

    // Automatic loadMore does nothing while paused.
    final countBeforeAuto = requested.length;
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    expect(requested.length, countBeforeAuto);

    // Manual loadMore hits transient error: keeps items and retryable nextPage.
    await container.read(browseProvider(_showsBrowse).notifier).loadMoreManually();
    final afterFail = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(afterFail.nextPage, 6);
    expect(afterFail.pausedAfterFiltered, isTrue);

    // Retrying manual loadMore succeeds and reaches the true end.
    await container.read(browseProvider(_showsBrowse).notifier).loadMoreManually();
    final done = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(done.items.cast<ShowItem>().map((s) => s.imdbId), ['tt1', 'tt2', 'tt3']);
    expect(done.hasMore, isFalse);
    expect(done.pausedAfterFiltered, isFalse);
  });

  test('series filter toggle reloads series browse, drops late loadMore responses, and leaves movies and search alone', () async {
    var hideAnime = true;
    var movieFetches = 0;
    var searchFetches = 0;
    final page2Gate = Completer<BrowseFetchResult>();
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        browseFetchProvider.overrideWithValue((q, page) async {
          if (q.kind == BrowseKind.movies) {
            movieFetches++;
            return (items: [movie('tt_m1')], nextPage: null, filteredOut: 0, scannedPages: 1);
          }
          if (q.keywords.isNotEmpty) {
            searchFetches++;
            return (items: [showItem('tt_anime')], nextPage: null, filteredOut: 0, scannedPages: 1);
          }
          if (page == 2) return page2Gate.future;
          return hideAnime
              ? (items: [showItem('tt_live')], nextPage: 2, filteredOut: 1, scannedPages: 1)
              : (items: [showItem('tt_anime'), showItem('tt_live')], nextPage: null, filteredOut: 0, scannedPages: 1);
        }),
      ],
    );
    addTearDown(container.dispose);

    final searchQ = searchQuery(BrowseKind.shows, 'anime');
    final subShows = container.listen(browseProvider(_showsBrowse), (_, _) {});
    final subMovies = container.listen(browseProvider(_moviesBrowse), (_, _) {});
    final subSearch = container.listen(browseProvider(searchQ), (_, _) {});
    addTearDown(() {
      subShows.close();
      subMovies.close();
      subSearch.close();
    });

    final initialShows = await container.read(browseProvider(_showsBrowse).future);
    await container.read(browseProvider(_moviesBrowse).future);
    await container.read(browseProvider(searchQ).future);
    expect(initialShows.items.cast<ShowItem>().map((s) => s.imdbId), ['tt_live']);

    // Start a page-2 fetch while hideAnime == true, then toggle hideAnime OFF before it finishes.
    final lateLoad = container.read(browseProvider(_showsBrowse).notifier).loadMore();
    hideAnime = false;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    final reloaded = await container.read(browseProvider(_showsBrowse).future);
    expect(reloaded.items.cast<ShowItem>().map((s) => s.imdbId), ['tt_anime', 'tt_live']);

    // Complete the stale page-2 response from the previous policy: must be ignored.
    page2Gate.complete((items: [showItem('tt_stale')], nextPage: 3, filteredOut: 0, scannedPages: 1));
    await lateLoad;
    final afterLate = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(afterLate.items.cast<ShowItem>().map((s) => s.imdbId), ['tt_anime', 'tt_live']);
    expect(movieFetches, 1, reason: 'Movies browse must not reload on series filter change');
    expect(searchFetches, 1, reason: 'Direct search must not reload on series filter change');
  });
}
