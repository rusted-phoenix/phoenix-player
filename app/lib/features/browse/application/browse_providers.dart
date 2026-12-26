import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../app/provider_cache.dart';
import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';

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
  const BrowsePage({required this.items, required this.nextPage});

  /// `MovieItem` or `ShowItem` entries.
  final List<Object> items;

  /// Catalog page for [BrowseNotifier.loadMore]; `null` at the end.
  final int? nextPage;

  bool get hasMore => nextPage != null;

  /// Catalog addons sometimes overlap pages or ignore the requested offset.
  BrowsePage append(int page, List<Object> incoming, int? next) {
    String id(Object item) => switch (item) {
      MovieItem m => m.imdbId,
      ShowItem s => s.imdbId,
      _ => throw ArgumentError.value(item),
    };
    final seen = items.map(id).toSet();
    final fresh = [for (final item in incoming) if (seen.add(id(item))) item];
    return BrowsePage(
      items: fresh.isEmpty ? items : [...items, ...fresh],
      nextPage: fresh.isNotEmpty && next != null && next > page ? next : null,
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
          year: query.year,
          studio: query.studio,
          theme: query.theme,
        );
        if (keywords == null) prefetchThemes(p.items.map((m) => m.imdbId), movies: true);
        return (items: List<Object>.of(p.items), nextPage: p.nextPage);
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
        return (items: List<Object>.of(p.items), nextPage: p.nextPage);
    }
  }

  @override
  Future<BrowsePage> build() async {
    ref.cacheFor(query.keywords.trim().isEmpty
        ? perTitleCacheDuration
        : const Duration(seconds: 30));
    final first = await _fetch(1);
    // The year menu may have given up while the source didn't answer.
    final years = yearsProvider(query.kind);
    if (ref.mounted && ref.read(years.exists) && ref.read(years).hasError) ref.invalidate(years);
    return const BrowsePage(items: [], nextPage: 1).append(1, first.items, first.nextPage);
  }

  /// Appends the next page (no-op while loading or at the end).
  Future<void> loadMore() async {
    final current = state.value;
    final page = current?.nextPage;
    if (current == null || page == null || _loadingMore) return;
    _loadingMore = true;
    try {
      final next = await _fetch(page);
      if (!ref.mounted || !identical(state.value, current)) return;
      state = AsyncData(current.append(page, next.items, next.nextPage));
    } catch (_) {
      // Keep what we have; the user can scroll again to retry.
    } finally {
      _loadingMore = false;
    }
  }
}

final browseProvider =
    AsyncNotifierProvider.autoDispose.family<BrowseNotifier, BrowsePage, BrowseQuery>(BrowseNotifier.new);
