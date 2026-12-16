import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/details_common.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

class _WebOnlyAddonApi implements RustLibApi {
  @override
  Future<SourceResultsItem> crateApiCatalogFetchMovieSources({required String imdbId}) async {
    if (imdbId == 'tt1000003') throw Exception('failed');
    return SourceResultsItem(
      sources: const [],
      coolingDownHosts: imdbId == 'tt1000002' ? const ['addon.example.test'] : const [],
      webOnlyAddons: imdbId == 'tt1000001' ? const ['addon.example.test'] : const [],
    );
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

void main() {
  final api = _WebOnlyAddonApi();
  setUpAll(() => RustLib.initMock(api: api));

  test('web-only, rate-limited and failed lookups never share hints', () async {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    final first = movieSourcesProvider('tt1000001');
    final limited = movieSourcesProvider('tt1000002');
    final failed = movieSourcesProvider('tt1000003');
    for (final provider in [first, limited, failed]) {
      final sub = container.listen(provider, (_, _) {});
      addTearDown(sub.close);
      await container.read(provider.future);
    }
    expect(container.read(limited).requireValue.webOnlyAddons, isEmpty);
    expect(container.read(limited).requireValue.coolingDownHosts, ['addon.example.test']);
    expect(container.read(failed).requireValue, emptySourceResults);
    expect(container.read(first).requireValue.webOnlyAddons, ['addon.example.test']);
    expect(container.read(first).requireValue.coolingDownHosts, isEmpty);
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
    expect(find.textContaining('Rate-limited'), findsOneWidget);
  });
}
