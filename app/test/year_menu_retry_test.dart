import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';

class _Api implements RustLibApi {
  var online = false;
  var yearsAsked = 0;

  @override
  Future<MoviePage> crateApiCatalogListMovies({
    required int page,
    required SortBy sort,
    String? keywords,
    String? genre,
    String? year,
    String? studio,
    String? theme,
  }) async {
    if (!online) throw AnyhowException('connection failed');
    return const MoviePage(items: []);
  }

  @override
  Future<List<String>> crateApiCatalogListYears({required bool movies}) async {
    yearsAsked++;
    if (!online) throw AnyhowException('connection failed');
    return const ['2030', '2029'];
  }

  @override
  Future<void> crateApiCatalogPrefetchThemes({required List<String> imdbIds, required bool movies}) async {}

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

void main() {
  final api = _Api();
  setUpAll(() => RustLib.initMock(api: api));

  testWidgets('Retry on Movies also brings back the year menu after a long time without a network', (tester) async {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    final page = browseProvider(searchQuery(BrowseKind.movies, ''));
    final years = yearsProvider(BrowseKind.movies);
    container
      ..listen(page, (_, _) {})
      ..listen(years, (_, _) {});
    await tester.pump(const Duration(minutes: 2));
    expect(container.read(page).hasError, isTrue);
    expect(container.read(years).hasError, isTrue);

    api.online = true;
    container.invalidate(page); // The Retry button.
    await tester.pump(const Duration(milliseconds: 10));
    await tester.pump(const Duration(milliseconds: 10));
    expect(container.read(page).hasValue, isTrue);
    expect(container.read(years).value, ['2030', '2029']);

    // What is there isn't asked for again.
    final asked = api.yearsAsked;
    container.invalidate(page);
    await tester.pump(const Duration(milliseconds: 10));
    expect(api.yearsAsked, asked);
  });
}
