import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/l10n/app_localizations_de.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/app_localizations_fr.dart';
import 'package:phoenix/l10n/l10n.dart' show AppLocalizations;

import 'support/search_backend.dart';

void main() {
  final en = AppLocalizationsEn();

  const drama = SearchTopic(kind: SearchTopicKind.genre, key: 'Drama', title: 'Drama', movies: true, shows: true);
  const war = SearchTopic(
    kind: SearchTopicKind.genre,
    key: 'War & Politics',
    title: 'War & Politics',
    movies: false,
    shows: true,
  );
  const timeWarner = SearchTopic(kind: SearchTopicKind.studio, key: 'tw', title: 'Time Pictures', movies: true, shows: false);
  const topics = [timeTravel, heist, superhero, drama, war, timeWarner];

  List<String> found(String text) => [for (final t in matchTopics(topics, text, en)) t.key];

  test('a name, a word in it or a word that means it, best first', () {
    expect(found('time travel'), ['time-travel']);
    expect(found('tim'), ['time-travel', 'tw'], reason: 'themes stand before studios');
    expect(found('travel'), ['time-travel']);
    expect(found('time mach'), ['time-travel'], reason: 'synonym');
    expect(found('politics'), ['War & Politics']);
    expect(found('avel'), isEmpty, reason: 'inside a word');
    expect(found('xyz'), isEmpty);
  });

  test('accents pasted as marks of their own, and names typed without their apostrophe', () {
    SearchTopic theme(String key) => SearchTopic(kind: SearchTopicKind.theme, key: key, movies: true, shows: true);
    final themes = [theme('heist'), theme('valentines-day'), theme('ancient-world'), theme('workplace')];
    List<String> of(String text, AppLocalizations l) => [for (final t in matchTopics(themes, text, l)) t.key];
    expect(of('Diebe und Raubzu\u0308ge', AppLocalizationsDe()), ['heist']);
    expect(of("L'Antiquite\u0301", AppLocalizationsFr()), ['ancient-world']);
    for (final text in ["valentine's day", 'valentine’s day', 'valentines day', 'valentines', 'valentine']) {
      expect(of(text, en), ['valentines-day'], reason: text);
    }
    expect(of('lantiquité', AppLocalizationsFr()), ['ancient-world']);
    expect(of('antiquité', AppLocalizationsFr()), ['ancient-world'], reason: 'a word of its own');
  });

  test("a word with a possessive s is found however it is written", () {
    // The app's words are kept without apostrophes: "writer s block".
    const writer = SearchTopic(kind: SearchTopicKind.theme, key: 'writer', movies: true, shows: true, words: ['writer s block']);
    for (final text in ["writer's block", 'writers block', 'writers blo', 'writer s block']) {
      expect(matchTopics([writer], text, en), [writer], reason: text);
    }
  });

  test('from the third letter on, and never by a word like "and"', () {
    expect(found('ti'), isEmpty);
    expect(found('he'), isEmpty);
    expect(found('hei'), ['heist']);
    const mixed = SearchTopic(kind: SearchTopicKind.genre, key: 'x', title: 'Fire and Ice', movies: true, shows: true);
    expect(matchTopics([mixed], 'and', en), isEmpty);
    expect(matchTopics([mixed], 'and ice', en), isEmpty);
    expect(matchTopics([mixed], 'ice', en), [mixed]);
  });

  test('a plural finds what its singular names, when nothing else fits', () {
    const magic = SearchTopic(
      kind: SearchTopicKind.theme,
      key: 'magic',
      movies: true,
      shows: true,
      words: ['wizard', 'witch hunt', 'fairy'],
    );
    const racing = SearchTopic(
      kind: SearchTopicKind.theme,
      key: 'racing',
      movies: true,
      shows: true,
      words: ['car race', 'carnival ride'],
    );
    List<SearchTopic> of(String text) => matchTopics([magic, racing], text, en);
    for (final typed in ['wizards', 'witches', 'fairies']) {
      expect(of(typed), [magic], reason: typed);
    }
    expect(of('cars'), [racing]);
    // Whole words only.
    expect(of('carnivals'), [racing]);
    expect(of('wizar s'), isEmpty);
    expect(of('chess'), isEmpty);
  });

  test('a word that means exactly it comes before one that only starts so', () {
    SearchTopic topic(String key, String word) =>
        SearchTopic(kind: SearchTopicKind.theme, key: key, movies: true, shows: true, words: [word]);
    final forensics = topic('forensics', 'medical examiner');
    final hospital = topic('hospital', 'medical');
    expect(matchTopics([forensics, hospital], 'medical', en), [hospital, forensics]);
  });

  test('a theme and a genre of the same name are one row', () {
    const theme = SearchTopic(kind: SearchTopicKind.theme, key: 'politics', movies: true, shows: true);
    const genre = SearchTopic(
      kind: SearchTopicKind.genre,
      key: 'Politics',
      title: 'Politics',
      movies: false,
      shows: true,
    );
    expect(theme.label(en), genre.label(en));
    expect(matchTopics(const [theme, genre], 'politics', en), const [theme]);
  });

  test('"The" alone says nothing yet', () {
    const cold = SearchTopic(kind: SearchTopicKind.theme, key: 'cold-war', movies: true, shows: true);
    List<SearchTopic> of(String text) => matchTopics([cold], text, en);
    expect(cold.label(en), 'The Cold War');
    expect(of('the'), isEmpty);
    expect(of('the co'), isEmpty);
    expect(of('the cold'), [cold]);
    expect(of('cold'), [cold]);
  });

  test("in the app's language and in English", () {
    final de = AppLocalizationsDe();
    expect(matchTopics(topics, 'zeitreise', de).firstOrNull?.key, 'time-travel');
    expect(matchTopics(topics, 'time tra', de).firstOrNull?.key, 'time-travel');
    // Typed without the accent.
    final fr = AppLocalizationsFr();
    final typed = foldSearchText(superhero.label(fr));
    expect(matchTopics(topics, typed, fr).firstOrNull?.key, 'superhero');
  });

  test('at most three, with the pages that have it', () {
    final many = [
      for (var i = 0; i < 6; i++)
        SearchTopic(kind: SearchTopicKind.studio, key: '$i', title: 'Studio $i', movies: true, shows: i.isEven),
    ];
    final hits = matchTopics(many, 'stu', en);
    expect([for (final t in hits) t.key], ['0', '1', '2']);
    expect(hits[0].pages, [BrowseKind.movies, BrowseKind.shows]);
    expect(hits[1].pages, [BrowseKind.movies]);
    expect(war.pages, [BrowseKind.shows]);
  });

  test('text is compared without case, accents and punctuation', () {
    expect(foldSearchText('  Amélie:  the “Movie” '), 'amelie the movie');
    expect(foldSearchText('Straße & Söhne'), 'strasse sohne');
    expect(foldSearchText('Шерлок'), 'шерлок');
    expect(foldSearchText('---'), '');
  });
}
