import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/catalog.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

/// The Rust side of Settings → Sources: a keychain with at most one token,
/// TMDB accepting only [goodToken], and one catalog-only addon.
class _Api implements RustLibApi {
  bool builtIn = true;
  static const goodToken = 'eyJgood';
  String? savedToken;
  final saved = <StoredSettingsItem>[];

  void reset({bool builtIn = true}) {
    this.builtIn = builtIn;
    savedToken = null;
    saved.clear();
  }

  @override
  bool crateApiCatalogTmdbBuiltIn() => builtIn;

  @override
  bool crateApiCatalogHasTmdbOwnToken() => savedToken != null;

  @override
  Future<TmdbTokenCheck> crateApiCatalogSaveTmdbOwnToken({required String token}) async {
    if (token != goodToken) return TmdbTokenCheck.rejected;
    savedToken = token;
    return TmdbTokenCheck.accepted;
  }

  @override
  Future<void> crateApiCatalogClearTmdbOwnToken() async => savedToken = null;

  @override
  void crateApiStoreSaveSettings({required StoredSettingsItem settings}) => saved.add(settings);

  @override
  Future<StremioAddonInfoItem> crateApiSourcesInspectStremioAddon({required String url}) async =>
      const StremioAddonInfoItem(
        name: 'Catalog only',
        baseUrl: 'https://catalog.example.test',
        hasStream: false,
        hasSubtitles: false,
        hasCatalog: true,
      );

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

final _en = AppLocalizationsEn();

Future<void> _pump(WidgetTester tester) async {
  tester.view.physicalSize = const Size(1280, 1600);
  tester.view.devicePixelRatio = 1.0;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      child: MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: const Scaffold(
          body: SingleChildScrollView(padding: EdgeInsets.all(24), child: SourcesSettingsSection()),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

/// Opens the picker (showing TMDB, the default) and picks [label].
Future<void> _choose(WidgetTester tester, String label) async {
  await tester.tap(find.text(_en.metadataSourceTmdb));
  await tester.pumpAndSettle();
  await tester.tap(find.text(label).last);
  await tester.pumpAndSettle();
}

ProviderContainer _container(WidgetTester tester) =>
    ProviderScope.containerOf(tester.element(find.byType(SourcesSettingsSection)));

void main() {
  final api = _Api();
  setUpAll(() => RustLib.initMock(api: api));
  setUp(api.reset);

  testWidgets('TMDB is the default and the old catalog field is gone', (tester) async {
    await _pump(tester);
    expect(find.text(_en.metadataSourceTitle), findsOneWidget);
    expect(find.text(_en.metadataSourceTmdb), findsOneWidget);
    expect(find.byKey(const ValueKey('metadata-source-status')), findsNothing);
    expect(find.text(_en.tmdbOwnTokenPlaceholder), findsNothing);
  });

  testWidgets('choosing Cinemeta saves the choice', (tester) async {
    await _pump(tester);
    await _choose(tester, _en.metadataSourceCinemeta);
    expect(_container(tester).read(settingsProvider).metadataSource, MetadataSourceChoice.cinemeta);
    expect(api.saved.last.metadataSource, MetadataSourceChoice.cinemeta);
    expect(find.text(_en.metadataSourceCinemeta), findsOneWidget);
  });

  testWidgets('own token: missing, rejected, accepted, removed', (tester) async {
    await _pump(tester);
    await _choose(tester, _en.metadataSourceTmdbOwn);
    expect(find.text(_en.tmdbOwnTokenMissing), findsOneWidget);

    // Save with nothing pasted says what is missing.
    await tester.tap(find.text(_en.save));
    await tester.pumpAndSettle();
    expect(find.text(_en.tmdbOwnTokenEmpty), findsOneWidget);
    expect(api.savedToken, isNull);

    final field = find.byType(TextField).last;
    await tester.enterText(field, 'eyJwrong');
    await tester.tap(find.text(_en.save));
    await tester.pumpAndSettle();
    expect(find.text(_en.tmdbOwnTokenRejected), findsOneWidget);
    expect(api.savedToken, isNull);

    await tester.enterText(field, _Api.goodToken);
    await tester.tap(find.text(_en.save));
    await tester.pumpAndSettle();
    expect(find.text(_en.tmdbOwnTokenAccepted), findsOneWidget);
    expect(find.text(_en.tmdbOwnTokenSaved), findsOneWidget);
    expect(find.text(_en.tmdbOwnTokenMissing), findsNothing);
    expect(find.text(_Api.goodToken), findsNothing, reason: 'the field empties');

    await tester.tap(find.text(_en.tmdbOwnTokenRemove));
    await tester.pumpAndSettle();
    expect(api.savedToken, isNull);
    expect(find.text(_en.tmdbOwnTokenMissing), findsOneWidget);
  });

  testWidgets('a build without a token says Cinemeta is used', (tester) async {
    api.reset(builtIn: false);
    await _pump(tester);
    expect(find.text(_en.metadataSourceTmdbMissing), findsOneWidget);
  });

  testWidgets('a catalog-only addon is not added', (tester) async {
    await _pump(tester);
    await tester.enterText(find.byType(TextField).first, 'https://catalog.example.test/manifest.json');
    await tester.tap(find.text(_en.add));
    await tester.pumpAndSettle();
    expect(find.text(_en.catalogAddonNotUsed), findsOneWidget);
    expect(api.saved, isEmpty, reason: 'settings unchanged');
  });
}
