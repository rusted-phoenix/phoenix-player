import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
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

    test('names come from the menu', () {
      const menu = [StudioItem(key: 'hbo', name: 'HBO')];
      expect(studioNameOf(null, menu), isNull);
      expect(studioNameOf('hbo', menu), 'HBO');
      expect(studioNameOf('gone', menu), isNull);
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

  group('Theme', () {
    test('goes with every sort on TMDB, never with Legacy', () {
      const f = BrowseFilterState(theme: 'heist', genre: 'Drama');
      for (final s in SortBy.values) {
        expect(f.copyWith(sort: s).toQuery(BrowseKind.movies, tmdb: true).theme, 'heist');
        expect(f.copyWith(sort: s).toQuery(BrowseKind.movies, tmdb: false).theme, isNull);
      }
    });

    test('from the search it is the only filter; other filters can be added', () {
      final container = ProviderContainer(overrides: [usesTmdbProvider.overrideWithValue(true)]);
      addTearDown(container.dispose);
      final filter = browseFilterProvider(BrowseKind.movies);
      container.listen(filter, (_, _) {});
      final notifier = container.read(filter.notifier)
        ..setGenre('Horror')
        ..setSort(SortBy.newest)
        ..setYear('2024')
        ..setStudio('hbo')
        ..showOnly(theme: 'heist');
      expect(container.read(filter).toQuery(BrowseKind.movies, tmdb: true), (
        kind: BrowseKind.movies,
        keywords: '',
        sort: const BrowseFilterState().sort,
        genre: null,
        year: null,
        studio: null,
        theme: 'heist',
      ));
      expect(browseHeading(AppLocalizationsEn(), container.read(filter), tmdb: true, year: null, studioName: null), startsWith('Heist'));
      notifier.setGenre('Comedy');
      expect(container.read(filter).theme, 'heist');
      notifier.setTheme(null);
      expect(container.read(filter).theme, isNull);
      expect(container.read(filter).genre, 'Comedy');
    });
  });

  test('a switch of the metadata source drops the genre, which the other may not have', () {
    final tmdb = NotifierProvider<_Flag, bool>(_Flag.new);
    final container = ProviderContainer(
      overrides: [usesTmdbProvider.overrideWith((ref) => ref.watch(tmdb))],
    );
    addTearDown(container.dispose);
    final filter = browseFilterProvider(BrowseKind.movies);
    container.listen(filter, (_, _) {});
    container.read(filter.notifier)
      ..setGenre('Biography')
      ..setTheme('heist')
      ..setSort(SortBy.newest)
      ..setYear('2024');
    container.read(tmdb.notifier).set(true);
    expect(container.read(filter).genre, isNull);
    // The rest means the same in both.
    expect(container.read(filter).sort, SortBy.newest);
    expect(container.read(filter).year, '2024');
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

class _Flag extends Notifier<bool> {
  @override
  bool build() => false;

  void set(bool value) => state = value;
}
