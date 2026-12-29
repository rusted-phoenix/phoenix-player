import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart' show usesTmdbProvider;
import 'package:phoenix/features/browse/application/release.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/discover.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/desktop_home_screen.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_home_screen.dart';

MovieItem _movie(String id, String title) => MovieItem(
  imdbId: id,
  title: title,
  year: 2010,
  synopsis: '',
  genres: const [],
  directors: const [],
  cast: const [],
  sources: const [],
);

/// Home's rows with the network gone or there.
class _Api implements RustLibApi {
  var online = true;
  var day = 1;
  var asked = 0;

  Future<List<T>> _row<T>(T Function(MovieItem) item) async {
    asked++;
    if (!online) throw AnyhowException('the metadata source does not answer');
    return [item(_movie('tt000000$day', 'Pick of day $day'))];
  }

  @override
  Future<List<RecommendedMovie>> crateApiDiscoverRecommendedMovies() =>
      _row((m) => RecommendedMovie(movie: m, reason: '', reasonKind: 'themes', reasonValues: const ['dragons']));

  @override
  Future<List<RecommendedShow>> crateApiDiscoverRecommendedShows() async => const [];

  @override
  Future<List<HiddenGemItem>> crateApiDiscoverHiddenGemMovies() async => const [];

  @override
  Future<List<MovieItem>> crateApiDiscoverNewReleaseMovies() async => const [];

  @override
  Future<List<MovieItem>> crateApiDiscoverTopRatedMovies() async => const [];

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

  void hide(String id) => state = {...state, id};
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
      ..asked = 0;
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
    final feed = _movie('tt0000009', 'Popular');
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          clockProvider.overrideWithValue(() => now),
          releaseNewsProvider.overrideWithValue(null),
          usesTmdbProvider.overrideWithValue(true),
          homeFeedProvider.overrideWith(
            (ref) async => HomeFeed(spotlight: [feed], topTenMovies: [feed], trendingShows: const []),
          ),
          tasteSignatureProvider.overrideWithValue(''),
          hasTasteHistoryProvider.overrideWithValue(true),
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

  Finder pick(int day) => find.text('Pick of day $day', skipOffstage: false);

  final homes = <String, (Widget, Size)>{
    'desktop': (const DesktopHomeScreen(), const Size(1440, 3000)),
    'phone': (const MobileHomeScreen(), const Size(800, 3000)),
    'TV': (const TvHomeScreen(), const Size(1920, 3000)),
  };
  for (final MapEntry(key: name, value: (home, size)) in homes.entries) {
    testWidgets('$name Home keeps its picks when a new day starts without a network', (tester) async {
      final container = await open(tester, home, size);
      expect(pick(1), findsWidgets);

      // The PC wakes up on the next day; its network comes a little later.
      api
        ..online = false
        ..day = 2;
      now = DateTime(2030, 1, 2, 8);
      container.invalidate(todayProvider);
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(api.asked, 2);
      expect(pick(1), findsWidgets);

      api.online = true;
      await tester.pump(const Duration(seconds: 20));
      await tester.pumpAndSettle();
      expect(pick(2), findsWidgets);
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 1));
    });
  }

  for (final MapEntry(key: name, value: (home, size)) in homes.entries) {
    testWidgets('$name Home drops a title hidden while nothing answers', (tester) async {
      final container = await open(tester, home, size);
      expect(pick(1), findsWidgets);

      api.online = false;
      (container.read(recommendationFeedbackProvider.notifier) as _Feedback).hide('tt0000001');
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      expect(pick(1), findsNothing);
      await tester.pump(const Duration(minutes: 2));
      expect(pick(1), findsNothing);
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 1));
    });
  }

  testWidgets('a row that never loads is left out after a while', (tester) async {
    api.online = false;
    await open(tester, const DesktopHomeScreen(), const Size(1440, 3000));
    await tester.pump(const Duration(minutes: 2));
    await tester.pumpAndSettle();
    final asked = api.asked;
    expect(asked, 5);
    expect(find.text(AppLocalizationsEn().homeTopPicks, skipOffstage: false), findsNothing);
    await tester.pump(const Duration(minutes: 5));
    expect(api.asked, asked);
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
  });
}
