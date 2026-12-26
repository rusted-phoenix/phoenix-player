import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../app/provider_cache.dart';
import '../../../app/serial_queue.dart';
import '../../../src/rust/frb_generated.dart' show RustLib;
import '../../../src/rust/api/cast.dart' as cast_api;
import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/discover.dart' as discover;
import '../../../src/rust/api/store.dart' as store;
import '../../../src/rust/api/stream.dart' as stream_api;
import '../../../src/rust/api/types.dart';
import '../../../ui/mobile/mobile_platform.dart' show compatibilityVideoModeByDefault, isAndroidTv;
import '../../details/presentation/show_details_screen.dart' show showDetailProvider;
import '../../details/presentation/source_picker.dart' show formatBytes;
import '../../diagnostics/application/error_report.dart';
import '../../player/application/dialogue_boost.dart';
import 'browse_providers.dart';
import 'metadata_source.dart';
import 'release.dart';
import 'title_details.dart';
import '../../../l10n/l10n.dart';
import '../../recommendations/application/recommendation_editor.dart' show recommendationPreferencesRevisionProvider;

/// Platform UI mode: widescreen desktop UX (also on Android TV) vs Liquid Glass mobile UX.
enum UiMode {
  /// Windows / macOS / Linux: mouse, keyboard, window chrome.
  desktop,

  /// Phones and tablets: touch.
  mobile,

  /// Android TV: the desktop screens on a TV, driven by the remote's D-pad.
  tv;

  /// True for the landscape big-screen layouts (desktop and TV).
  bool get isBigScreen => this != UiMode.mobile;
}

/// Resolves the UI surface from the host platform (overridable in widget tests).
final uiModeProvider = Provider<UiMode>((ref) {
  return switch (defaultTargetPlatform) {
    TargetPlatform.android when isAndroidTv => UiMode.tv,
    TargetPlatform.iOS || TargetPlatform.android => UiMode.mobile,
    _ => UiMode.desktop,
  };
});

/// Active filter state for a browse section (owned in Riverpod so the desktop
/// top bar and mobile filter sheets stay synchronized with the grid).
///
/// TMDB mode combines every sort with a genre and a year or decade. Legacy
/// mode (the Stremio catalog) has three fixed lists: Newest takes a year
/// instead of a genre, and the others take no year.
class BrowseFilterState {
  const BrowseFilterState({
    this.sort = SortBy.popular,
    this.genre,
    this.year,
    this.studio,
    this.theme,
  });

  final SortBy sort;

  /// Genre (`null` = all).
  final String? genre;

  /// Year (`"2024"`) or, with TMDB, decade (`"2010s"`). `null` = all years
  /// with TMDB, the newest year for Legacy's Newest.
  final String? year;

  /// Studio key from [studiosProvider] (`null` = all studios). TMDB only.
  final String? studio;

  /// Theme key, picked in the search (`null` = none). TMDB only.
  final String? theme;

  /// The sort this mode offers: Oldest is TMDB's.
  SortBy sortFor({required bool tmdb}) => !tmdb && sort == SortBy.oldest ? SortBy.popular : sort;

  /// Whether the year menu shows (with TMDB for every sort).
  bool showsYear({required bool tmdb}) => tmdb || sortFor(tmdb: tmdb) == SortBy.newest;

  /// Whether the genre filter shows (Legacy's Newest takes a year instead).
  bool showsGenres({required bool tmdb}) => tmdb || sortFor(tmdb: tmdb) != SortBy.newest;

  /// The year to ask for: Legacy only takes single years, and only on Newest.
  String? yearFor({required bool tmdb}) {
    if (!showsYear(tmdb: tmdb)) return null;
    final y = year;
    if (y == null || tmdb) return y;
    return RegExp(r'^\d{4}$').hasMatch(y) ? y : null;
  }

  BrowseFilterState copyWith({
    SortBy? sort,
    String? Function()? genre,
    String? Function()? year,
    String? Function()? studio,
    String? Function()? theme,
  }) {
    return BrowseFilterState(
      sort: sort ?? this.sort,
      genre: genre != null ? genre() : this.genre,
      year: year != null ? year() : this.year,
      studio: studio != null ? studio() : this.studio,
      theme: theme != null ? theme() : this.theme,
    );
  }

  BrowseQuery toQuery(BrowseKind kind, {required bool tmdb}) => (
        kind: kind,
        keywords: '',
        sort: sortFor(tmdb: tmdb),
        genre: showsGenres(tmdb: tmdb) ? genre : null,
        year: yearFor(tmdb: tmdb),
        studio: tmdb ? studio : null,
        theme: tmdb ? theme : null,
      );
}

/// The name the Studio menu shows for [key], `null` for all studios (or a key
/// the menu doesn't list).
String? studioNameOf(String? key, List<StudioItem> studios) =>
    key == null ? null : studios.where((s) => s.key == key).firstOrNull?.name;

/// The sorts a browse page offers in this mode.
List<SortBy> browseSorts({required bool tmdb}) => tmdb
    ? const [SortBy.popular, SortBy.featured, SortBy.newest, SortBy.oldest]
    : const [SortBy.popular, SortBy.featured, SortBy.newest];

class BrowseFilterNotifier extends Notifier<BrowseFilterState> {
  BrowseFilterNotifier(this.kind);

  final BrowseKind kind;

  @override
  BrowseFilterState build() {
    // TMDB and Cinemeta offer different genres; one the new source doesn't
    // know would name a list it doesn't filter. Only TMDB has themes.
    ref.listen(usesTmdbProvider, (_, _) => state = state.copyWith(genre: () => null, theme: () => null));
    return const BrowseFilterState();
  }

  void setSort(SortBy v) => state = state.copyWith(sort: v);
  void setGenre(String? v) => state = state.copyWith(genre: () => v);
  void setYear(String? v) => state = state.copyWith(year: () => v);
  void setStudio(String? v) => state = state.copyWith(studio: () => v);

  void setTheme(String? v) => state = state.copyWith(theme: () => v);

  /// Shows everything of this one theme, genre or studio, whatever the page
  /// was filtered by before.
  void showOnly({String? genre, String? studio, String? theme}) =>
      state = BrowseFilterState(genre: genre, studio: studio, theme: theme);

  /// Back to how the page first opens.
  void reset() => state = const BrowseFilterState();
}

final browseFilterProvider =
    NotifierProvider.family<BrowseFilterNotifier, BrowseFilterState, BrowseKind>(
  BrowseFilterNotifier.new,
);

/// Home discovery feed: trending movies (Spotlight + Top 10) and trending series.
/// The other Home rails load on their own (below) so they never hold up the page.
class HomeFeed {
  const HomeFeed({
    required this.spotlight,
    required this.topTenMovies,
    required this.trendingShows,
  });

  final List<MovieItem> spotlight;
  final List<MovieItem> topTenMovies;
  final List<ShowItem> trendingShows;
}

/// Home's feed is retried once, after a second: the catalog already falls
/// back between sources, and Riverpod's default (ten tries over about 40 s)
/// kept a spinner up for a minute before Home said the source was down.
Duration? homeFeedRetry(int retryCount, Object error) => retryCount < 1 ? const Duration(seconds: 1) : null;

final homeFeedProvider = FutureProvider<HomeFeed>(retry: homeFeedRetry, (ref) {
  // On a new day the lists load beside the ones on screen, which stay for good if nobody
  // answers: a PC that slept has no network yet. The reload then finds them cached.
  Timer? again;
  ref.onDispose(() => again?.cancel());
  Future<void> renew(int tries) async {
    try {
      await _loadHomeFeed();
      if (ref.mounted) ref.invalidateSelf();
    } catch (e) {
      final wait = homeRowRetry(tries, e);
      if (ref.mounted && wait != null) again = Timer(wait, () => unawaited(renew(tries + 1)));
    }
  }

  ref.listen(todayProvider, (_, _) {
    again?.cancel();
    unawaited(renew(0));
  });
  return _loadHomeFeed();
});

Future<HomeFeed> _loadHomeFeed() async {
  final results = await Future.wait([
    catalog.listMovies(page: 1, sort: SortBy.popular),
    catalog.listShows(page: 1, sort: SortBy.popular),
  ]);
  final trending = (results[0] as MoviePage).items;
  final shows = (results[1] as ShowPage).items;
  prefetchThemes(trending.map((m) => m.imdbId), movies: true);
  prefetchThemes(shows.map((s) => s.imdbId), movies: false);
  return HomeFeed(
    spotlight: trending.take(5).toList(),
    topTenMovies: trending.take(10).toList(),
    trendingShows: shows.take(16).toList(),
  );
}

/// [movies] after starting a background theme lookup for them.
List<MovieItem> _withThemes(List<MovieItem> movies) {
  prefetchThemes(movies.map((m) => m.imdbId), movies: true);
  return movies;
}

/// Home's other rows try again for about a minute after a failure. They load on every
/// new day, for a PC that slept right as it wakes up and has no network yet. A row that
/// was there stays meanwhile, and afterwards if nothing answers.
Duration? homeRowRetry(int retryCount, Object error) =>
    retryCount < 4 ? Duration(seconds: const [2, 5, 10, 30][retryCount]) : null;

/// Home "New Releases": popular movies released in the last ~5 months.
final newReleasesProvider = FutureProvider<List<MovieItem>>(
  retry: homeRowRetry,
  (ref) async {
    ref.watch(todayProvider);
    return _withThemes(await discover.newReleaseMovies());
  },
);

/// Reloads every list that comes from the metadata source (after the user
/// changes the catalog addon, or the source switches by itself).
void invalidateCatalogQueries(Ref ref) {
  ref.invalidate(browseProvider);
  ref.invalidate(genresProvider);
  ref.invalidate(yearsProvider);
  ref.invalidate(studiosProvider);
  ref.invalidate(homeFeedProvider);
  ref.invalidate(newReleasesProvider);
  ref.invalidate(topRatedMoviesProvider);
  ref.invalidate(recommendedMoviesProvider);
  ref.invalidate(recommendedShowsProvider);
  ref.invalidate(hiddenGemsProvider);
  ref.invalidate(newEpisodesProvider);
  ref.invalidate(similarMoviesProvider);
  ref.invalidate(similarShowsProvider);
  ref.invalidate(showDetailProvider);
  ref.invalidate(titleDetailsProvider);
  ref.invalidate(freshReleasesProvider);
}

/// Home "Top rated": well-voted classics by their rating (IMDb's with the
/// Stremio catalog, TMDB's with TMDB).
final topRatedMoviesProvider = FutureProvider<List<MovieItem>>(
  retry: homeRowRetry,
  (ref) async {
    ref.watch(todayProvider);
    return _withThemes(await discover.topRatedMovies());
  },
);

/// Local feedback is independent of library sync. Serialize rapid toggles and
/// update the rails only after the write succeeds.
class RecommendationFeedback extends Notifier<Set<String>> {
  final _writes = SerialQueue();

  @override
  Set<String> build() {
    if (!RustLib.instance.initialized) return const {};
    return discover.hiddenRecommendations().toSet();
  }

  Future<void> toggle(String id) => _writes.run(() async {
    if (!ref.mounted) return;
    final hide = !state.contains(id);
    if (RustLib.instance.initialized) {
      try {
        await discover.setRecommendationHidden(imdbId: id, hidden: hide);
      } catch (e) {
        if (ref.mounted) ref.read(libraryWriteFailureProvider.notifier).report(e);
        return;
      }
    }
    if (!ref.mounted) return;
    final next = {...state};
    if (hide) {
      next.add(id);
    } else {
      next.remove(id);
    }
    state = next;
  });
}

final recommendationFeedbackProvider =
    NotifierProvider<RecommendationFeedback, Set<String>>(RecommendationFeedback.new);

/// Changes whenever the user's in-app history changes (favorites, watched
/// titles & episodes, or Continue Watching), so the personal rails re-learn.
/// Progress is bucketed to 10 % steps so playback ticks don't trigger it.
final tasteSignatureProvider = Provider<String>((ref) {
  final library = ref.watch(_librarySignatureProvider);
  final progress = ref.watch(_progressSignatureProvider);
  return '$library|$progress';
});

/// Favorites, watched titles and watched episodes. Its own provider so a
/// playback tick (Continue Watching changes every few seconds) doesn't re-sort
/// the whole, possibly Trakt-sized, library.
final _librarySignatureProvider = Provider<String>((ref) {
  final lib = ref.watch(libraryProvider);
  if (RustLib.instance.initialized) {
    final rev = store.historyRevision();
    return 'rev:$rev|${lib.favorites.length}|${lib.watched.length}|${lib.watchedEpisodes.length}';
  }
  final favs = [for (final e in lib.favorites.values) '${e.id}@${e.stored.addedAt}']..sort();
  final watched = [for (final e in lib.watched.values) '${e.id}@${e.stored.addedAt}']..sort();
  final episodes = lib.watchedEpisodes.toList()..sort();
  return '0|${favs.join(',')}|${watched.join(',')}|${episodes.join(',')}';
});

/// Continue Watching bucketed to 10 % steps.
final _progressSignatureProvider = Provider<String>((ref) {
  final progress = ref.watch(continueWatchingProvider);
  final buckets = [
    for (final p in progress)
      '${p.key}@${p.durationSecs > 0 ? (p.positionSecs * 10 ~/ p.durationSecs) : 0}',
  ]..sort();
  return buckets.join(',');
});

/// Whether any positive activity is available for personalization.
final hasTasteHistoryProvider = Provider<bool>((ref) {
  ref.watch(tasteSignatureProvider);
  try {
    return discover.hasRecommendationHistory();
  } catch (_) {
    final lib = ref.watch(libraryProvider);
    return lib.favorites.isNotEmpty ||
        lib.watched.isNotEmpty ||
        lib.watchedEpisodes.isNotEmpty ||
        ref.watch(continueWatchingProvider).isNotEmpty;
  }
});

/// Goes up while the app looks up the rest of the user's library in the
/// background: the picks then learn from more titles.
class LibraryLearnedNotifier extends Notifier<int> {
  @override
  int build() {
    if (!RustLib.instance.initialized) return 0;
    var alive = true;
    ref.onDispose(() => alive = false);
    unawaited(_follow(() => alive));
    return 0;
  }

  Future<void> _follow(bool Function() alive) async {
    var known = BigInt.zero;
    while (alive()) {
      try {
        known = await discover.waitLibraryLearned(knownRevision: known);
      } catch (_) {
        return;
      }
      if (alive()) state = known.toInt();
    }
  }
}

/// See [LibraryLearnedNotifier].
final libraryLearnedProvider = NotifierProvider<LibraryLearnedNotifier, int>(LibraryLearnedNotifier.new);

/// How far a big first lookup of the user's library is; `null` when there is
/// nothing to show.
class LibraryProgressNotifier extends Notifier<discover.LibraryProgress?> {
  @override
  discover.LibraryProgress? build() {
    if (!RustLib.instance.initialized) return null;
    var alive = true;
    ref.onDispose(() => alive = false);
    unawaited(_follow(() => alive));
    return null;
  }

  Future<void> _follow(bool Function() alive) async {
    discover.LibraryProgress? seen;
    while (alive()) {
      try {
        seen = await discover.waitLibraryProgress(seen: seen);
      } catch (_) {
        if (alive()) state = null;
        return;
      }
      if (alive()) state = seen;
    }
  }
}

/// See [LibraryProgressNotifier].
final libraryProgressProvider =
    NotifierProvider<LibraryProgressNotifier, discover.LibraryProgress?>(LibraryProgressNotifier.new);

/// Personal movie picks learned on-device from this user's own activity only.
final recommendedMoviesProvider = FutureProvider<List<discover.RecommendedMovie>>(retry: homeRowRetry, (ref) async {
  ref.watch(tasteSignatureProvider);
  ref.watch(discoveryDayProvider);
  ref.watch(recommendationFeedbackProvider);
  ref.watch(recommendationPreferencesRevisionProvider);
  ref.watch(libraryLearnedProvider);
  ref.watch(todayProvider); // A movie joins on its release day.
  return loadReleased(ref, discover.recommendedMovies, (p) => p.movie);
});

/// Personal series picks (same learned taste).
final recommendedShowsProvider = FutureProvider<List<discover.RecommendedShow>>(retry: homeRowRetry, (ref) async {
  ref.watch(tasteSignatureProvider);
  ref.watch(discoveryDayProvider);
  ref.watch(recommendationFeedbackProvider);
  ref.watch(recommendationPreferencesRevisionProvider);
  ref.watch(libraryLearnedProvider);
  return discover.recommendedShows();
});

/// TMDB Home "Hidden gems": a different set each day (empty in Legacy mode),
/// carrying optional truthful personal reasons when scored against taste.
final hiddenGemsProvider = FutureProvider<List<discover.HiddenGemItem>>(retry: homeRowRetry, (ref) async {
  ref.watch(tasteSignatureProvider);
  ref.watch(discoveryDayProvider);
  ref.watch(recommendationFeedbackProvider);
  ref.watch(recommendationPreferencesRevisionProvider);
  ref.watch(todayProvider);
  return loadReleased(ref, discover.hiddenGemMovies, (g) => g.movie);
});

/// The personal rows as Home shows them: without what the user hid. A new row leaves that
/// out by itself, but the old one stays while the source doesn't answer.
final shownMoviePicksProvider = Provider<AsyncValue<List<discover.RecommendedMovie>>>(
  (ref) => _without(ref.watch(recommendedMoviesProvider), ref.watch(recommendationFeedbackProvider), (p) => p.movie.imdbId),
);
final shownShowPicksProvider = Provider<AsyncValue<List<discover.RecommendedShow>>>(
  (ref) => _without(ref.watch(recommendedShowsProvider), ref.watch(recommendationFeedbackProvider), (p) => p.show_.imdbId),
);
final shownHiddenGemsProvider = Provider<AsyncValue<List<discover.HiddenGemItem>>>(
  (ref) => _without(ref.watch(hiddenGemsProvider), ref.watch(recommendationFeedbackProvider), (g) => g.movie.imdbId),
);
final shownNewEpisodesProvider = Provider<AsyncValue<List<discover.NewEpisodeItem>>>(
  (ref) => _without(ref.watch(newEpisodesProvider), ref.watch(newEpisodesHiddenProvider), (e) => e.show_.imdbId),
);

AsyncValue<List<T>> _without<T>(AsyncValue<List<T>> row, Set<String> hidden, String Function(T) id) {
  final items = row.value;
  if (items == null || !items.any((i) => hidden.contains(id(i)))) return row;
  return AsyncData([for (final i in items) if (!hidden.contains(id(i))) i]);
}

/// Asks at launch, and on every new day, whether saved movies that aren't out
/// yet have a new release date (Rust asks for few, see `refresh_saved_releases`).
final savedReleasesProvider = Provider<void>((ref) {
  ref.watch(todayProvider);
  if (!RustLib.instance.initialized) return;
  unawaited(() async {
    try {
      if (await store.refreshSavedReleases() && ref.mounted) ref.read(libraryProvider.notifier).reload();
    } catch (_) {
      // Offline: the dates it has stay.
    }
  }());
});

/// Watched titles (movies and whole shows). "More Like This" leaves them out
/// in Rust, so the rails reload when this changes.
final _watchedSignatureProvider = Provider<String>((ref) {
  final watched = ref.watch(libraryProvider).watched.keys.toList()..sort();
  return watched.join(',');
});

/// The rows of an open title page try again three times after a failure: the
/// first request after the device slept can be lost with its connection, and
/// the row would stay away for as long as the page is open.
Duration? titleRowRetry(int retryCount, Object error) =>
    retryCount < 3 ? Duration(seconds: const [2, 5, 10][retryCount]) : null;

/// "More Like This" movies for a movie's IMDb id, ranked in Rust by genre
/// overlap, shared themes (Wikidata), director, cast, franchise, year and
/// rating (`phoenix-catalog` `similar.rs`), without watched titles. After a
/// failure it tries again ([titleRowRetry]); until then the rail is hidden.
final similarMoviesProvider = FutureProvider.autoDispose.family<List<MovieItem>, String>(
  retry: titleRowRetry,
  (ref, imdbId) async {
    ref.watch(tasteSignatureProvider);
    ref.watch(_watchedSignatureProvider);
    ref.watch(recommendationFeedbackProvider);
    ref.watch(recommendationPreferencesRevisionProvider);
    ref.watch(todayProvider);
    final movies = await loadReleased(ref, () => catalog.similarMovies(imdbId: imdbId), (m) => m);
    if (ref.mounted) ref.cacheFor(const Duration(seconds: 10));
    return movies;
  },
);

/// TMDB: the collection a movie belongs to ("Dune" with its films in release
/// order, the movie itself included). `null` in Legacy mode and for a movie
/// without one. A failure is tried again ([titleRowRetry]) and never kept.
final movieCollectionProvider = FutureProvider.autoDispose.family<MovieCollectionItem?, String>(
  retry: titleRowRetry,
  (ref, imdbId) async {
    if (!ref.watch(usesTmdbProvider)) return null;
    final collection = await catalog.movieCollection(imdbId: imdbId);
    if (ref.mounted) ref.cacheFor(const Duration(minutes: 5));
    return collection;
  },
);

/// The other films of [imdbId]'s collection, in release order (empty without one).
List<MovieItem> collectionOthers(MovieCollectionItem? c, String imdbId) => [
  for (final m in c?.movies ?? const <MovieItem>[])
    if (m.imdbId != imdbId) m,
];

/// More Like This without the films the collection row already shows.
List<MovieItem> similarBesides(List<MovieItem> similar, List<MovieItem> collection) {
  if (collection.isEmpty) return similar;
  final shown = {for (final m in collection) m.imdbId};
  return [for (final m in similar) if (!shown.contains(m.imdbId)) m];
}

/// "More Like This" shows for a show's IMDb id (same ranking; creators in place
/// of directors, same retries).
final similarShowsProvider = FutureProvider.autoDispose.family<List<ShowItem>, String>(
  retry: titleRowRetry,
  (ref, imdbId) async {
    ref.watch(tasteSignatureProvider);
    ref.watch(_watchedSignatureProvider);
    ref.watch(recommendationFeedbackProvider);
    ref.watch(recommendationPreferencesRevisionProvider);
    final shows = await catalog.similarShows(imdbId: imdbId);
    if (ref.mounted) ref.cacheFor(const Duration(seconds: 10));
    return shows;
  },
);

/// Hints always travel with the sources that produced them, including cache hits.
const emptySourceResults = SourceResultsItem(sources: [], coolingDownHosts: [], webOnlyAddons: []);

final movieSourcesProvider = FutureProvider.autoDispose.family<SourceResultsItem, String>(
  (ref, imdbId) => _foundSources(ref, () => catalog.fetchMovieSources(imdbId: imdbId)),
);

/// What [look] finds, kept for a while. Nothing found isn't kept: the network may just
/// have been away, and opening the page again looks again.
Future<SourceResultsItem> _foundSources(Ref ref, Future<SourceResultsItem> Function() look) async {
  try {
    final found = await look();
    if (ref.mounted && found.sources.isNotEmpty) ref.cacheFor(perTitleCacheDuration);
    return found;
  } catch (_) {
    return emptySourceResults;
  }
}

/// Query key for live multi-provider episode torrent lookup.
typedef EpisodeSourcesQuery = ({String imdbId, int season, int episode});

final episodeSourcesProvider = FutureProvider.autoDispose.family<SourceResultsItem, EpisodeSourcesQuery>(
  (ref, q) => _foundSources(
    ref,
    () => catalog.fetchEpisodeSources(imdbId: q.imdbId, season: q.season, episode: q.episode),
  ),
);

/// Locally installed external players (VLC, mpv) — strictly separate from network Cast.
final externalPlayersProvider = Provider<List<CastDeviceItem>>((ref) {
  try {
    return cast_api.listExternalPlayers();
  } catch (_) {
    return const [];
  }
});

/// Selected playback engine for the Watch Now split button (`null` = built-in libmpv).
class SelectedExternalPlayerNotifier extends Notifier<CastDeviceItem?> {
  @override
  CastDeviceItem? build() => null;

  void select(CastDeviceItem? player) => state = player;
}

final selectedExternalPlayerProvider =
    NotifierProvider<SelectedExternalPlayerNotifier, CastDeviceItem?>(
  SelectedExternalPlayerNotifier.new,
);

/// Stored entry in Favorites or Watched. Keeps a full in-memory [MovieItem] or
/// [ShowItem] when available, plus a [StoredMediaItem] snapshot loaded from disk.
class LibraryEntry {
  LibraryEntry.movie(MovieItem m)
      : id = m.imdbId,
        movie = m,
        show = null,
        stored = StoredMediaItem(
          imdbId: m.imdbId,
          isMovie: true,
          title: m.title,
          year: m.year,
          numSeasons: 0,
          rating: m.rating,
          poster: m.poster,
          fanart: m.fanart,
          addedAt: 0,
          release: m.release,
        );

  LibraryEntry.show(ShowItem s)
      : id = s.imdbId,
        movie = null,
        show = s,
        stored = StoredMediaItem(
          imdbId: s.imdbId,
          isMovie: false,
          title: s.title,
          year: s.year,
          numSeasons: s.numSeasons,
          rating: s.rating,
          poster: s.poster,
          fanart: s.fanart,
          addedAt: 0,
        );

  LibraryEntry.fromStored(this.stored)
      : id = stored.imdbId,
        movie = null,
        show = stored.isMovie
            ? null
            : ShowItem(
                imdbId: stored.imdbId,
                title: stored.title,
                year: stored.year,
                numSeasons: stored.numSeasons,
                rating: stored.rating,
                poster: stored.poster,
                fanart: stored.fanart,
              );

  const LibraryEntry._(this.id, this.movie, this.show, this.stored);

  final String id;
  final MovieItem? movie;
  final ShowItem? show;
  final StoredMediaItem stored;

  /// The same entry, added at [unixSecs] (orders Recently added).
  LibraryEntry addedAt(int unixSecs) => LibraryEntry._(
        id,
        movie,
        show,
        StoredMediaItem(
          imdbId: stored.imdbId,
          isMovie: stored.isMovie,
          title: stored.title,
          year: stored.year,
          numSeasons: stored.numSeasons,
          rating: stored.rating,
          poster: stored.poster,
          fanart: stored.fanart,
          addedAt: unixSecs,
          release: stored.release,
        ),
      );

  bool get isMovie => stored.isMovie;
  String get title => stored.title;
  int? get year => stored.year;
  int get numSeasons => stored.numSeasons;
  double? get rating => stored.rating;
  String? get poster => stored.poster;
  String? get fanart => stored.fanart;
}

/// Recently added order: newest first; titles added at the same second (a sync
/// import without dates) by title, so every device lists them alike.
int compareRecentlyAdded(LibraryEntry a, LibraryEntry b) {
  final byDate = b.stored.addedAt.compareTo(a.stored.addedAt);
  if (byDate != 0) return byDate;
  final byTitle = a.title.toLowerCase().compareTo(b.title.toLowerCase());
  return byTitle != 0 ? byTitle : a.id.compareTo(b.id);
}

/// Canonical per-episode watched key matching `phoenix-store` (`tt12345:S01E02`).
String episodeWatchedKey(String showImdbId, int season, int episode) =>
    '${showImdbId.trim()}:S${season.toString().padLeft(2, '0')}E${episode.toString().padLeft(2, '0')}';

class LibraryState {
  const LibraryState({
    this.favorites = const {},
    this.watched = const {},
    this.watchedEpisodes = const {},
  });

  final Map<String, LibraryEntry> favorites;
  final Map<String, LibraryEntry> watched;
  final Set<String> watchedEpisodes;

  bool isFavorite(String id) => favorites.containsKey(id);
  bool isWatched(String id) => watched.containsKey(id);
  bool isEpisodeWatched(String showImdbId, int season, int episode) =>
      watchedEpisodes.contains(episodeWatchedKey(showImdbId, season, episode));
}

/// Catalog previews without the native bridge keep their library in memory.
/// With a store attached, publish a change only once the write succeeds.
bool _persist(Ref ref, void Function() write) {
  if (!RustLib.instance.initialized) return true;
  try {
    write();
    return true;
  } catch (e) {
    debugPrint('Library write failed');
    ref.read(libraryWriteFailureProvider.notifier).report(e);
    return false;
  }
}

class LibraryWriteFailure extends Notifier<int> {
  @override
  int build() => 0;

  /// Counts a failed library write (the app shows a notice) and logs [error].
  void report(Object error) {
    logError('library', error);
    state++;
  }
}

final libraryWriteFailureProvider =
    NotifierProvider<LibraryWriteFailure, int>(LibraryWriteFailure.new);

class LibraryNotifier extends Notifier<LibraryState> {
  @override
  LibraryState build() => _loadFromStore();

  LibraryState _loadFromStore() {
    try {
      final favs = <String, LibraryEntry>{};
      for (final item in store.listFavorites()) {
        favs[item.imdbId] = LibraryEntry.fromStored(item);
      }
      final seen = <String, LibraryEntry>{};
      for (final item in store.listWatched()) {
        seen[item.imdbId] = LibraryEntry.fromStored(item);
      }
      final seenEps = store.listWatchedEpisodes().toSet();
      return LibraryState(favorites: favs, watched: seen, watchedEpisodes: seenEps);
    } catch (_) {
      return const LibraryState();
    }
  }

  /// Reloads Favorites, Watched & watched episodes from Rust storage.
  void reload() {
    final disk = _loadFromStore();
    // Same titles, dates and episodes as in memory: the merged state would be
    // identical, so don't notify every watcher.
    if (_sameEntries(disk.favorites, state.favorites) &&
        _sameEntries(disk.watched, state.watched) &&
        setEquals(disk.watchedEpisodes, state.watchedEpisodes)) {
      return;
    }
    // Preserve in-memory full MovieItem references when already known, with the
    // date on disk (a Trakt sync dates titles as Trakt does).
    LibraryEntry merged(LibraryEntry fromDisk, LibraryEntry? known) {
      // A new release date: what is in memory still has the old one.
      if (known == null || !sameRelease(known.stored.release, fromDisk.stored.release)) return fromDisk;
      final at = fromDisk.stored.addedAt;
      return known.stored.addedAt == at ? known : known.addedAt(at);
    }

    final mergedFavs = <String, LibraryEntry>{};
    for (final e in disk.favorites.entries) {
      mergedFavs[e.key] = merged(e.value, state.favorites[e.key]);
    }
    final mergedWatched = <String, LibraryEntry>{};
    for (final e in disk.watched.entries) {
      mergedWatched[e.key] = merged(e.value, state.watched[e.key]);
    }
    state = LibraryState(
      favorites: mergedFavs,
      watched: mergedWatched,
      watchedEpisodes: disk.watchedEpisodes,
    );
  }

  /// A title added now. Entries built from catalog items carry no add time (the
  /// store sets it on disk), and without one they would sort last in Recently
  /// added until the next start.
  static LibraryEntry _stamped(LibraryEntry entry) => entry.stored.addedAt > 0
      ? entry
      : entry.addedAt(DateTime.now().millisecondsSinceEpoch ~/ 1000);

  static bool _sameEntries(Map<String, LibraryEntry> a, Map<String, LibraryEntry> b) =>
      a.length == b.length &&
      a.entries.every((e) {
        final other = b[e.key]?.stored;
        final own = e.value.stored;
        return other?.addedAt == own.addedAt && sameRelease(other?.release, own.release);
      });

  void toggleFavorite(LibraryEntry entry) {
    final next = Map<String, LibraryEntry>.from(state.favorites);
    if (next.containsKey(entry.id)) {
      next.remove(entry.id);
    } else {
      next[entry.id] = _stamped(entry);
    }
    if (!_persist(ref, () => store.toggleFavorite(item: entry.stored))) return;
    state = LibraryState(
      favorites: next,
      watched: state.watched,
      watchedEpisodes: state.watchedEpisodes,
    );
  }

  void toggleWatched(LibraryEntry entry) {
    final next = Map<String, LibraryEntry>.from(state.watched);
    var episodes = state.watchedEpisodes;
    final removed = next.remove(entry.id);
    if (removed == null) {
      next[entry.id] = _stamped(entry);
    } else if (!removed.isMovie) {
      // Un-marking a whole show un-marks its episodes too (as the store and
      // Trakt do), so a sync doesn't mark it watched again.
      final prefix = '${entry.id}:';
      episodes = {
        for (final k in episodes)
          if (!k.startsWith(prefix)) k,
      };
    }
    if (!_persist(ref, () => store.toggleWatched(item: entry.stored))) return;
    state = LibraryState(
      favorites: state.favorites,
      watched: next,
      watchedEpisodes: episodes,
    );
    // A whole show marked watched: its aired episodes follow.
    if (removed == null && !entry.isMovie) unawaited(fillShowEpisodes(entry.id));
  }

  /// Marks every aired episode of [showImdbId] watched while the show itself
  /// is marked watched (after marking it, or for a show marked before episodes
  /// followed the show), then reloads. The episode list may need a catalog
  /// lookup, so this finishes a moment later.
  Future<void> fillShowEpisodes(String showImdbId) async {
    try {
      if (await store.fillWatchedShowEpisodes(showImdbId: showImdbId)) reload();
    } catch (_) {}
  }

  /// Marks [showImdbId] watched once every aired episode is, or takes the mark
  /// away when one isn't any more; call after its episodes changed.
  Future<void> syncShowWatched(String showImdbId) async {
    try {
      if (await store.syncShowWatched(showImdbId: showImdbId)) reload();
    } catch (_) {}
  }

  void toggleEpisodeWatched(String showImdbId, int season, int episode) {
    final key = episodeWatchedKey(showImdbId, season, episode);
    final next = Set<String>.from(state.watchedEpisodes);
    if (next.contains(key)) {
      next.remove(key);
    } else {
      next.add(key);
    }
    if (!_persist(ref, () => store.toggleEpisodeWatched(showImdbId: showImdbId, season: season, episode: episode))) return;
    state = LibraryState(
      favorites: state.favorites,
      watched: state.watched,
      watchedEpisodes: next,
    );
    unawaited(syncShowWatched(showImdbId));
  }

  void setSeasonWatched(String showImdbId, int season, List<int> episodes, bool watched) {
    final next = Set<String>.from(state.watchedEpisodes);
    for (final ep in episodes) {
      final key = episodeWatchedKey(showImdbId, season, ep);
      if (watched) {
        next.add(key);
      } else {
        next.remove(key);
      }
    }
    if (!_persist(ref, () => store.setSeasonWatched(
        showImdbId: showImdbId,
        season: season,
        episodes: episodes,
        watched: watched,
      ))) {
      return;
    }
    state = LibraryState(
      favorites: state.favorites,
      watched: state.watched,
      watchedEpisodes: next,
    );
    unawaited(syncShowWatched(showImdbId));
  }
}

final libraryProvider = NotifierProvider<LibraryNotifier, LibraryState>(LibraryNotifier.new);

/// Minimum playback position (in seconds) before a title is recorded in Continue
/// Watching and offered for Resume (matches `phoenix_store::MIN_RESUME_SECS`).
const int kMinResumeSecs = 2;

final RegExp _btihRegExp = RegExp(
  r'btih:([a-fA-F0-9]{40}|[a-zA-Z2-7]{32})',
  caseSensitive: false,
);

/// Most magnets whose info-hash [extractInfoHash] remembers.
const int _infoHashCacheSize = 2048;

/// Magnet → info-hash, oldest first (insertion order), so details pages that
/// look up every source's hash on each rebuild don't re-run the regex.
final Map<String, String?> _infoHashCache = <String, String?>{};

/// Extracts a lowercase BitTorrent info-hash from a `magnet:?xt=urn:btih:...` URI.
String? extractInfoHash(String magnet) {
  if (_infoHashCache.containsKey(magnet)) return _infoHashCache[magnet];
  final raw = _btihRegExp.firstMatch(magnet)?.group(1);
  final hash = raw == null || raw.isEmpty ? null : raw.toLowerCase();
  if (_infoHashCache.length >= _infoHashCacheSize) {
    _infoHashCache.remove(_infoHashCache.keys.first);
  }
  _infoHashCache[magnet] = hash;
  return hash;
}

/// Builds the storage key matching `phoenix-store`:
/// - Movie with torrent hash: `tt12345#<info_hash>`
/// - Episode with torrent hash: `tt12345:S01E02#<info_hash>`
/// - Legacy/hashless fallback: `tt12345` or `tt12345:S01E02`
String watchProgressKey({
  required String imdbId,
  int? season,
  int? episode,
  String? infoHash,
}) {
  final base = (season != null && episode != null)
      ? '$imdbId:S${season.toString().padLeft(2, '0')}E${episode.toString().padLeft(2, '0')}'
      : imdbId;
  if (infoHash != null && infoHash.isNotEmpty) {
    return '$base#${infoHash.toLowerCase()}';
  }
  return base;
}

/// Short human-readable summary for a torrent source (e.g. `1080p · 3.7 GB`).
String sourceSummaryLabel(SourceItem source) {
  final parts = <String>[
    if (source.quality.isNotEmpty) source.quality,
    if (source.sizeBytes != null && source.sizeBytes! > 0)
      formatBytes(source.sizeBytes!.toDouble()),
  ];
  return parts.join(' · ');
}

/// Drop superseded checkpoints while a slow disk is busy. Completion,
/// removal and a different torrent each start a new sequence.
class ProgressWrites {
  final _queue = SerialQueue();
  String? _key;
  void Function()? _supersede;

  Future<bool> save(String key, bool completed, Future<bool> Function() write) {
    if (_key == key) _supersede?.call();
    var skipped = false;
    _key = completed ? null : key;
    _supersede = completed ? null : () => skipped = true;
    return _queue.run(() async => !skipped && await write());
  }

  Future<void> remove(Future<void> Function() clear) {
    _key = null;
    _supersede = null;
    return _queue.run(clear);
  }
}

/// Persisted Continue Watching / Resume positions (scoped per specific torrent).
class ContinueWatchingNotifier extends Notifier<List<WatchProgressItem>> {
  @override
  List<WatchProgressItem> build() => _load();

  List<WatchProgressItem> _load() {
    try {
      return store.listContinueWatching();
    } catch (_) {
      return const [];
    }
  }

  /// Reloads from the store; keeps the current list (no rebuilds) when nothing changed.
  void refresh() {
    final next = _load();
    if (!listEquals(next, state)) state = next;
  }

  /// Returns saved resume progress keyed by lowercase `infoHash` for a movie or episode.
  Map<String, WatchProgressItem> byHashForScope({
    required String imdbId,
    int? season,
    int? episode,
  }) {
    final result = <String, WatchProgressItem>{};
    for (final p in state) {
      if (p.media.imdbId != imdbId) continue;
      if (p.season != season || p.episode != episode) continue;
      final hash = p.infoHash?.toLowerCase() ??
          (p.magnet != null ? extractInfoHash(p.magnet!) : null);
      if (hash != null && hash.isNotEmpty) {
        result.putIfAbsent(hash, () => p);
      }
    }
    return result;
  }

  /// Most recently watched torrent progress for a movie or episode (if any).
  WatchProgressItem? latestForScope({
    required String imdbId,
    int? season,
    int? episode,
  }) {
    for (final p in state) {
      if (p.media.imdbId != imdbId) continue;
      if (p.season != season || p.episode != episode) continue;
      final hash = p.infoHash ?? (p.magnet != null ? extractInfoHash(p.magnet!) : null);
      if (hash != null && hash.isNotEmpty) return p;
    }
    return null;
  }

  final _writes = ProgressWrites();

  Future<bool> save(WatchProgressItem progress) => _writes.save(
    progress.key,
    progress.durationSecs > 0 && progress.positionSecs / progress.durationSecs >= 0.90,
    () => _save(progress),
  );

  Future<bool> _save(WatchProgressItem progress) async {
    try {
      await store.saveWatchProgress(progress: progress);
    } catch (e) {
      debugPrint('saveWatchProgress failed');
      if (ref.mounted) ref.read(libraryWriteFailureProvider.notifier).report(e);
      return false;
    }
    if (ref.mounted) refresh();
    return true;
  }

  /// Resolve the keys after earlier saves finish, including other torrents
  /// for this movie or episode, so a dismissed card cannot reappear.
  void removeCard(WatchProgressItem card) {
    final scope = progressScopeKey(card);
    unawaited(_writes.remove(() async {
      try {
        final keys = {card.key, for (final p in store.listContinueWatching())
          if (progressScopeKey(p) == scope) p.key};
        for (final key in keys) {
          await store.clearWatchProgress(key: key);
        }
      } catch (e) {
        debugPrint('clearWatchProgress failed');
        if (ref.mounted) ref.read(libraryWriteFailureProvider.notifier).report(e);
      } finally {
        if (ref.mounted) refresh();
      }
    }));
  }
}

/// The movie or episode a saved position belongs to (`tt1` or `tt1:S01E02`),
/// whichever torrent it was played from.
String progressScopeKey(WatchProgressItem p) =>
    watchProgressKey(imdbId: p.media.imdbId, season: p.season, episode: p.episode);

/// Continue Watching cards: the latest position of each movie or episode.
/// Positions are kept per torrent, so a title started on one torrent and
/// continued on another has two; [items] is newest first, as the store lists it.
List<WatchProgressItem> continueWatchingCards(List<WatchProgressItem> items) {
  final seen = <String>{};
  return [for (final p in items) if (seen.add(progressScopeKey(p))) p];
}

/// How long a favorite waits before Rediscover offers it again.
const Duration kRediscoverAfter = Duration(days: 30);

/// Most titles in the Rediscover row.
const int kRediscoverLimit = 20;

/// Home "Rediscover": favorites saved at least [kRediscoverAfter] before
/// [nowSecs] (Unix seconds) and never started: not watched, no watched episode,
/// nothing in Continue Watching ([startedIds], IMDb ids). Saved longest ago
/// first. Favorites without an add date are left out.
List<LibraryEntry> rediscoverEntries(
  LibraryState library,
  Set<String> startedIds, {
  required int nowSecs,
  int limit = kRediscoverLimit,
}) {
  final cutoff = nowSecs - kRediscoverAfter.inSeconds;
  final showsWithEpisodes = {
    for (final key in library.watchedEpisodes) key.split(':').first,
  };
  final picks = [
    for (final e in library.favorites.values)
      if (e.stored.addedAt > 0 &&
          e.stored.addedAt <= cutoff &&
          !library.isWatched(e.id) &&
          !startedIds.contains(e.id) &&
          !showsWithEpisodes.contains(e.id))
        e,
  ]..sort((a, b) {
      // Oldest first; titles saved at the same moment stay in A-Z order.
      final byDate = a.stored.addedAt.compareTo(b.stored.addedAt);
      return byDate != 0 ? byDate : compareRecentlyAdded(a, b);
    });
  return picks.take(limit).toList();
}

/// IMDb ids in Continue Watching, as one sorted string so a playback tick
/// (a new position, same titles) doesn't rebuild Rediscover.
final _startedIdsProvider = Provider<String>((ref) {
  final ids = {for (final p in ref.watch(continueWatchingProvider)) p.media.imdbId}.toList()..sort();
  return ids.join('\n');
});

/// Shows kept out of Home "New episodes" (local; serialized writes like
/// [RecommendationFeedback], the rows update only after the write succeeds).
class NewEpisodesHidden extends Notifier<Set<String>> {
  final _writes = SerialQueue();

  @override
  Set<String> build() {
    if (!RustLib.instance.initialized) return const {};
    return discover.newEpisodesHidden().toSet();
  }

  /// Hides [imdbId] from the row, or shows it again.
  Future<void> toggle(String imdbId) => _writes.run(() async {
    if (!ref.mounted) return;
    final hide = !state.contains(imdbId);
    if (RustLib.instance.initialized) {
      try {
        await discover.setNewEpisodesHidden(imdbId: imdbId, hidden: hide);
      } catch (e) {
        if (ref.mounted) ref.read(libraryWriteFailureProvider.notifier).report(e);
        return;
      }
    }
    if (!ref.mounted) return;
    state = hide ? {...state, imdbId} : ({...state}..remove(imdbId));
  });
}

final newEpisodesHiddenProvider = NotifierProvider<NewEpisodesHidden, Set<String>>(NewEpisodesHidden.new);

/// What "New episodes" depends on in the library, as one string, so a
/// playback tick or a movie toggle doesn't refetch the row: favorite shows,
/// watched episodes, and which episodes are in Continue Watching.
final _newEpisodesSignatureProvider = Provider<String>((ref) {
  final library = ref.watch(libraryProvider);
  final shows = [
    for (final e in library.favorites.values)
      if (e.show != null) e.id,
  ]..sort();
  final episodes = library.watchedEpisodes.toList()..sort();
  final started = {for (final p in ref.watch(continueWatchingProvider)) progressScopeKey(p)}.toList()..sort();
  return '${shows.join(',')}|${episodes.join(',')}|${started.join(',')}';
});

/// How often in a row "New episodes" was asked again for series that got no answer.
final _newEpisodesTriesProvider = Provider<_Tries>((_) => _Tries());

class _Tries {
  var count = 0;
  var again = false;
}

/// Home "New episodes" (built in Rust, `new_episodes`). Without cards the row is hidden.
/// While series are missing in it because nobody answered for them, it shows the others
/// and asks again as often as after a failure ([homeRowRetry]).
final newEpisodesProvider = FutureProvider<List<discover.NewEpisodeItem>>(retry: homeRowRetry, (ref) async {
  ref.watch(discoveryDayProvider);
  ref.watch(newEpisodesHiddenProvider);
  ref.watch(_newEpisodesSignatureProvider);
  if (!RustLib.instance.initialized) return const [];
  try {
    final tries = ref.read(_newEpisodesTriesProvider);
    if (!tries.again) tries.count = 0;
    tries.again = false;
    final row = await discover.newEpisodes();
    final wait = row.complete ? null : homeRowRetry(tries.count, 'series without an answer');
    if (wait != null && ref.mounted) {
      final timer = Timer(wait, () {
        tries
          ..count += 1
          ..again = true;
        ref.invalidateSelf();
      });
      ref.onDispose(timer.cancel);
    }
    return row.items;
  } catch (e) {
    // The row just stays as it is, but the error log records why.
    logError('home', e);
    rethrow;
  }
});

/// The Home "Rediscover" row ([rediscoverEntries]); empty hides it.
final rediscoverProvider = Provider<List<LibraryEntry>>((ref) {
  ref.watch(discoveryDayProvider);
  final started = ref.watch(_startedIdsProvider);
  return rediscoverEntries(
    ref.watch(libraryProvider),
    started.isEmpty ? const {} : started.split('\n').toSet(),
    nowSecs: DateTime.now().millisecondsSinceEpoch ~/ 1000,
  );
});

/// Lowercase info-hashes of torrents currently cached/retained in Downloads.
///
/// Torrents kept from the last run are checked once at startup ("initializing",
/// nothing counted yet): look again shortly so their Cached badge shows up.
final cachedTorrentHashesProvider = FutureProvider<Set<String>>((ref) async {
  try {
    final managed = await stream_api.listActiveTorrents();
    if (ref.mounted && managed.any((t) => t.state == 'initializing')) {
      final timer = Timer(const Duration(seconds: 2), ref.invalidateSelf);
      ref.onDispose(timer.cancel);
    }
    return {
      for (final t in managed)
        if (t.downloadedBytes > 0 && t.infoHash.isNotEmpty) t.infoHash.toLowerCase(),
    };
  } catch (_) {
    return const <String>{};
  }
});

final continueWatchingProvider =
    NotifierProvider<ContinueWatchingNotifier, List<WatchProgressItem>>(
  ContinueWatchingNotifier.new,
);

/// Default keyless Stremio subtitle addon (appears in `subtitleAddons` and can
/// be removed or replaced in Settings → Sources & Addons).
const String kDefaultSubtitleAddon = 'https://opensubtitles-v3.strem.io';

/// User playback/catalog/cache/bandwidth/sources preferences backed by `phoenix-store`.
class AppSettings {
  const AppSettings({
    this.defaultQualityHeight = 1080,
    this.startFullscreen = false,
    this.downloadNextEpisode = true,
    this.keepCacheAfterPlayback = false,
    this.language = 'English',
    this.downloadLimitKbps = 0,
    this.uploadLimitKbps = 0,
    this.seedingEnabled = true,
    this.shareDownloads = false,
    this.customCacheDir,
    this.softwareVideoRendering = false,
    this.defaultSubtitleLanguage,
    this.subtitleScalePct = 100,
    this.subtitleColor = '#FFFFFF',
    this.subtitleBackground = 'outline',
    this.audioPassthrough = false,
    this.dialogueBoost = DialogueBoost.off,
    this.windowX,
    this.windowY,
    this.windowWidth,
    this.windowHeight,
    this.windowMaximized = false,
    this.streamAddons = const [],
    this.subtitleAddons = const [kDefaultSubtitleAddon],
    this.metadataSource = MetadataSourceChoice.tmdb,
    this.killSwitchInterface,
    this.uiLanguage,
    this.checkForUpdates = true,
  });

  final int defaultQualityHeight;
  final bool startFullscreen;
  /// Download the next episode once the current one is fully downloaded.
  final bool downloadNextEpisode;
  final bool keepCacheAfterPlayback;
  final String language;
  final int downloadLimitKbps;
  final int uploadLimitKbps;
  final bool seedingEnabled;

  /// Keep sharing finished downloads and kept films (only with [seedingEnabled]).
  final bool shareDownloads;
  final String? customCacheDir;

  /// Compatibility video mode: libmpv S/W rendering instead of the GPU texture
  /// (desktop), the decoder's direct output (Android). Loaded settings the user
  /// never changed take the device default (on for Android TV).
  final bool softwareVideoRendering;

  /// Preferred subtitle language code (`null` = Off).
  final String? defaultSubtitleLanguage;

  /// Subtitle font scale percentage (`75`, `100`, `125`, `150`).
  final int subtitleScalePct;

  /// Subtitle color hex (`#FFFFFF`, `#F5D76E`, …).
  final String subtitleColor;

  /// Subtitle background style (`'outline'`, `'box'`, `'none'`).
  final String subtitleBackground;

  /// HDMI/optical surround passthrough (`audio-spdif` in libmpv).
  final bool audioPassthrough;
  final DialogueBoost dialogueBoost;

  final int? windowX;
  final int? windowY;
  final int? windowWidth;
  final int? windowHeight;
  final bool windowMaximized;

  /// User-configured Stremio stream addon base URLs.
  final List<String> streamAddons;

  /// Active Stremio subtitle addon base URLs (defaults to `opensubtitles-v3.strem.io`).
  final List<String> subtitleAddons;

  /// Where titles, posters and ratings come from (Settings → Sources).
  final MetadataSourceChoice metadataSource;

  /// VPN kill switch: network interface to watch (`null` = off).
  final String? killSwitchInterface;

  /// App interface language code (`'en'`, `'de'`, …; `null` = follow the OS).
  final String? uiLanguage;

  /// Ask GitHub Releases for a newer version when the app starts.
  final bool checkForUpdates;

  /// Whether at least one stream addon is configured.
  bool get hasConfiguredStreamSources => streamAddons.isNotEmpty;

  AppSettings copyWith({
    int? defaultQualityHeight,
    bool? startFullscreen,
    bool? downloadNextEpisode,
    bool? keepCacheAfterPlayback,
    String? language,
    int? downloadLimitKbps,
    int? uploadLimitKbps,
    bool? seedingEnabled,
    bool? shareDownloads,
    String? Function()? customCacheDir,
    bool? softwareVideoRendering,
    String? Function()? defaultSubtitleLanguage,
    int? subtitleScalePct,
    String? subtitleColor,
    String? subtitleBackground,
    bool? audioPassthrough,
    DialogueBoost? dialogueBoost,
    int? Function()? windowX,
    int? Function()? windowY,
    int? Function()? windowWidth,
    int? Function()? windowHeight,
    bool? windowMaximized,
    List<String>? streamAddons,
    List<String>? subtitleAddons,
    MetadataSourceChoice? metadataSource,
    String? Function()? killSwitchInterface,
    String? Function()? uiLanguage,
    bool? checkForUpdates,
  }) {
    return AppSettings(
      defaultQualityHeight: defaultQualityHeight ?? this.defaultQualityHeight,
      startFullscreen: startFullscreen ?? this.startFullscreen,
      downloadNextEpisode: downloadNextEpisode ?? this.downloadNextEpisode,
      keepCacheAfterPlayback: keepCacheAfterPlayback ?? this.keepCacheAfterPlayback,
      language: language ?? this.language,
      downloadLimitKbps: downloadLimitKbps ?? this.downloadLimitKbps,
      uploadLimitKbps: uploadLimitKbps ?? this.uploadLimitKbps,
      seedingEnabled: seedingEnabled ?? this.seedingEnabled,
      shareDownloads: shareDownloads ?? this.shareDownloads,
      customCacheDir: customCacheDir != null ? customCacheDir() : this.customCacheDir,
      softwareVideoRendering: softwareVideoRendering ?? this.softwareVideoRendering,
      defaultSubtitleLanguage: defaultSubtitleLanguage != null
          ? defaultSubtitleLanguage()
          : this.defaultSubtitleLanguage,
      subtitleScalePct: subtitleScalePct ?? this.subtitleScalePct,
      subtitleColor: subtitleColor ?? this.subtitleColor,
      subtitleBackground: subtitleBackground ?? this.subtitleBackground,
      audioPassthrough: audioPassthrough ?? this.audioPassthrough,
      dialogueBoost: dialogueBoost ?? this.dialogueBoost,
      windowX: windowX != null ? windowX() : this.windowX,
      windowY: windowY != null ? windowY() : this.windowY,
      windowWidth: windowWidth != null ? windowWidth() : this.windowWidth,
      windowHeight: windowHeight != null ? windowHeight() : this.windowHeight,
      windowMaximized: windowMaximized ?? this.windowMaximized,
      streamAddons: streamAddons ?? this.streamAddons,
      subtitleAddons: subtitleAddons ?? this.subtitleAddons,
      metadataSource: metadataSource ?? this.metadataSource,
      killSwitchInterface:
          killSwitchInterface != null ? killSwitchInterface() : this.killSwitchInterface,
      uiLanguage: uiLanguage != null ? uiLanguage() : this.uiLanguage,
      checkForUpdates: checkForUpdates ?? this.checkForUpdates,
    );
  }

  StoredSettingsItem toStored() => StoredSettingsItem(
        defaultQualityHeight: defaultQualityHeight,
        startFullscreen: startFullscreen,
        downloadNextEpisode: downloadNextEpisode,
        keepCacheAfterPlayback: keepCacheAfterPlayback,
        language: language,
        downloadLimitKbps: downloadLimitKbps,
        uploadLimitKbps: uploadLimitKbps,
        seedingEnabled: seedingEnabled,
        shareDownloads: shareDownloads,
        customCacheDir: customCacheDir,
        softwareVideoRendering: softwareVideoRendering,
        defaultSubtitleLanguage: defaultSubtitleLanguage,
        subtitleScalePct: subtitleScalePct,
        subtitleColor: subtitleColor,
        subtitleBackground: subtitleBackground,
        audioPassthrough: audioPassthrough,
        dialogueBoost: dialogueBoost.index,
        windowX: windowX,
        windowY: windowY,
        windowWidth: windowWidth,
        windowHeight: windowHeight,
        windowMaximized: windowMaximized,
        streamAddons: streamAddons,
        subtitleAddons: subtitleAddons,
        metadataSource: metadataSource,
        killSwitchInterface: killSwitchInterface,
        uiLanguage: uiLanguage,
        checkForUpdates: checkForUpdates,
      );

  static AppSettings fromStored(StoredSettingsItem s) => AppSettings(
        defaultQualityHeight: s.defaultQualityHeight,
        startFullscreen: s.startFullscreen,
        downloadNextEpisode: s.downloadNextEpisode,
        keepCacheAfterPlayback: s.keepCacheAfterPlayback,
        language: s.language,
        downloadLimitKbps: s.downloadLimitKbps,
        uploadLimitKbps: s.uploadLimitKbps,
        seedingEnabled: s.seedingEnabled,
        shareDownloads: s.shareDownloads,
        customCacheDir: s.customCacheDir,
        softwareVideoRendering:
            s.softwareVideoRendering ?? compatibilityVideoModeByDefault(tv: isAndroidTv),
        defaultSubtitleLanguage: s.defaultSubtitleLanguage,
        subtitleScalePct: s.subtitleScalePct > 0 ? s.subtitleScalePct : 100,
        subtitleColor: s.subtitleColor.isNotEmpty ? s.subtitleColor : '#FFFFFF',
        subtitleBackground: s.subtitleBackground.isNotEmpty ? s.subtitleBackground : 'outline',
        audioPassthrough: s.audioPassthrough,
        dialogueBoost: DialogueBoost.fromStored(s.dialogueBoost),
        windowX: s.windowX,
        windowY: s.windowY,
        windowWidth: s.windowWidth,
        windowHeight: s.windowHeight,
        windowMaximized: s.windowMaximized,
        streamAddons: List<String>.unmodifiable(s.streamAddons),
        subtitleAddons: List<String>.unmodifiable(s.subtitleAddons),
        metadataSource: s.metadataSource,
        killSwitchInterface: s.killSwitchInterface,
        uiLanguage: s.uiLanguage,
        checkForUpdates: s.checkForUpdates,
      );
}

class SettingsNotifier extends Notifier<AppSettings> {
  @override
  AppSettings build() {
    try {
      final stored = store.getSettings();
      final settings = AppSettings.fromStored(stored);
      // TVs never keep sharing finished downloads (nothing finished is kept
      // there, and TV Settings has no switch for it); the Rust side reads the
      // stored value, so turn a value from an older version off once.
      if (isAndroidTv && stored.shareDownloads) {
        final off = settings.copyWith(shareDownloads: false);
        try {
          store.saveSettings(settings: off.toStored());
        } catch (_) {}
        return off;
      }
      return settings;
    } catch (_) {
      return const AppSettings();
    }
  }

  void _update(AppSettings next) {
    if (_persist(ref, () => store.saveSettings(settings: next.toStored()))) state = next;
  }

  void _invalidateSourceQueries({bool includeCatalog = false}) {
    ref.invalidate(movieSourcesProvider);
    ref.invalidate(episodeSourcesProvider);
    if (includeCatalog) invalidateCatalogQueries(ref);
  }

  /// Reloads settings from Rust persistence (e.g. after JSON bundle import).
  void reload({bool includeCatalog = false}) {
    try {
      state = AppSettings.fromStored(store.getSettings());
    } catch (_) {}
    _invalidateSourceQueries(includeCatalog: includeCatalog);
  }

  void setDefaultQuality(int height) => _update(state.copyWith(defaultQualityHeight: height));
  void setStartFullscreen(bool v) => _update(state.copyWith(startFullscreen: v));
  void setDownloadNextEpisode(bool v) => _update(state.copyWith(downloadNextEpisode: v));
  void setKeepCache(bool v) => _update(state.copyWith(keepCacheAfterPlayback: v));
  void setLanguage(String v) => _update(state.copyWith(language: v));
  /// Sets the app interface language (`null` = follow the OS locale).
  void setUiLanguage(String? code) => _update(state.copyWith(uiLanguage: () => code));
  void setDownloadLimitKbps(int kbps) => _update(state.copyWith(downloadLimitKbps: kbps));
  void setUploadLimitKbps(int kbps) => _update(state.copyWith(uploadLimitKbps: kbps));
  void setSeedingEnabled(bool v) => _update(state.copyWith(seedingEnabled: v));
  void setShareDownloads(bool v) => _update(state.copyWith(shareDownloads: v));
  void setSoftwareVideoRendering(bool v) => _update(state.copyWith(softwareVideoRendering: v));
  void setDefaultSubtitleLanguage(String? code) =>
      _update(state.copyWith(defaultSubtitleLanguage: () => code));
  void setSubtitleScalePct(int pct) => _update(state.copyWith(subtitleScalePct: pct));
  void setSubtitleColor(String hex) => _update(state.copyWith(subtitleColor: hex));
  void setSubtitleBackground(String style) => _update(state.copyWith(subtitleBackground: style));
  void setAudioPassthrough(bool v) => _update(state.copyWith(audioPassthrough: v));
  void setDialogueBoost(DialogueBoost v) => _update(state.copyWith(dialogueBoost: v));
  void setCheckForUpdates(bool v) => _update(state.copyWith(checkForUpdates: v));

  /// Sets the VPN kill switch interface (`null` or empty = off). Applied live.
  void setKillSwitchInterface(String? name) {
    final clean = name?.trim();
    _update(state.copyWith(
      killSwitchInterface: () => (clean == null || clean.isEmpty) ? null : clean,
    ));
  }

  /// Switches where titles, posters and ratings come from; every catalog
  /// list reloads.
  void setMetadataSource(MetadataSourceChoice source) {
    if (source == state.metadataSource) return;
    _update(state.copyWith(metadataSource: source));
    invalidateCatalogQueries(ref);
  }

  /// The user's own TMDB token was saved or removed: reload the lists when
  /// it is the one in use.
  void ownTmdbTokenChanged() {
    if (state.metadataSource == MetadataSourceChoice.tmdbOwnToken) {
      invalidateCatalogQueries(ref);
    }
  }

  void addStreamAddon(String url) {
    if (state.streamAddons.contains(url)) return;
    _update(state.copyWith(streamAddons: [...state.streamAddons, url]));
    _invalidateSourceQueries();
  }

  void removeStreamAddon(String url) {
    _update(state.copyWith(streamAddons: [for (final u in state.streamAddons) if (u != url) u]));
    _invalidateSourceQueries();
  }

  void addSubtitleAddon(String url) {
    if (state.subtitleAddons.contains(url)) return;
    _update(state.copyWith(subtitleAddons: [...state.subtitleAddons, url]));
  }

  void removeSubtitleAddon(String url) {
    _update(
      state.copyWith(subtitleAddons: [for (final u in state.subtitleAddons) if (u != url) u]),
    );
  }

  void setWindowBounds({int? x, int? y, int? width, int? height, required bool maximized}) {
    _update(
      state.copyWith(
        windowX: () => x ?? state.windowX,
        windowY: () => y ?? state.windowY,
        windowWidth: () => width ?? state.windowWidth,
        windowHeight: () => height ?? state.windowHeight,
        windowMaximized: maximized,
      ),
    );
  }

  void setCustomCacheDir(String? dir) {
    final cleaned = dir?.trim();
    _update(state.copyWith(customCacheDir: () => cleaned == null || cleaned.isEmpty ? null : cleaned));
  }
}

final settingsProvider = NotifierProvider<SettingsNotifier, AppSettings>(SettingsNotifier.new);

/// Live torrent cache directory path & disk usage.
final cacheStatsProvider = FutureProvider<CacheStatsItem>((ref) => store.getCacheStats());

/// Formats seconds as `42:15` or `1:12:08`.
String formatTimestamp(int seconds) {
  final s = seconds.clamp(0, 864000);
  final h = s ~/ 3600;
  final m = (s % 3600) ~/ 60;
  final rem = s % 60;
  if (h > 0) {
    return '$h:${m.toString().padLeft(2, '0')}:${rem.toString().padLeft(2, '0')}';
  }
  return '$m:${rem.toString().padLeft(2, '0')}';
}

/// Human-readable sort label shared across desktop and mobile.
String sortLabel(AppLocalizations l, SortBy s, {bool tmdb = false}) => switch (s) {
      SortBy.popular => l.sortPopular,
      SortBy.newest => l.sortNewest,
      // The same list: TMDB's top rated is the honest name there.
      SortBy.featured => tmdb ? l.sortTopRated : l.sortFeatured,
      SortBy.oldest => l.sortOldest,
    };

/// What a browse list shows, in words
/// ("Time travel · Pixar · Comedy · Popular · 2010s"; all years are not named).
String browseHeading(
  AppLocalizations l,
  BrowseFilterState filter, {
  required bool tmdb,
  required String? year,
  required String? studioName,
}) {
  final theme = tmdb ? filter.theme : null;
  final genre = filter.showsGenres(tmdb: tmdb) ? filter.genre : null;
  return [
    if (theme != null) ?themeLabel(l, theme),
    ?studioName,
    if (genre != null) genreLabel(l, genre),
    sortLabel(l, filter.sortFor(tmdb: tmdb), tmdb: tmdb),
    if (filter.showsYear(tmdb: tmdb) && year != null) yearLabel(l, year),
  ].join(' · ');
}

/// A year menu entry: a year as is, a decade (`"2010s"`) in the UI language,
/// `null` as All years.
String yearLabel(AppLocalizations l, String? year) {
  if (year == null) return l.filterAllYears;
  final decade = RegExp(r'^(\d{4})s$').firstMatch(year);
  return decade == null ? year : l.browseDecade(decade.group(1)!);
}
