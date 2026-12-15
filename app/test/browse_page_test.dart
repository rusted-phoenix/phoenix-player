import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';

MovieItem movie(String id) => MovieItem(
  imdbId: id,
  title: 'Open film',
  synopsis: '',
  genres: const [],
  directors: const [],
  cast: const [],
  sources: const [],
);

void main() {
  test('overlap preserves order and a repeated page ends infinite scroll', () {
    final page = BrowsePage(items: [movie('tt1')], nextPage: 2);
    final more = page.append(2, [movie('tt1'), movie('tt2'), movie('tt2')], 3);
    expect(more.items.cast<MovieItem>().map((m) => m.imdbId), ['tt1', 'tt2']);
    expect(more.nextPage, 3);
    final end = more.append(3, [movie('tt2'), movie('tt1')], 4);
    expect(end.items, same(more.items));
    expect(end.hasMore, isFalse);
    expect(page.append(2, [movie('tt3')], 2).hasMore, isFalse);
    expect(page.append(2, const [], 3).hasMore, isFalse);
  });
}
