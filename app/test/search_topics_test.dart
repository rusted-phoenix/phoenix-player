import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/l10n/app_localizations_de.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/app_localizations_fr.dart';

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

  test('from the third letter on, and never by a word like "and"', () {
    expect(found('ti'), isEmpty);
    expect(found('he'), isEmpty);
    expect(found('hei'), ['heist']);
    const mixed = SearchTopic(kind: SearchTopicKind.genre, key: 'x', title: 'Fire and Ice', movies: true, shows: true);
    expect(matchTopics([mixed], 'and', en), isEmpty);
    expect(matchTopics([mixed], 'and ice', en), isEmpty);
    expect(matchTopics([mixed], 'ice', en), [mixed]);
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
