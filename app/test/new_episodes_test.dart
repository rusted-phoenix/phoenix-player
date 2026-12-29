import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/details/presentation/show_details_screen.dart' show showDetailProvider;
import 'package:phoenix/ui/mobile/mobile_details_screens.dart' show MobileShowDetailsScreen;
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/discover.dart' show NewEpisodeItem;
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/details_common.dart' show FilterPill;
import 'package:phoenix/ui/desktop/desktop_show_details.dart'
    show DesktopShowDetailsScreen, formatAirDate, nextEpisodeAirDate, pickInitialEpisode;

const _day = 86400;
const _now = 1800000000;

EpisodeItem _ep(int season, int episode, {int? firstAired}) => EpisodeItem(
      season: season,
      episode: episode,
      title: 'S${season}E$episode',
      overview: '',
      sources: const [],
      firstAired: firstAired ?? _now - 30 * _day,
    );

final _show = StoredMediaItem(imdbId: 'tt0000001', isMovie: false, title: 'Open Series', numSeasons: 1, addedAt: 0);

WatchProgressItem _progressAt(int season, int episode) => WatchProgressItem(
      key: watchProgressKey(imdbId: 'tt0000001', season: season, episode: episode, infoHash: 'a' * 40),
      media: _show,
      season: season,
      episode: episode,
      infoHash: 'a' * 40,
      positionSecs: 600,
      durationSecs: 2400,
      updatedAt: _now,
    );

void main() {
  group('pickInitialEpisode requested', () {
    final eps = [for (var e = 1; e <= 5; e++) _ep(1, e)];

    test('requested episode wins over the resume episode', () {
      final picked = pickInitialEpisode(
        allEpisodes: eps,
        lastProgress: _progressAt(1, 2),
        watchedEpisodes: const {},
        showImdbId: 'tt0000001',
        nowUnixSecs: _now,
        requested: (season: 1, episode: 4),
      );
      expect(picked, (season: 1, episode: 4));
    });

    test('a requested episode already watched gives way to the normal rules', () {
      // Opened from the card at S1E4, watched it to the end, came back.
      final picked = pickInitialEpisode(
        allEpisodes: eps,
        lastProgress: null,
        watchedEpisodes: {episodeWatchedKey('tt0000001', 1, 3), episodeWatchedKey('tt0000001', 1, 4)},
        showImdbId: 'tt0000001',
        nowUnixSecs: _now,
        requested: (season: 1, episode: 4),
      );
      expect(picked, (season: 1, episode: 5));
    });

    test('missing requested episode falls back', () {
      ({int season, int? episode}) pick(({int season, int episode})? requested) => pickInitialEpisode(
            allEpisodes: eps,
            lastProgress: _progressAt(1, 2),
            watchedEpisodes: const {},
            showImdbId: 'tt0000001',
            nowUnixSecs: _now,
            requested: requested,
          );
      expect(pick((season: 9, episode: 1)), pick(null));
      expect(pick(null), (season: 1, episode: 2));
    });
  });

  group('newEpisodeLabel', () {
    final en = AppLocalizationsEn();
    NewEpisodeItem item({int more = 0, bool premiere = false, int season = 2, int episode = 5}) => NewEpisodeItem(
          show_: const ShowItem(imdbId: 'tt0000001', title: 'Open Series', numSeasons: 3),
          season: season,
          episode: episode,
          episodeTitle: 'The Open Road',
          moreCount: more,
          premiere: premiere,
        );

    test('episode code, with how many more follow', () {
      expect(newEpisodeLabel(en, item()), 'S02E05');
      expect(newEpisodeLabel(en, item(more: 2)), 'S02E05 · +2 more');
    });

    test('premiere card says the season is out', () {
      expect(newEpisodeLabel(en, item(premiere: true, season: 3, episode: 1)), 'Season 3 out now');
    });
  });

  group('nextEpisodeAirDate', () {
    test('picks the earliest future regular episode', () {
      final eps = [
        _ep(2, 2, firstAired: _now - 3 * _day),
        _ep(0, 1, firstAired: _now + 1 * _day),
        _ep(2, 4, firstAired: _now + 10 * _day),
        _ep(2, 3, firstAired: _now + 3 * _day),
      ];
      expect(nextEpisodeAirDate(eps, _now), _now + 3 * _day);
    });

    test('an episode airing today is still the next one (not out until tomorrow)', () {
      final eps = [_ep(2, 2, firstAired: _now - _day ~/ 2), _ep(2, 3, firstAired: _now + 6 * _day)];
      expect(nextEpisodeAirDate(eps, _now), _now - _day ~/ 2);
    });

    test('none scheduled', () {
      expect(nextEpisodeAirDate([_ep(1, 1), _ep(1, 2)], _now), isNull);
      expect(nextEpisodeAirDate([_ep(0, 1, firstAired: _now + _day)], _now), isNull);
    });
  });

  group('show page', () {
    const show = ShowItem(imdbId: 'tt0000001', title: 'Open Series', numSeasons: 2);
    final soon = DateTime.now().millisecondsSinceEpoch ~/ 1000 + 3 * _day;

    Future<void> pumpPage(WidgetTester tester, Widget page, Size size, {List<EpisodeItem>? episodes}) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            showDetailProvider.overrideWith(
              (ref, id) async => ShowDetail(
                show_: show,
                synopsis: '',
                genres: const [],
                creators: const [],
                cast: const [],
                episodes: episodes ?? [_ep(1, 1), _ep(1, 2, firstAired: soon)],
              ),
            ),
            episodeSourcesProvider.overrideWith((ref, q) async => emptySourceResults),
            similarShowsProvider.overrideWith((ref, id) async => const []),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: page,
          ),
        ),
      );
      await tester.pumpAndSettle();
    }

    testWidgets('desktop shows the next episode date and hides the show from New episodes', (tester) async {
      await pumpPage(tester, const DesktopShowDetailsScreen(show: show), const Size(1600, 1000));
      expect(find.text('Next episode: ${formatAirDate(soon)}'), findsOneWidget);
      await tester.tap(find.text('Hide new episodes'));
      await tester.pumpAndSettle();
      final container = ProviderScope.containerOf(tester.element(find.byType(DesktopShowDetailsScreen)));
      expect(container.read(newEpisodesHiddenProvider), {'tt0000001'});
      expect(find.text('Show new episodes'), findsOneWidget);
    });

    testWidgets('desktop reaches every season of a series that has many', (tester) async {
      final episodes = [for (var s = 0; s <= 37; s++) _ep(s, 1)];
      for (final width in [980.0, 1600.0]) {
        await pumpPage(tester, const DesktopShowDetailsScreen(show: show), Size(width, 1600), episodes: episodes);
        expect(tester.takeException(), isNull, reason: 'window $width wide');
        final last = tester.getRect(find.widgetWithText(FilterPill, 'Season 37'));
        expect(last.right, lessThanOrEqualTo(width - PhoenixMetrics.pageGutter));
        await tester.tap(find.widgetWithText(FilterPill, 'Season 37'));
        await tester.pumpAndSettle();
        expect(find.text('Play S37E01'), findsOneWidget);
        await tester.pumpWidget(const SizedBox());
      }
    });

    testWidgets('desktop keeps an episode number on one line', (tester) async {
      final page = const DesktopShowDetailsScreen(show: show);
      await pumpPage(tester, page, const Size(1600, 1000), episodes: [_ep(1, 1), _ep(1, 7), _ep(1, 1042)]);
      expect(tester.getSize(find.text('1042')).height, tester.getSize(find.text('07')).height);
      expect(tester.getRect(find.text('1042')).left, tester.getRect(find.text('07')).left);
    });

    testWidgets('phone shows the next episode date and the hide button', (tester) async {
      await pumpPage(tester, const MobileShowDetailsScreen(show: show), const Size(393, 852));
      // The phone hero joins its meta items into one line.
      expect(find.textContaining('Next episode: ${formatAirDate(soon)}'), findsOneWidget);
      await tester.tap(find.byTooltip('Hide new episodes'));
      await tester.pumpAndSettle();
      final container = ProviderScope.containerOf(tester.element(find.byType(MobileShowDetailsScreen)));
      expect(container.read(newEpisodesHiddenProvider), {'tt0000001'});
      expect(find.byTooltip('Show new episodes'), findsOneWidget);
    });
  });

  group('newEpisodesProvider refreshes', () {
    WatchProgressItem at(int season, int episode, int position) => WatchProgressItem(
          key: watchProgressKey(imdbId: 'tt0000001', season: season, episode: episode, infoHash: 'a' * 40),
          media: _show,
          season: season,
          episode: episode,
          infoHash: 'a' * 40,
          positionSecs: position,
          durationSecs: 2400,
          updatedAt: _now,
        );

    (ProviderContainer, List<int>) setUp(List<WatchProgressItem> initial) {
      final container = ProviderContainer(
        overrides: [continueWatchingProvider.overrideWith(() => _SettableProgress(initial))],
      );
      addTearDown(container.dispose);
      final builds = <int>[0];
      container.listen(newEpisodesProvider, (_, next) {
        if (!next.isLoading) builds[0]++;
      }, fireImmediately: true);
      return (container, builds);
    }

    test('on a new Continue Watching episode of a show already there, not on a playback tick', () async {
      final (container, builds) = setUp([at(1, 3, 600)]);
      await container.read(newEpisodesProvider.future);
      final before = builds[0];
      (container.read(continueWatchingProvider.notifier) as _SettableProgress).set([at(1, 3, 660)]);
      await container.read(newEpisodesProvider.future);
      expect(builds[0], before, reason: 'a position tick must not refetch');
      (container.read(continueWatchingProvider.notifier) as _SettableProgress).set([at(1, 3, 660), at(2, 5, 600)]);
      await container.read(newEpisodesProvider.future);
      expect(builds[0], greaterThan(before));
    });

    test('when catalog queries are invalidated (Retry, metadata source change)', () async {
      final (container, builds) = setUp(const []);
      await container.read(newEpisodesProvider.future);
      final before = builds[0];
      container.read(_invalidateCatalog)();
      await container.read(newEpisodesProvider.future);
      expect(builds[0], greaterThan(before));
    });
  });
}

final _invalidateCatalog = Provider<void Function()>((ref) => () => invalidateCatalogQueries(ref));

class _SettableProgress extends ContinueWatchingNotifier {
  _SettableProgress(this._initial);
  final List<WatchProgressItem> _initial;

  @override
  List<WatchProgressItem> build() => _initial;

  void set(List<WatchProgressItem> items) => state = items;
}
