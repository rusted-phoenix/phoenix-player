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
  List<SearchTopic> merged(
    SearchTopicKind kind,
    Map<BrowseKind, List<({String key, String title})>> pages, {
    Map<String, List<String>> words = const {},
  }) {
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
          words: words[title.toLowerCase()] ?? const [],
        ),
    ];
  }

  return [
    ...ref.watch(searchThemesProvider),
    ...merged(SearchTopicKind.genre, words: _genreWords, {
      for (final kind in BrowseKind.values)
        kind: [for (final g in ref.watch(genresProvider(kind)).value ?? const []) (key: g.key, title: g.title)],
    }),
    ...merged(SearchTopicKind.studio, {
      for (final kind in BrowseKind.values)
        kind: [for (final s in ref.watch(studiosProvider(kind)).value ?? const []) (key: s.key, title: s.name)],
    }),
  ];
});

/// What people also call a genre (its lowercase English name).
const _genreWords = {
  'comedy': ['funny'],
  'history': ['historical'],
  'horror': ['scary'],
  'music': ['singer', 'band'],
  'romance': ['love story'],
  'sci-fi': ['science fiction', 'scifi'],
  'soap': ['soap opera'],
  'thriller': ['suspense'],
  'western': ['wild west', 'cowboy'],
};

/// Topics are found from this many letters on, "the" not counted: it starts
/// hundreds of titles.
const int kTopicMinLetters = 3;

/// At most [max] topics whose name (in the app's language or English) or
/// synonym starts with [text], or has a main word that does. Best first. When
/// there is none, an English plural finds what its singular names ("witches").
List<SearchTopic> matchTopics(List<SearchTopic> topics, String text, AppLocalizations l, {int max = 3}) {
  final typed = foldSearchText(text);
  final said = typed == 'the' ? '' : typed.replaceFirst(RegExp('^the '), '');
  if (said.length < kTopicMinLetters) return const [];
  final en = AppLocalizationsEn();
  final found = <(int, int, SearchTopic)>[];
  for (final (i, topic) in topics.indexed) {
    final names = {..._foldName(topic.label(l)), ..._foldName(topic.label(en))};
    final fit = names.contains(typed)
        ? 0
        : names.any((n) => n.startsWith(typed))
        ? 1
        : names.any((n) => _hasWord(n, typed))
        ? 2
        : topic.words.any((w) => _foldName(w).contains(typed))
        ? 3
        : topic.words.any((w) => _foldName(w).any((n) => n.startsWith(typed)))
        ? 4
        : null;
    if (fit != null) found.add((fit, i, topic));
  }
  if (found.isEmpty) {
    final one = _singulars(typed);
    bool names(String word) => one.any((s) => word == s || word.startsWith('$s '));
    for (final (i, topic) in topics.indexed) {
      if (topic.words.any((w) => _foldName(w).any(names))) found.add((0, i, topic));
    }
  }
  // Equal ones keep their order: themes, genres, studios.
  found.sort((a, b) => a.$1 != b.$1 ? a.$1.compareTo(b.$1) : a.$2.compareTo(b.$2));
  // A theme and a genre can have one name ("Politics"): the theme has it all.
  final named = <String>{};
  return [
    for (final f in found)
      if (named.add(_foldName(f.$3.label(l)).first)) f.$3,
  ].take(max).toList();
}

/// [foldSearchText] of a topic's name or word, and what it is when typed
/// without its apostrophe ("valentines day"; the words are kept as "writer s
/// block"). Remembered: a few thousand are compared with every letter typed.
List<String> _foldName(String name) => _folded[name] ??= {
  foldSearchText(name),
  foldSearchText(name.replaceAll(_apostrophe, '')).replaceAll(_looseS, 's'),
}.toList();
final _folded = <String, List<String>>{};
final _apostrophe = RegExp("['’]");
final _looseS = RegExp(r' s(?= |$)');

/// What the English plural [word] may be the plural of.
List<String> _singulars(String word) => [
  if (word.length > kTopicMinLetters && word.endsWith('s') && !word.endsWith('ss')) ...[
    word.substring(0, word.length - 1),
    if (word.endsWith('es')) word.substring(0, word.length - 2),
    if (word.endsWith('ies')) '${word.substring(0, word.length - 3)}y',
  ],
];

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
    // The accent of the letter before it, in text copied from some apps.
    if (rune >= 0x300 && rune <= 0x36f) continue;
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
