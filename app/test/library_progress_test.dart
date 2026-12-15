import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_show_details.dart' show pickInitialEpisode;

StoredMediaItem _media(String id, {bool isMovie = true, int addedAt = 0}) => StoredMediaItem(
      imdbId: id,
      isMovie: isMovie,
      title: 'Open Film $id',
      numSeasons: isMovie ? 0 : 2,
      addedAt: addedAt,
    );

WatchProgressItem _progress(String id, String hash, int at, {int? season, int? episode}) =>
    WatchProgressItem(
      key: watchProgressKey(imdbId: id, season: season, episode: episode, infoHash: hash),
      media: _media(id, isMovie: season == null),
      season: season,
      episode: episode,
      infoHash: hash,
      positionSecs: 600,
      durationSecs: 6000,
      updatedAt: at,
    );

void main() {
  test('slow saves coalesce positions without reordering completion or removal', () async {
    final writes = ProgressWrites();
    final log = <int>[];
    Future<bool> save(int position) => writes.save('tt1', position >= 90, () async {
      log.add(position);
      return true;
    });
    final pending = [save(10), save(20), save(90), save(5), save(15)];
    final clear = writes.remove(() async => log.add(-1));
    final last = save(17);
    expect(await Future.wait(pending), [false, false, true, false, true]);
    await clear;
    expect(await last, isTrue);
    expect(log, [90, 15, -1, 17]);
  });

  test('syncing a new date for the same title invalidates recommendations', () {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    final library = container.read(libraryProvider.notifier);
    final entry = LibraryEntry.fromStored(_media('tt0000001', addedAt: 100));
    library.toggleWatched(entry);
    final before = container.read(tasteSignatureProvider);
    library..toggleWatched(entry)..toggleWatched(entry.addedAt(200));
    expect(container.read(tasteSignatureProvider), isNot(before));
  });

  test('a title added this session sorts as the most recently added', () {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    final library = container.read(libraryProvider.notifier);
    // As loaded from disk: the store stamps the add time.
    final older = LibraryEntry.fromStored(_media('tt0000001', addedAt: 1700000000));
    library.toggleFavorite(older);
    // From a catalog card: no add time yet.
    const fresh = MovieItem(
      imdbId: 'tt0000002',
      title: 'Open Film 2',
      synopsis: '',
      genres: [],
      directors: [],
      cast: [],
      sources: [],
    );
    library
      ..toggleFavorite(LibraryEntry.movie(fresh))
      ..toggleWatched(LibraryEntry.movie(fresh));

    final state = container.read(libraryProvider);
    expect(state.favorites['tt0000001']!.stored.addedAt, 1700000000, reason: 'kept as stored');
    expect(state.favorites['tt0000002']!.stored.addedAt, greaterThan(1700000000));
    expect(state.watched['tt0000002']!.stored.addedAt, greaterThan(1700000000));
    // The full catalog item is kept for opening the details page.
    expect(state.favorites['tt0000002']!.movie, same(fresh));
  });

  test('un-marking a watched show un-marks its episodes, not other shows\' ones', () {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    final library = container.read(libraryProvider.notifier);
    final show = LibraryEntry.fromStored(_media('tt0000005', isMovie: false));
    library
      ..setSeasonWatched('tt0000005', 1, [1, 2], true)
      ..setSeasonWatched('tt00000050', 1, [1], true)
      ..toggleWatched(show);
    expect(container.read(libraryProvider).watchedEpisodes, hasLength(3));

    library.toggleWatched(show);
    final state = container.read(libraryProvider);
    expect(state.isWatched('tt0000005'), isFalse);
    expect(state.watchedEpisodes, {episodeWatchedKey('tt00000050', 1, 1)});

    // A movie has no episodes to touch.
    final movie = LibraryEntry.fromStored(_media('tt0000006'));
    library
      ..toggleWatched(movie)
      ..toggleWatched(movie);
    expect(container.read(libraryProvider).watchedEpisodes, hasLength(1));
  });

  test('Continue Watching shows one card per movie or episode, the latest torrent', () {
    final items = [
      _progress('tt0000001', 'b' * 40, 30), // newest: the torrent switched to
      _progress('tt0000003', 'c' * 40, 25, season: 1, episode: 2),
      _progress('tt0000001', 'a' * 40, 20), // same movie, first torrent
      _progress('tt0000003', 'd' * 40, 15, season: 1, episode: 3),
      _progress('tt0000003', 'e' * 40, 10, season: 1, episode: 2),
    ];
    final cards = continueWatchingCards(items);
    expect(cards.map((p) => p.key), [
      'tt0000001#${'b' * 40}',
      'tt0000003:S01E02#${'c' * 40}',
      'tt0000003:S01E03#${'d' * 40}',
    ]);
    expect(progressScopeKey(items[1]), 'tt0000003:S01E02');
  });

  test('opening a show you are caught up on never lands on an unaired episode', () {
    const now = 1800000000;
    const day = 86400;
    const eps = [
      EpisodeItem(season: 1, episode: 1, title: 'E1', overview: '', sources: [], firstAired: now - 30 * day),
      EpisodeItem(season: 1, episode: 2, title: 'E2', overview: '', sources: [], firstAired: now - 23 * day),
      EpisodeItem(season: 1, episode: 3, title: 'E3', overview: '', sources: [], firstAired: now + 5 * day),
      EpisodeItem(season: 1, episode: 4, title: 'E4', overview: '', sources: [], firstAired: now + 12 * day),
    ];
    ({int season, int? episode}) pick(Set<String> watched) => pickInitialEpisode(
          allEpisodes: eps,
          lastProgress: null,
          watchedEpisodes: watched,
          showImdbId: 'tt1',
          nowUnixSecs: now,
        );

    // Watched E1: the next aired one.
    expect(pick({episodeWatchedKey('tt1', 1, 1)}), (season: 1, episode: 2));
    // Caught up: stay on the latest aired episode, not E3 (airs in 5 days, no sources).
    expect(
      pick({episodeWatchedKey('tt1', 1, 1), episodeWatchedKey('tt1', 1, 2)}),
      (season: 1, episode: 2),
    );
    // Watched only E2: wrap back to the unwatched aired E1, not forward to E3.
    expect(pick({episodeWatchedKey('tt1', 1, 2)}), (season: 1, episode: 1));
  });
}
