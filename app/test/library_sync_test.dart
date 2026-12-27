// The library while a Trakt sync changes it: a sync writes what Trakt has into the store first and
// tells the screen when it is through, seconds or (the first time) minutes later.

import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/accounts/application/accounts_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/accounts.dart' as accounts_api;
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';

StoredMediaItem _media(String id, {bool isMovie = true}) =>
    StoredMediaItem(imdbId: id, isMovie: isMovie, title: 'Open Film $id', numSeasons: isMovie ? 0 : 1, addedAt: 100);

/// The store as it is on disk; it changes when the app says so, and when a sync does.
class _Store implements RustLibApi {
  final favorites = <String, StoredMediaItem>{}, watched = <String, StoredMediaItem>{};
  final episodes = <String>{};
  Completer<accounts_api.TraktSyncReportItem>? sync;

  void _set(Map<String, StoredMediaItem> list, StoredMediaItem item, bool on) =>
      on ? list.putIfAbsent(item.imdbId, () => item) : list.remove(item.imdbId);

  @override
  List<StoredMediaItem> crateApiStoreListFavorites() => [...favorites.values];
  @override
  List<StoredMediaItem> crateApiStoreListWatched() => [...watched.values];
  @override
  List<String> crateApiStoreListWatchedEpisodes({String? showImdbId}) => [...episodes];
  @override
  void crateApiStoreSetFavorite({required StoredMediaItem item, required bool favorite}) =>
      _set(favorites, item, favorite);
  @override
  void crateApiStoreSetWatched({required StoredMediaItem item, required bool watched}) =>
      _set(this.watched, item, watched);
  @override
  void crateApiStoreSetSeasonWatched({
    required String showImdbId,
    required int season,
    required List<int> episodes,
    required bool watched,
  }) {
    final keys = [for (final e in episodes) episodeWatchedKey(showImdbId, season, e)];
    watched ? this.episodes.addAll(keys) : this.episodes.removeAll(keys);
  }

  @override
  Future<bool> crateApiStoreFillWatchedShowEpisodes({required String showImdbId}) async => false;
  @override
  Future<bool> crateApiStoreSyncShowWatched({required String showImdbId}) async => false;
  @override
  Future<accounts_api.TraktSyncReportItem> crateApiAccountsTraktSyncNow() => (sync = Completer()).future;
  @override
  Future<accounts_api.TraktStatusItem> crateApiAccountsTraktStatus() async => const accounts_api.TraktStatusItem(
    configured: true,
    customKeys: true,
    hasBuildKeys: false,
    connected: true,
  );

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked ${invocation.memberName}');
}

void main() {
  final store = _Store();
  setUpAll(() => RustLib.initMock(api: store));
  setUp(() {
    store
      ..favorites.clear()
      ..watched.clear()
      ..episodes.clear();
  });

  ProviderContainer open() {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    container.read(libraryProvider);
    return container;
  }

  test('an empty heart adds the title, also when a sync has just brought it', () {
    final app = open();
    store.favorites['tt1'] = _media('tt1');
    app.read(libraryProvider.notifier).toggleFavorite(LibraryEntry.fromStored(_media('tt1')));
    expect(app.read(libraryProvider).isFavorite('tt1'), isTrue);
    expect(store.favorites.keys, ['tt1']);
  });

  test('a full heart removes the title, also when a sync has just taken it away', () {
    store.favorites['tt1'] = _media('tt1');
    final app = open();
    store.favorites.clear();
    app.read(libraryProvider.notifier).toggleFavorite(LibraryEntry.fromStored(_media('tt1')));
    expect(app.read(libraryProvider).isFavorite('tt1'), isFalse);
    expect(store.favorites, isEmpty);
  });

  test('the same for Watched, of a film, a series and an episode', () {
    final app = open();
    final library = app.read(libraryProvider.notifier);
    store
      ..watched['tt1'] = _media('tt1')
      ..watched['tt2'] = _media('tt2', isMovie: false)
      ..episodes.add(episodeWatchedKey('tt3', 1, 2));
    library
      ..toggleWatched(LibraryEntry.fromStored(_media('tt1')))
      ..toggleWatched(LibraryEntry.fromStored(_media('tt2', isMovie: false)))
      ..toggleEpisodeWatched('tt3', 1, 2);
    expect(store.watched.keys, ['tt1', 'tt2']);
    expect(store.episodes, [episodeWatchedKey('tt3', 1, 2)]);
    library
      ..toggleWatched(LibraryEntry.fromStored(_media('tt1')))
      ..toggleWatched(LibraryEntry.fromStored(_media('tt2', isMovie: false)))
      ..toggleEpisodeWatched('tt3', 1, 2);
    expect(store.watched, isEmpty);
    expect(store.episodes, isEmpty);
  });

  testWidgets('what a sync brought shows also when it fails on the way', (tester) async {
    late WidgetRef ref;
    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        child: Consumer(
          builder: (_, r, _) {
            ref = r;
            return const SizedBox();
          },
        ),
      ),
    );
    final app = ProviderScope.containerOf(ref.context);
    expect(app.read(libraryProvider).favorites, isEmpty);

    final byHand = expectLater(runTraktSync(ref), throwsException);
    store.favorites['tt1'] = _media('tt1');
    store.sync!.completeError(Exception('Trakt did not answer'));
    await byHand;
    expect(app.read(libraryProvider).isFavorite('tt1'), isTrue);

    final background = app.listen(traktAutoSyncProvider, (_, _) {});
    addTearDown(background.close);
    await tester.pump();
    store.favorites['tt2'] = _media('tt2');
    store.sync!.completeError(Exception('Trakt did not answer'));
    await tester.pump();
    expect(app.read(libraryProvider).isFavorite('tt2'), isTrue);
  });
}
