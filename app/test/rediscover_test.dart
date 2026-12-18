import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';

const int _now = 1800000000;
const int _day = 86400;

LibraryEntry _entry(String id, {bool isMovie = true, int savedDaysAgo = 60}) => LibraryEntry.fromStored(
      StoredMediaItem(
        imdbId: id,
        isMovie: isMovie,
        title: 'Open Film $id',
        numSeasons: isMovie ? 0 : 2,
        addedAt: savedDaysAgo < 0 ? 0 : _now - savedDaysAgo * _day,
      ),
    );

Map<String, LibraryEntry> _byId(List<LibraryEntry> entries) => {for (final e in entries) e.id: e};

List<String> _ids(List<LibraryEntry> entries) => [for (final e in entries) e.id];

void main() {
  test('Rediscover offers old favorites never started, saved longest ago first', () {
    final favorites = _byId([
      _entry('tt0000001', savedDaysAgo: 40),
      _entry('tt0000002', savedDaysAgo: 400),
      _entry('tt0000003', savedDaysAgo: 5), // saved recently
      _entry('tt0000004', savedDaysAgo: 90), // watched
      _entry('tt0000005', savedDaysAgo: 90), // in Continue Watching
      _entry('tt0000006', isMovie: false, savedDaysAgo: 200), // an episode watched
      _entry('tt0000007', isMovie: false, savedDaysAgo: 100),
      _entry('tt0000008', savedDaysAgo: -1), // no add date
    ]);
    final library = LibraryState(
      favorites: favorites,
      watched: _byId([_entry('tt0000004')]),
      watchedEpisodes: {episodeWatchedKey('tt0000006', 1, 1)},
    );
    final picks = rediscoverEntries(library, {'tt0000005'}, nowSecs: _now);
    expect(_ids(picks), ['tt0000002', 'tt0000007', 'tt0000001']);
  });

  test('a favorite enters Rediscover once it has waited long enough', () {
    final waited = kRediscoverAfter.inDays;
    final library = LibraryState(
      favorites: _byId([
        _entry('tt0000001', savedDaysAgo: waited),
        _entry('tt0000002', savedDaysAgo: waited - 1),
      ]),
    );
    expect(_ids(rediscoverEntries(library, const {}, nowSecs: _now)), ['tt0000001']);
  });

  test('Rediscover keeps the row short', () {
    final library = LibraryState(
      favorites: _byId([
        for (var i = 0; i < kRediscoverLimit + 5; i++)
          _entry('tt${(i + 1).toString().padLeft(7, '0')}', savedDaysAgo: 100 + i),
      ]),
    );
    final picks = rediscoverEntries(library, const {}, nowSecs: _now);
    expect(picks, hasLength(kRediscoverLimit));
    expect(picks.first.id, 'tt${(kRediscoverLimit + 5).toString().padLeft(7, '0')}');
  });

  test('titles saved at the same moment stay in A-Z order', () {
    // Favorites imported together share one add date.
    final library = LibraryState(
      favorites: _byId([
        _entry('tt0000003', savedDaysAgo: 100),
        _entry('tt0000001', savedDaysAgo: 100),
        _entry('tt0000002', savedDaysAgo: 100),
        _entry('tt0000009', savedDaysAgo: 300),
      ]),
    );
    expect(
      _ids(rediscoverEntries(library, const {}, nowSecs: _now)),
      ['tt0000009', 'tt0000001', 'tt0000002', 'tt0000003'],
    );
  });
}
