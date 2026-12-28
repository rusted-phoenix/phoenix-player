import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart' show usesTmdbProvider;
import 'package:phoenix/features/browse/application/release.dart';
import 'package:phoenix/features/browse/presentation/metadata_source_down.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/discover.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/desktop_home_screen.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_home_screen.dart';

/// Home's lists, one title each that names the day it was asked on.
class _Api implements RustLibApi {
  var online = true;
  var day = 1;
  var feeds = 0;

  Future<MovieItem> _movie(String list, int id) async {
    if (!online) throw AnyhowException('the metadata source does not answer');
    return MovieItem(
      imdbId: 'tt00000$id$day',
      title: '$list of day $day',
      year: 2010,
      synopsis: '',
      genres: const [],
      directors: const [],
      cast: const [],
      sources: const [],
    );
  }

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
    feeds++;
    return MoviePage(items: [await _movie('Popular', 1)]);
  }

  @override
  Future<ShowPage> crateApiCatalogListShows({
    required int page,
    required SortBy sort,
    String? keywords,
    String? genre,
    String? year,
    String? studio,
    String? theme,
    int? maxScanPages,
  }) async => const ShowPage(items: []);

  @override
  Future<void> crateApiCatalogPrefetchThemes({required List<String> imdbIds, required bool movies}) async {}

  @override
  Future<List<MovieItem>> crateApiDiscoverNewReleaseMovies() async => [await _movie('Release', 2)];

  @override
  Future<List<MovieItem>> crateApiDiscoverTopRatedMovies() async => [await _movie('Classic', 3)];

  @override
  Future<List<RecommendedMovie>> crateApiDiscoverRecommendedMovies() async => const [];

  @override
  Future<List<RecommendedShow>> crateApiDiscoverRecommendedShows() async => const [];

  @override
  Future<List<HiddenGemItem>> crateApiDiscoverHiddenGemMovies() async => const [];

  @override
  Future<NewEpisodes> crateApiDiscoverNewEpisodes() async => const NewEpisodes(items: [], complete: true);

  @override
  List<String> crateApiDiscoverNewEpisodesHidden() => const [];

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

class _NoWatching extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

class _Library extends LibraryNotifier {
  @override
  LibraryState build() => const LibraryState();
}

class _Feedback extends RecommendationFeedback {
  @override
  Set<String> build() => const {};
}

class _Learned extends LibraryLearnedNotifier {
  @override
  int build() => 0;
}

class _Progress extends LibraryProgressNotifier {
  @override
  LibraryProgress? build() => null;
}

void main() {
  final api = _Api();
  var now = DateTime(2030, 1, 1, 12);
  setUpAll(() => RustLib.initMock(api: api));
  setUp(() {
    api
      ..online = true
      ..day = 1
      ..feeds = 0;
    now = DateTime(2030, 1, 1, 12);
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel('plugins.flutter.io/path_provider'),
      (_) async => '.',
    );
  });

  Future<ProviderContainer> open(WidgetTester tester, Widget home, Size size) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          clockProvider.overrideWithValue(() => now),
          releaseNewsProvider.overrideWithValue(null),
          usesTmdbProvider.overrideWithValue(true),
          tasteSignatureProvider.overrideWithValue(''),
          hasTasteHistoryProvider.overrideWithValue(false),
          libraryProvider.overrideWith(_Library.new),
          continueWatchingProvider.overrideWith(_NoWatching.new),
          recommendationFeedbackProvider.overrideWith(_Feedback.new),
          libraryLearnedProvider.overrideWith(_Learned.new),
          libraryProgressProvider.overrideWith(_Progress.new),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: Scaffold(body: home),
        ),
      ),
    );
    await tester.pumpAndSettle();
    return ProviderScope.containerOf(tester.element(find.byType(Scaffold).first));
  }

  Finder title(String list, int day) => find.text('$list of day $day', skipOffstage: false);

  final homes = <String, (Widget, Size)>{
    'desktop': (const DesktopHomeScreen(), const Size(1440, 3000)),
    'phone': (const MobileHomeScreen(), const Size(800, 3000)),
    'TV': (const TvHomeScreen(), const Size(1920, 3000)),
  };
  for (final MapEntry(key: name, value: (home, size)) in homes.entries) {
    testWidgets('$name Home left open shows the lists of the new day', (tester) async {
      final container = await open(tester, home, size);
      for (final list in ['Popular', 'Release', 'Classic']) {
        expect(title(list, 1), findsWidgets, reason: list);
      }
      final feeds = api.feeds;

      api.day = 2;
      now = DateTime(2030, 1, 2, 0, 0, 1);
      container.invalidate(todayProvider);
      // Nothing of the page goes away meanwhile.
      await tester.pump();
      expect(find.byType(CircularProgressIndicator), findsNothing);
      await tester.pumpAndSettle();
      for (final list in ['Popular', 'Release', 'Classic']) {
        expect(title(list, 2), findsWidgets, reason: list);
        expect(title(list, 1), findsNothing, reason: list);
      }

      // Coming back to the app on the same day asks for nothing.
      final asked = api.feeds;
      expect(asked, greaterThan(feeds));
      now = DateTime(2030, 1, 2, 9);
      container.invalidate(todayProvider);
      await tester.pumpAndSettle();
      expect(api.feeds, asked);
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 1));
    });

    testWidgets('$name Home stays as it is when a new day starts without a network', (tester) async {
      final container = await open(tester, home, size);

      api
        ..online = false
        ..day = 2;
      now = DateTime(2030, 1, 2, 8);
      container.invalidate(todayProvider);
      for (var second = 0; second < 5; second++) {
        await tester.pump(const Duration(seconds: 1));
        expect(find.byType(MetadataSourceDownView), findsNothing);
        expect(find.byType(CircularProgressIndicator), findsNothing);
        for (final list in ['Popular', 'Release', 'Classic']) {
          expect(title(list, 1), findsWidgets, reason: list);
        }
      }

      api.online = true;
      await tester.pump(const Duration(seconds: 20));
      await tester.pumpAndSettle();
      for (final list in ['Popular', 'Release', 'Classic']) {
        expect(title(list, 2), findsWidgets, reason: list);
      }
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 1));
    });
  }

  testWidgets('a phone that slept past midnight has the new day once the app is back', (tester) async {
    final container = await open(tester, const MobileHomeScreen(), const Size(800, 3000));
    container.listen(todayOnResumeProvider, (_, _) {});
    final day = container.read(discoveryDayProvider);
    now = DateTime.utc(2030, 1, 2, 23).toLocal();
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await tester.pumpAndSettle();
    expect(container.read(discoveryDayProvider).isAfter(day), isTrue);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
  });
}
