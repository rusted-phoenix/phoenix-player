import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../l10n/app_localizations_en.dart';
import '../../../l10n/l10n.dart';
import '../../../src/rust/api/search.dart' as api;
import '../../browse/application/browse_providers.dart';
import '../../browse/application/metadata_source.dart';

/// What a [SearchTopic] is.
enum SearchTopicKind { theme, genre, studio }

/// Something to browse Movies and Series by: a theme, a genre or a studio.
class SearchTopic {
  const SearchTopic({
    required this.kind,
    required this.key,
    this.title = '',
    required this.movies,
    required this.shows,
    this.words = const [],
  });

  final SearchTopicKind kind;

  /// What the browse filter takes.
  final String key;

  /// The catalog's name of a genre, or the studio's name.
  final String title;

  /// Which pages have titles of it (at least one does).
  final bool movies;
  final bool shows;

  /// Lowercase English words that also mean it.
  final List<String> words;

  /// The pages that have it, Movies first.
  List<BrowseKind> get pages => [if (movies) BrowseKind.movies, if (shows) BrowseKind.shows];

  /// Its name in the app's language.
  String label(AppLocalizations l) => switch (kind) {
    SearchTopicKind.theme => themeLabel(l, key) ?? title,
    SearchTopicKind.genre => genreLabel(l, title),
    SearchTopicKind.studio => title,
  };
}

/// The themes with a name, empty without TMDB (overridden in tests).
final searchThemesProvider = Provider<List<SearchTopic>>((ref) {
  ref.watch(metadataSourceProvider);
  final List<api.SearchThemeItem> themes;
  try {
    themes = api.searchThemes();
  } catch (_) {
    return const [];
  }
  final en = AppLocalizationsEn();
  return [
    for (final t in themes)
      if (themeLabel(en, t.key) != null)
        SearchTopic(kind: SearchTopicKind.theme, key: t.key, movies: t.movies, shows: t.shows, words: t.words),
  ];
});

/// Every theme, genre and studio of the metadata source in use.
final searchTopicsProvider = Provider<List<SearchTopic>>((ref) {
  /// One topic per key, with the pages that have it.
  List<SearchTopic> merged(SearchTopicKind kind, Map<BrowseKind, List<({String key, String title})>> pages) {
    final movies = {for (final i in pages[BrowseKind.movies]!) i.key: i.title};
    final shows = {for (final i in pages[BrowseKind.shows]!) i.key: i.title};
    return [
      for (final MapEntry(:key, value: title) in {...shows, ...movies}.entries)
        SearchTopic(
          kind: kind,
          key: key,
          title: title,
          movies: movies.containsKey(key),
          shows: shows.containsKey(key),
        ),
    ];
  }

  return [
    ...ref.watch(searchThemesProvider),
    ...merged(SearchTopicKind.genre, {
      for (final kind in BrowseKind.values)
        kind: [for (final g in ref.watch(genresProvider(kind)).value ?? const []) (key: g.key, title: g.title)],
    }),
    ...merged(SearchTopicKind.studio, {
      for (final kind in BrowseKind.values)
        kind: [for (final s in ref.watch(studiosProvider(kind)).value ?? const []) (key: s.key, title: s.name)],
    }),
  ];
});

/// Topics are found from this many letters on.
const int kTopicMinLetters = 3;

/// At most [max] topics whose name (in the app's language or English) or
/// synonym starts with [text], or has a main word that does. Best first.
List<SearchTopic> matchTopics(List<SearchTopic> topics, String text, AppLocalizations l, {int max = 3}) {
  final typed = foldSearchText(text);
  if (typed.length < kTopicMinLetters) return const [];
  final en = AppLocalizationsEn();
  final found = <(int, int, SearchTopic)>[];
  for (final (i, topic) in topics.indexed) {
    final names = {foldSearchText(topic.label(l)), foldSearchText(topic.label(en))};
    final fit = names.contains(typed)
        ? 0
        : names.any((n) => n.startsWith(typed))
        ? 1
        : names.any((n) => _hasWord(n, typed))
        ? 2
        : topic.words.any((w) => foldSearchText(w).startsWith(typed))
        ? 3
        : null;
    if (fit != null) found.add((fit, i, topic));
  }
  // Equal ones keep their order: themes, genres, studios.
  found.sort((a, b) => a.$1 != b.$1 ? a.$1.compareTo(b.$1) : a.$2.compareTo(b.$2));
  return [for (final f in found.take(max)) f.$3];
}

/// Words that say nothing about a topic, in the app's languages.
const _smallWords = {
  'and', 'the', 'with', //
  'und', 'der', 'die', 'das', 'mit',
  'los', 'las', 'del', 'con',
  'les', 'des', 'aux', 'avec',
  'gli', 'dei', 'degli', 'delle',
};

/// Whether [typed] is in [name] from the start of one of its main words.
bool _hasWord(String name, String typed) {
  for (var at = name.indexOf(typed); at >= 0; at = name.indexOf(typed, at + 1)) {
    if (at > 0 && name[at - 1] != ' ') continue;
    final end = name.indexOf(' ', at);
    if (!_smallWords.contains(name.substring(at, end < 0 ? name.length : end))) return true;
  }
  return false;
}

/// [text] as it is compared: lowercase, without accents and punctuation, one
/// space between words.
String foldSearchText(String text) {
  final out = StringBuffer();
  var gap = false;
  for (final rune in text.toLowerCase().runes) {
    final c = String.fromCharCode(rune);
    final plain = _plain[c] ?? c;
    final letter = rune > 0x7f && !_plain.containsKey(c)
        ? !_punctuation.contains(c)
        : _letterOrDigit.hasMatch(plain);
    if (!letter) {
      gap = out.isNotEmpty;
      continue;
    }
    if (gap) out.write(' ');
    gap = false;
    out.write(plain);
  }
  return out.toString();
}

final _letterOrDigit = RegExp(r'^[a-z0-9]+$');
const _punctuation = '«»„“”‘’–—…·¿¡ ';
final _plain = {
  for (final (plain, accented) in const [
    ('a', 'àáâãäå'),
    ('c', 'ç'),
    ('e', 'èéêë'),
    ('i', 'ìíîï'),
    ('n', 'ñ'),
    ('o', 'òóôõöø'),
    ('u', 'ùúûü'),
    ('y', 'ýÿ'),
    ('ss', 'ß'),
    ('oe', 'œ'),
    ('ae', 'æ'),
  ])
    for (final c in accented.split('')) c: plain,
};
