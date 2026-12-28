import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/recommendations/application/recommendation_editor.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart' show BrowseEndListener, DesktopBrowseScreen;
import 'package:phoenix/ui/mobile/mobile_browse_screen.dart' show MobileBrowseScreen;
import 'package:phoenix/ui/theme/phoenix_theme.dart';

MovieItem movie(String id) => MovieItem(
  imdbId: id,
  title: 'Open film',
  synopsis: '',
  genres: const [],
  directors: const [],
  cast: const [],
  sources: const [],
);

ShowItem showItem(String id, [String? title]) => ShowItem(
  imdbId: id,
  title: title ?? 'Show $id',
  synopsis: '',
  numSeasons: 1,
);

const BrowseQuery _showsBrowse = (
  kind: BrowseKind.shows,
  keywords: '',
  sort: SortBy.popular,
  genre: null,
  year: null,
  studio: null,
  theme: null,
);

const BrowseQuery _moviesBrowse = (
  kind: BrowseKind.movies,
  keywords: '',
  sort: SortBy.popular,
  genre: null,
  year: null,
  studio: null,
  theme: null,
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

  test('overlap plus hidden anime bridges forward within scan cap and pauses at cap for manual load more', () async {
    final requested = <int>[];
    var failPage6Once = true;
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        browseFetchProvider.overrideWithValue((q, page) async {
          requested.add(page);
          return switch (page) {
            1 => (items: [showItem('tt1')], nextPage: 2, filteredOut: 0, scannedPages: 1),
            // Page 2 has only an already-seen item plus hidden anime: should auto-bridge to page 3.
            2 => (items: [showItem('tt1')], nextPage: 3, filteredOut: 5, scannedPages: 1),
            3 => (items: [showItem('tt2')], nextPage: 4, filteredOut: 1, scannedPages: 1),
            // Rust hit its 3-page scan cap on pages 4..6 and returned empty with cursor 6.
            4 => (items: const <Object>[], nextPage: 6, filteredOut: 30, scannedPages: 3),
            6 when failPage6Once => (() {
              failPage6Once = false;
              throw StateError('transient failure');
            })(),
            6 => (items: [showItem('tt3')], nextPage: null, filteredOut: 0, scannedPages: 1),
            _ => (items: const <Object>[], nextPage: null, filteredOut: 0, scannedPages: 1),
          };
        }),
      ],
    );
    addTearDown(container.dispose);

    final first = await container.read(browseProvider(_showsBrowse).future);
    expect(first.items.cast<ShowItem>().map((s) => s.imdbId), ['tt1']);
    expect(first.pausedAfterFiltered, isFalse);

    // Bridges overlap+hidden page 2 to visible page 3 in one loadMore.
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    final bridged = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(bridged.items.cast<ShowItem>().map((s) => s.imdbId), ['tt1', 'tt2']);
    expect(bridged.nextPage, 4);
    expect(bridged.pausedAfterFiltered, isFalse);

    // Hits 3-page scan cap: pauses auto-scroll while keeping nextPage = 6.
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    final paused = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(paused.items.cast<ShowItem>().map((s) => s.imdbId), ['tt1', 'tt2']);
    expect(paused.nextPage, 6);
    expect(paused.pausedAfterFiltered, isTrue);

    // Automatic loadMore does nothing while paused.
    final countBeforeAuto = requested.length;
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    expect(requested.length, countBeforeAuto);

    // Manual loadMore hits transient error: keeps items and retryable nextPage.
    await container.read(browseProvider(_showsBrowse).notifier).loadMoreManually();
    final afterFail = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(afterFail.nextPage, 6);
    expect(afterFail.pausedAfterFiltered, isTrue);

    // Retrying manual loadMore succeeds and reaches the true end.
    await container.read(browseProvider(_showsBrowse).notifier).loadMoreManually();
    final done = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(done.items.cast<ShowItem>().map((s) => s.imdbId), ['tt1', 'tt2', 'tt3']);
    expect(done.hasMore, isFalse);
    expect(done.pausedAfterFiltered, isFalse);
  });

  test('series filter toggle reloads series browse, drops late loadMore responses, and leaves movies and search alone', () async {
    var hideAnime = true;
    var movieFetches = 0;
    var searchFetches = 0;
    final page2Gate = Completer<BrowseFetchResult>();
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        browseFetchProvider.overrideWithValue((q, page) async {
          if (q.kind == BrowseKind.movies) {
            movieFetches++;
            return (items: [movie('tt_m1')], nextPage: null, filteredOut: 0, scannedPages: 1);
          }
          if (q.keywords.isNotEmpty) {
            searchFetches++;
            return (items: [showItem('tt_anime')], nextPage: null, filteredOut: 0, scannedPages: 1);
          }
          if (page == 2) return page2Gate.future;
          return hideAnime
              ? (items: [showItem('tt_live')], nextPage: 2, filteredOut: 1, scannedPages: 1)
              : (items: [showItem('tt_anime'), showItem('tt_live')], nextPage: null, filteredOut: 0, scannedPages: 1);
        }),
      ],
    );
    addTearDown(container.dispose);

    final searchQ = searchQuery(BrowseKind.shows, 'anime');
    final subShows = container.listen(browseProvider(_showsBrowse), (_, _) {});
    final subMovies = container.listen(browseProvider(_moviesBrowse), (_, _) {});
    final subSearch = container.listen(browseProvider(searchQ), (_, _) {});
    addTearDown(() {
      subShows.close();
      subMovies.close();
      subSearch.close();
    });

    final initialShows = await container.read(browseProvider(_showsBrowse).future);
    await container.read(browseProvider(_moviesBrowse).future);
    await container.read(browseProvider(searchQ).future);
    expect(initialShows.items.cast<ShowItem>().map((s) => s.imdbId), ['tt_live']);

    // Start a page-2 fetch while hideAnime == true, then toggle hideAnime OFF before it finishes.
    final lateLoad = container.read(browseProvider(_showsBrowse).notifier).loadMore();
    hideAnime = false;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    final reloaded = await container.read(browseProvider(_showsBrowse).future);
    expect(reloaded.items.cast<ShowItem>().map((s) => s.imdbId), ['tt_anime', 'tt_live']);

    // Complete the stale page-2 response from the previous policy: must be ignored.
    page2Gate.complete((items: [showItem('tt_stale')], nextPage: 3, filteredOut: 0, scannedPages: 1));
    await lateLoad;
    final afterLate = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(afterLate.items.cast<ShowItem>().map((s) => s.imdbId), ['tt_anime', 'tt_live']);
    expect(movieFetches, 1, reason: 'Movies browse must not reload on series filter change');
    expect(searchFetches, 1, reason: 'Direct search must not reload on series filter change');
  });

  test('new grid can loadMore while prior policy loadMore is still in flight, regardless of completion order', () async {
    final oldPage2Gate = Completer<BrowseFetchResult>();
    final newPage2Gate = Completer<BrowseFetchResult>();
    var hideAnime = false;
    var newPage2Calls = 0;
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        browseFetchProvider.overrideWithValue((q, page) async {
          if (page == 1) {
            return (items: [showItem(hideAnime ? 'tt2' : 'tt1')], nextPage: 2, filteredOut: 0, scannedPages: 1);
          }
          if (!hideAnime) return oldPage2Gate.future;
          newPage2Calls++;
          return newPage2Gate.future;
        }),
      ],
    );
    addTearDown(container.dispose);
    final sub = container.listen(browseProvider(_showsBrowse), (_, _) {});
    addTearDown(sub.close);

    await container.read(browseProvider(_showsBrowse).future);
    final staleLoad = container.read(browseProvider(_showsBrowse).notifier).loadMore();

    // Toggle Hide anime while old page-2 loadMore is still pending.
    hideAnime = true;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    await container.read(browseProvider(_showsBrowse).future);

    // Start new page-2 loadMore AND let old page-2 finish BEFORE new page-2 finishes:
    // old finally must not clear the new request's ownership, so a concurrent call is still coalesced.
    final freshLoad = container.read(browseProvider(_showsBrowse).notifier).loadMore();
    oldPage2Gate.complete((items: [showItem('tt_stale')], nextPage: null, filteredOut: 0, scannedPages: 1));
    await staleLoad;
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    expect(newPage2Calls, 1, reason: 'stale completion must not clear newer active load ownership');

    newPage2Gate.complete((items: [showItem('tt3')], nextPage: null, filteredOut: 0, scannedPages: 1));
    await freshLoad;
    expect(
      container.read(browseProvider(_showsBrowse)).requireValue.items.cast<ShowItem>().map((s) => s.imdbId),
      ['tt2', 'tt3'],
    );
  });

  test('loadMore during replacement page-1 reload cannot mix old and new filter items', () async {
    final replacementPage1 = Completer<BrowseFetchResult>();
    var hideAnime = false;
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        browseFetchProvider.overrideWithValue((q, page) async {
          if (page == 1) {
            return hideAnime
                ? replacementPage1.future
                : (items: [showItem('tt1')], nextPage: 2, filteredOut: 0, scannedPages: 1);
          }
          return (items: [showItem('tt3')], nextPage: null, filteredOut: 0, scannedPages: 1);
        }),
      ],
    );
    addTearDown(container.dispose);
    final sub = container.listen(browseProvider(_showsBrowse), (_, _) {});
    addTearDown(sub.close);

    await container.read(browseProvider(_showsBrowse).future);
    hideAnime = true;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    expect(container.read(browseProvider(_showsBrowse)).isLoading, isTrue);

    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    final during = container.read(browseProvider(_showsBrowse));
    expect(during.isLoading, isTrue, reason: 'loadMore while reloading must not publish stale+new AsyncData');

    replacementPage1.complete((items: [showItem('tt2')], nextPage: null, filteredOut: 0, scannedPages: 1));
    final settled = await container.read(browseProvider(_showsBrowse).future);
    expect(settled.items.cast<ShowItem>().map((s) => s.imdbId), ['tt2']);
  });

  test('rapid ON -> OFF -> ON toggles with out-of-order delayed responses keep only latest policy results', () async {
    final rev1Page1 = Completer<BrowseFetchResult>();
    final rev2Page1 = Completer<BrowseFetchResult>();
    var rev = 0;
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        browseFetchProvider.overrideWithValue((q, page) async {
          if (rev == 0) return (items: [showItem('tt_on_0')], nextPage: 2, filteredOut: 1, scannedPages: 1);
          if (rev == 1) return rev1Page1.future;
          return rev2Page1.future;
        }),
      ],
    );
    addTearDown(container.dispose);
    final sub = container.listen(browseProvider(_showsBrowse), (_, _) {});
    addTearDown(sub.close);

    await container.read(browseProvider(_showsBrowse).future);
    rev = 1;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    rev = 2;
    container.read(seriesFilterRevisionProvider.notifier).bump();

    // Complete latest rev (2) first, then stale rev (1) later.
    rev2Page1.complete((items: [showItem('tt_on_final')], nextPage: null, filteredOut: 1, scannedPages: 1));
    final latest = await container.read(browseProvider(_showsBrowse).future);
    expect(latest.items.cast<ShowItem>().map((s) => s.imdbId), ['tt_on_final']);

    rev1Page1.complete((items: [showItem('tt_off_stale')], nextPage: 2, filteredOut: 0, scannedPages: 1));
    await container.pump();
    expect(
      container.read(browseProvider(_showsBrowse)).requireValue.items.cast<ShowItem>().map((s) => s.imdbId),
      ['tt_on_final'],
    );
  });

  test('repeated mixed pages end pagination instead of offering Load more forever', () async {
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        browseFetchProvider.overrideWithValue(
          (q, page) async => (items: [showItem('tt1')], nextPage: page + 1, filteredOut: 1, scannedPages: 1),
        ),
      ],
    );
    addTearDown(container.dispose);
    final sub = container.listen(browseProvider(_showsBrowse), (_, _) {});
    addTearDown(sub.close);

    await container.read(browseProvider(_showsBrowse).future);
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    await container.read(browseProvider(_showsBrowse).notifier).loadMoreManually();
    final state = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(state.hasMore, isFalse);
    expect(state.pausedAfterFiltered, isFalse);
  });

  test('changing metadata provider during pagination drops stale page 2 and lets new provider paginate', () async {
    final oldProviderPage2 = Completer<BrowseFetchResult>();
    final tmdbState = _MutableBool(true);
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWith((ref) => ref.watch(_testTmdbToggleProvider(tmdbState))),
        browseFetchProvider.overrideWithValue((q, page) async {
          final isTmdb = tmdbState.value;
          if (page == 1) {
            return (items: [showItem(isTmdb ? 'tt_tmdb_1' : 'tt_legacy_1')], nextPage: 2, filteredOut: 0, scannedPages: 1);
          }
          if (isTmdb) return oldProviderPage2.future;
          return (items: [showItem('tt_legacy_2')], nextPage: null, filteredOut: 0, scannedPages: 1);
        }),
      ],
    );
    addTearDown(container.dispose);
    final sub = container.listen(browseProvider(_showsBrowse), (_, _) {});
    addTearDown(sub.close);

    await container.read(browseProvider(_showsBrowse).future);
    final staleLoad = container.read(browseProvider(_showsBrowse).notifier).loadMore();

    // Switch provider from TMDB to Legacy while TMDB page 2 is still in flight.
    tmdbState.set(container, false);
    final legacyPage1 = await container.read(browseProvider(_showsBrowse).future);
    expect(legacyPage1.items.cast<ShowItem>().map((s) => s.imdbId), ['tt_legacy_1']);

    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    oldProviderPage2.complete((items: [showItem('tt_tmdb_stale')], nextPage: 3, filteredOut: 0, scannedPages: 1));
    await staleLoad;

    expect(
      container.read(browseProvider(_showsBrowse)).requireValue.items.cast<ShowItem>().map((s) => s.imdbId),
      ['tt_legacy_1', 'tt_legacy_2'],
    );
  });

  test('combined Rust and Dart raw-page budget stays at most 3 and distinguishes raw-ID repeat cases', () async {
    var rawPagesFetched = 0;
    var failPage3Once = false;
    final budgetsSeen = <int>[];

    // Simulates Rust list_shows obeying maxScanPages and returning rawIds.
    final pages = <int, ({List<ShowItem> visible, List<String> rawIds, int hidden, int? next})>{
      1: (visible: [showItem('tt1')], rawIds: ['tt1', 'anime1'], hidden: 1, next: 2),
      // Overlap visible + NEW hidden titles (must continue within shared budget).
      2: (visible: [showItem('tt1')], rawIds: ['tt1', 'anime2'], hidden: 1, next: 3),
      3: (visible: [showItem('tt1')], rawIds: ['tt1', 'anime3'], hidden: 1, next: 4),
      // Three hidden-only pages with NEW hidden IDs.
      4: (visible: const [], rawIds: ['anime4'], hidden: 1, next: 5),
      5: (visible: const [], rawIds: ['anime5'], hidden: 1, next: 6),
      6: (visible: const [], rawIds: ['anime6'], hidden: 1, next: 7),
      // Next visible title on page 7.
      7: (visible: [showItem('tt2')], rawIds: ['tt2'], hidden: 0, next: 8),
      // Genuinely repeated mixed pages across manual continuations (pages 8, 9).
      8: (visible: [showItem('tt2')], rawIds: ['tt2', 'anime8'], hidden: 1, next: 9),
      9: (visible: [showItem('tt2')], rawIds: ['tt2', 'anime8'], hidden: 1, next: 10),
    };

    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        browseChunkFetchProvider.overrideWithValue((q, startPage, maxScanPages) async {
          budgetsSeen.add(maxScanPages);
          var cur = startPage;
          var scanned = 0;
          var filteredOut = 0;
          final rawIds = <String>[];
          while (scanned < maxScanPages) {
            if (cur == 3 && failPage3Once) {
              failPage3Once = false;
              throw StateError('transient network error');
            }
            final spec = pages[cur];
            scanned++;
            rawPagesFetched++;
            if (spec == null) {
              return (items: const <Object>[], nextPage: null, filteredOut: filteredOut, scannedPages: scanned, rawIds: rawIds);
            }
            rawIds.addAll(spec.rawIds);
            filteredOut += spec.hidden;
            if (spec.visible.isNotEmpty) {
              return (
                items: List<Object>.of(spec.visible),
                nextPage: spec.next,
                filteredOut: filteredOut,
                scannedPages: scanned,
                rawIds: rawIds,
              );
            }
            if (spec.next == null) {
              return (items: const <Object>[], nextPage: null, filteredOut: filteredOut, scannedPages: scanned, rawIds: rawIds);
            }
            cur = spec.next!;
          }
          return (items: const <Object>[], nextPage: cur, filteredOut: filteredOut, scannedPages: scanned, rawIds: rawIds);
        }),
      ],
    );
    addTearDown(container.dispose);
    final sub = container.listen(browseProvider(_showsBrowse), (_, _) {});
    addTearDown(sub.close);

    await container.read(browseProvider(_showsBrowse).future);
    rawPagesFetched = 0;
    budgetsSeen.clear();

    // First attempt hits transient error on page 3 after seeing overlap+new-hidden page 2:
    // must keep nextPage=2, mark loadMoreFailed, avoid auto retry storm, and NOT poison seen raw IDs.
    failPage3Once = true;
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    final afterPage3Fail = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(afterPage3Fail.nextPage, 2);
    expect(afterPage3Fail.loadMoreFailed, isTrue);

    // Automatic loadMore must not retry-storm after a failure.
    rawPagesFetched = 0;
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    expect(rawPagesFetched, 0);

    // Manual retry succeeds within the strict 3-page budget: p2 (1) + p3 (1) + p4 (maxScanPages=1) = 3.
    rawPagesFetched = 0;
    budgetsSeen.clear();
    await container.read(browseProvider(_showsBrowse).notifier).loadMoreManually();
    expect(rawPagesFetched, 3, reason: 'combined Rust + Dart raw pages must never exceed 3');
    expect(budgetsSeen, [3, 2, 1]);
    final paused = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(paused.nextPage, 5);
    expect(paused.pausedAfterFiltered, isTrue);
    expect(paused.loadMoreFailed, isFalse);
    expect(paused.hasMore, isTrue);

    // Manual continuation consumes pages 5, 6, 7 (3 raw pages) and surfaces tt2.
    rawPagesFetched = 0;
    await container.read(browseProvider(_showsBrowse).notifier).loadMoreManually();
    expect(rawPagesFetched, 3);
    final afterManual = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(afterManual.items.cast<ShowItem>().map((s) => s.imdbId), ['tt1', 'tt2']);
    expect(afterManual.nextPage, 8);
    expect(afterManual.pausedAfterFiltered, isFalse);

    // Page 8 has new hidden 'anime8' (continues to page 9), page 9 repeats ['tt2', 'anime8'] -> stops!
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    final ended = container.read(browseProvider(_showsBrowse)).requireValue;
    expect(ended.hasMore, isFalse);
    expect(ended.pausedAfterFiltered, isFalse);
  });

  testWidgets('BrowseEndListener resumes pagination on short grid with unchanged scroll extent when recheckKey updates', (tester) async {
    var nearEndCalls = 0;
    Widget harness(Object key) => Directionality(
      textDirection: TextDirection.ltr,
      child: SizedBox(
        width: 400,
        height: 600,
        child: BrowseEndListener(
          ahead: (_) => 300,
          recheckKey: key,
          onNearEnd: () => nearEndCalls++,
          child: ListView(children: const [SizedBox(height: 100)]),
        ),
      ),
    );

    await tester.pumpWidget(harness('epoch-1'));
    await tester.pump();
    final initialCalls = nearEndCalls;
    expect(initialCalls, greaterThan(0));

    // Rebuilding with the SAME recheckKey must not trigger redundant near-end calls.
    await tester.pumpWidget(harness('epoch-1'));
    await tester.pump();
    expect(nearEndCalls, initialCalls);

    // Updating recheckKey with the exact same short scroll extent MUST re-check and call onNearEnd.
    await tester.pumpWidget(harness('epoch-2'));
    await tester.pump();
    expect(nearEndCalls, initialCalls + 1);
  });

  test('pagination failure coalesces concurrent retry, drops stale retry on filter change, and prevents retry storm', () async {
    var hide = false;
    var failOldPage2 = true;
    var oldPage2Calls = 0;
    final oldRetryGate = Completer<BrowsePageChunk>();
    final container = ProviderContainer(
      overrides: [
        usesTmdbProvider.overrideWithValue(true),
        browseChunkFetchProvider.overrideWithValue((q, page, maxScanPages) async {
          if (page == 1) {
            return (
              items: [showItem(hide ? 'tt_new_1' : 'tt_old_1')],
              nextPage: 2,
              filteredOut: hide ? 1 : 0,
              scannedPages: 1,
              rawIds: [hide ? 'tt_new_1' : 'tt_old_1'],
            );
          }
          if (!hide) {
            oldPage2Calls++;
            if (failOldPage2) {
              failOldPage2 = false;
              throw StateError('transient');
            }
            return oldRetryGate.future;
          }
          return (
            items: [showItem('tt_new_2')],
            nextPage: null,
            filteredOut: 0,
            scannedPages: 1,
            rawIds: const ['tt_new_2'],
          );
        }),
      ],
    );
    addTearDown(container.dispose);
    final sub = container.listen(browseProvider(_showsBrowse), (_, _) {});
    addTearDown(sub.close);

    await container.read(browseProvider(_showsBrowse).future);
    // Page 2 fails once: keeps tt_old_1 and nextPage 2.
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    expect(oldPage2Calls, 1);
    expect(container.read(browseProvider(_showsBrowse)).requireValue.nextPage, 2);

    // Automatic loadMore must NOT fire a retry storm after a pagination failure.
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    expect(oldPage2Calls, 1, reason: 'automatic loadMore must not retry-storm after failure');

    // Manual retry starts; a second concurrent manual retry while running is coalesced.
    final pendingRetry = container.read(browseProvider(_showsBrowse).notifier).loadMoreManually();
    await container.read(browseProvider(_showsBrowse).notifier).loadMoreManually();
    expect(oldPage2Calls, 2, reason: 'concurrent retry while running must be coalesced');

    // Filter changes while manual retry is pending, and the new filter loads page 1 + page 2.
    hide = true;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    await container.read(browseProvider(_showsBrowse).future);
    await container.read(browseProvider(_showsBrowse).notifier).loadMore();
    expect(
      container.read(browseProvider(_showsBrowse)).requireValue.items.cast<ShowItem>().map((s) => s.imdbId),
      ['tt_new_1', 'tt_new_2'],
    );

    // Stale manual retry completes AFTER the newer successful request: must be ignored.
    oldRetryGate.complete((
      items: [showItem('tt_stale_retry')],
      nextPage: null,
      filteredOut: 0,
      scannedPages: 1,
      rawIds: const ['tt_stale_retry'],
    ));
    await pendingRetry;
    expect(
      container.read(browseProvider(_showsBrowse)).requireValue.items.cast<ShowItem>().map((s) => s.imdbId),
      ['tt_new_1', 'tt_new_2'],
    );
  });

  testWidgets('DesktopBrowseScreen hides obsolete results on failed refresh and recovers from short-grid pagination failure', (
    tester,
  ) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(1280, 900);
    addTearDown(tester.view.reset);

    var hide = false;
    var failPage1 = false;
    Completer<BrowsePageChunk>? pendingPage1;
    var page2Calls = 0;
    var failPage2Once = true;

    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: [
          usesTmdbProvider.overrideWithValue(true),
          libraryProvider.overrideWith(_EmptyLibrary.new),
          genresProvider.overrideWith((ref, kind) async => const []),
          yearsProvider.overrideWith((ref, kind) async => const []),
          studiosProvider.overrideWith((ref, kind) async => const []),
          browseChunkFetchProvider.overrideWithValue((q, page, maxScanPages) async {
            if (page == 1) {
              if (pendingPage1 case final gate?) return gate.future;
              if (failPage1) throw Exception('offline');
              if (!hide) {
                return (
                  items: [showItem('tt_anime', 'OldAnime')],
                  nextPage: null,
                  filteredOut: 0,
                  scannedPages: 1,
                  rawIds: const ['tt_anime'],
                );
              }
              return (
                items: [showItem('tt_live_1', 'LiveShow 1')],
                nextPage: 2,
                filteredOut: 1,
                scannedPages: 1,
                rawIds: const ['tt_anime', 'tt_live_1'],
              );
            }
            page2Calls++;
            if (failPage2Once) {
              failPage2Once = false;
              throw StateError('transient');
            }
            return (
              items: [showItem('tt_live_2', 'LiveShow 2')],
              nextPage: null,
              filteredOut: 0,
              scannedPages: 1,
              rawIds: const ['tt_live_2'],
            );
          }),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: const Scaffold(body: DesktopBrowseScreen(kind: BrowseKind.shows)),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('OldAnime'), findsOneWidget);

    // Enable Hide anime while offline: OldAnime must disappear and Retry must show.
    final container = ProviderScope.containerOf(tester.element(find.byType(DesktopBrowseScreen)), listen: false);
    hide = true;
    failPage1 = true;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    await tester.pumpAndSettle();
    expect(find.text('OldAnime'), findsNothing);
    expect(find.text('Retry'), findsOneWidget);

    // Tap Retry while response is pending: must show loading and NEVER flash OldAnime back.
    final retryGate = Completer<BrowsePageChunk>();
    failPage1 = false;
    pendingPage1 = retryGate;
    await tester.tap(find.text('Retry'));
    await tester.pump();
    expect(find.text('OldAnime'), findsNothing);
    expect(find.byType(CircularProgressIndicator), findsOneWidget);

    // Complete Retry: page 1 succeeds, auto page 2 fails once -> footer Retry appears.
    pendingPage1 = null;
    retryGate.complete((
      items: [showItem('tt_live_1', 'LiveShow 1')],
      nextPage: 2,
      filteredOut: 1,
      scannedPages: 1,
      rawIds: const ['tt_anime', 'tt_live_1'],
    ));
    await tester.pumpAndSettle();
    expect(find.text('LiveShow 1'), findsOneWidget);
    expect(page2Calls, 1);
    expect(find.text('Retry'), findsOneWidget, reason: 'short desktop grid must expose Retry after pagination failure');

    // Tap pagination Retry: appends LiveShow 2 cleanly.
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(page2Calls, 2);
    expect(find.text('LiveShow 2'), findsOneWidget);
    expect(find.text('Retry'), findsNothing);

    // Same-config refresh must keep showing current results without flickering to a spinner.
    final sameConfigGate = Completer<BrowsePageChunk>();
    pendingPage1 = sameConfigGate;
    container.invalidate(browseProvider(_showsBrowse));
    await tester.pump();
    expect(find.text('LiveShow 1'), findsOneWidget);
    expect(find.text('LiveShow 2'), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsNothing);
    pendingPage1 = null;
    sameConfigGate.complete((
      items: [showItem('tt_live_1', 'LiveShow 1'), showItem('tt_live_2', 'LiveShow 2')],
      nextPage: null,
      filteredOut: 1,
      scannedPages: 1,
      rawIds: const ['tt_anime', 'tt_live_1', 'tt_live_2'],
    ));
    await tester.pumpAndSettle();
  });

  testWidgets('MobileBrowseScreen hides obsolete results on failed refresh and recovers from short-grid pagination failure', (
    tester,
  ) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(393, 852);
    addTearDown(tester.view.reset);

    var hide = false;
    var failPage1 = false;
    var page2Calls = 0;
    var failPage2Once = true;

    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: [
          usesTmdbProvider.overrideWithValue(true),
          libraryProvider.overrideWith(_EmptyLibrary.new),
          genresProvider.overrideWith((ref, kind) async => const []),
          yearsProvider.overrideWith((ref, kind) async => const []),
          studiosProvider.overrideWith((ref, kind) async => const []),
          browseChunkFetchProvider.overrideWithValue((q, page, maxScanPages) async {
            if (page == 1) {
              if (failPage1) throw Exception('offline');
              if (!hide) {
                return (
                  items: [showItem('tt_anime', 'OldAnime')],
                  nextPage: null,
                  filteredOut: 0,
                  scannedPages: 1,
                  rawIds: const ['tt_anime'],
                );
              }
              return (
                items: [showItem('tt_live_1', 'LiveShow 1')],
                nextPage: 2,
                filteredOut: 1,
                scannedPages: 1,
                rawIds: const ['tt_anime', 'tt_live_1'],
              );
            }
            page2Calls++;
            if (failPage2Once) {
              failPage2Once = false;
              throw StateError('transient');
            }
            return (
              items: [showItem('tt_live_2', 'LiveShow 2')],
              nextPage: null,
              filteredOut: 0,
              scannedPages: 1,
              rawIds: const ['tt_live_2'],
            );
          }),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: const Scaffold(body: MobileBrowseScreen(kind: BrowseKind.shows)),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('OldAnime'), findsOneWidget);

    final container = ProviderScope.containerOf(tester.element(find.byType(MobileBrowseScreen)), listen: false);
    hide = true;
    failPage1 = true;
    container.read(seriesFilterRevisionProvider.notifier).bump();
    await tester.pumpAndSettle();
    expect(find.text('OldAnime'), findsNothing);
    expect(find.text('Retry'), findsOneWidget);

    failPage1 = false;
    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(find.text('LiveShow 1'), findsOneWidget);
    expect(page2Calls, 1);
    expect(find.text('Retry'), findsOneWidget, reason: 'short mobile grid must expose Retry after pagination failure');

    await tester.tap(find.text('Retry'));
    await tester.pumpAndSettle();
    expect(page2Calls, 2);
    expect(find.text('LiveShow 2'), findsOneWidget);
    expect(find.text('Retry'), findsNothing);
  });
}

class _EmptyLibrary extends LibraryNotifier {
  @override
  LibraryState build() => const LibraryState();
}

class _MutableBool {
  _MutableBool(this.value);
  bool value;
  void set(ProviderContainer container, bool next) {
    value = next;
    container.invalidate(_testTmdbToggleProvider(this));
  }
}

final _testTmdbToggleProvider = Provider.family<bool, _MutableBool>((ref, box) => box.value);
