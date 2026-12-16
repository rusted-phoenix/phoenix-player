import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/details_common.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

/// An addon that answers with web links only: the source list comes back
/// empty, and from then on the status names it.
class _WebOnlyAddonApi implements RustLibApi {
  bool queried = false;

  @override
  Future<List<SourceItem>> crateApiCatalogFetchMovieSources({required String imdbId}) async {
    queried = true;
    return const [];
  }

  @override
  SourceProviderStatusItem crateApiSourcesSourcesProviderStatus() => SourceProviderStatusItem(
        hasConfiguredProviders: true,
        coolingDownHosts: const [],
        webOnlyAddons: queried ? const ['addon.example.test'] : const [],
      );

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

class _Settings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings();
}

void main() {
  final api = _WebOnlyAddonApi();
  setUpAll(() => RustLib.initMock(api: api));

  test('the provider status is read again once a source query finishes', () async {
    final container = ProviderContainer(
      overrides: [settingsProvider.overrideWith(_Settings.new)],
    );
    addTearDown(container.dispose);
    container.listen(sourceProviderStatusProvider, (_, _) {});
    expect(container.read(sourceProviderStatusProvider)!.webOnlyAddons, isEmpty);

    final sub = container.listen(movieSourcesProvider('tt1000001'), (_, _) {});
    addTearDown(sub.close);
    expect(await container.read(movieSourcesProvider('tt1000001').future), isEmpty);

    expect(container.read(sourceProviderStatusProvider)!.webOnlyAddons, ['addon.example.test']);
  });

  testWidgets('an empty source list names addons that sent only web links', (tester) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: Scaffold(
          body: TorrentSourcesList(
            sources: const [],
            loading: false,
            selected: null,
            progressByHash: const {},
            cachedHashes: const {},
            coolingDownHosts: const ['other.example.test (120s)'],
            webOnlyAddons: const ['addon.example.test'],
            onSelect: (_) {},
            onDoubleTapPlay: (_) {},
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.textContaining('addon.example.test sent only web links'), findsOneWidget);
    expect(find.textContaining('Rate-limited'), findsNothing);
  });
}
