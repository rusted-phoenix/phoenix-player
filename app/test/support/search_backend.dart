// A search without the Rust side: a few titles this device knows, and what the
// metadata source would find.

import 'dart:async';

import 'package:phoenix/features/search/application/search_session.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/src/rust/api/search.dart';
import 'package:phoenix/src/rust/api/types.dart';

SearchTitleItem foundTitle(String title, {bool isMovie = true, String? imdbId, int? tmdbId, int? year}) =>
    SearchTitleItem(isMovie: isMovie, imdbId: imdbId, tmdbId: tmdbId, title: title, year: year);

StoredMediaItem storedTitle(String title, {String imdbId = 'tt9000101', bool isMovie = true}) => StoredMediaItem(
  imdbId: imdbId,
  isMovie: isMovie,
  title: title,
  year: 2010,
  numSeasons: isMovie ? 0 : 1,
  addedAt: 0,
);

SearchHits foundHits({
  List<SearchOwnItem> yours = const [],
  List<SearchTitleItem> movies = const [],
  List<SearchTitleItem> shows = const [],
  bool showsFirst = false,
}) => SearchHits(yours: yours, movies: movies, shows: shows, showsFirst: showsFirst);

const timeTravel = SearchTopic(
  kind: SearchTopicKind.theme,
  key: 'time-travel',
  movies: true,
  shows: true,
  words: ['time machine'],
);
const heist = SearchTopic(kind: SearchTopicKind.theme, key: 'heist', movies: true, shows: true);
const superhero = SearchTopic(kind: SearchTopicKind.theme, key: 'superhero', movies: true, shows: true);

/// On the Movies page only.
const silentFilm = SearchTopic(kind: SearchTopicKind.theme, key: 'silent-film', movies: true, shows: false);

class FakeSearchBackend extends SearchBackend {
  FakeSearchBackend({this.device, this.internet, this.themes = const [], this.opened});

  /// What this device finds.
  FutureOr<SearchHits> Function(String text)? device;

  /// What the metadata source finds.
  FutureOr<SearchHits> Function(String text)? internet;

  /// Themes the user watches.
  List<String> themes;

  /// The title behind a TMDB id.
  Future<Object> Function(int tmdbId)? opened;

  /// Every text asked for, and how many titles of each kind.
  final deviceAsked = <(String, int)>[];
  final onlineAsked = <String>[];

  @override
  Future<SearchHits> onDevice(String text, {required int each}) async {
    deviceAsked.add((text, each));
    return await device?.call(text) ?? foundHits();
  }

  @override
  Future<SearchHits> online(String text) async {
    onlineAsked.add(text);
    return await internet?.call(text) ?? foundHits();
  }

  @override
  Future<List<String>> watchedThemes() async => themes;

  @override
  Future<MovieItem> movie(int tmdbId) async => await opened!(tmdbId) as MovieItem;

  @override
  Future<ShowItem> show(int tmdbId) async => await opened!(tmdbId) as ShowItem;
}
