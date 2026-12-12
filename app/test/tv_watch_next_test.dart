import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/tv_watch_next.dart';
import 'package:phoenix/features/player/presentation/player_screen.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/tv/tv_watch_next.dart';

StoredMediaItem _media(String id, {bool movie = true, String? fanart, String? poster}) => StoredMediaItem(
  imdbId: id,
  isMovie: movie,
  title: 'Title $id',
  numSeasons: movie ? 0 : 2,
  poster: poster,
  fanart: fanart,
  addedAt: 0,
);

WatchProgressItem _progress(
  String id, {
  String hash = 'a111',
  int? season,
  int? episode,
  int position = 600,
  int updatedAt = 1000,
  String? fanart = 'https://img.example.test/wide.jpg',
  String? poster = 'https://img.example.test/poster.jpg',
}) => WatchProgressItem(
  key: '$id#$hash',
  media: _media(id, movie: season == null, fanart: fanart, poster: poster),
  season: season,
  episode: episode,
  infoHash: hash,
  magnet: 'magnet:?xt=urn:btih:$hash',
  sourceLabel: '1080p',
  positionSecs: position,
  durationSecs: 6000,
  updatedAt: updatedAt,
);

class _Cards extends ContinueWatchingNotifier {
  _Cards(this._initial);

  final List<WatchProgressItem> _initial;

  @override
  List<WatchProgressItem> build() => _initial;

  void set(List<WatchProgressItem> items) => state = items;
}

void main() {
  group('watchNextEntries', () {
    test('one tile per movie or episode, newest torrent first, in milliseconds', () {
      final entries = watchNextEntries([
        _progress('tt1', hash: 'b222', position: 900, updatedAt: 2000),
        _progress('tt1', position: 100), // same movie, older torrent
        _progress('tt2', season: 1, episode: 3),
      ]);
      expect(entries, hasLength(2));
      expect(entries[0], {
        'key': 'tt1',
        'title': 'Title tt1',
        'isMovie': true,
        'season': null,
        'episode': null,
        'image': 'https://img.example.test/wide.jpg',
        'wide': true,
        'positionMs': 900000,
        'durationMs': 6000000,
        'updatedAtMs': 2000000,
      });
      expect(entries[1]['key'], 'tt2:S01E03');
      expect(entries[1]['isMovie'], false);
      expect(entries[1]['season'], 1);
      expect(entries[1]['episode'], 3);
    });

    test('poster when there is no backdrop, nothing when neither', () {
      final entries = watchNextEntries([_progress('tt1', fanart: ''), _progress('tt2', fanart: null, poster: null)]);
      expect(entries[0]['image'], 'https://img.example.test/poster.jpg');
      expect(entries[0]['wide'], false);
      expect(entries[1]['image'], isNull);
    });

    test('keeps the row short', () {
      final many = [for (var i = 0; i < 25; i++) _progress('tt$i')];
      expect(watchNextEntries(many), hasLength(kWatchNextLimit));
      expect(watchNextEntries(many, limit: 3).map((e) => e['key']), ['tt0', 'tt1', 'tt2']);
    });

    test('a tile finds its card again, or nothing once it is gone', () {
      final items = [_progress('tt1'), _progress('tt2', season: 2, episode: 1)];
      expect(watchNextCard(items, 'tt2:S02E01')?.media.imdbId, 'tt2');
      expect(watchNextCard(items, 'tt9'), isNull);
    });
  });

  group('TvWatchNextHost', () {
    const channel = MethodChannel('test/watchnext');
    late List<MethodCall> calls;
    String? pendingOpen;

    setUp(() {
      calls = [];
      pendingOpen = null;
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async {
        calls.add(call);
        if (call.method == 'consumePendingOpen') {
          final key = pendingOpen;
          pendingOpen = null;
          return key;
        }
        return null;
      });
    });

    tearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(channel, null);
    });

    Future<(_Cards, GoRouter)> pumpHost(WidgetTester tester, List<WatchProgressItem> items) async {
      final cards = _Cards(items);
      final router = GoRouter(
        routes: [
          GoRoute(path: '/', builder: (_, _) => const Text('home')),
          GoRoute(
            path: '/player',
            builder: (_, state) {
              final req = state.extra! as PlayRequest;
              return Text('playing ${req.title} from ${req.resumePositionSecs}');
            },
          ),
        ],
      );
      addTearDown(router.dispose);
      await tester.pumpWidget(
        ProviderScope(
          overrides: [continueWatchingProvider.overrideWith(() => cards)],
          child: MaterialApp.router(
            routerConfig: router,
            builder: (_, child) => TvWatchNextHost(router: router, channel: channel, child: child!),
          ),
        ),
      );
      await tester.pump();
      return (cards, router);
    }

    List<MethodCall> syncs() => calls.where((c) => c.method == 'sync').toList();

    testWidgets('sends the row at start and after a change, only when it changed', (tester) async {
      final (cards, _) = await pumpHost(tester, [_progress('tt1')]);
      await tester.pump(const Duration(milliseconds: 10)); // the first write waits one timer tick
      expect(syncs(), hasLength(1));
      expect((syncs().single.arguments as List).single, containsPair('key', 'tt1'));

      // Same tiles again: nothing to send.
      cards.set([_progress('tt1')]);
      await tester.pump(const Duration(seconds: 3));
      expect(syncs(), hasLength(1));

      // Progress saved twice while playing: one write, after the pause.
      cards.set([_progress('tt1', position: 700)]);
      await tester.pump(const Duration(seconds: 1));
      cards.set([_progress('tt1', position: 710)]);
      await tester.pump(const Duration(seconds: 1));
      expect(syncs(), hasLength(1));
      await tester.pump(const Duration(seconds: 2));
      expect(syncs(), hasLength(2));
      expect((syncs().last.arguments as List).single, containsPair('positionMs', 710000));

      // The last card removed: the row is emptied.
      cards.set(const []);
      await tester.pump(const Duration(seconds: 3));
      expect(syncs().last.arguments, isEmpty);
    });

    testWidgets('a title picked on the TV home screen before start resumes it', (tester) async {
      pendingOpen = 'tt2:S01E03';
      await pumpHost(tester, [_progress('tt1'), _progress('tt2', season: 1, episode: 3, position: 1234)]);
      await tester.pumpAndSettle();
      expect(find.text('playing Title tt2 · S01E03 from 1234'), findsOneWidget);
    });

    testWidgets('a title picked while the app runs resumes it; a gone one does nothing', (tester) async {
      await pumpHost(tester, [_progress('tt1', position: 42)]);
      Future<void> open(String key) async {
        await TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.handlePlatformMessage(
          channel.name,
          channel.codec.encodeMethodCall(MethodCall('open', key)),
          (_) {},
        );
        await tester.pumpAndSettle();
      }

      await open('tt9');
      expect(find.text('home'), findsOneWidget);
      await open('tt1');
      expect(find.text('playing Title tt1 from 42'), findsOneWidget);
    });
  });
}
