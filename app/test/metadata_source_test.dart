import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/l10n/app_localizations_de.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';

void main() {
  test('Top rated names IMDb only when the ratings are IMDb\'s', () {
    final en = AppLocalizationsEn();
    expect(topRatedTitle(en, tmdb: false), 'Top rated on IMDb');
    expect(topRatedTitle(en, tmdb: true), 'Top rated');
    expect(topRatedTitle(AppLocalizationsDe(), tmdb: true), isNot(contains('IMDb')));
  });

  test('without the Rust bridge the source is unknown and not TMDB', () {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    expect(container.read(metadataSourceProvider), isNull);
    expect(container.read(usesTmdbProvider), isFalse);
  });

  test('TMDB genres have translated labels', () {
    final de = AppLocalizationsDe();
    for (final g in ['Music', 'TV Movie', 'Kids', 'News', 'Politics', 'Reality', 'Soap', 'Talk']) {
      expect(genreLabel(de, g), isNot(g), reason: g);
    }
  });

  test('the TMDB notice stays in TMDB\'s English wording', () {
    expect(AppLocalizationsDe().aboutTmdbNotice, AppLocalizationsEn().aboutTmdbNotice);
  });
}
