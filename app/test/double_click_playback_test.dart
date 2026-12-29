// Double-clicking an episode or torrent source row plays it, but only when
// the two clicks are consecutive, compatible, nearby, on the same target, on
// the same page, and within the system double-click interval. Intervening
// clicks on other rows, buttons, whitespace, cancelled gestures, navigation,
// or changed row identities must invalidate the sequence.

import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/double_click.dart';
import 'package:phoenix/app/stray_clicks.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/details/presentation/show_details_screen.dart'
    show showDetailProvider;
import 'package:phoenix/features/player/presentation/player_screen.dart' show PlayRequest;
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_movie_details.dart';
import 'package:phoenix/ui/desktop/desktop_show_details.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/clicks.dart';

const _show = ShowItem(imdbId: 'tt0000101', title: 'Open Series', numSeasons: 2);

const _movie = MovieItem(
  imdbId: 'tt0000201',
  title: 'Open Movie',
  year: 2024,
  synopsis: 'Test film',
  genres: ['Drama'],
  directors: [],
  cast: [],
  sources: [],
);

class _NoProgress extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

class _MemLibrary extends LibraryNotifier {
  @override
  LibraryState build() => const LibraryState();
}

SourceItem _source(int n, {int seeds = 50}) => SourceItem(
  magnet: 'magnet:?xt=urn:btih:${n.toString().padLeft(40, 'a')}',
  quality: '1080p',
  height: 1080,
  language: 'en',
  seeds: seeds,
  peers: 5,
  title: 'Release.Source.$n.1080p',
);

SourceResultsItem _epSources(int season, int episode) => SourceResultsItem(
  sources: [_source(season * 100 + episode)],
  coolingDownHosts: const [],
  webOnlyAddons: const [],
);

class _ShowHarness {
  _ShowHarness(this.tester);

  final WidgetTester tester;
  final played = <PlayRequest>[];
  late final GoRouter router;

  Future<void> start({int doubleClickMs = 500}) async {
    debugDoubleClickTime = Duration(milliseconds: doubleClickMs);
    addTearDown(() => debugDoubleClickTime = null);
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(1440, 1600);
    addTearDown(tester.view.reset);

    router = GoRouter(
      observers: [StrayClicks.instance.observer()],
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => const DesktopShowDetailsScreen(show: _show),
        ),
        GoRoute(
          path: '/other',
          builder: (_, _) => const Scaffold(body: Text('other')),
        ),
        GoRoute(
          path: '/player',
          builder: (_, state) {
            played.add(state.extra! as PlayRequest);
            return const Scaffold(body: Text('video'));
          },
        ),
      ],
    );
    StrayClicks.instance.watch(router);
    addTearDown(router.dispose);

    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: [
          libraryProvider.overrideWith(_MemLibrary.new),
          continueWatchingProvider.overrideWith(_NoProgress.new),
          cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
          similarShowsProvider.overrideWith((ref, id) async => const []),
          episodeSourcesProvider.overrideWith(
            (ref, q) async => _epSources(q.season, q.episode),
          ),
          showDetailProvider.overrideWith(
            (ref, id) async => ShowDetail(
              show_: _show,
              synopsis: '',
              genres: const [],
              creators: const [],
              cast: const [],
              episodes: [
                for (var s = 1; s <= 2; s++)
                  for (var e = 1; e <= 3; e++)
                    EpisodeItem(
                      season: s,
                      episode: e,
                      title: 'S${s}Part $e',
                      overview: 'Overview S$s E$e',
                      sources: const [],
                    ),
              ],
            ),
          ),
        ],
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
        ),
      ),
    );
    await settle();
  }

  Future<void> settle() async {
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
  }

  Offset epCenter(int season, int episode) =>
      tester.getCenter(find.text('S${season}Part $episode').first);
}

class _MovieSourcesHarness {
  _MovieSourcesHarness(this.tester);

  final WidgetTester tester;
  final played = <PlayRequest>[];
  late final GoRouter router;
  late ProviderContainer container;
  var _sources = <SourceItem>[_source(1, seeds: 90), _source(2, seeds: 60), _source(3, seeds: 30)];

  Future<void> start({int doubleClickMs = 500}) async {
    debugDoubleClickTime = Duration(milliseconds: doubleClickMs);
    addTearDown(() => debugDoubleClickTime = null);
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(1440, 1600);
    addTearDown(tester.view.reset);

    router = GoRouter(
      observers: [StrayClicks.instance.observer()],
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => const DesktopMovieDetailsScreen(movie: _movie),
        ),
        GoRoute(
          path: '/player',
          builder: (_, state) {
            played.add(state.extra! as PlayRequest);
            return const Scaffold(body: Text('video'));
          },
        ),
      ],
    );
    StrayClicks.instance.watch(router);
    addTearDown(router.dispose);

    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: [
          libraryProvider.overrideWith(_MemLibrary.new),
          continueWatchingProvider.overrideWith(_NoProgress.new),
          cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
          similarMoviesProvider.overrideWith((ref, id) async => const []),
          movieCollectionProvider.overrideWith((ref, id) async => null),
          movieSourcesProvider.overrideWith(
            (ref, id) async => SourceResultsItem(
              sources: _sources,
              coolingDownHosts: const [],
              webOnlyAddons: const [],
            ),
          ),
        ],
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
        ),
      ),
    );
    container = ProviderScope.containerOf(tester.element(find.byType(Navigator).first));
    await settle();
  }

  void replaceSources(List<SourceItem> next) {
    _sources = next;
    container.invalidate(movieSourcesProvider(_movie.imdbId));
  }

  Future<void> settle() async {
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
  }

  // Left side of the row title stays put when the right-side "Selected" badge appears.
  Offset sourceCenter(int n) =>
      tester.getTopLeft(find.text('Release.Source.$n.1080p').first) + const Offset(20, 8);
}

Future<void> _pauseMs(WidgetTester tester, int ms) async {
  for (var left = ms; left > 0; left -= 10) {
    await tester.pump(Duration(milliseconds: left < 10 ? left : 10));
  }
}

const _boundaries = [50, 100, 120, 200, 300, 350, 400, 450, 490, 500, 550, 650];

void main() {
  group('episode rows: consecutive clicks requirement', () {
    for (final (order, expectedPlayed) in [
      ([2, 2], [2]),
      ([2, 3], <int>[]),
      ([2, 3, 2], <int>[]),
      ([2, 3, 3], [3]),
      ([2, 1, 2], <int>[]),
      ([2, 3, 2, 2], [2]),
    ]) {
      testWidgets('sequence $order -> played $expectedPlayed', (tester) async {
        final app = _ShowHarness(tester);
        await app.start();
        for (var i = 0; i < order.length; i++) {
          if (i > 0) await _pauseMs(tester, 150); // 60 ms held + 150 ms = 210 ms between presses
          await clickAt(tester, app.epCenter(1, order[i]));
        }
        await app.settle();
        expect([for (final r in app.played) r.episode], expectedPlayed);
      });
    }

    testWidgets('intervening click on Mark Watched pill invalidates double-click', (tester) async {
      final app = _ShowHarness(tester);
      await app.start();
      final ep2 = app.epCenter(1, 2);
      // Find the eye icon on the same y-band as ep2.
      final eye = find
          .byIcon(Icons.visibility_outlined)
          .evaluate()
          .map((e) => tester.getCenter(find.byWidget(e.widget)))
          .firstWhere((p) => (p.dy - ep2.dy).abs() < 20);
      await clickAt(tester, ep2);
      await _pauseMs(tester, 100);
      await clickAt(tester, eye);
      await _pauseMs(tester, 100);
      await clickAt(tester, ep2);
      await app.settle();
      expect(app.played, isEmpty);
    });

    testWidgets('intervening right-click invalidates double-click', (tester) async {
      final app = _ShowHarness(tester);
      await app.start();
      final ep2 = app.epCenter(1, 2);
      await clickAt(tester, ep2);
      await _pauseMs(tester, 100);
      await clickAt(tester, ep2, buttons: kSecondaryButton);
      await _pauseMs(tester, 100);
      await clickAt(tester, ep2);
      await app.settle();
      expect(app.played, isEmpty);
    });

    testWidgets('intervening cancelled pointer gesture invalidates double-click', (tester) async {
      final app = _ShowHarness(tester);
      await app.start();
      final ep2 = app.epCenter(1, 2);
      await clickAt(tester, ep2);
      await _pauseMs(tester, 100);
      final g = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await g.down(ep2);
      await tester.pump(const Duration(milliseconds: 20));
      await g.cancel();
      await tester.pump();
      await g.removePointer();
      await _pauseMs(tester, 100);
      await clickAt(tester, ep2);
      await app.settle();
      expect(app.played, isEmpty);
    });

    testWidgets('large horizontal movement on the same row does not double-click', (tester) async {
      final app = _ShowHarness(tester);
      await app.start();
      final ep2 = app.epCenter(1, 2);
      await clickAt(tester, ep2 - const Offset(80, 0));
      await _pauseMs(tester, 140);
      await clickAt(tester, ep2 + const Offset(80, 0));
      await app.settle();
      expect(app.played, isEmpty);
    });

    testWidgets('small mouse tremble still counts as intentional double-click', (tester) async {
      final app = _ShowHarness(tester);
      await app.start();
      final ep2 = app.epCenter(1, 2);
      await clickAt(tester, ep2);
      await _pauseMs(tester, 140);
      await clickAt(tester, ep2 + const Offset(6, -4));
      await app.settle();
      expect([for (final r in app.played) r.episode], [2]);
    });

    testWidgets('different pointer kinds (mouse then touch) do not double-click', (tester) async {
      final app = _ShowHarness(tester);
      await app.start();
      final ep2 = app.epCenter(1, 2);
      await clickAt(tester, ep2);
      await _pauseMs(tester, 140);
      await clickAt(tester, ep2, kind: PointerDeviceKind.touch);
      await app.settle();
      expect(app.played, isEmpty);
    });

    testWidgets('route push and pop between clicks invalidates double-click', (tester) async {
      final app = _ShowHarness(tester);
      await app.start();
      final ep2 = app.epCenter(1, 2);
      await clickAt(tester, ep2);
      unawaited(app.router.push('/other'));
      await tester.pump();
      app.router.pop();
      await tester.pump();
      await _pauseMs(tester, 100);
      await clickAt(tester, ep2);
      await app.settle();
      expect(app.played, isEmpty);
    });

    testWidgets('switching season between clicks does not double-click new season row', (
      tester,
    ) async {
      final app = _ShowHarness(tester);
      await app.start();
      final s1e1 = app.epCenter(1, 1);
      await clickAt(tester, s1e1);
      await _pauseMs(tester, 100);
      await clickAt(tester, tester.getCenter(find.text('Season 2')));
      await _pauseMs(tester, 100);
      // Now S02E01 sits at the exact coordinates where S01E01 was.
      await clickAt(tester, app.epCenter(2, 1));
      await app.settle();
      expect(app.played, isEmpty);
    });
  });

  group('episode rows: timing boundaries and system intervals', () {
    for (final gap in _boundaries) {
      testWidgets('500 ms interval: gap $gap ms ${gap <= 500 ? 'plays' : 'selects only'}', (
        tester,
      ) async {
        final app = _ShowHarness(tester);
        await app.start();
        final ep2 = app.epCenter(1, 2);
        final held = gap <= 60 ? const Duration(milliseconds: 20) : kHeld;
        await clickAt(tester, ep2, held: held);
        await _pauseMs(tester, gap - held.inMilliseconds);
        await clickAt(tester, ep2, held: held);
        await app.settle();
        expect([for (final r in app.played) r.episode], gap <= 500 ? [2] : isEmpty);
      });
    }

    testWidgets('200 ms system interval: 180 ms plays, 250 ms selects only', (tester) async {
      final app = _ShowHarness(tester);
      await app.start(doubleClickMs: 200);
      final ep2 = app.epCenter(1, 2);
      await clickAt(tester, ep2);
      await _pauseMs(tester, 190); // 60 + 190 = 250 ms > 200 ms
      await clickAt(tester, ep2);
      await app.settle();
      expect(app.played, isEmpty);

      await _pauseMs(tester, 400);
      await clickAt(tester, ep2);
      await _pauseMs(tester, 120); // 60 + 120 = 180 ms <= 200 ms
      await clickAt(tester, ep2);
      await app.settle();
      expect([for (final r in app.played) r.episode], [2]);
    });

    testWidgets('900 ms system interval: 800 ms plays, 950 ms selects only', (tester) async {
      final app = _ShowHarness(tester);
      await app.start(doubleClickMs: 900);
      final ep2 = app.epCenter(1, 2);
      await clickAt(tester, ep2);
      await _pauseMs(tester, 890); // 950 ms > 900 ms
      await clickAt(tester, ep2);
      await app.settle();
      expect(app.played, isEmpty);

      await _pauseMs(tester, 1000);
      await clickAt(tester, ep2);
      await _pauseMs(tester, 740); // 800 ms <= 900 ms
      await clickAt(tester, ep2);
      await app.settle();
      expect([for (final r in app.played) r.episode], [2]);
    });
  });

  group('torrent source rows: consecutive clicks and identity changes', () {
    for (final (order, expectedSource) in [
      ([1, 1], 1),
      ([1, 2], null),
      ([1, 2, 1], null),
      ([1, 2, 2], 2),
      ([2, 1, 2], null),
    ]) {
      testWidgets('source sequence $order -> plays $expectedSource', (tester) async {
        final app = _MovieSourcesHarness(tester);
        await app.start();
        for (var i = 0; i < order.length; i++) {
          if (i > 0) await _pauseMs(tester, 150);
          await clickAt(tester, app.sourceCenter(order[i]));
        }
        await app.settle();
        if (expectedSource == null) {
          expect(app.played, isEmpty);
        } else {
          expect(app.played, hasLength(1));
          expect(app.played.single.source.title, 'Release.Source.$expectedSource.1080p');
        }
      });
    }

    testWidgets('intervening Copy magnet click invalidates source double-click', (tester) async {
      final app = _MovieSourcesHarness(tester);
      await app.start();
      final row1 = app.sourceCenter(1);
      final copyBtn = find
          .byIcon(Icons.link_rounded)
          .evaluate()
          .map((e) => tester.getCenter(find.byWidget(e.widget)))
          .firstWhere((p) => (p.dy - row1.dy).abs() < 20);
      await clickAt(tester, row1);
      await _pauseMs(tester, 100);
      await clickAt(tester, copyBtn);
      await _pauseMs(tester, 100);
      await clickAt(tester, row1);
      await app.settle();
      expect(app.played, isEmpty);
    });

    testWidgets('source list reorder between clicks does not play replacement source', (
      tester,
    ) async {
      final app = _MovieSourcesHarness(tester);
      await app.start();
      final slot0 = app.sourceCenter(1);
      await clickAt(tester, slot0);
      // A newly discovered higher-seeded source arrives at slot 0 before the second click.
      app.replaceSources([_source(99, seeds: 500), _source(1, seeds: 90), _source(2, seeds: 60)]);
      await _pauseMs(tester, 140);
      await clickAt(tester, slot0);
      await app.settle();
      expect(app.played, isEmpty);
    });
  });
}
