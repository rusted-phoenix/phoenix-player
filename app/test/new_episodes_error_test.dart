import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/discover.dart' show NewEpisodeItem;
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';

/// The New episodes row fails to load (the catalog is down).
class _FailingApi implements RustLibApi {
  final logged = <(String, String)>[];

  @override
  void crateApiDiagnosticsLogError({required String area, required String kind}) => logged.add((area, kind));

  @override
  List<String> crateApiDiscoverNewEpisodesHidden() => const [];

  @override
  Future<List<NewEpisodeItem>> crateApiDiscoverNewEpisodes() async =>
      throw AnyhowException('catalog request failed: connection refused');

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

class _NoProgress extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

void main() {
  final api = _FailingApi();
  setUpAll(() => RustLib.initMock(api: api));

  test('a failed New episodes load hides the row and is logged', () async {
    final container = ProviderContainer(overrides: [continueWatchingProvider.overrideWith(_NoProgress.new)]);
    addTearDown(container.dispose);

    container.listen(newEpisodesProvider, (_, _) {});
    await Future<void>.delayed(Duration.zero);

    expect(container.read(newEpisodesProvider).value, isNull);
    expect(api.logged.map((e) => e.$1), contains('home'));
  });
}
