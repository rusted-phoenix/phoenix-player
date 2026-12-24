import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/date_symbol_data_local.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/release.dart';
import 'package:phoenix/features/browse/application/title_details.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_media_card.dart';
import 'package:phoenix/ui/desktop/desktop_movie_details.dart';
import 'package:phoenix/ui/mobile/mobile_details_screens.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_poster_marks.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_movie_screen.dart';
import 'package:phoenix/ui/tv/tv_poster_marks.dart';
import 'package:phoenix/ui/tv/tv_theme.dart';

import 'support/title_app.dart';

final _today = DateTime(2026, 12, 24, 15, 30);

ReleaseItem _on(int year, int month, int day) => ReleaseItem(
  date: '$year-${'$month'.padLeft(2, '0')}-${'$day'.padLeft(2, '0')}',
  inTheMaking: false,
  outFrom: calendarDay(DateTime(year, month, day)),
);

/// Announced, without a day.
const _someDay = ReleaseItem(inTheMaking: true, outFrom: 0x7fffffff);

MovieItem _movie(String id, String title, {ReleaseItem? release, int? year = 2027, double? rating}) => MovieItem(
  imdbId: id,
  title: title,
  year: year,
  release: release,
  rating: rating,
  synopsis: 'Synopsis.',
  genres: const ['Animation'],
  directors: const [],
  cast: const [],
  sources: const [],
);

class _Library extends LibraryNotifier {
  _Library(this.favorites, this.watched);

  final Set<String> favorites;
  final Set<String> watched;

  static Map<String, LibraryEntry> _entries(Set<String> ids) => {
    for (final id in ids) id: LibraryEntry.movie(_movie(id, id)),
  };

  @override
  LibraryState build() => LibraryState(favorites: _entries(favorites), watched: _entries(watched));
}

class _Saved extends LibraryNotifier {
  _Saved(this.entries);

  final Map<String, LibraryEntry> entries;

  @override
  LibraryState build() => LibraryState(favorites: entries, watched: entries);
}

class _Watching extends ContinueWatchingNotifier {
  _Watching(this.movie);

  final MovieItem movie;

  @override
  List<WatchProgressItem> build() => [
    WatchProgressItem(
      key: movie.imdbId,
      media: LibraryEntry.movie(movie).stored,
      positionSecs: 600,
      durationSecs: 6000,
      updatedAt: 0,
    ),
  ];
}

class _Browse extends BrowseNotifier {
  _Browse(super.query, this.movie);

  final MovieItem movie;

  @override
  Future<BrowsePage> build() async => BrowsePage(items: [movie], nextPage: null);
}

Override _at(DateTime time) => clockProvider.overrideWithValue(() => time);

Finder get _badge => find.descendant(of: find.byType(UpcomingBadge), matching: find.byType(DecoratedBox));

void main() {
  setUpAll(() async {
    await initializeDateFormatting();
    await loadRealFont();
  });

  test('a movie is upcoming until the day it comes out', () {
    final today = calendarDay(_today);
    expect(isUpcoming(_on(2027, 1, 14), today), isTrue);
    expect(isUpcoming(_on(2026, 12, 25), today), isTrue);
    expect(isUpcoming(_on(2026, 12, 24), today), isFalse, reason: 'out today');
    expect(isUpcoming(_on(2026, 12, 23), today), isFalse);
    expect(isUpcoming(_someDay, today), isTrue);
    expect(isUpcoming(null, today), isFalse, reason: 'nothing says it is not out');
  });

  test('only an exact day is shown as the release date', () {
    expect(releaseDate(_on(2027, 1, 14)), DateTime(2027, 1, 14));
    expect(releaseDate(_someDay), isNull);
    // Only the year is known, or the date belongs to something else.
    final newYear = calendarDay(DateTime(2027));
    expect(releaseDate(ReleaseItem(inTheMaking: false, outFrom: newYear)), isNull);
    expect(releaseDate(ReleaseItem(date: '2031-05-01', inTheMaking: false, outFrom: newYear)), isNull);
    expect(releaseDate(ReleaseItem(date: 'soon', inTheMaking: false, outFrom: newYear)), isNull);
  });

  test('the day in the details decides, and missing details take nothing back', () {
    final listed = _on(2026, 12, 18);
    expect(agreedRelease(listed, _on(2027, 3, 5)), _on(2027, 3, 5), reason: 'put off');
    expect(agreedRelease(listed, _on(2026, 11, 20)), _on(2026, 11, 20), reason: 'brought forward');
    final justAYear = ReleaseItem(inTheMaking: false, outFrom: calendarDay(DateTime(2026)));
    for (final vague in [null, _someDay, justAYear]) {
      expect(agreedRelease(listed, vague), listed);
      expect(agreedRelease(vague, listed), listed);
      expect(agreedRelease(null, vague), vague);
      expect(agreedRelease(vague, null), vague);
    }
    expect(agreedRelease(justAYear, _someDay), _someDay);
  });

  test('details are only asked for while a release may still move', () {
    final today = calendarDay(_today);
    bool settled(ReleaseItem? release, int? year) =>
        releaseIsSettled(_movie('tt1', 'Sintel', release: release, year: year), today);
    ReleaseItem year(int year) => ReleaseItem(inTheMaking: false, outFrom: calendarDay(DateTime(year)));
    expect(settled(_on(2027, 1, 14), 2027), isFalse);
    expect(settled(_on(2026, 12, 1), 2026), isFalse, reason: 'the date may be an old one');
    expect(settled(_on(2026, 9, 1), 2026), isTrue);
    expect(settled(year(2026), 2026), isFalse);
    expect(settled(year(2025), 2025), isTrue);
    expect(settled(null, 1999), isTrue);
    expect(settled(null, null), isFalse, reason: 'nothing is known');
    expect(settled(_someDay, 2024), isFalse, reason: 'announced for years');
    // A rerun: the film itself is old.
    final rerun = ReleaseItem(date: '2027-02-01', inTheMaking: false, outFrom: calendarDay(DateTime(1999)));
    expect(settled(rerun, 1999), isTrue);
  });

  test('news about one movie reach only its own badges', () {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    final told = <String>[];
    for (final id in ['tt1', 'tt2']) {
      container.listen(freshReleasesProvider.select((known) => known[id]), (_, _) => told.add(id));
    }
    final fresh = container.read(freshReleasesProvider.notifier);
    fresh.note(_movie('tt1', 'Sintel', release: _on(2027, 3, 5)));
    fresh.note(_movie('tt1', 'Sintel', release: _on(2027, 3, 5)));
    fresh.note(_movie('tt1', 'Sintel'));
    container.read(freshReleasesProvider);
    expect(told, ['tt1']);
    expect(container.read(freshReleasesProvider), {'tt1': _on(2027, 3, 5)});
  });

  testWidgets('today moves on at midnight while the app stays open', (tester) async {
    final evening = DateTime(2026, 12, 24, 23, 59);
    final started = tester.binding.clock.now();
    final container = ProviderContainer(
      overrides: [
        clockProvider.overrideWithValue(() => evening.add(tester.binding.clock.now().difference(started))),
      ],
    );
    final days = <int>[];
    container.listen(todayProvider, (_, day) => days.add(day), fireImmediately: true);
    await tester.pump(const Duration(minutes: 2));
    final eve = calendarDay(evening);
    expect(days, [eve, eve + 1]);
    container.dispose();
  });

  testWidgets('coming back to the app looks at the calendar and time zone again', (tester) async {
    var now = DateTime(2026, 12, 24, 23);
    final told = <Duration>[];
    final container = ProviderContainer(
      overrides: [
        clockProvider.overrideWithValue(() => now),
        tellUtcOffsetProvider.overrideWithValue(told.add),
      ],
    );
    container.listen(todayOnResumeProvider, (_, _) {});
    container.listen(todayProvider, (_, _) {}, fireImmediately: true);
    expect(told, [now.timeZoneOffset]);
    // The device slept through the night; its timers did not run.
    now = DateTime(2026, 12, 25, 8);
    for (final state in [AppLifecycleState.inactive, AppLifecycleState.resumed]) {
      tester.binding.handleAppLifecycleStateChanged(state);
    }
    await tester.pump();
    expect(container.read(todayProvider), calendarDay(now));
    expect(told, hasLength(2));
    container.dispose();
  });

  /// Every badge, mark and pill on a poster keeps clear of the others.
  void expectNoCollisions(WidgetTester tester, Rect poster, {required bool marks, required String reason}) {
    final badge = tester.getRect(_badge.first);
    expect(poster.deflate(4).expandToInclude(badge), poster.deflate(4), reason: '$reason: inside the poster');
    expect(badge.height, greaterThan(13), reason: '$reason: still readable');
    for (final other in [
      if (marks) find.byType(PosterStateMarks),
      find.byType(RatingPill),
      find.byType(PosterWatchedBadge),
      find.byType(LinearProgressIndicator),
    ]) {
      if (other.evaluate().isEmpty) continue;
      expect(badge.overlaps(tester.getRect(other)), isFalse, reason: '$reason: $other');
    }
  }

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('no poster is too small for the badge (${locale.languageCode})', (tester) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(600, 600);
      addTearDown(tester.view.reset);
      addTearDown(() => debugTvUiOverride = null);
      final release = _on(2027, 1, 14);
      final label = lookupAppLocalizations(locale).upcoming;

      Future<void> pump(Widget card, Set<String> favorites, Set<String> watched) => tester.pumpWidget(
        ProviderScope(
          key: UniqueKey(),
          overrides: [_at(_today), libraryProvider.overrideWith(() => _Library(favorites, watched))],
          child: MaterialApp(
            locale: locale,
            theme: phoenixTheme(),
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            home: Scaffold(body: Center(child: card)),
          ),
        ),
      );

      for (final (favorites, watched) in [
        (<String>{}, <String>{}),
        ({'tt1'}, <String>{}),
        ({'tt1'}, {'tt1'}),
      ]) {
        final marked = favorites.isNotEmpty;
        // Phones: three in a row on the narrowest one, a rail, Continue watching.
        for (final (width, progress) in [(85.0, null), (108.0, null), (126.0, null), (126.0, 0.4)]) {
          await pump(
            SizedBox(
              height: width * 1.5 + 22,
              child: MobilePosterTile(
                width: width,
                title: 'Sintel',
                poster: null,
                rating: progress == null ? 7.4 : null,
                progress: progress,
                imdbId: 'tt1',
                release: (id: 'tt1', listed: release),
                onTap: () {},
              ),
            ),
            favorites,
            watched,
          );
          expect(find.text(label), findsOneWidget);
          final tile = tester.getRect(find.byType(ClipRRect).first);
          expectNoCollisions(tester, tile, marks: marked, reason: 'phone $width $progress $marked');
        }
        // Desktop: Top 10 and rails. The eye and heart show on hover, so their
        // room is always kept.
        for (final width in [152.0, 166.0]) {
          await pump(
            SizedBox(
              width: width,
              height: width * 1.5,
              child: DesktopMediaCard(
                title: 'Sintel',
                subtitle: '2027',
                poster: null,
                rating: 7.4,
                release: (id: 'tt1', listed: release),
                posterOnly: true,
                isFavorite: favorites.isNotEmpty,
                isWatched: watched.isNotEmpty,
                onTap: () {},
                onToggleFavorite: () {},
                onToggleWatched: () {},
              ),
            ),
            favorites,
            watched,
          );
          expect(find.text(label), findsOneWidget);
          final card = tester.getRect(find.byType(DesktopMediaCard));
          expectNoCollisions(tester, card, marks: true, reason: 'desktop $width $marked');
        }
        // TV, with and without art (then the title stands at the bottom).
        debugTvUiOverride = true;
        for (final art in [true, false]) {
          await pump(
            SizedBox.fromSize(
              size: TvMetrics.posterCard,
              child: TvPosterMarks(id: 'tt1', release: (id: 'tt1', listed: release), hasArt: art),
            ),
            favorites,
            watched,
          );
          expect(find.text(label), findsOneWidget);
          final badge = tester.getRect(_badge.first);
          final card = tester.getRect(find.byType(TvPosterMarks));
          expect(badge.center.dy > card.center.dy, art);
          expectNoCollisions(tester, card, marks: marked, reason: 'tv $art $marked');
        }
        debugTvUiOverride = null;
      }
    });
  }

  for (final mode in UiMode.values) {
    group('$mode', () {
      final soon = _movie('tt9100001', 'Coming Soon', release: _on(2027, 1, 14));
      final out = _movie('tt9100002', 'Out Today', release: _on(2026, 12, 24), year: 2026);
      Future<GoRouter> pump(WidgetTester tester, DateTime now, [List<Override> extra = const []]) => pumpTitleApp(
        tester,
        mode,
        feed: HomeFeed(spotlight: [soon], topTenMovies: [soon, out], trendingShows: const []),
        collectionMovies: [out, soon],
        extra: [_at(now), ...extra],
      );
      Type page() => switch (mode) {
        UiMode.tv => TvMovieScreen,
        UiMode.desktop => DesktopMovieDetailsScreen,
        UiMode.mobile => MobileMovieDetailsScreen,
      };

      testWidgets('Home and the page of an upcoming movie say so', (tester) async {
        final router = await pump(tester, _today);
        // The featured card, and its poster in Top 10.
        expect(find.text('Upcoming · Jan 14, 2027'), findsAtLeast(1));
        expect(find.text('Upcoming'), findsAtLeast(1));

        unawaited(router.push('/movie', extra: soon));
        await settleTitles(tester);
        Finder on(String text) => find.descendant(of: find.byType(page()), matching: find.text(text));
        expect(on('Upcoming · Jan 14, 2027'), findsOneWidget);
        expect(on('Upcoming'), findsNothing, reason: 'the only other film of the collection is out');
        expect(tester.takeException(), isNull);
        router.pop();
        await settleTitles(tester);

        unawaited(router.push('/movie', extra: out));
        await settleTitles(tester);
        expect(on('Upcoming · Dec 24, 2026'), findsNothing);
        expect(on('Upcoming'), findsOneWidget, reason: 'its sequel in the collection row');
        await finishTitles(tester);
      });

      testWidgets('nothing says Upcoming once the day has come', (tester) async {
        final router = await pump(tester, DateTime(2027, 1, 14));
        expect(find.textContaining('Upcoming'), findsNothing);
        unawaited(router.push('/movie', extra: soon));
        await settleTitles(tester);
        expect(find.textContaining('Upcoming'), findsNothing);
        await finishTitles(tester);
      });

      testWidgets('a search hit with only a year takes its date from its details', (tester) async {
        final hit = _movie('tt9100001', 'Coming Soon', year: 2026);
        var asked = 0;
        final router = await pump(tester, DateTime(2026, 12), [
          titleDetailsProvider.overrideWith((ref, key) async {
            asked++;
            return _movie(key.id, 'Coming Soon', release: _on(2026, 12, 18), year: 2026);
          }),
        ]);
        unawaited(router.push('/movie', extra: hit));
        await settleTitles(tester);
        expect(find.text('Upcoming · Dec 18, 2026'), findsOneWidget);
        expect(asked, 1);
        router.pop();
        await settleTitles(tester);
        // An old film can't be upcoming: nobody asks.
        unawaited(router.push('/movie', extra: _movie('tt9100003', 'Old Film', year: 1999)));
        await settleTitles(tester);
        expect(asked, 1);
        await finishTitles(tester);
      });

      for (final (what, listed, day, badge) in [
        ('put off', _on(2026, 11, 20), _on(2026, 12, 18), 'Upcoming · Dec 18, 2026'),
        ('put off again', _on(2026, 12, 10), _on(2026, 12, 18), 'Upcoming · Dec 18, 2026'),
        ('brought forward', _on(2026, 12, 18), _on(2026, 11, 20), null),
      ]) {
        testWidgets('a movie that was $what goes by its details', (tester) async {
          final film = _movie('tt9100019', 'Moved Film', release: listed, year: 2026);
          final router = await pump(tester, DateTime(2026, 12), [
            titleDetailsProvider.overrideWith(
              (ref, key) async => _movie(key.id, 'Moved Film', release: day, year: 2026),
            ),
          ]);
          unawaited(router.push('/movie', extra: film));
          await settleTitles(tester);
          final shown = find.descendant(of: find.byType(page()), matching: find.textContaining('Upcoming · '));
          expect([for (final e in shown.evaluate()) (e.widget as Text).data], [?badge]);
          expect(tester.takeException(), isNull);
          await finishTitles(tester);
        });
      }

      testWidgets('every poster of a movie agrees with its page afterwards', (tester) async {
        // Every list only knows that it is of this year.
        final film = _movie('tt9100019', 'Next Film', year: 2026);
        final entries = {film.imdbId: LibraryEntry.movie(film)};
        final asked = <String>[];
        final router = await pumpTitleApp(
          tester,
          mode,
          feed: HomeFeed(spotlight: [film], topTenMovies: [film, out], trendingShows: const []),
          collectionMovies: [film, out],
          rows: [film],
          watching: () => _Watching(film),
          extra: [
            _at(DateTime(2026, 12)),
            libraryProvider.overrideWith(() => _Saved(entries)),
            browseProvider.overrideWith2((q) => _Browse(q, film)),
            titleDetailsProvider.overrideWith((ref, key) async {
              asked.add(key.id);
              return _movie(key.id, 'Next Film', release: _on(2026, 12, 18), year: 2026);
            }),
          ],
        );
        final badges = find.byWidgetPredicate((w) => w is UpcomingBadge && w.release?.id == film.imdbId);
        final visible = find.descendant(of: badges, matching: find.byType(DecoratedBox));
        const places = ['/home', '/movies', '/favorites', '/watched'];
        final before = <String, int>{};
        // On TV the details of the title with the focus are shown, and loaded.
        for (final place in mode == UiMode.tv ? places.take(1) : places) {
          router.go(place);
          await settleTitles(tester);
          before[place] = badges.evaluate().length;
          expect(before[place], greaterThan(0), reason: place);
          expect(visible, findsNothing, reason: place);
        }
        // Posters never ask for anything.
        expect(asked, isEmpty);

        router.go('/home');
        await settleTitles(tester);
        unawaited(router.push('/movie', extra: film));
        await settleTitles(tester);
        final onPage = find.descendant(of: find.byType(page()), matching: badges);
        expect(find.descendant(of: onPage, matching: find.text('Upcoming · Dec 18, 2026')), findsOneWidget);
        router.pop();
        await settleTitles(tester);
        for (final place in places) {
          router.go(place);
          await settleTitles(tester);
          final posters = badges.evaluate().length;
          expect(posters, before[place] ?? greaterThan(0), reason: place);
          expect(visible.evaluate().length, posters, reason: place);
          expect(tester.takeException(), isNull, reason: place);
        }
        expect(asked.length, lessThanOrEqualTo(2));
        await finishTitles(tester);
      });
    });
  }

  test('a favorite keeps its release date, and takes a new one from disk', () {
    final entry = LibraryEntry.movie(_movie('tt1', 'Sintel', release: _on(2027, 1, 14)));
    expect(entry.stored.release, _on(2027, 1, 14));
    expect(entry.addedAt(5).stored.release, _on(2027, 1, 14));
  });
}
