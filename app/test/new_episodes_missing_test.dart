import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/discover.dart' show NewEpisodeItem, NewEpisodes;
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';

NewEpisodeItem _card(String id) => NewEpisodeItem(
  show_: ShowItem(imdbId: id, title: 'Show $id', numSeasons: 1, synopsis: ''),
  season: 1,
  episode: 2,
  episodeTitle: 'Two',
  moreCount: 0,
  premiere: false,
);

/// Two followed series; the second gets no answer for a while.
class _Api implements RustLibApi {
  var answering = false;
  var asked = 0;

  @override
  List<String> crateApiDiscoverNewEpisodesHidden() => const [];

  @override
  Future<NewEpisodes> crateApiDiscoverNewEpisodes() async {
    asked++;
    return NewEpisodes(items: [_card('tt0000001'), if (answering) _card('tt0000002')], complete: answering);
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

class _Progress extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];

  void start(String id) => state = [
    WatchProgressItem(
      key: watchProgressKey(imdbId: id, season: 1, episode: 1, infoHash: 'a' * 40),
      media: StoredMediaItem(imdbId: id, isMovie: false, title: id, numSeasons: 1, addedAt: 0),
      season: 1,
      episode: 1,
      infoHash: 'a' * 40,
      positionSecs: 60,
      durationSecs: 600,
      updatedAt: 0,
    ),
  ];
}

void main() {
  final api = _Api();
  setUpAll(() => RustLib.initMock(api: api));
  setUp(() {
    api
      ..answering = false
      ..asked = 0;
  });

  Future<(ProviderContainer, List<String> Function())> open(WidgetTester tester) async {
    final container = ProviderContainer(overrides: [continueWatchingProvider.overrideWith(_Progress.new)]);
    container.listen(newEpisodesProvider, (_, _) {});
    await tester.pump();
    return (container, () => [for (final c in container.read(newEpisodesProvider).value!) c.show_.imdbId]);
  }

  testWidgets('a series nobody answered for joins New episodes once somebody does', (tester) async {
    final (container, shown) = await open(tester);
    expect(shown(), ['tt0000001']);
    await tester.pump(const Duration(seconds: 3));
    expect(api.asked, 2);
    expect(shown(), ['tt0000001']);

    api.answering = true;
    await tester.pump(const Duration(seconds: 10));
    expect(shown(), ['tt0000001', 'tt0000002']);
    final asked = api.asked;
    await tester.pump(const Duration(hours: 1));
    expect(api.asked, asked);
    container.dispose();
  });

  testWidgets('New episodes gives up on a series after a minute, until the library changes', (tester) async {
    final (container, shown) = await open(tester);
    await tester.pump(const Duration(hours: 1));
    expect(api.asked, 5);
    expect(shown(), ['tt0000001']);

    (container.read(continueWatchingProvider.notifier) as _Progress).start('tt0000001');
    await tester.pump();
    await tester.pump(const Duration(hours: 1));
    expect(api.asked, 10);
    container.dispose();
  });
}
