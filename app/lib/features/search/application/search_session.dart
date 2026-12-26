import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/search.dart' as api;
import '../../../src/rust/api/types.dart';
import '../../browse/application/library_providers.dart';
import '../../browse/application/metadata_source.dart';
import '../../diagnostics/application/error_report.dart';
import '../../recommendations/application/recommendation_editor.dart' show recommendationPreferencesRevisionProvider;
import 'search_topics.dart';

/// The Rust side of the search (replaced in tests).
class SearchBackend {
  const SearchBackend();

  /// What fits on this device, up to [each] movies and series.
  Future<api.SearchHits> onDevice(String text, {required int each}) => api.searchTitles(text: text, each: each);

  /// What the metadata source finds, people's names included.
  Future<api.SearchHits> online(String text) => api.searchOnline(text: text);

  /// Keys of the themes the user watches, strongest first.
  Future<List<String>> watchedThemes() => api.watchedThemes();

  Future<MovieItem> movie(int tmdbId) => api.openSearchMovie(tmdbId: tmdbId);
  Future<ShowItem> show(int tmdbId) => api.openSearchShow(tmdbId: tmdbId);
}

final searchBackendProvider = Provider<SearchBackend>((_) => const SearchBackend());

/// One line of the search.
sealed class SearchRow {
  const SearchRow();

  /// Tells rows apart, also after the list changed.
  String get id;
}

/// Something in progress; choosing it resumes, as on Home.
class SearchResumeRow extends SearchRow {
  const SearchResumeRow(this.progress);

  final WatchProgressItem progress;

  @override
  String get id => 'resume:${progress.key}';
}

/// A title of the user's own.
class SearchOwnRow extends SearchRow {
  const SearchOwnRow(this.own);

  final api.SearchOwnItem own;

  @override
  String get id => 'own:${own.media.imdbId}';
}

/// Any other movie or series.
class SearchTitleRow extends SearchRow {
  const SearchTitleRow(this.title, {this.item});

  SearchTitleRow.movie(MovieItem m)
    : item = m,
      title = api.SearchTitleItem(isMovie: true, imdbId: m.imdbId, title: m.title, year: m.year, poster: m.poster);

  SearchTitleRow.show(ShowItem s)
    : item = s,
      title = api.SearchTitleItem(isMovie: false, imdbId: s.imdbId, title: s.title, year: s.year, poster: s.poster);

  final api.SearchTitleItem title;

  /// The [MovieItem] or [ShowItem], when the app has it already.
  final Object? item;

  @override
  String get id => '${title.isMovie ? 'movie' : 'show'}:${title.imdbId ?? title.tmdbId}';
}

/// A theme, genre or studio.
class SearchTopicRow extends SearchRow {
  const SearchTopicRow(this.topic);

  final SearchTopic topic;

  @override
  String get id => '${topic.kind.name}:${topic.key}';
}

/// The last row: opens the search page.
class SearchPageRow extends SearchRow {
  const SearchPageRow(this.text);

  final String text;

  @override
  String get id => 'page';
}

/// What the rows of a [SearchSection] are.
enum SearchSectionKind { continueWatching, themesYouWatch, popularThemes, topPicks, trending, yours, topics, movies, shows }

/// Rows under one heading.
class SearchSection {
  const SearchSection(this.kind, this.rows);

  final SearchSectionKind kind;
  final List<SearchRow> rows;

  String heading(AppLocalizations l) => switch (kind) {
    SearchSectionKind.continueWatching => l.homeContinueWatching,
    SearchSectionKind.themesYouWatch => l.searchThemesYouWatch,
    SearchSectionKind.popularThemes => l.searchPopularThemes,
    SearchSectionKind.topPicks => l.homeTopPicks,
    SearchSectionKind.trending => l.searchTrending,
    SearchSectionKind.yours => l.searchYourTitles,
    SearchSectionKind.topics => _topicsHeading(l),
    SearchSectionKind.movies => l.navMovies,
    SearchSectionKind.shows => l.navSeries,
  };

  /// Names the topics if they are all of a kind.
  String _topicsHeading(AppLocalizations l) {
    final kinds = {for (final row in rows) if (row is SearchTopicRow) row.topic.kind};
    return switch (kinds.length == 1 ? kinds.first : null) {
      SearchTopicKind.theme => l.recSignalThemes,
      SearchTopicKind.genre => l.recSignalGenres,
      SearchTopicKind.studio => l.searchStudios,
      null => l.searchBrowse,
    };
  }
}

/// How much of what is in progress shows before typing.
const int kSearchContinueWatching = 2;

/// Themes, or titles in their place, that show before typing.
const int kSearchSuggestions = 3;

const _popularThemes = ['time-travel', 'heist', 'superhero'];

/// The themes the user watches (keys). Learned on this device.
final watchedThemesProvider = FutureProvider<List<String>>((ref) async {
  ref.watch(tasteSignatureProvider);
  ref.watch(recommendationPreferencesRevisionProvider);
  ref.watch(libraryLearnedProvider);
  ref.watch(metadataSourceProvider);
  try {
    return await ref.watch(searchBackendProvider).watchedThemes();
  } catch (_) {
    return const [];
  }
});

/// A movie, a series, a movie…
List<SearchRow> _inTurn(List<MovieItem> movies, List<ShowItem> shows) {
  final rows = <SearchRow>[];
  for (var i = 0; rows.length < kSearchSuggestions && (i < movies.length || i < shows.length); i++) {
    if (i < movies.length) rows.add(SearchTitleRow.movie(movies[i]));
    if (i < shows.length) rows.add(SearchTitleRow.show(shows[i]));
  }
  return rows.take(kSearchSuggestions).toList();
}

/// What the search shows before anything is typed.
final searchSuggestionsProvider = Provider.autoDispose<List<SearchSection>>((ref) {
  final playing = continueWatchingCards(ref.watch(continueWatchingProvider)).take(kSearchContinueWatching);
  final themes = {for (final t in ref.watch(searchThemesProvider)) t.key: t};
  final history = ref.watch(hasTasteHistoryProvider);

  List<SearchRow> topics(List<String> keys) =>
      [for (final key in keys) if (themes[key] case final topic?) SearchTopicRow(topic)];
  SearchSection trending() {
    final feed = ref.watch(homeFeedProvider).value;
    return SearchSection(
      SearchSectionKind.trending,
      _inTurn(feed?.topTenMovies ?? const [], feed?.trendingShows ?? const []),
    );
  }

  final sections = [
    SearchSection(SearchSectionKind.continueWatching, [for (final p in playing) SearchResumeRow(p)]),
  ];
  if (themes.isEmpty) {
    // Legacy or a custom catalog.
    final movies = history ? ref.watch(recommendedMoviesProvider).value : null;
    final shows = history ? ref.watch(recommendedShowsProvider).value : null;
    final picks = _inTurn([...?movies?.map((p) => p.movie)], [...?shows?.map((p) => p.show_)]);
    sections.add(picks.isEmpty ? trending() : SearchSection(SearchSectionKind.topPicks, picks));
  } else {
    if (!history) sections.add(trending());
    // Not known yet: nothing, rather than popular themes that change at once.
    final watched = history ? ref.watch(watchedThemesProvider).value : const <String>[];
    if (watched != null) {
      final rows = topics(watched).take(kSearchSuggestions).toList();
      sections.add(
        rows.isEmpty
            ? SearchSection(SearchSectionKind.popularThemes, topics(_popularThemes))
            : SearchSection(SearchSectionKind.themesYouWatch, rows),
      );
    }
  }
  return [for (final s in sections) if (s.rows.isNotEmpty) s];
});

/// The typed text and what it found.
@immutable
class SearchState {
  const SearchState({this.text = '', this.found, this.asking = false});

  /// As typed.
  final String text;

  /// The answer to it, or still the one to the text before it; `null` until
  /// the first answer.
  final List<SearchSection>? found;

  /// Nothing on this device fits and the metadata source is being asked.
  final bool asking;

  /// What to search for, empty when nothing is typed.
  String get query => text.trim();
}

/// How long typing rests before the metadata source is asked for something
/// this device doesn't know.
const Duration kSearchAskAfter = Duration(milliseconds: 250);

/// One search: from opening the window (or the tab) to closing it.
class SearchNotifier extends Notifier<SearchState> {
  Timer? _ask;

  /// Counts the searches: an answer to an older one is dropped.
  int _turn = 0;

  /// [SearchState.found] came from the metadata source.
  bool _fromOnline = false;

  @override
  SearchState build() {
    ref.onDispose(() {
      _turn++;
      _ask?.cancel();
    });
    // Another source, or a title marked meanwhile: the answer is another one.
    ref.listen(metadataSourceProvider, (_, _) => _search());
    ref.listen(tasteSignatureProvider, (_, _) => _search());
    // Loaded with the first search, so its topics are there with the titles.
    ref.listen(searchTopicsProvider, (_, _) => _search());
    return const SearchState();
  }

  void setText(String text) {
    final same = text.trim() == state.query;
    state = SearchState(text: text, found: text.trim().isEmpty ? null : state.found, asking: same && state.asking);
    if (!same) _search();
  }

  void _search() {
    _ask?.cancel();
    final turn = ++_turn;
    if (state.query.isNotEmpty) unawaited(_answer(state.query, turn));
  }

  Future<void> _answer(String query, int turn) async {
    final backend = ref.read(searchBackendProvider);
    final each = ref.read(uiModeProvider) == UiMode.tv ? 6 : 4;
    api.SearchHits? hits;
    try {
      hits = await backend.onDevice(query, each: each);
    } catch (e) {
      logError('browse', e);
    }
    if (!ref.mounted) return;
    // Reading them can start this search over (genres that just loaded), so
    // the turn is checked after it.
    final topics = matchTopics(ref.read(searchTopicsProvider), query, currentL10n);
    if (turn != _turn) return;
    final sections = _sections(hits, topics);
    if (sections.isNotEmpty) {
      _fromOnline = false;
      state = SearchState(text: state.text, found: sections);
      return;
    }
    // Titles found online for the text before stay until the next answer.
    state = SearchState(text: state.text, found: (_fromOnline ? state.found : null) ?? const [], asking: true);
    _ask = Timer(kSearchAskAfter, () => unawaited(_askOnline(query, turn)));
  }

  Future<void> _askOnline(String query, int turn) async {
    api.SearchHits? hits;
    try {
      hits = await ref.read(searchBackendProvider).online(query);
    } catch (e) {
      // The last row still opens the search page, which says what is wrong.
      logError('browse', e);
    }
    if (turn != _turn) return;
    _fromOnline = true;
    state = SearchState(text: state.text, found: _sections(hits, const []));
  }

  List<SearchSection> _sections(api.SearchHits? hits, List<SearchTopic> topics) {
    // Catalogs can have a title twice.
    final seen = <String>{};
    List<SearchRow> rows(List<api.SearchTitleItem> titles) =>
        [for (final t in titles) SearchTitleRow(t)].where((row) => seen.add(row.id)).toList();
    final movies = SearchSection(SearchSectionKind.movies, rows(hits?.movies ?? const []));
    final shows = SearchSection(SearchSectionKind.shows, rows(hits?.shows ?? const []));
    final showsFirst = hits?.showsFirst ?? false;
    return [
      for (final section in [
        SearchSection(SearchSectionKind.yours, [...?hits?.yours.map(SearchOwnRow.new)]),
        SearchSection(SearchSectionKind.topics, [for (final t in topics) SearchTopicRow(t)]),
        if (showsFirst) shows,
        movies,
        if (!showsFirst) shows,
      ])
        if (section.rows.isNotEmpty) section,
    ];
  }
}

/// The search of the open window, tab or page; closing it forgets the text.
final searchProvider = NotifierProvider.autoDispose<SearchNotifier, SearchState>(SearchNotifier.new);

/// The rows to show now: suggestions until something is typed and answered.
final searchSectionsProvider = Provider.autoDispose<List<SearchSection>>((ref) {
  final found = ref.watch(searchProvider.select((s) => s.query.isEmpty ? null : s.found));
  return found ?? ref.watch(searchSuggestionsProvider);
});

/// What this device knows for the search page's text, when the metadata
/// source can't be asked.
final searchOnDeviceProvider = FutureProvider.autoDispose.family<api.SearchHits, String>(
  (ref, text) => ref.watch(searchBackendProvider).onDevice(text, each: 20),
);
