import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';

void main() {
  test('Newest sends the year, the other lists the genre', () {
    const f = BrowseFilterState(genre: 'Crime', year: '2025');
    expect(f.toQuery(BrowseKind.movies).genre, 'Crime');
    final newest = f.copyWith(sort: SortBy.newest);
    expect(newest.picksYear, isTrue);
    expect(newest.toQuery(BrowseKind.movies).genre, '2025');
    // Back to a genre list: the genre was kept, not replaced by the year.
    final featured = newest.copyWith(sort: SortBy.featured);
    expect(featured.toQuery(BrowseKind.movies).genre, 'Crime');
  });

  test('Newest without a picked year leaves it to the catalog (newest year)', () {
    const f = BrowseFilterState(sort: SortBy.newest, genre: 'Crime');
    expect(f.toQuery(BrowseKind.shows).genre, isNull);
  });
}
