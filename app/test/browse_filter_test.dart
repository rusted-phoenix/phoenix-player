import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/l10n/app_localizations_de.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/src/rust/api/types.dart';

void main() {
  group('Legacy', () {
    test('Newest sends the year, the other lists the genre', () {
      const f = BrowseFilterState(genre: 'Crime', year: '2025');
      expect(f.toQuery(BrowseKind.movies, tmdb: false).genre, 'Crime');
      expect(f.toQuery(BrowseKind.movies, tmdb: false).year, isNull);
      final newest = f.copyWith(sort: SortBy.newest);
      expect(newest.showsYear(tmdb: false), isTrue);
      expect(newest.showsGenres(tmdb: false), isFalse);
      expect(newest.toQuery(BrowseKind.movies, tmdb: false).year, '2025');
      expect(newest.toQuery(BrowseKind.movies, tmdb: false).genre, isNull);
      // Back to a genre list: the genre was kept, not replaced by the year.
      final featured = newest.copyWith(sort: SortBy.featured);
      expect(featured.toQuery(BrowseKind.movies, tmdb: false).genre, 'Crime');
    });

    test('Newest without a picked year leaves it to the catalog (newest year)', () {
      const f = BrowseFilterState(sort: SortBy.newest, genre: 'Crime');
      expect(f.toQuery(BrowseKind.shows, tmdb: false).year, isNull);
    });

    test("TMDB's picks fall back: Oldest is Popular, a decade no year", () {
      const f = BrowseFilterState(sort: SortBy.oldest, year: '1980s');
      expect(f.toQuery(BrowseKind.movies, tmdb: false).sort, SortBy.popular);
      final newest = f.copyWith(sort: SortBy.newest);
      expect(newest.toQuery(BrowseKind.movies, tmdb: false).year, isNull);
      expect(browseSorts(tmdb: false), isNot(contains(SortBy.oldest)));
    });
  });

  group('Studio', () {
    test('TMDB sends the studio, Legacy never does', () {
      const f = BrowseFilterState(studio: 'hbo', sort: SortBy.featured);
      expect(f.toQuery(BrowseKind.shows, tmdb: true).studio, 'hbo');
      expect(f.toQuery(BrowseKind.shows, tmdb: false).studio, isNull);
    });

    test("a Home row's See all starts clean and keeps the row's name", () {
      final container = ProviderContainer();
      addTearDown(container.dispose);
      final provider = browseFilterProvider(BrowseKind.movies);
      container.listen(provider, (_, _) {});
      final notifier = container.read(provider.notifier);
      notifier.setGenre('Horror');
      notifier.setYear('1980s');
      notifier.showStudio('company:41077', 'A24');
      expect(notifier.state.toQuery(BrowseKind.movies, tmdb: true), (
        kind: BrowseKind.movies,
        keywords: '',
        sort: SortBy.popular,
        genre: null,
        year: null,
        studio: 'company:41077',
      ));
      expect(studioNameOf(notifier.state.studio, const [], fallback: notifier.state.studioName), 'A24');
      // Picking from the menu drops the row's name.
      notifier.setStudio('hbo');
      expect(notifier.state.studioName, isNull);
    });

    test('names come from the menu first', () {
      const menu = [StudioItem(key: 'hbo', name: 'HBO')];
      expect(studioNameOf(null, menu), isNull);
      expect(studioNameOf('hbo', menu, fallback: 'Home Box Office'), 'HBO');
      expect(studioNameOf('network:67', menu, fallback: 'Showtime'), 'Showtime');
    });
  });

  group('TMDB', () {
    test('every sort takes a genre and a year or decade', () {
      const f = BrowseFilterState(genre: 'Horror', year: '1980s');
      for (final s in SortBy.values) {
        final q = f.copyWith(sort: s).toQuery(BrowseKind.movies, tmdb: true);
        expect(q.sort, s);
        expect(q.genre, 'Horror');
        expect(q.year, '1980s');
      }
      expect(const BrowseFilterState().toQuery(BrowseKind.shows, tmdb: true).year, isNull, reason: 'All years');
    });
  });

  test('year labels: All years, years as is, decades per language', () {
    final en = AppLocalizationsEn();
    expect(yearLabel(en, null), 'All years');
    expect(yearLabel(en, '2024'), '2024');
    expect(yearLabel(en, '1980s'), '1980s');
    expect(yearLabel(AppLocalizationsDe(), '1980s'), '1980er');
    expect(sortLabel(en, SortBy.featured), 'Featured');
    expect(sortLabel(en, SortBy.featured, tmdb: true), 'Top rated');
    expect(sortLabel(en, SortBy.oldest, tmdb: true), 'Oldest');
    expect(browseSorts(tmdb: true), [SortBy.popular, SortBy.featured, SortBy.newest, SortBy.oldest]);
    expect(browseSorts(tmdb: false), [SortBy.popular, SortBy.featured, SortBy.newest]);
  });
}
