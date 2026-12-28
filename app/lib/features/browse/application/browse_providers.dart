import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../app/provider_cache.dart';
import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';
import '../../recommendations/application/recommendation_editor.dart' show seriesFilterRevisionProvider;
import 'metadata_source.dart' show usesTmdbProvider;

/// Maximum consecutive raw pages scanned to bridge a filtered-out gap before
/// pausing for an explicit user-triggered "Load more".
const int kMaxBrowseScanPages = 3;

/// One fetched catalog page with optional filtering metadata for series browse.
typedef BrowseFetchResult = ({
  List<Object> items,
  int? nextPage,
  int filteredOut,
  int scannedPages,
});

/// Injectable page loader (overridable in unit/widget tests).
typedef BrowseFetch = Future<BrowseFetchResult> Function(BrowseQuery query, int page);

Future<BrowseFetchResult> _defaultBrowseFetch(BrowseQuery query, int page) async {
  final keywords = query.keywords.trim().isEmpty ? null : query.keywords.trim();
  switch (query.kind) {
    case BrowseKind.movies:
      final p = await catalog.listMovies(
        page: page,
        sort: query.sort,
        keywords: keywords,
        genre: query.genre,
        year: query.year,
        studio: query.studio,
        theme: query.theme,
      );
      if (keywords == null) prefetchThemes(p.items.map((m) => m.imdbId), movies: true);
      return (items: List<Object>.of(p.items), nextPage: p.nextPage, filteredOut: 0, scannedPages: 1);
    case BrowseKind.shows:
      final p = await catalog.listShows(
        page: page,
        sort: query.sort,
        keywords: keywords,
        genre: query.genre,
        year: query.year,
        studio: query.studio,
        theme: query.theme,
      );
      if (keywords == null) prefetchThemes(p.items.map((s) => s.imdbId), movies: false);
      return (
        items: List<Object>.of(p.items),
        nextPage: p.nextPage,
        filteredOut: p.filteredOut,
        scannedPages: p.scannedPages,
      );
  }
}

final browseFetchProvider = Provider<BrowseFetch>((ref) => _defaultBrowseFetch);

/// Which catalog section a browse screen shows.
enum BrowseKind { movies, shows }

/// What to list. Records compare by value, so equal queries share state.
typedef BrowseQuery = ({
  BrowseKind kind,
  String keywords,
  SortBy sort,
  String? genre,
  String? year,
  String? studio,
  String? theme,
});

/// The query of a search for [keywords]: it ignores every filter.
BrowseQuery searchQuery(BrowseKind kind, String keywords) =>
    (kind: kind, keywords: keywords, sort: SortBy.popular, genre: null, year: null, studio: null, theme: null);

/// Available genres for movies or shows, sorted by title count.
final genresProvider = FutureProvider.family<List<GenreItem>, BrowseKind>(
  (ref, kind) => catalog.listGenres(movies: kind == BrowseKind.movies),
);

/// The Studio menu (TMDB mode; empty with Cinemeta): big studios and
/// networks, only those with titles on this page.
final studiosProvider = FutureProvider.family<List<StudioItem>, BrowseKind>(
  (ref, kind) => catalog.listStudios(movies: kind == BrowseKind.movies),
);

/// The year menu, newest first. Legacy: the years the catalog's Newest list
/// offers (one at a time). TMDB: the last ten years, then decades ("2010s").
final yearsProvider = FutureProvider.family<List<String>, BrowseKind>(
  (ref, kind) => catalog.listYears(movies: kind == BrowseKind.movies),
);

/// Paged list state: items so far, and the catalog page to load next.
class BrowsePage {
  const BrowsePage({
    required this.items,
    required this.nextPage,
    this.pausedAfterFiltered = false,
  });

  /// `MovieItem` or `ShowItem` entries.
  final List<Object> items;

  /// Catalog page for [BrowseNotifier.loadMore]; `null` at the end.
  final int? nextPage;

  /// True when consecutive filtered-out pages hit the scan cap, so auto-scroll
  /// stops and the UI offers an explicit "Load more" button instead.
  final bool pausedAfterFiltered;

  bool get hasMore => nextPage != null;

  /// Catalog addons sometimes overlap pages or ignore the requested offset.
  /// When [filteredGap] is true (a page lost items to Hide anime), an advancing
  /// [next] cursor stays live so a bounded continuation can bridge the gap.
  BrowsePage append(
    int page,
    List<Object> incoming,
    int? next, {
    bool filteredGap = false,
    bool pausedAfterFiltered = false,
  }) {
    String id(Object item) => switch (item) {
      MovieItem m => m.imdbId,
      ShowItem s => s.imdbId,
      _ => throw ArgumentError.value(item),
    };
    final seen = items.map(id).toSet();
    final fresh = [for (final item in incoming) if (seen.add(id(item))) item];
    final canContinue = next != null && next > page && (fresh.isNotEmpty || filteredGap);
    return BrowsePage(
      items: fresh.isEmpty ? items : [...items, ...fresh],
      nextPage: canContinue ? next : null,
      pausedAfterFiltered: canContinue && pausedAfterFiltered,
    );
  }
}

/// Looks up in the background what these titles are about (Wikidata themes,
/// remembered per title), so opening one shows "More Like This" without
/// waiting. Only for public lists (catalog pages, Home's shared rails), never
/// search results or personal picks: Wikidata learns nothing about the user.
/// Fire and forget; does nothing without the Rust bridge (tests).
void prefetchThemes(Iterable<String> imdbIds, {required bool movies}) {
  final ids = [for (final id in imdbIds) if (id.isNotEmpty) id];
  if (ids.isEmpty) return;
  try {
    unawaited(catalog.prefetchThemes(imdbIds: ids, movies: movies).catchError((Object _) {}));
  } catch (_) {}
}

/// Loads pages of movies/shows from the Rust catalog client.
class BrowseNotifier extends AsyncNotifier<BrowsePage> {
  BrowseNotifier(this.query);

  final BrowseQuery query;
  bool _loadingMore = false;

  bool get _usesSeriesFilter => query.kind == BrowseKind.shows && query.keywords.trim().isEmpty;

  /// One catalog page. The screens call [loadMore] until the grid reaches past
  /// the bottom of the window (`BrowseEndListener`).
  Future<BrowseFetchResult> _fetch(int page) => ref.read(browseFetchProvider)(query, page);

  @override
  Future<BrowsePage> build() async {
    if (_usesSeriesFilter) ref.watch(seriesFilterRevisionProvider);
    ref.cacheFor(query.keywords.trim().isEmpty
        ? perTitleCacheDuration
        : const Duration(seconds: 30));
    final first = await _fetch(1);
    // The year menu may have given up while the source didn't answer.
    final years = yearsProvider(query.kind);
    if (ref.mounted && ref.read(years.exists) && ref.read(years).hasError) ref.invalidate(years);
    final paused = first.items.isEmpty &&
        first.filteredOut > 0 &&
        first.nextPage != null &&
        first.nextPage! > 1;
    return const BrowsePage(items: [], nextPage: 1).append(
      1,
      first.items,
      first.nextPage,
      filteredGap: first.filteredOut > 0,
      pausedAfterFiltered: paused,
    );
  }

  /// Appends the next page (no-op while loading, at the end, or paused after a
  /// filtered-out scan cap).
  Future<void> loadMore() => _loadMore(manual: false);

  /// User-triggered continuation after consecutive filtered-out pages paused
  /// automatic scrolling at [kMaxBrowseScanPages].
  Future<void> loadMoreManually() => _loadMore(manual: true);

  Future<void> _loadMore({required bool manual}) async {
    final current = state.value;
    final startPage = current?.nextPage;
    if (current == null || startPage == null || _loadingMore) return;
    if (current.pausedAfterFiltered && !manual) return;
    final policyRev = _usesSeriesFilter ? ref.read(seriesFilterRevisionProvider) : null;
    final sourceTmdb = ref.read(usesTmdbProvider);
    _loadingMore = true;
    try {
      var page = startPage;
      var scanned = 0;
      var anyFiltered = false;
      BrowsePage? updated;
      while (scanned < kMaxBrowseScanPages) {
        final next = await _fetch(page);
        if (!ref.mounted || !identical(state.value, current)) return;
        if (policyRev != null && ref.read(seriesFilterRevisionProvider) != policyRev) return;
        if (ref.read(usesTmdbProvider) != sourceTmdb) return;
        scanned += next.scannedPages > 0 ? next.scannedPages : 1;
        anyFiltered = anyFiltered || next.filteredOut > 0;
        final candidate = current.append(
          page,
          next.items,
          next.nextPage,
          filteredGap: anyFiltered,
        );
        if (candidate.items.length > current.items.length) {
          updated = candidate;
          break;
        }
        if (candidate.nextPage != null && candidate.nextPage! > page) {
          if (scanned >= kMaxBrowseScanPages) {
            updated = BrowsePage(
              items: current.items,
              nextPage: candidate.nextPage,
              pausedAfterFiltered: true,
            );
            break;
          }
          page = candidate.nextPage!;
          continue;
        }
        updated = candidate;
        break;
      }
      if (updated != null && ref.mounted && identical(state.value, current)) {
        state = AsyncData(updated);
      }
    } catch (_) {
      // Keep what we have; the user can scroll or tap Load more again to retry.
    } finally {
      _loadingMore = false;
    }
  }
}

final browseProvider =
    AsyncNotifierProvider.autoDispose.family<BrowseNotifier, BrowsePage, BrowseQuery>(BrowseNotifier.new);
