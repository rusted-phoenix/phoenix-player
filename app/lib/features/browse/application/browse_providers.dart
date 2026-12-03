import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';

/// Which catalog section a browse screen shows.
enum BrowseKind { movies, shows }

/// What to list. Records compare by value, so equal queries share state.
typedef BrowseQuery = ({BrowseKind kind, String keywords, SortBy sort, String? genre});

/// Available genres for movies or shows, sorted by title count.
final genresProvider = FutureProvider.family<List<GenreItem>, BrowseKind>(
  (ref, kind) => catalog.listGenres(movies: kind == BrowseKind.movies),
);

/// Years the Newest list offers (newest first, from the catalog's manifest).
/// Newest shows one year at a time; the catalog requires one.
final yearsProvider = FutureProvider.family<List<String>, BrowseKind>(
  (ref, kind) => catalog.listYears(movies: kind == BrowseKind.movies),
);

/// Paged list state: items so far, and the catalog page to load next.
class BrowsePage {
  const BrowsePage({required this.items, required this.nextPage});

  /// `MovieItem` or `ShowItem` entries.
  final List<Object> items;

  /// Catalog page for [BrowseNotifier.loadMore]; `null` at the end.
  final int? nextPage;

  bool get hasMore => nextPage != null;
}

/// Loads pages of movies/shows from the Rust catalog client.
class BrowseNotifier extends AsyncNotifier<BrowsePage> {
  BrowseNotifier(this.query);

  final BrowseQuery query;
  bool _loadingMore = false;

  /// One catalog page. The screens call [loadMore] until the grid reaches past
  /// the bottom of the window (`BrowseEndListener`).
  Future<({List<Object> items, int? nextPage})> _fetch(int page) async {
    final keywords = query.keywords.trim().isEmpty ? null : query.keywords.trim();
    switch (query.kind) {
      case BrowseKind.movies:
        final p = await catalog.listMovies(
          page: page,
          sort: query.sort,
          keywords: keywords,
          genre: query.genre,
        );
        return (items: List<Object>.of(p.items), nextPage: p.nextPage);
      case BrowseKind.shows:
        final p = await catalog.listShows(
          page: page,
          sort: query.sort,
          keywords: keywords,
          genre: query.genre,
        );
        return (items: List<Object>.of(p.items), nextPage: p.nextPage);
    }
  }

  @override
  Future<BrowsePage> build() async {
    final first = await _fetch(1);
    return BrowsePage(items: first.items, nextPage: first.nextPage);
  }

  /// Appends the next page (no-op while loading or at the end).
  Future<void> loadMore() async {
    final current = state.value;
    final page = current?.nextPage;
    if (current == null || page == null || _loadingMore) return;
    _loadingMore = true;
    try {
      final next = await _fetch(page);
      state = AsyncData(BrowsePage(
        items: [...current.items, ...next.items],
        // An empty page ends the list.
        nextPage: next.items.isEmpty ? null : next.nextPage,
      ));
    } catch (_) {
      // Keep what we have; the user can scroll again to retry.
    } finally {
      _loadingMore = false;
    }
  }
}

final browseProvider =
    AsyncNotifierProvider.family<BrowseNotifier, BrowsePage, BrowseQuery>(BrowseNotifier.new);
