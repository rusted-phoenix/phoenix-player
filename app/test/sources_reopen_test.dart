import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/app/provider_cache.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';

const _source = SourceItem(
  quality: '1080p',
  height: 1080,
  provider: 'Addon',
  magnet: 'magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567',
  seeds: 5,
  peers: 5,
);

/// An addon that answers with what [answers] says next.
class _Api implements RustLibApi {
  final answers = <Object>[];
  var asked = 0;

  Future<SourceResultsItem> _next() async {
    asked++;
    final answer = answers.removeAt(0);
    if (answer is SourceResultsItem) return answer;
    throw answer;
  }

  @override
  Future<SourceResultsItem> crateApiCatalogFetchMovieSources({required String imdbId}) => _next();

  @override
  Future<SourceResultsItem> crateApiCatalogFetchEpisodeSources({
    required String imdbId,
    required int season,
    required int episode,
  }) => _next();

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

void main() {
  final api = _Api();
  setUpAll(() => RustLib.initMock(api: api));

  const found = SourceResultsItem(sources: [_source], coolingDownHosts: [], webOnlyAddons: []);
  final lookups = {
    'movie': movieSourcesProvider('tt0000001'),
    'episode': episodeSourcesProvider((imdbId: 'tt0000002', season: 1, episode: 1)),
  };
  for (final MapEntry(key: name, value: provider) in lookups.entries) {
    test('a $name page opened again looks for sources again when there were none', () async {
      final container = ProviderContainer();
      addTearDown(container.dispose);
      Future<int> open() async {
        final page = container.listen(provider, (_, _) {});
        final sources = await container.read(provider.future);
        page.close();
        await Future<void>.delayed(const Duration(milliseconds: 20));
        return sources.sources.length;
      }

      api
        ..asked = 0
        ..answers.addAll([AnyhowException('connection failed'), emptySourceResults, found]);
      expect(await open(), 0);
      expect(await open(), 0);
      expect(await open(), 1);
      // What was found is there at once when going back.
      expect(await open(), 1);
      expect(api.asked, 3);
    });

    testWidgets('the sources of a $name are kept briefly after its page closes, then released', (tester) async {
      final container = ProviderContainer();
      addTearDown(container.dispose);
      api.answers.add(found);
      final page = container.listen(provider, (_, _) {});
      await tester.pump();
      page.close();
      await tester.pump(perTitleCacheDuration - const Duration(seconds: 10));
      expect(container.read(provider.exists), isTrue, reason: 'still cached for going back');
      await tester.pump(const Duration(seconds: 20));
      expect(container.read(provider.exists), isFalse, reason: 'released after the cache time');
    });
  }
}
