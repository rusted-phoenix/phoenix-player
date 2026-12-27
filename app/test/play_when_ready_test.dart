// An episode picked before its streams are known starts once they are in, but
// only while the user still waits for it.

import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/details/presentation/show_details_screen.dart' show showDetailProvider;
import 'package:phoenix/features/player/presentation/player_screen.dart' show PlayRequest;
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_show_details.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_show_screen.dart';

const _show = ShowItem(imdbId: 'tt0000001', title: 'Open Series', numSeasons: 1);

class _NoProgress extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

SourceResultsItem _sources(int episode) => SourceResultsItem(
  sources: [
    SourceItem(
      magnet: 'magnet:?xt=urn:btih:${'$episode' * 40}',
      quality: '1080p',
      height: 1080,
      language: 'en',
      seeds: 50,
      peers: 5,
      title: 'Open.Series.S01E0$episode',
    ),
  ],
  coolingDownHosts: const [],
  webOnlyAddons: const [],
);

class _App {
  _App(this.tester);

  final WidgetTester tester;
  final played = <int?>[];
  final _found = <int, Completer<SourceResultsItem>>{};
  late final GoRouter router;

  void found(int episode) => _found[episode]!.complete(_sources(episode));

  Future<void> settle() async {
    for (var i = 0; i < 8; i++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  Future<void> start({required bool tv}) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = tv ? const Size(960, 540) : const Size(1440, 1600);
    addTearDown(tester.view.reset);
    debugTvUiOverride = tv;
    addTearDown(() => debugTvUiOverride = null);
    router = GoRouter(
      routes: [
        GoRoute(
          path: '/',
          builder: (_, _) => tv ? const TvShowScreen(show: _show) : const DesktopShowDetailsScreen(show: _show),
        ),
        GoRoute(path: '/other', builder: (_, _) => const Scaffold(body: Text('another title'))),
        GoRoute(
          path: '/player',
          builder: (_, state) {
            played.add((state.extra! as PlayRequest).episode);
            return const Scaffold(body: Text('video'));
          },
        ),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: [
          continueWatchingProvider.overrideWith(_NoProgress.new),
          cachedTorrentHashesProvider.overrideWith((ref) async => const <String>{}),
          similarShowsProvider.overrideWith((ref, id) async => const []),
          episodeSourcesProvider.overrideWith((ref, q) => (_found[q.episode] = Completer()).future),
          showDetailProvider.overrideWith(
            (ref, id) async => ShowDetail(
              show_: _show,
              synopsis: '',
              genres: const [],
              creators: const [],
              cast: const [],
              episodes: [
                for (var e = 1; e <= 3; e++)
                  EpisodeItem(season: 1, episode: e, title: 'Part $e', overview: '', sources: const []),
              ],
            ),
          ),
        ],
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          actions: tv ? tvAppActions : null,
        ),
      ),
    );
    await settle();
  }

  /// Double-clicks an episode, or activates its card on TV.
  Future<void> play(int episode, {required bool tv}) async {
    if (tv) {
      final label = 'S01E0$episode';
      await tester.tap(
        find.byWidgetPredicate((w) => w is Semantics && (w.properties.label?.startsWith(label) ?? false)),
      );
    } else {
      final row = find.text('Part $episode').first;
      await tester.tap(row);
      await tester.pump(const Duration(milliseconds: 60));
      await tester.tap(row);
    }
    await tester.pump(const Duration(milliseconds: 400));
  }
}

void main() {
  for (final tv in [false, true]) {
    final name = tv ? 'TV' : 'desktop';

    testWidgets('$name: an episode starts once its streams are in', (tester) async {
      final app = _App(tester);
      await app.start(tv: tv);
      await app.play(2, tv: tv);
      expect(app.played, isEmpty);
      app.found(2);
      await app.settle();
      expect(app.played, [2]);
    });

    testWidgets('$name: nor over a window the user opened meanwhile, or behind it', (tester) async {
      final app = _App(tester);
      await app.start(tv: tv);
      await app.play(2, tv: tv);
      final page = tester.element(find.byType(tv ? TvShowScreen : DesktopShowDetailsScreen));
      unawaited(showDialog<void>(context: page, builder: (_) => const AlertDialog(content: Text('search'))));
      await app.settle();
      app.found(2);
      await app.settle();
      expect(app.played, isEmpty);
      expect(find.text('search'), findsOneWidget);
      Navigator.of(page, rootNavigator: true).pop();
      await app.settle();
      expect(app.played, isEmpty, reason: 'back on the page');
    });

    testWidgets('$name: not any more after the user went to another title', (tester) async {
      final app = _App(tester);
      await app.start(tv: tv);
      await app.play(2, tv: tv);
      unawaited(app.router.push('/other'));
      await app.settle();
      app.found(2);
      await app.settle();
      expect(app.played, isEmpty);
      app.router.pop();
      await app.settle();
      expect(app.played, isEmpty, reason: 'back on the page');
    });
  }

  testWidgets('TV: Play in the panel of a held OK starts it too, though the panel is still closing', (tester) async {
    final app = _App(tester);
    await app.start(tv: true);
    await tester.longPress(
      find.byWidgetPredicate((w) => w is Semantics && (w.properties.label?.startsWith('S01E02') ?? false)),
    );
    await app.settle();
    await tester.tap(find.text(AppLocalizationsEn().play).last);
    await tester.pump();
    app.found(2);
    await app.settle();
    expect(app.played, [2]);
  });

  testWidgets('desktop: another episode that is only looked at does not start', (tester) async {
    final app = _App(tester);
    await app.start(tv: false);
    await app.play(2, tv: false);
    await tester.tap(find.text('Part 3').first);
    await tester.pump(const Duration(milliseconds: 400));
    app.found(3);
    await app.settle();
    expect(app.played, isEmpty);
  });
}
