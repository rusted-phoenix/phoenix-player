import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../app/provider_cache.dart';
import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';
import '../../recommendations/application/recommendation_editor.dart' show seriesFilterRevisionProvider;
import 'metadata_source.dart' show metadataSourceProvider, usesTmdbProvider;

/// Maximum consecutive raw pages scanned to bridge a filtered-out gap before
/// pausing for an explicit user-triggered "Load more".
const int kMaxBrowseScanPages = 3;

/// Bounded per-epoch raw-ID tracking capacity to detect repeated catalog pages
/// without unbounded memory growth during long sessions.
const int _maxTrackedRawIds = 2048;
const int _maxTrackedFallbackMixed = 256;

/// One fetched catalog page with optional filtering metadata for series browse.
typedef BrowseFetchResult = ({
  List<Object> items,
  int? nextPage,
  int filteredOut,
  int scannedPages,
});

/// Injectable page loader (overridable in unit/widget tests).
typedef BrowseFetch = Future<BrowseFetchResult> Function(BrowseQuery query, int page);

/// Budget-aware catalog chunk including raw upstream IDs for repeat detection.
typedef BrowsePageChunk = ({
  List<Object> items,
  int? nextPage,
  int filteredOut,
  int scannedPages,
  List<String>? rawIds,
});

/// Authoritative budget-aware page loader: [maxScanPages] bounds how many raw
/// upstream pages one call may consume (always clamped to `1..=kMaxBrowseScanPages`).
typedef BrowseChunkFetch = Future<BrowsePageChunk> Function(
  BrowseQuery query,
  int page,
  int maxScanPages,
);

Future<BrowsePageChunk> _defaultBrowseChunkFetch(
  BrowseQuery query,
  int page,
  int maxScanPages,
) async {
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
      return (
        items: List<Object>.of(p.items),
        nextPage: p.nextPage,
        filteredOut: 0,
        scannedPages: 1,
        rawIds: null,
      );
    case BrowseKind.shows:
      final p = await catalog.listShows(
        page: page,
        sort: query.sort,
        keywords: keywords,
        genre: query.genre,
        year: query.year,
        studio: query.studio,
        theme: query.theme,
        maxScanPages: maxScanPages,
      );
      if (keywords == null) prefetchThemes(p.items.map((s) => s.imdbId), movies: false);
      return (
        items: List<Object>.of(p.items),
        nextPage: p.nextPage,
        filteredOut: p.filteredOut,
        scannedPages: p.scannedPages,
        rawIds: p.rawIds,
      );
  }
}

Future<BrowseFetchResult> _defaultBrowseFetch(BrowseQuery query, int page) async {
  final chunk = await _defaultBrowseChunkFetch(query, page, kMaxBrowseScanPages);
  return (
    items: chunk.items,
    nextPage: chunk.nextPage,
    filteredOut: chunk.filteredOut,
    scannedPages: chunk.scannedPages,
  );
}

final browseFetchProvider = Provider<BrowseFetch>((ref) => _defaultBrowseFetch);

final browseChunkFetchProvider = Provider<BrowseChunkFetch>((ref) {
  final legacy = ref.watch(browseFetchProvider);
  if (!identical(legacy, _defaultBrowseFetch)) {
    return (query, page, _) async {
      final r = await legacy(query, page);
      return (
        items: r.items,
        nextPage: r.nextPage,
        filteredOut: r.filteredOut,
        scannedPages: r.scannedPages,
        rawIds: null,
      );
    };
  }
  return _defaultBrowseChunkFetch;
});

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

  /// Incremented on every [build] so pagination requests from an earlier policy
  /// or provider epoch can neither block nor clear a newer epoch's loads.
  int _epoch = 0;
  int _loadToken = 0;
  int? _activeLoadToken;

  /// Bounded per-epoch raw catalog IDs seen so far (for repeat detection across
  /// pagination calls without unbounded memory growth).
  final Set<String> _seenRawIds = <String>{};

  /// Bounded fallback mixed-page signatures used only when a test override does
  /// not provide raw upstream IDs.
  final Set<String> _seenFallbackMixed = <String>{};

  bool get _usesSeriesFilter => query.kind == BrowseKind.shows && query.keywords.trim().isEmpty;

  static String _itemId(Object item) => switch (item) {
    MovieItem m => m.imdbId,
    ShowItem s => s.imdbId,
    _ => throw ArgumentError.value(item),
  };

  static String? _fallbackMixedSignature(BrowsePageChunk chunk) {
    if (chunk.rawIds != null || chunk.items.isEmpty || chunk.filteredOut <= 0) return null;
    final ids = chunk.items.map(_itemId).join(',');
    return '$ids|${chunk.filteredOut}';
  }

  static void _addBounded(Set<String> target, Iterable<String> entries, int maxSize) {
    for (final e in entries) {
      target.remove(e);
      target.add(e);
      while (target.length > maxSize) {
        target.remove(target.first);
      }
    }
  }

  bool _isRepeatedRawPage(
    BrowsePageChunk chunk, {
    required Set<String> pendingRawIds,
    required Set<String> pendingFallbackMixed,
  }) {
    final rawIds = chunk.rawIds;
    if (rawIds != null) {
      if (rawIds.isEmpty) return false;
      var anyNew = false;
      for (final id in rawIds) {
        if (!_seenRawIds.contains(id) && pendingRawIds.add(id)) {
          anyNew = true;
        }
      }
      return !anyNew;
    }
    final sig = _fallbackMixedSignature(chunk);
    if (sig == null) return false;
    if (_seenFallbackMixed.contains(sig) || !pendingFallbackMixed.add(sig)) {
      return true;
    }
    return false;
  }

  /// One catalog page chunk capped at [maxScanPages] raw upstream pages.
  Future<BrowsePageChunk> _fetchChunk(int page, int maxScanPages) =>
      ref.read(browseChunkFetchProvider)(query, page, maxScanPages.clamp(1, kMaxBrowseScanPages));

  @override
  Future<BrowsePage> build() async {
    final epoch = ++_epoch;
    _activeLoadToken = null;
    _seenRawIds.clear();
    _seenFallbackMixed.clear();
    if (_usesSeriesFilter) ref.watch(seriesFilterRevisionProvider);
    ref.watch(usesTmdbProvider);
    ref.watch(metadataSourceProvider.select((m) => m?.generation));
    ref.cacheFor(query.keywords.trim().isEmpty
        ? perTitleCacheDuration
        : const Duration(seconds: 30));
    final first = await _fetchChunk(1, kMaxBrowseScanPages);
    if (!ref.mounted || epoch != _epoch) {
      return const BrowsePage(items: [], nextPage: null);
    }
    if (first.rawIds case final rawIds?) {
      _addBounded(_seenRawIds, rawIds, _maxTrackedRawIds);
    } else if (_fallbackMixedSignature(first) case final sig?) {
      _addBounded(_seenFallbackMixed, [sig], _maxTrackedFallbackMixed);
    }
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

  /// Appends the next page (no-op while loading, reloading, at the end, or
  /// paused after a filtered-out scan cap).
  Future<void> loadMore() => _loadMore(manual: false);

  /// User-triggered continuation after consecutive filtered-out pages paused
  /// automatic scrolling at [kMaxBrowseScanPages].
  Future<void> loadMoreManually() => _loadMore(manual: true);

  Future<void> _loadMore({required bool manual}) async {
    // Never paginate against retained AsyncValue data while a replacement
    // page 1 is loading or after an error.
    if (state.isLoading || state.hasError) return;
    final current = state.value;
    final startPage = current?.nextPage;
    if (current == null || startPage == null || _activeLoadToken != null) return;
    if (current.pausedAfterFiltered && !manual) return;

    final epoch = _epoch;
    final token = ++_loadToken;
    _activeLoadToken = token;
    final policyRev = _usesSeriesFilter ? ref.read(seriesFilterRevisionProvider) : null;
    final sourceTmdb = ref.read(usesTmdbProvider);
    final sourceGen = ref.read(metadataSourceProvider)?.generation;

    bool isStale() =>
        !ref.mounted ||
        epoch != _epoch ||
        _activeLoadToken != token ||
        state.isLoading ||
        !identical(state.value, current) ||
        (policyRev != null && ref.read(seriesFilterRevisionProvider) != policyRev) ||
        ref.read(usesTmdbProvider) != sourceTmdb ||
        ref.read(metadataSourceProvider)?.generation != sourceGen;

    try {
      var page = startPage;
      var scanned = 0;
      final pendingRawIds = <String>{};
      final pendingFallbackMixed = <String>{};
      BrowsePage? updated;
      while (scanned < kMaxBrowseScanPages) {
        final remaining = kMaxBrowseScanPages - scanned;
        final next = await _fetchChunk(page, remaining);
        if (isStale()) return;

        scanned += next.scannedPages > 0 ? next.scannedPages : 1;
        final repeatedRaw = _isRepeatedRawPage(
          next,
          pendingRawIds: pendingRawIds,
          pendingFallbackMixed: pendingFallbackMixed,
        );
        final candidate = current.append(
          page,
          next.items,
          next.nextPage,
          filteredGap: next.filteredOut > 0 && !repeatedRaw,
        );
        if (candidate.items.length > current.items.length) {
          updated = candidate;
          break;
        }
        if (repeatedRaw) {
          updated = BrowsePage(items: current.items, nextPage: null);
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
      if (updated != null && !isStale()) {
        _addBounded(_seenRawIds, pendingRawIds, _maxTrackedRawIds);
        _addBounded(_seenFallbackMixed, pendingFallbackMixed, _maxTrackedFallbackMixed);
        state = AsyncData(updated);
      }
    } catch (_) {
      // Keep what we have (and leave seen-raw tracking untouched so retry works).
    } finally {
      if (_activeLoadToken == token) _activeLoadToken = null;
    }
  }
}

final browseProvider =
    AsyncNotifierProvider.autoDispose.family<BrowseNotifier, BrowsePage, BrowseQuery>(BrowseNotifier.new);
