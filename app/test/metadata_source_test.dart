import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/update/application/update_providers.dart';
import 'package:phoenix/l10n/app_localizations_de.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/desktop/desktop_settings_screen.dart';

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

  testWidgets('About shows TMDB\'s logo and notice', (tester) async {
    await tester.pumpWidget(
      ProviderScope(
        overrides: [appVersionProvider.overrideWith((ref) async => '2.0.0')],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const Scaffold(body: SingleChildScrollView(child: SettingsAboutPane())),
        ),
      ),
    );
    await tester.pump();
    final logo = tester.widget<Image>(find.byWidgetPredicate((w) => w is Image && w.semanticLabel == 'TMDB'));
    expect((logo.image as AssetImage).assetName, 'assets/images/tmdb_logo.png');
    expect(find.text(AppLocalizationsEn().aboutTmdbNotice), findsOneWidget);
  });
}
