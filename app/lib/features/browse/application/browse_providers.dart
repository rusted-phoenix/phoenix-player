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

/// Paged list state: items so far, whether more pages exist.
class BrowsePage {
  const BrowsePage({required this.items, required this.page, required this.hasMore});

  /// `MovieItem` or `ShowItem` entries.
  final List<Object> items;
  final int page;
  final bool hasMore;
}

/// Loads pages of movies/shows from the Rust catalog client.
class BrowseNotifier extends AsyncNotifier<BrowsePage> {
  BrowseNotifier(this.query);

  final BrowseQuery query;
  bool _loadingMore = false;

  Future<List<Object>> _fetch(int page) {
    final keywords = query.keywords.trim().isEmpty ? null : query.keywords.trim();
    return switch (query.kind) {
      BrowseKind.movies => catalog.listMovies(
          page: page,
          sort: query.sort,
          keywords: keywords,
          genre: query.genre,
        ),
      BrowseKind.shows => catalog.listShows(
          page: page,
          sort: query.sort,
          keywords: keywords,
          genre: query.genre,
        ),
    };
  }

  @override
  Future<BrowsePage> build() async {
    final items = await _fetch(1);
    return BrowsePage(items: items, page: 1, hasMore: items.isNotEmpty);
  }

  /// Appends the next page (no-op while loading or at the end).
  Future<void> loadMore() async {
    final current = state.value;
    if (current == null || !current.hasMore || _loadingMore) return;
    _loadingMore = true;
    try {
      final next = await _fetch(current.page + 1);
      state = AsyncData(BrowsePage(
        items: [...current.items, ...next],
        page: current.page + 1,
        hasMore: next.isNotEmpty,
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
