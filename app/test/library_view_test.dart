import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/library_view.dart';
import 'package:phoenix/src/rust/api/types.dart';

LibraryEntry _entry(String title, {bool movie = true, int? year, double? rating, int added = 0}) =>
    LibraryEntry.fromStored(
      StoredMediaItem(
        imdbId: 'tt-$title',
        isMovie: movie,
        title: title,
        year: year,
        numSeasons: movie ? 0 : 1,
        rating: rating,
        addedAt: added,
      ),
    );

void main() {
  final all = [
    _entry('banana', year: 2001, rating: 6, added: 30),
    _entry('Apple', movie: false, year: 2020, added: 10),
    _entry('Cherry', rating: 9, added: 20),
  ];
  List<String> titles(LibraryKind kind, LibrarySort sort) => [
    for (final e in libraryEntries(all, (kind: kind, sort: sort))) e.title,
  ];

  test('sorts a library by when it was added, title, rating and year', () {
    expect(titles(LibraryKind.all, LibrarySort.recent), ['banana', 'Cherry', 'Apple']);
    expect(titles(LibraryKind.all, LibrarySort.title), ['Apple', 'banana', 'Cherry']);
    // Titles without a rating or a year come last.
    expect(titles(LibraryKind.all, LibrarySort.rating), ['Cherry', 'banana', 'Apple']);
    expect(titles(LibraryKind.all, LibrarySort.year), ['Apple', 'banana', 'Cherry']);
  });

  test('keeps only movies or only series', () {
    expect(titles(LibraryKind.movies, LibrarySort.recent), ['banana', 'Cherry']);
    expect(titles(LibraryKind.series, LibrarySort.recent), ['Apple']);
  });
}
