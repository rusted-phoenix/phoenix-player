import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart' show debugDefaultTargetPlatformOverride;
import 'package:flutter/rendering.dart' show RenderParagraph;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/app.dart' show phoenixTheme;
import 'package:phoenix/app/double_click.dart' show debugDoubleClickTime;
import 'package:phoenix/features/browse/application/library_providers.dart'
    show AppSettings, SettingsNotifier, settingsProvider, cacheStatsProvider, RecommendationFeedback, recommendationFeedbackProvider, LibraryLearnedNotifier, libraryLearnedProvider, LibraryProgressNotifier, libraryProgressProvider, recommendedMoviesProvider, recommendedShowsProvider, hasTasteHistoryProvider, similarMoviesProvider, similarShowsProvider;
import 'package:phoenix/features/browse/application/pick_activity.dart';
import 'package:phoenix/features/browse/application/release.dart';
import 'package:phoenix/features/recommendations/application/recommendation_editor.dart';
import 'package:phoenix/features/recommendations/data/recommendation_api.dart';
import 'package:phoenix/features/recommendations/presentation/recommendations_section.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/discover.dart' show LibraryProgress;
import 'package:phoenix/src/rust/api/recommendations.dart';
import 'package:phoenix/src/rust/api/types.dart' show CacheStatsItem, MovieItem, ReleaseItem;
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_glass.dart';
import 'package:phoenix/ui/theme/phoenix_image.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart' show PhoenixTextField;
import 'package:phoenix/ui/tv/tv_settings_screen.dart';
import 'package:phoenix/ui/mobile/mobile_settings_sections.dart';
import 'package:phoenix/ui/mobile/mobile_widgets.dart' show kMobilePagePadding;
import 'package:phoenix/ui/tv/tv_recommendations_section.dart';

import 'support/clicks.dart';
import 'support/focused_row.dart';
import 'support/text_check.dart';
import 'support/title_app.dart' show loadRealFont;

const _std = RecWeights(themes: 2, genres: 2, makers: 2, cast: 2, era: 2, rating: 2, familiarity: 0, recency: 0);

RecPreferences _prefs({int revision = 0, RecWeights shared = _std, RecWeights? movies, bool hideAnime = true}) =>
    RecPreferences(
      revision: revision,
      shared: shared,
      movies: movies,
      intoMovies: 2,
      intoShows: 2,
      pinned: const [],
      ignored: const [],
      hideAnime: hideAnime,
    );

/// Records calls; preview answers can be held back to test ordering.
class _Learned extends LibraryLearnedNotifier {
  @override
  int build() => 0;

  void more() => state++;
}

class _Progress extends LibraryProgressNotifier {
  _Progress(this.value);

  final LibraryProgress? value;

  @override
  LibraryProgress? build() => value;
}

class _FakeApi implements RecommendationApi {
  RecPreferences saved = _prefs();
  final begins = <(bool isShow, bool allowNetwork)>[];
  final previews = <(int handle, RecPreferences draft, int request)>[];
  final ended = <int>[];
  final applied = <RecPreferences>[];
  int historyCalls = 0;
  int summaryCalls = 0;
  String applyStatus = 'saved';
  Completer<void>? applying;
  int expiries = 0;
  int forgets = 0;
  bool forgetFails = false;
  Completer<void>? forgetting;
  String? poster;

  /// Home hasn't found any titles yet, or there is nothing watched either.
  bool cold = false;
  bool nothingWatched = false;
  int _handles = 0;

  /// When set, previews for these call indices (1-based) wait on the completer.
  final held = <int, Completer<void>>{};
  /// When set, `begin` for these call indices (1-based) waits on the completer.
  final heldBegins = <int, Completer<void>>{};

  List<RecHistoryItem> historyItems = const [
    RecHistoryItem(
      imdbId: 'tt0000001',
      title: 'Starlight',
      isShow: false,
      knownKind: true,
      origin: 'favorite',
      activityAt: 1000,
      action: 'normal',
      hidden: false,
      availableLocally: true,
    ),
    RecHistoryItem(
      imdbId: 'tt0000002',
      title: 'Orbit Nine',
      isShow: true,
      knownKind: true,
      origin: 'watched',
      activityAt: 900,
      action: 'normal',
      hidden: true,
      availableLocally: true,
    ),
  ];

  RecPreview _preview(int handle, int request, String id, {String status = 'ok'}) => RecPreview(
    handle: handle,
    request: request,
    status: status,
    picks: [
      if (!cold && !nothingWatched) RecPreviewPick(
        movie: MovieItem(
          imdbId: 'tt9000001',
          title: 'Alpha $id',
          year: 2018,
          poster: poster,
          synopsis: '',
          genres: const ['Sci-Fi'],
          directors: const [],
          cast: const [],
          sources: const [],
        ),
        reasonKind: 'genres',
        reasonValues: [id],
      ),
    ],
    historySelected: 3,
    historyProfiled: 3,
    historyConsidered: nothingWatched ? 0 : 5,
    historyEligible: 4,
    historyUnavailable: 0,
    historyPending: 1,
    candidates: cold || nothingWatched ? 0 : 10,
  );

  bool writable = true;

  @override
  RecSettingsInfo settings() => RecSettingsInfo(
    schema: 1,
    saved: saved,
    defaults: _prefs(),
    maxLevel: 4,
    maxShift: 2,
    maxPinsPerKind: 8,
    writable: writable,
  );

  @override
  Future<RecApplyOutcome> apply(int expectedRevision, RecPreferences draft) async {
    applied.add(draft);
    if (applying != null) await applying!.future;
    if (applyStatus == 'error') throw StateError('write failed');
    if (applyStatus == 'invalid') return RecApplyOutcome(status: 'invalid', current: saved);
    if (applyStatus == 'conflict') {
      saved = _prefs(revision: saved.revision + 5);
      return RecApplyOutcome(status: 'conflict', current: saved);
    }
    saved = RecPreferences(
      revision: expectedRevision + 1,
      shared: draft.shared,
      movies: draft.movies,
      shows: draft.shows,
      intoMovies: draft.intoMovies,
      intoShows: draft.intoShows,
      pinned: draft.pinned,
      ignored: draft.ignored,
      hideAnime: draft.hideAnime,
    );
    return RecApplyOutcome(status: 'saved', current: saved);
  }

  @override
  Future<RecPreview> begin({required bool isShow, bool allowNetwork = false}) async {
    begins.add((isShow, allowNetwork));
    final handle = ++_handles;
    final wait = heldBegins[handle];
    if (wait != null) await wait.future;
    return _preview(handle, 0, 'saved$handle');
  }

  @override
  Future<RecPreview> preview(int handle, RecPreferences draft, int request) async {
    previews.add((handle, draft, request));
    final callIndex = previews.length;
    final wait = held[callIndex] ?? held[request];
    if (wait != null) await wait.future;
    if (callIndex <= expiries) return _preview(handle, request, '', status: 'expired');
    return _preview(handle, request, 'draft$callIndex');
  }

  @override
  void end(int handle) => ended.add(handle);

  @override
  Future<void> forgetSeenPicks() async {
    forgets++;
    if (forgetting != null) await forgetting!.future;
    if (forgetFails) throw StateError('write failed');
  }

  @override
  Future<RecHistorySummary> historySummary({
    List<String>? draftPinned,
    List<String>? draftIgnored,
  }) async {
    summaryCalls++;
    final pinned = (draftPinned ?? saved.pinned).toSet();
    final ignored = (draftIgnored ?? saved.ignored).toSet();
    var pinnedMovies = 0;
    var pinnedShows = 0;
    for (final h in historyItems) {
      if (ignored.contains(h.imdbId) || !pinned.contains(h.imdbId)) continue;
      if (h.isShow) {
        pinnedShows++;
      } else {
        pinnedMovies++;
      }
    }
    return RecHistorySummary(
      pinnedMovies: pinnedMovies,
      pinnedShows: pinnedShows,
      ignoredTotal: ignored.length,
      libraryTotal: historyItems.length,
    );
  }

  @override
  Future<RecHistoryPage> history({
    String query = '',
    String kind = 'all',
    String action = 'all',
    int cursor = 0,
    int pageSize = 25,
    List<String>? draftPinned,
    List<String>? draftIgnored,
  }) async {
    historyCalls++;
    final pinned = (draftPinned ?? saved.pinned).toSet();
    final ignored = (draftIgnored ?? saved.ignored).toSet();
    final items = <RecHistoryItem>[];
    var pinnedMovies = 0;
    var pinnedShows = 0;
    for (final h in historyItems) {
      final act = ignored.contains(h.imdbId)
          ? 'ignore'
          : pinned.contains(h.imdbId)
          ? 'pin'
          : 'normal';
      if (act == 'pin') {
        if (h.isShow) {
          pinnedShows++;
        } else {
          pinnedMovies++;
        }
      }
      final updated = RecHistoryItem(
        imdbId: h.imdbId,
        title: h.title,
        isShow: h.isShow,
        knownKind: h.knownKind,
        origin: h.origin,
        activityAt: h.activityAt,
        action: act,
        hidden: h.hidden,
        availableLocally: h.availableLocally,
      );
      if (query.isNotEmpty &&
          !updated.title.toLowerCase().contains(query.toLowerCase()) &&
          !updated.imdbId.toLowerCase().contains(query.toLowerCase())) {
        continue;
      }
      if (kind == 'movie' && updated.isShow) continue;
      if (kind == 'show' && !updated.isShow) continue;
      if (action != 'all' && updated.action != action) continue;
      items.add(updated);
    }
    // Like the bridge: at most 100 titles per answer.
    final page = items.skip(cursor).take(pageSize.clamp(1, 100)).toList();
    final next = cursor + page.length;
    return RecHistoryPage(
      items: page,
      total: items.length,
      nextCursor: next < items.length ? next : null,
      pinnedMovies: pinnedMovies,
      pinnedShows: pinnedShows,
      ignoredTotal: ignored.length,
      libraryTotal: historyItems.length,
    );
  }
}

/// A library of [count] titles, newest first: every third is a series.
List<RecHistoryItem> _library(int count) => [
  for (var i = 1; i <= count; i++)
    RecHistoryItem(
      imdbId: 'tt${i.toString().padLeft(7, '0')}',
      title: 'Title $i',
      isShow: i % 3 == 0,
      knownKind: true,
      origin: 'watched',
      activityAt: 100000 - i,
      action: 'normal',
      hidden: false,
      availableLocally: true,
    ),
];

Future<void> _settle() => Future<void>.delayed(const Duration(milliseconds: 320));

(ProviderContainer, _FakeApi) _container([_FakeApi? api]) {
  final fake = api ?? _FakeApi();
  final c = ProviderContainer(overrides: [recommendationApiProvider.overrideWithValue(fake)]);
  c.listen(recommendationEditorProvider, (_, _) {});
  return (c, fake);
}

void main() {
  test('edits stay a draft and a burst of edits makes one preview', () async {
    final (c, api) = _container();
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);
    expect(c.read(recommendationEditorProvider).dirty, isFalse);

    editor.setLevel(RecSignal.themes, 4);
    editor.setLevel(RecSignal.cast, 0);
    expect(c.read(recommendationEditorProvider).dirty, isTrue);
    await _settle();

    expect(api.previews, hasLength(1));
    expect(api.previews.single.$2.shared.themes, 4);
    expect(api.previews.single.$2.shared.cast, 0);
    expect(api.applied, isEmpty, reason: 'nothing is saved before Apply');
  });

  test('an older preview answering late does not replace a newer one (bounded concurrency)', () async {
    final api = _FakeApi()..held[1] = Completer<void>();
    final (c, _) = _container(api);
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);

    editor.setLevel(RecSignal.themes, 4);
    await _settle(); // call 1 in flight, held
    editor.setLevel(RecSignal.themes, 0);
    await _settle(); // queued behind call 1 (bounded concurrency: at most 1 running)
    expect(api.previews, hasLength(1));

    api.held[1]!.complete();
    await Future<void>.delayed(const Duration(milliseconds: 20));
    expect(api.previews, hasLength(2));
    expect(api.previews.last.$2.shared.themes, 0);
    expect(c.read(recommendationEditorProvider).preview?.picks.single.reasonValues, ['draft2']);
  });

  test('R3: stale initial open cannot overwrite the latest movie preview after Movies -> Series -> Movies', () async {
    final api = _FakeApi()..heldBegins[1] = Completer<void>();
    final (c, _) = _container(api);
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);

    await editor.setPreviewShows(true);
    await editor.setPreviewShows(false);
    expect(c.read(recommendationEditorProvider).preview?.handle, 3);

    api.heldBegins[1]!.complete();
    await Future<void>.delayed(Duration.zero);
    expect(c.read(recommendationEditorProvider).preview?.handle, 3);
    expect(api.ended, contains(1), reason: 'superseded handle 1 must be closed');
  });

  test('R3: a pending draft response completing after Apply cannot overwrite the applied baseline', () async {
    final api = _FakeApi()..held[1] = Completer<void>();
    final (c, _) = _container(api);
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);

    editor.setLevel(RecSignal.themes, 4);
    await _settle(); // draft call 1 held on handle 1
    await editor.apply();
    await Future<void>.delayed(Duration.zero);
    expect(c.read(recommendationEditorProvider).preview?.handle, 2);

    api.held[1]!.complete();
    await Future<void>.delayed(Duration.zero);
    expect(c.read(recommendationEditorProvider).preview?.handle, 2);
  });

  test('R5: opening, switching tabs and Apply stay cache-only; only Refresh allows network', () async {
    final (c, api) = _container();
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);

    expect(api.begins, [(false, false)]);
    await editor.setPreviewShows(true);
    expect(api.begins.last, (true, false));
    editor.setLevel(RecSignal.themes, 3);
    await editor.apply();
    await Future<void>.delayed(Duration.zero);
    expect(api.begins.last, (true, false));
    expect(api.begins.every((b) => !b.$2), isTrue);

    await editor.refreshPreview();
    expect(api.begins.last, (true, true));
  });

  test('Apply saves, bumps the Home revision and clears the draft', () async {
    final (c, api) = _container();
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);
    final before = c.read(recommendationPreferencesRevisionProvider);

    editor.setLevel(RecSignal.genres, 3);
    await editor.apply();

    final s = c.read(recommendationEditorProvider);
    expect(api.applied.single.shared.genres, 3);
    expect(s.notice, 'saved');
    expect(s.dirty, isFalse);
    expect(s.info!.saved.revision, 1);
    expect(c.read(recommendationPreferencesRevisionProvider), before + 1);
  });

  test('Apply refreshes only More Like This rows with changed tie-breaks or filters', () async {
    var movies = 0, shows = 0;
    final c = ProviderContainer(overrides: [
      recommendationApiProvider.overrideWithValue(_FakeApi()),
      similarMoviesProvider.overrideWith((ref, id) async {
        movies++;
        return const [];
      }),
      similarShowsProvider.overrideWith((ref, id) async {
        shows++;
        return const [];
      }),
    ]);
    addTearDown(c.dispose);
    c.listen(recommendationEditorProvider, (_, _) {});
    c.listen(similarMoviesProvider('tt0000001'), (_, _) {});
    c.listen(similarShowsProvider('tt0000002'), (_, _) {});
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);
    Future<void> applyAndCheck(int expectedMovies, int expectedShows) async {
      await editor.apply();
      await c.pump();
      expect((movies, shows), (expectedMovies, expectedShows));
    }

    editor.setLevel(RecSignal.era, 4);
    editor.setFamiliarity(2);
    editor.setRecency(-2);
    editor.setIntoShows(4);
    editor.setIntoMovies(0);
    await applyAndCheck(1, 1);
    editor.setScope(RecScope.movies);
    editor.setLevel(RecSignal.cast, 4);
    await applyAndCheck(2, 1);
    editor.setScope(RecScope.shared);
    editor.setLevel(RecSignal.rating, 4);
    await applyAndCheck(2, 2);
    editor.setHideAnime(false);
    await applyAndCheck(2, 3);
    editor.setTitleAction('tt0000003', 'ignore');
    await applyAndCheck(3, 4);
  });

  test('a conflict keeps the draft and takes the newer revision', () async {
    final api = _FakeApi()..applyStatus = 'conflict';
    final (c, _) = _container(api);
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);
    final before = c.read(recommendationPreferencesRevisionProvider);

    editor.setLevel(RecSignal.era, 0);
    await editor.apply();

    final s = c.read(recommendationEditorProvider);
    expect(s.notice, 'conflict');
    expect(s.draft!.shared.era, 0);
    expect(s.draft!.revision, 5);
    expect(s.dirty, isTrue);
    expect(c.read(recommendationPreferencesRevisionProvider), before);
  });

  for (final outcome in ['conflict', 'invalid', 'error']) {
    test('Apply $outcome while a draft is ranking leaves Refresh usable', () async {
      final api = _FakeApi()..applyStatus = outcome;
      api.held[1] = Completer<void>();
      final (c, _) = _container(api);
      addTearDown(c.dispose);
      await Future<void>.delayed(Duration.zero);
      final editor = c.read(recommendationEditorProvider.notifier);
      editor.setLevel(RecSignal.themes, 4);
      await _settle();
      expect(api.previews, hasLength(1));
      await editor.apply();
      api.held[1]!.complete();
      await _settle();
      final state = c.read(recommendationEditorProvider);
      expect(state.dirty, isTrue);
      expect(state.previewBusy, isFalse);
      expect(state.notice, outcome);
      expect(api.previews, hasLength(2));
      expect(api.begins.every((b) => !b.$2), isTrue);
    });
  }

  test('persistent expiry reopens once and a manual refresh can recover', () async {
    final (c, api) = _container(_FakeApi()..expiries = 5);
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);
    editor.setLevel(RecSignal.themes, 4);
    await _settle();
    expect(api.begins, hasLength(2));
    expect(api.ended, [1, 2]);
    expect(c.read(recommendationEditorProvider).previewBusy, isFalse);
    api.expiries = 0;
    await editor.refreshPreview();
    await _settle();
    expect(c.read(recommendationEditorProvider).preview?.handle, 3);
  });

  test('preview counts changes below the first six and distinguishes moves from new picks', () {
    final api = _FakeApi();
    final preview = api._preview(1, 1, 'draft');
    final state = RecEditorState(
      info: api.settings(),
      draft: _prefs(shared: withSignal(_std, RecSignal.era, 4)),
      preview: preview,
      baselineIds: [for (var i = 1; i <= 9; i++) 'tt900000$i'],
    );
    final picks = [
      for (final n in [1, 2, 3, 4, 5, 6, 9, 8, 0])
        RecPreviewPick(
          movie: MovieItem(
            imdbId: 'tt900000$n',
            title: 'Film $n',
            synopsis: '',
            genres: const [],
            directors: const [],
            cast: const [],
            sources: const [],
          ),
          reasonKind: 'genres',
          reasonValues: const [],
        ),
    ];
    expect(state.previewChanges(picks), (added: 1, moved: 1));
    expect(state.rankDelta('tt9000009', 0), 8);
    expect(state.rankDelta('tt9000000', 0), 0);
    expect(state.copyWith(previewBusy: true).previewChanges(picks), isNull);
    expect(state.copyWith(draft: _prefs()).previewChanges(picks), isNull);
  });

  test('changing the edit scope previews the corresponding picks from cache', () async {
    final (c, api) = _container();
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);
    editor.setScope(RecScope.shows);
    editor.setLevel(RecSignal.era, 4);
    await _settle();
    expect(c.read(recommendationEditorProvider).previewShows, isTrue);
    expect(api.previews.last.$2.shows?.era, 4);
    editor.setScope(RecScope.shared);
    expect(c.read(recommendationEditorProvider).previewShows, isTrue);
    editor.setScope(RecScope.movies);
    await _settle();
    expect(c.read(recommendationEditorProvider).previewShows, isFalse);
    expect(api.begins, [(false, false), (true, false), (false, false)]);
  });

  test('one-way influences and series filtering preview the affected row from cache', () async {
    final (c, api) = _container();
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);
    editor.setIntoShows(4);
    await _settle();
    expect(c.read(recommendationEditorProvider).previewShows, isTrue);
    expect(api.previews.last.$2.intoShows, 4);
    editor.setIntoMovies(0);
    await _settle();
    expect(c.read(recommendationEditorProvider).previewShows, isFalse);
    expect(api.previews.last.$2.intoMovies, 0);
    editor.setHideAnime(false);
    await _settle();
    expect(api.begins, [(false, false), (true, false), (false, false), (true, false)]);
    expect(api.previews.last.$2.hideAnime, isFalse);
  });

  test('All picks explains which rows still follow the shared settings', () {
    final (c, _) = _container();
    addTearDown(c.dispose);
    final editor = c.read(recommendationEditorProvider.notifier);
    final l = AppLocalizationsEn();
    String? hint() => recScopeHint(l, c.read(recommendationEditorProvider).draft!, RecScope.shared);
    expect(hint(), isNull);
    editor.setScope(RecScope.shows);
    editor.setLevel(RecSignal.rating, 3);
    expect(hint(), l.recSharedMoviesOnly);
    editor.setScope(RecScope.movies);
    editor.setLevel(RecSignal.era, 4);
    expect(hint(), l.recSharedNeither);
    editor.setScope(RecScope.shows);
    editor.followShared();
    expect(hint(), l.recSharedSeriesOnly);
  });

  test('a shared change previews the row still following shared settings', () async {
    final (c, _) = _container();
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);
    editor.setScope(RecScope.movies);
    editor.setLevel(RecSignal.cast, 4);
    editor.setScope(RecScope.shared);
    editor.setRecency(1);
    expect(c.read(recommendationEditorProvider).previewShows, isTrue);
    editor.setScope(RecScope.movies);
    await editor.setPreviewShows(true);
    editor.setFamiliarity(1);
    expect(c.read(recommendationEditorProvider).previewShows, isFalse);
  });

  test('selecting the current level leaves the row following shared settings', () {
    final (c, _) = _container();
    addTearDown(c.dispose);
    final editor = c.read(recommendationEditorProvider.notifier);
    editor.setScope(RecScope.movies);
    editor.setLevel(RecSignal.cast, _std.cast);
    expect(c.read(recommendationEditorProvider).draft!.movies, isNull);
    expect(c.read(recommendationEditorProvider).dirty, isFalse);
  });

  test('a movies edit starts an override that can follow shared again', () async {
    final (c, _) = _container();
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);

    editor.setScope(RecScope.movies);
    editor.setLevel(RecSignal.rating, 4);
    var d = c.read(recommendationEditorProvider).draft!;
    expect(d.movies?.rating, 4);
    expect(d.movies?.themes, 2, reason: 'the override starts from the shared values');
    expect(d.shared.rating, 2);

    editor.followShared();
    d = c.read(recommendationEditorProvider).draft!;
    expect(d.movies, isNull);
    expect(c.read(recommendationEditorProvider).dirty, isFalse);
  });

  test('restore defaults is staged and cancel drops the draft', () async {
    final api = _FakeApi()..saved = _prefs(revision: 3, shared: withSignal(_std, RecSignal.cast, 0));
    final (c, _) = _container(api);
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);

    editor.restoreDefaults();
    var s = c.read(recommendationEditorProvider);
    expect(s.draft!.shared.cast, 2);
    expect(s.draft!.revision, 3);
    expect(s.notice, 'restored');
    expect(api.applied, isEmpty);

    editor.cancel();
    s = c.read(recommendationEditorProvider);
    expect(s.draft!.shared.cast, 0);
    expect(s.dirty, isFalse);
  });

  test('ranks again, once, when a shown movie turns out not to be out yet', () async {
    for (final loading in [false, true]) {
      final api = _FakeApi();
      if (loading) api.heldBegins[1] = Completer();
      final (c, _) = _container(api);
      addTearDown(c.dispose);
      await Future<void>.delayed(Duration.zero);
      void learn(String id, int year) => c.read(freshReleasesProvider.notifier).note(
        MovieItem(
          imdbId: id,
          title: id,
          release: ReleaseItem(inTheMaking: false, outFrom: calendarDay(DateTime(year)), revision: year),
          synopsis: '',
          genres: const [],
          directors: const [],
          cast: const [],
          sources: const [],
        ),
      );
      learn('tt9000002', 2098);
      learn('tt9000001', 2098);
      api.heldBegins[1]?.complete();
      await _settle();
      expect(api.previews, hasLength(1), reason: 'loading: $loading');
      // The fake keeps it: that's the end of it, whatever else is heard.
      learn('tt9000001', 2099);
      await _settle();
      expect(api.previews, hasLength(1), reason: 'loading: $loading');
      expect(c.read(recommendationEditorProvider).preview!.picks, hasLength(1));
      expect(api.begins, [(false, false)], reason: 'nothing is looked up');
    }
  });

  test('closing the editor ends its preview', () async {
    final (c, api) = _container();
    await Future<void>.delayed(Duration.zero);
    c.dispose();
    expect(api.ended, [1]);
  });

  group('Forget seen picks', () {
    /// An open editor over a Home that counts how often its rows are ranked.
    (ProviderContainer, _FakeApi, List<String>, ProviderSubscription<RecEditorState>) open() {
      final api = _FakeApi();
      final ranked = <String>[];
      final c = ProviderContainer(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendedMoviesProvider.overrideWith((ref) async {
            ranked.add('movies');
            return const [];
          }),
          recommendedShowsProvider.overrideWith((ref) async {
            ranked.add('series');
            return const [];
          }),
        ],
      );
      addTearDown(c.dispose);
      c.listen(recommendedMoviesProvider, (_, _) {});
      c.listen(recommendedShowsProvider, (_, _) {});
      return (c, api, ranked, c.listen(recommendationEditorProvider, (_, _) {}));
    }

    test('ranks Home and the preview again and keeps the unsaved draft', () async {
      final (c, api, ranked, _) = open();
      await Future<void>.delayed(Duration.zero);
      final editor = c.read(recommendationEditorProvider.notifier);
      editor.setLevel(RecSignal.genres, 4);
      await _settle();
      final seenBefore = pickActivity.generation;
      ranked.clear();
      api.begins.clear();

      await editor.forgetSeenPicks();
      await _settle();

      expect(api.forgets, 1);
      expect(ranked, unorderedEquals(['movies', 'series']));
      // From what is cached: nothing is looked up again.
      expect(api.begins, [(false, false)]);
      // Cards noted but not written yet are dropped too.
      expect(pickActivity.generation, greaterThan(seenBefore));
      final s = c.read(recommendationEditorProvider);
      expect(s.seenPicks, SeenPicks.forgotten);
      expect(s.draft!.shared.genres, 4);
      expect(s.dirty, isTrue);
      expect(api.applied, isEmpty);
    });

    test('says when it failed, leaves Home alone and works the next time', () async {
      final (c, api, ranked, _) = open();
      await Future<void>.delayed(Duration.zero);
      final editor = c.read(recommendationEditorProvider.notifier);
      ranked.clear();

      api.forgetFails = true;
      await editor.forgetSeenPicks();
      await Future<void>.delayed(Duration.zero);
      expect(c.read(recommendationEditorProvider).seenPicks, SeenPicks.failed);
      expect(ranked, isEmpty);

      api.forgetFails = false;
      await editor.forgetSeenPicks();
      expect(c.read(recommendationEditorProvider).seenPicks, SeenPicks.forgotten);
      expect(api.forgets, 2);
    });

    test('still ranks Home again when Settings closes before it is done', () async {
      final (c, api, ranked, settings) = open();
      await Future<void>.delayed(Duration.zero);
      ranked.clear();
      api.forgetting = Completer<void>();

      final forgetting = c.read(recommendationEditorProvider.notifier).forgetSeenPicks();
      await Future<void>.delayed(Duration.zero);
      settings.close();
      await Future<void>.delayed(Duration.zero);
      api.forgetting!.complete();
      await forgetting;
      await Future<void>.delayed(Duration.zero);

      expect(ranked, unorderedEquals(['movies', 'series']));
      // The closed editor lets go of its previews afterwards.
      expect(api.ended, unorderedEquals([for (var i = 1; i <= api.begins.length; i++) i]));
    });

    // The shared tracker keeps a future from the zone it is first used in; a
    // widget test's own zone is gone when the next test awaits it.
    setUp(() => pickActivity.generation);

    /// Lets the tracker's future and the widget test's own take turns.
    Future<void> settle(WidgetTester tester) async {
      for (var i = 0; i < 4; i++) {
        await tester.runAsync(() => Future<void>.delayed(Duration.zero));
        await tester.pump();
      }
    }

    Widget section(_FakeApi api, {required bool tv}) => ProviderScope(
      overrides: [
        recommendationApiProvider.overrideWithValue(api),
        recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
      ],
      child: MaterialApp(
        actions: tv ? tvAppActions : null,
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: Scaffold(
          body: SingleChildScrollView(
            child: tv ? const TvRecommendationsSection() : const RecommendationsSettingsSection(),
          ),
        ),
      ),
    );

    testWidgets('one press forgets them, without Apply', (tester) async {
      final api = _FakeApi();
      await tester.pumpWidget(section(api, tv: false));
      await tester.pumpAndSettle();
      final l = AppLocalizationsEn();
      // What is remembered, and for how long, is said before anything is pressed.
      expect(find.text(l.recSeenPicksDesc), findsOneWidget);

      await tester.ensureVisible(find.text(l.recSeenPicksForget));
      await tester.tap(find.text(l.recSeenPicksForget));
      await settle(tester);

      expect(api.forgets, 1);
      expect(api.applied, isEmpty);
      expect(find.text(l.recSeenPicksForgotten), findsOneWidget);
    });

    testWidgets('with the remote: OK forgets them and the row keeps the focus', (tester) async {
      debugTvUiOverride = true;
      addTearDown(() => debugTvUiOverride = null);
      final api = _FakeApi()..forgetting = Completer<void>();
      await tester.pumpWidget(section(api, tv: true));
      await tester.pumpAndSettle();
      final l = AppLocalizationsEn();
      // The whole description, not one shortened line.
      expect(tester.renderObject<RenderParagraph>(find.text(l.recSeenPicksDesc)).didExceedMaxLines, isFalse);

      final row = find.text(l.recSeenPicksForget);
      await tester.ensureVisible(row);
      bool focused() => Focus.of(tester.element(row)).hasPrimaryFocus;
      Focus.of(tester.element(row)).requestFocus();
      await tester.pumpAndSettle();
      expect(focused(), isTrue);

      await tester.sendKeyEvent(LogicalKeyboardKey.select);
      await settle(tester);
      expect(api.forgets, 1);
      expect(focused(), isTrue);
      // A second OK while it works does nothing.
      await tester.sendKeyEvent(LogicalKeyboardKey.select);
      await settle(tester);
      expect(api.forgets, 1);

      api.forgetting!.complete();
      await settle(tester);
      expect(focused(), isTrue);
      expect(api.applied, isEmpty);
      expect(find.text(l.recSeenPicksForgotten), findsOneWidget);
    });
  });

  testWidgets('the section shows all controls, coverage, history editor and restore confirmation', (tester) async {
    final api = _FakeApi()..saved = _prefs(revision: 1, shared: withSignal(_std, RecSignal.themes, 4));
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const Scaffold(
            body: SingleChildScrollView(child: SizedBox(width: 960, child: RecommendationsSettingsSection())),
          ),
        ),
      ),
    );
    await tester.pump();
    await tester.pump();
    final l = AppLocalizationsEn();
    for (final label in [
      l.recSignalThemes,
      l.recSignalGenres,
      l.recSignalMakers,
      l.recSignalCast,
      l.recSignalEra,
      l.recSignalRating,
      l.recFamiliarity,
      l.recRecency,
      l.recIntoMovies,
      l.recIntoShows,
      l.recHistoryTitle,
    ]) {
      expect(find.text(label), findsOneWidget, reason: label);
    }
    expect(find.text(l.recPreviewCoveragePending(3, 4, 1)), findsOneWidget);

    FilledButton apply() => tester.widget<FilledButton>(find.widgetWithText(FilledButton, l.recApply));
    expect(apply().onPressed, isNull);

    // Open local History editor, pin a title, close, and verify Apply enables.
    await tester.ensureVisible(find.text(l.recHistoryManage));
    await tester.tap(find.text(l.recHistoryManage));
    await tester.pumpAndSettle();
    expect(find.text('Starlight'), findsOneWidget);
    expect(find.text('Orbit Nine'), findsOneWidget);
    await tester.tap(find.text(l.recHistoryActionPin).first);
    await tester.pump();
    await tester.tap(find.byTooltip(l.close));
    await tester.pumpAndSettle();
    expect(apply().onPressed, isNotNull);

    // Restore defaults opens confirmation dialog with override counts.
    await tester.ensureVisible(find.text(l.recRestoreDefaults));
    await tester.tap(find.text(l.recRestoreDefaults));
    await tester.pumpAndSettle();
    expect(find.text(l.recRestoreConfirmTitle), findsOneWidget);
    expect(find.text(l.recRestoreConfirmBody(1, 1, 0)), findsOneWidget);
    await tester.tap(find.widgetWithText(FilledButton, l.recRestoreDefaults));
    await tester.pumpAndSettle();
    expect(find.text(l.recNoticeRestored), findsOneWidget);
    await tester.pump(const Duration(milliseconds: 300));
  });

  test('recency, cross-kind and pin/ignore actions stay in draft until Apply', () async {
    final (c, api) = _container();
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);

    editor.setRecency(2);
    editor.setIntoMovies(0);
    editor.setIntoShows(3);
    editor.setTitleAction('tt0000001', 'pin');
    editor.setTitleAction('tt0000002', 'ignore');
    final d = c.read(recommendationEditorProvider).draft!;
    expect(d.shared.recency, 2);
    expect(d.intoMovies, 0);
    expect(d.intoShows, 3);
    expect(d.pinned, ['tt0000001']);
    expect(d.ignored, ['tt0000002']);
    expect(api.applied, isEmpty);

    await editor.apply();
    expect(api.applied.single.shared.recency, 2);
    expect(api.applied.single.intoMovies, 0);
    expect(api.applied.single.pinned, ['tt0000001']);
    expect(api.applied.single.ignored, ['tt0000002']);
  });

  for (final tv in [false, true]) {
    testWidgets('uncached preview poster stays local (TV $tv)', (tester) async {
      final tmp = Directory.systemTemp.createTempSync('phoenix_poster');
      addTearDown(() => tmp.deleteSync(recursive: true));
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel('plugins.flutter.io/path_provider'), (_) async => tmp.path,
      );
      final api = _FakeApi()..poster = 'https://images.example.test/poster.jpg';
      await tester.pumpWidget(ProviderScope(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: Scaffold(body: SingleChildScrollView(
            child: tv ? const TvRecommendationsSection() : const RecommendationsSettingsSection(),
          )),
        ),
      ));
      await tester.pump();
      await tester.pump();
      expect(find.byType(PhoenixCachedPoster), findsOneWidget);
      expect(find.text('2018'), findsOneWidget);
      expect(find.byType(PhoenixNetworkImage), findsNothing);
      expect(api.begins, [(false, false)]);
    });
  }

  for (final tv in [false, true]) {
    for (final watched in [false, true]) {
      testWidgets('an empty preview says why (TV $tv, watched $watched)', (tester) async {
        final api = _FakeApi()
          ..cold = watched
          ..nothingWatched = !watched;
        await tester.pumpWidget(ProviderScope(
          overrides: [
            recommendationApiProvider.overrideWithValue(api),
            recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            home: Scaffold(body: SingleChildScrollView(
              child: tv ? const TvRecommendationsSection() : const RecommendationsSettingsSection(),
            )),
          ),
        ));
        await tester.pump();
        await tester.pump();
        final l = AppLocalizationsEn();
        expect(find.text(l.recPreviewCold), watched ? findsOneWidget : findsNothing);
        expect(find.text(l.recPreviewEmpty), watched ? findsNothing : findsOneWidget);
      });
    }
  }

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('$locale: every text of the recommendation settings on a phone can be read whole', (tester) async {
      await tester.runAsync(loadRealFont);
      debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
      addTearDown(tester.view.reset);
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      tester.view
        ..devicePixelRatio = 1
        ..physicalSize = const Size(360, 5000);
      tester.platformDispatcher.localesTestValue = [locale];
      final l = lookupAppLocalizations(locale);
      bool isTitle(String text) => ['Alpha', 'Starlight', 'Orbit'].any(text.startsWith);
      final problems = <String>[];
      await tester.pumpWidget(ProviderScope(
        overrides: [
          recommendationApiProvider.overrideWithValue(_FakeApi()),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: const Scaffold(body: SingleChildScrollView(child: RecommendationsSettingsSection())),
        ),
      ));
      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 1));
      problems.addAll(await textProblemsOnPhones(tester, 'settings', height: 5000, byDesign: isTitle));
      await tester.tap(find.text(l.recHistoryManage));
      await tester.pump(const Duration(seconds: 1));
      await tester.pump(const Duration(seconds: 1));
      problems.addAll(await textProblemsOnPhones(tester, 'history', byDesign: isTitle));
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 1));
      debugDefaultTargetPlatformOverride = null;
      expect(problems.join('\n'), isEmpty);
    });
  }

  testWidgets('preview posters are decoded at twice the width they are drawn at', (tester) async {
    for (final (width, dpr) in [(155.0, 1.0), (155.0, 1.5), (96.0, 2.0), (340.0, 3.0)]) {
      tester.view.devicePixelRatio = dpr;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(Directionality(
        textDirection: TextDirection.ltr,
        child: MediaQuery(
          data: MediaQueryData(devicePixelRatio: dpr),
          child: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(width: width, height: 60, child: PhoenixPosterFile(file: File('missing.jpg'))),
          ),
        ),
      ));
      final image = tester.widget<Image>(find.byType(Image)).image as ResizeImage;
      expect(image.width, greaterThanOrEqualTo(2 * width * dpr), reason: '$width at $dpr');
      expect(image.width, lessThan(2 * width * dpr + 60), reason: '$width at $dpr');
    }
  });

  testWidgets('the preview counts more titles as the library is looked up, and keeps the draft', (tester) async {
    final api = _FakeApi();
    final container = ProviderContainer(overrides: [
      recommendationApiProvider.overrideWithValue(api),
      recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
      libraryLearnedProvider.overrideWith(_Learned.new),
    ]);
    addTearDown(container.dispose);
    container.listen(recommendationEditorProvider, (_, _) {});
    await tester.pump();
    await tester.pump();
    expect(api.begins, [(false, false)]);
    container.read(recommendationEditorProvider.notifier).setTitleAction('tt0000001', 'pin');
    (container.read(libraryLearnedProvider.notifier) as _Learned).more();
    await tester.pump();
    expect(container.read(recommendationEditorProvider).preview, isNotNull, reason: 'no empty flash');
    await tester.pump(const Duration(seconds: 1));
    expect(api.begins, [(false, false), (false, false)]);
    expect(container.read(recommendationEditorProvider).draft!.pinned, ['tt0000001']);
    await tester.pump(const Duration(seconds: 1));
  });

  for (final (total, known, shown) in [(4, 3, 3), (4, 2, 3), (9, 7, 3)]) {
    testWidgets('the preview counts along with a lookup of the same titles ($known of $total)', (tester) async {
      // The fake preview knows 3 of 4 titles.
      final live = LibraryProgress(known: known, checked: known, total: total);
      await tester.pumpWidget(ProviderScope(
        overrides: [
          recommendationApiProvider.overrideWithValue(_FakeApi()),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
          libraryProgressProvider.overrideWith(() => _Progress(live)),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const Scaffold(
            body: SingleChildScrollView(child: SizedBox(width: 960, child: RecommendationsSettingsSection())),
          ),
        ),
      ));
      await tester.pump();
      await tester.pump();
      expect(find.text(AppLocalizationsEn().recPreviewCoveragePending(shown, 4, 1)), findsOneWidget);
    });
  }

  testWidgets('TV Recommendations section fits 540 dp and steps with Left/Right keys', (tester) async {
    tester.view.physicalSize = const Size(960, 540);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    final api = _FakeApi();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const Scaffold(
            body: SingleChildScrollView(child: TvRecommendationsSection()),
          ),
        ),
      ),
    );
    await tester.pump();
    await tester.pump();
    final l = AppLocalizationsEn();
    expect(find.text(l.recSignalThemes), findsOneWidget);
    expect(find.text(l.recRecency), findsOneWidget);
    expect(find.text(l.recIntoMovies), findsOneWidget);

    // Focus the Themes row and press Right to step from Standard (2) -> More (3).
    final themesFinder = find.text(l.recSignalThemes);
    final focusNode = Focus.of(tester.element(themesFinder));
    focusNode.requestFocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
    await tester.pump();
    // Apply row surfaces at the top immediately without traversing posters.
    expect(find.text(l.recApply), findsOneWidget);
    // R5 + R8: focusing/rendering TV Recommendations never requests network or scans full history pages.
    expect(api.begins.every((b) => !b.$2), isTrue);
    expect(api.historyCalls, 0);
    await tester.pump(const Duration(milliseconds: 300));
  });

  testWidgets('TV draft survives pane changes, blocks Back during Apply and exits once on Discard', (tester) async {
    debugTvUiOverride = true;
    addTearDown(() => debugTvUiOverride = null);
    tester.view.physicalSize = const Size(960, 540);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = _FakeApi();
    final nav = GlobalKey<NavigatorState>();
    await tester.pumpWidget(ProviderScope(
      overrides: [
        settingsProvider.overrideWith(_MemorySettings.new),
        cacheStatsProvider.overrideWith((ref) async => const CacheStatsItem(path: '/cache', sizeBytes: 0)),
        recommendationApiProvider.overrideWithValue(api),
        recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
      ],
      child: MaterialApp(
        navigatorKey: nav,
        theme: phoenixTheme(),
        actions: tvAppActions,
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: const SizedBox(),
      ),
    ));
    unawaited(nav.currentState!.push<void>(MaterialPageRoute(builder: (_) => const TvSettingsScreen())));
    await tester.pumpAndSettle();
    Future<void> press(LogicalKeyboardKey key) async {
      await tester.sendKeyEvent(key);
      await tester.pumpAndSettle();
    }
    for (var i = 0; i < 4; i++) {
      await press(LogicalKeyboardKey.arrowDown);
    }
    expect(find.byType(TvRecommendationsSection), findsOneWidget);
    final context = tester.element(find.byType(TvSettingsScreen));
    final container = ProviderScope.containerOf(context);
    final editor = container.read(recommendationEditorProvider.notifier);
    editor.setLevel(RecSignal.themes, 4);
    await press(LogicalKeyboardKey.arrowUp);
    expect(find.byType(TvRecommendationsSection), findsNothing);
    await press(LogicalKeyboardKey.arrowDown);
    expect(container.read(recommendationEditorProvider).draft!.shared.themes, 4);
    api.applying = Completer<void>();
    final saving = editor.apply();
    await tester.pump();
    await tester.binding.handlePopRoute();
    await tester.pump();
    expect(find.byType(TvSettingsScreen), findsOneWidget);
    expect(find.text('Discard'), findsNothing);
    api.applying!.complete();
    await saving;
    editor.setLevel(RecSignal.themes, 1);
    await tester.pumpAndSettle();
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.text('Discard'), findsOneWidget);
    await press(LogicalKeyboardKey.select); // Keep editing.
    expect(container.read(recommendationEditorProvider).dirty, isTrue);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    await press(LogicalKeyboardKey.arrowDown);
    final guard = _ExitGuard(container);
    ModalRoute.of(context)!.registerPopEntry(guard);
    await press(LogicalKeyboardKey.select);
    expect(guard.blocked, 0);
    expect(find.byType(TvSettingsScreen), findsNothing);
  });

  test('the history list can grow past the 100 titles one answer holds', () async {
    final api = _FakeApi()..historyItems = _library(250);
    final (c, _) = _container(api);
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);

    final some = await editor.historyUpTo(130);
    expect(some.items, hasLength(130));
    expect(some.nextCursor, 130);
    final all = await editor.historyUpTo(300);
    expect(all.items.map((i) => i.imdbId).toSet(), hasLength(250));
    expect(all.nextCursor, isNull);
    expect(all.total, 250);
  });

  testWidgets('TV history: Show more, search and kind reach every title with the remote', (tester) async {
    debugTvUiOverride = true;
    addTearDown(() => debugTvUiOverride = null);
    tester.view.physicalSize = const Size(960, 540);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = _FakeApi()..historyItems = _library(130);
    final l = AppLocalizationsEn();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
        ],
        child: MaterialApp(
          theme: phoenixTheme(),
          actions: tvAppActions,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const Scaffold(body: SingleChildScrollView(child: TvRecommendationsSection())),
        ),
      ),
    );
    await tester.pumpAndSettle();
    Future<void> press(LogicalKeyboardKey key) async {
      await tester.sendKeyEvent(key);
      await tester.pumpAndSettle();
    }

    Focus.of(tester.element(find.text(l.recHistoryTitle))).requestFocus();
    await tester.pump();
    await press(LogicalKeyboardKey.select);
    expect(find.text('Title 1'), findsOneWidget);
    // Filters sit side by side and leave the room to the list.
    expect(
      tester.getCenter(find.text(l.recHistoryFilterPinned)).dy,
      tester.getCenter(find.text(l.recHistoryFilterAll)).dy,
    );

    // Walk down to the end of the first page: the last row offers more.
    final more = find.text(l.recHistoryLoadMore);
    bool onMore() => more.evaluate().isNotEmpty && Focus.of(tester.element(more)).hasFocus;
    for (var i = 0; i < 60 && !onMore(); i++) {
      await press(LogicalKeyboardKey.arrowDown);
    }
    expect(onMore(), isTrue, reason: 'the remote reaches Show more');
    expectFocusedRowNotCut(tester);
    await press(LogicalKeyboardKey.select);
    // The remote stays where it was, now on the first new title.
    expect(Focus.of(tester.element(find.text('Title 41'))).hasFocus, isTrue);

    // Series only, then a search inside them.
    await tester.tap(find.text(l.recScopeShows));
    await tester.pumpAndSettle();
    expect(find.text('Title 3'), findsOneWidget);
    expect(find.text('Title 1'), findsNothing);
    final field = tester.widget<PhoenixTextField>(find.byType(PhoenixTextField));
    field.controller.text = 'title 129';
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
    expect(find.text('Title 129'), findsOneWidget);
    expect(find.text('Title 3'), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('desktop history: Show more goes past 100 titles', (tester) async {
    tester.view.physicalSize = const Size(1200, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = _FakeApi()..historyItems = _library(130);
    final l = AppLocalizationsEn();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
        ],
        child: MaterialApp(
          theme: phoenixTheme(),
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const Scaffold(body: SingleChildScrollView(child: RecommendationsSettingsSection())),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.text(l.recHistoryManage));
    await tester.tap(find.text(l.recHistoryManage));
    await tester.pumpAndSettle();
    // Frosted like every other dialog, so the page behind can't be read through it.
    expect(find.ancestor(of: find.byType(TextField), matching: find.byType(PhoenixGlassDialog)), findsOneWidget);
    expect(find.descendant(of: find.byType(PhoenixGlassDialog), matching: find.text(l.recHistoryTitle)), findsOneWidget);
    final list = find.byType(Scrollable).last;
    for (var i = 0; i < 4; i++) {
      await tester.scrollUntilVisible(find.text(l.recHistoryLoadMore), 600, scrollable: list);
      await tester.tap(find.text(l.recHistoryLoadMore));
      await tester.pumpAndSettle();
    }
    await tester.scrollUntilVisible(find.text('Title 130'), 600, scrollable: list);
    expect(find.text(l.recHistoryLoadMore), findsNothing);
  });

  testWidgets('desktop history: a double-click takes one title off the ignored ones, not two', (tester) async {
    tester.view.physicalSize = const Size(1200, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    debugDoubleClickTime = const Duration(milliseconds: 500);
    addTearDown(() => debugDoubleClickTime = null);
    final l = AppLocalizationsEn();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          recommendationApiProvider.overrideWithValue(_FakeApi()..historyItems = _library(9)),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
        ],
        child: MaterialApp(
          theme: phoenixTheme(),
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const Scaffold(body: SingleChildScrollView(child: RecommendationsSettingsSection())),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.ensureVisible(find.text(l.recHistoryManage));
    await tester.tap(find.text(l.recHistoryManage));
    await tester.pumpAndSettle();
    final app = ProviderScope.containerOf(tester.element(find.byType(RecommendationsSettingsSection)));
    List<String> ignored() => app.read(recommendationEditorProvider).draft!.ignored;
    for (var i = 1; i <= 4; i++) {
      app.read(recommendationEditorProvider.notifier).setTitleAction('tt000000$i', 'ignore');
    }
    await tester.tap(find.text(l.recHistoryFilterIgnored).first);
    await tester.pumpAndSettle();
    expect(find.text('Title 1'), findsOneWidget);
    expect(find.text('Title 9'), findsNothing);
    // The row goes away and the next one comes up to the pointer.
    await clicksAt(tester, tester.getCenter(find.text(l.recHistoryActionNormal).first), gap: 400);
    await tester.pumpAndSettle();
    expect(ignored(), ['tt0000002', 'tt0000003', 'tt0000004']);
  });

  testWidgets('R4: folding the phone recommendations category preserves unsaved edits', (tester) async {
    final api = _FakeApi();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const Scaffold(
            body: SingleChildScrollView(
              child: MobileSettingsSections(
                initiallyOpen: 0,
                sections: [
                  (title: 'Fold me', description: null, icon: Icons.settings, children: [RecommendationsSettingsSection()]),
                ],
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    // R8: initial section render uses async summary, zero full history page scans.
    expect(api.historyCalls, 0);
    final c = ProviderScope.containerOf(tester.element(find.byType(RecommendationsSettingsSection)));
    c.read(recommendationEditorProvider.notifier).setLevel(RecSignal.themes, 4);
    await tester.pumpAndSettle();
    expect(c.read(recommendationEditorProvider).dirty, isTrue);

    // Fold and reopen: unsaved draft must still be intact.
    await tester.tap(find.text('Fold me'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Fold me'));
    await tester.pumpAndSettle();
    expect(c.read(recommendationEditorProvider).dirty, isTrue);
    expect(c.read(recommendationEditorProvider).draft?.shared.themes, 4);
  });

  group('History choices on a phone', () {
    /// Opens the sheet; answers the draft's owner.
    Future<ProviderContainer> open(WidgetTester tester, {double width = 430, Locale locale = const Locale('en')}) async {
      tester.view.physicalSize = Size(width, 932);
      tester.view.devicePixelRatio = 1;
      tester.view.padding = const FakeViewPadding(top: 59, bottom: 34);
      tester.view.viewPadding = const FakeViewPadding(top: 59, bottom: 34);
      // The test font is one em per letter, about twice as wide as a real one.
      tester.platformDispatcher.textScaleFactorTestValue = 0.5;
      addTearDown(tester.view.reset);
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      await tester.pumpWidget(
        ProviderScope(
          overrides: [
            recommendationApiProvider.overrideWithValue(_FakeApi()..historyItems = _library(60)),
            recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
          ],
          child: MaterialApp(
            locale: locale,
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: SingleChildScrollView(child: RecommendationsSettingsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final container = ProviderScope.containerOf(tester.element(find.byType(RecommendationsSettingsSection)));
      final manage = find.text(lookupAppLocalizations(locale).recHistoryManage);
      await tester.ensureVisible(manage);
      await tester.tap(manage);
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsOneWidget);
      return container;
    }

    Finder inSheet(Finder f) => find.descendant(of: find.byType(BottomSheet), matching: f);

    for (final width in [320.0, 393.0, 430.0]) {
      for (final locale in AppLocalizations.supportedLocales) {
        testWidgets('keeps its margins and readable titles ($width px, $locale)', (tester) async {
          await open(tester, width: width, locale: locale);
          expect(tester.takeException(), isNull);
          final l = lookupAppLocalizations(locale);
          for (final f in [
            inSheet(find.byType(Text)),
            inSheet(find.byType(TextField)),
            inSheet(find.byType(FilledButton)),
            inSheet(find.byType(OutlinedButton)),
          ]) {
            for (final e in f.evaluate()) {
              final r = tester.getRect(find.byWidget(e.widget));
              expect(r.left, greaterThanOrEqualTo(kMobilePagePadding), reason: '${e.widget}');
              expect(r.right, lessThanOrEqualTo(width - kMobilePagePadding), reason: '${e.widget}');
            }
          }
          final title = tester.renderObject<RenderParagraph>(find.text('Title 1'));
          expect(title.constraints.maxWidth, greaterThanOrEqualTo(width / 4), reason: 'room for a film name');
          expect(title.maxLines, 2, reason: 'a long name goes on to a second line');
          // Kind and choice are two filters: neither breaks in the middle, and
          // all but the smallest phones show them on one line.
          double y(String label) => tester.getCenter(inSheet(find.text(label)).first).dy;
          expect(y(l.recScopeMovies), y(l.recScopeShows));
          expect(y(l.recHistoryFilterPinned), y(l.recHistoryFilterIgnored));
          if (width > 320) {
            expect(y(l.recScopeMovies), y(l.recHistoryFilterPinned));
            // Pinned and Ignored end at the right edge, above the rows' own buttons.
            double right(String label) => tester
                .getRect(find.ancestor(of: inSheet(find.text(label)).first, matching: find.byType(OutlinedButton)))
                .right;
            expect(right(l.recHistoryFilterIgnored), moreOrLessEquals(width - kMobilePagePadding));
            expect(right(l.recHistoryActionIgnore), moreOrLessEquals(width - kMobilePagePadding));
          }
        });
      }
    }

    testWidgets('the filters switch on and off, none on shows everything', (tester) async {
      await open(tester);
      final l = AppLocalizationsEn();
      Finder on(String label) => inSheet(find.widgetWithText(FilledButton, label));
      Future<void> tapFilter(String label) async {
        await tester.tap(inSheet(find.text(label)).first);
        await tester.pumpAndSettle();
      }

      expect(inSheet(find.text(l.recHistoryFilterAll)), findsNothing);
      expect(inSheet(find.byType(FilledButton)), findsNothing, reason: 'red marks a filter that is on');
      expect(find.text('Title 1'), findsOneWidget);
      // Every third title is a series.
      await tapFilter(l.recScopeShows);
      expect(on(l.recScopeShows), findsOneWidget);
      expect(find.text('Title 1'), findsNothing);
      expect(find.text('Title 3'), findsOneWidget);
      await tapFilter(l.recScopeMovies);
      expect(on(l.recScopeShows), findsNothing, reason: 'one kind at a time');
      expect(find.text('Title 1'), findsOneWidget);
      expect(find.text('Title 3'), findsNothing);
      // Both filters count together.
      await tapFilter(l.recHistoryFilterPinned);
      expect(find.text(l.recHistoryNoMatches), findsOneWidget);
      await tapFilter(l.recHistoryFilterPinned);
      await tapFilter(l.recScopeMovies);
      expect(inSheet(find.byType(FilledButton)), findsNothing);
      expect(find.text('Title 1'), findsOneWidget);
      expect(find.text('Title 3'), findsOneWidget);
    });

    testWidgets('Pin and Ignore switch on, over and off', (tester) async {
      final container = await open(tester);
      final l = AppLocalizationsEn();
      RecPreferences draft() => container.read(recommendationEditorProvider).draft!;
      Future<void> tapFirst(String label) async {
        await tester.tap(inSheet(find.text(label)).first);
        await tester.pumpAndSettle();
      }

      await tapFirst(l.recHistoryActionPin);
      expect([draft().pinned, draft().ignored], [['tt0000001'], <String>[]]);
      expect(inSheet(find.widgetWithText(FilledButton, l.recHistoryActionPin)), findsOneWidget);
      await tapFirst(l.recHistoryActionIgnore);
      expect([draft().pinned, draft().ignored], [<String>[], ['tt0000001']]);
      await tapFirst(l.recHistoryActionIgnore);
      expect([draft().pinned, draft().ignored], [<String>[], <String>[]]);
    });

    testWidgets('closes by swiping the list down and scrolls the other way', (tester) async {
      await open(tester);
      await tester.drag(find.text('Title 3'), const Offset(0, -300));
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsOneWidget);
      expect(find.text('Title 1').hitTestable(), findsNothing);
      await tester.drag(find.text('Title 9'), const Offset(0, 320));
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsOneWidget, reason: 'back at the top first');
      await tester.timedDrag(find.text('Title 1'), const Offset(0, 380), const Duration(milliseconds: 250));
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), findsNothing);
    });

    testWidgets('the keyboard leaves the list readable', (tester) async {
      await open(tester);
      tester.view.viewInsets = const FakeViewPadding(bottom: 336);
      tester.view.padding = const FakeViewPadding(top: 59);
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      expect(tester.getRect(inSheet(find.byType(ListView))).bottom, lessThanOrEqualTo(932 - 336));
      expect(find.text('Title 1').hitTestable(), findsOneWidget);
    });
  });

  group('Hide anime switch', () {
    testWidgets('desktop and phone Settings show default-on switch without history and follow draft/Apply/Cancel/Restore/read-only', (tester) async {
      final api = _FakeApi();
      final container = ProviderContainer(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
          settingsProvider.overrideWith(_MemorySettings.new),
          hasTasteHistoryProvider.overrideWithValue(false),
        ],
      );
      addTearDown(container.dispose);

      // Start on narrow phone width (320 px) with large text scale (1.6x).
      tester.view.physicalSize = const Size(320, 840);
      tester.view.devicePixelRatio = 1.0;
      tester.platformDispatcher.textScaleFactorTestValue = 1.6;
      addTearDown(() {
        tester.view.resetPhysicalSize();
        tester.view.resetDevicePixelRatio();
        tester.platformDispatcher.clearAllTestValues();
      });

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: ThemeData.dark(),
            home: const Scaffold(body: SingleChildScrollView(child: RecommendationsSettingsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);

      final l = AppLocalizationsEn();
      expect(find.text(l.recHideAnime), findsOneWidget);
      expect(find.text(l.recHideAnimeDesc), findsOneWidget);
      final swFinder = find.byKey(const ValueKey('rec-hide-anime-switch'));
      expect(tester.widget<Switch>(swFinder).value, isTrue);
      expect(container.read(recommendationEditorProvider).dirty, isFalse);

      // Toggling stages a draft without changing saved state or seriesFilterRevisionProvider.
      final revBefore = container.read(seriesFilterRevisionProvider);
      await tester.tap(swFinder);
      await tester.pumpAndSettle();
      expect(tester.widget<Switch>(swFinder).value, isFalse);
      expect(container.read(recommendationEditorProvider).dirty, isTrue);
      expect(container.read(seriesFilterRevisionProvider), revBefore);

      // Cancel drops the draft and flips the switch back ON.
      await tester.ensureVisible(find.text(l.cancel));
      await tester.tap(find.text(l.cancel));
      await tester.pumpAndSettle();
      expect(tester.widget<Switch>(swFinder).value, isTrue);
      expect(container.read(recommendationEditorProvider).dirty, isFalse);

      // Toggle OFF -> Apply saves and bumps seriesFilterRevisionProvider.
      await tester.ensureVisible(swFinder);
      await tester.tap(swFinder);
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text(l.recApply));
      await tester.tap(find.text(l.recApply));
      await tester.pumpAndSettle();
      expect(container.read(recommendationEditorProvider).info!.saved.hideAnime, isFalse);
      expect(container.read(recommendationEditorProvider).dirty, isFalse);
      expect(container.read(seriesFilterRevisionProvider), revBefore + 1);

      // Applying an unrelated weight change must NOT bump seriesFilterRevisionProvider.
      final revAfterHide = container.read(seriesFilterRevisionProvider);
      container.read(recommendationEditorProvider.notifier).setLevel(RecSignal.genres, 3);
      await container.read(recommendationEditorProvider.notifier).apply();
      await tester.pumpAndSettle();
      expect(container.read(seriesFilterRevisionProvider), revAfterHide);

      // Restore defaults stages hideAnime = true without saving until Apply.
      container.read(recommendationEditorProvider.notifier).restoreDefaults();
      await tester.pumpAndSettle();
      expect(tester.widget<Switch>(swFinder).value, isTrue);
      expect(container.read(recommendationEditorProvider).dirty, isTrue);
    });

    testWidgets('read-only recommendations disable the Hide anime switch on desktop and TV', (tester) async {
      final api = _FakeApi()..writable = false;
      final container = ProviderContainer(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
          settingsProvider.overrideWith(_MemorySettings.new),
          hasTasteHistoryProvider.overrideWithValue(false),
        ],
      );
      addTearDown(container.dispose);

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: ThemeData.dark(),
            home: const Scaffold(body: SingleChildScrollView(child: RecommendationsSettingsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final sw = tester.widget<Switch>(find.byKey(const ValueKey('rec-hide-anime-switch')));
      expect(sw.onChanged, isNull);

      // TV read-only row ignores activation without crashing or marking dirty.
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: ThemeData.dark(),
            home: const Scaffold(body: SingleChildScrollView(child: TvRecommendationsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('tv-rec-hide-anime-toggle')));
      await tester.pumpAndSettle();
      expect(container.read(recommendationEditorProvider).draft!.hideAnime, isTrue);
      expect(container.read(recommendationEditorProvider).dirty, isFalse);
    });

    testWidgets('TV Settings shows Hide anime toggle without history and supports draft/Apply', (tester) async {
      final api = _FakeApi();
      final container = ProviderContainer(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
          settingsProvider.overrideWith(_MemorySettings.new),
          hasTasteHistoryProvider.overrideWithValue(false),
        ],
      );
      addTearDown(container.dispose);

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: ThemeData.dark(),
            home: const Scaffold(body: SingleChildScrollView(child: TvRecommendationsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final l = AppLocalizationsEn();
      final toggle = find.byKey(const ValueKey('tv-rec-hide-anime-toggle'));
      expect(toggle, findsOneWidget);
      expect(find.text(l.recHideAnime), findsOneWidget);

      await tester.tap(toggle);
      await tester.pumpAndSettle();
      expect(container.read(recommendationEditorProvider).draft!.hideAnime, isFalse);
      expect(find.text(l.recApply), findsOneWidget);

      await tester.tap(find.text(l.recApply));
      await tester.pumpAndSettle();
      expect(container.read(recommendationEditorProvider).info!.saved.hideAnime, isFalse);
      expect(container.read(recommendationEditorProvider).dirty, isFalse);
    });

    test('restoreDefaultsSummary does not count Hide anime as a weight override', () {
      final defaults = _prefs();
      final onlyHideAnime = _prefs(hideAnime: false);
      final summary = restoreDefaultsSummary(onlyHideAnime, defaults);
      expect(summary.weightOverrides, 0);
      expect(summary.pins, 0);
      expect(summary.ignores, 0);
      expect(summary.hideAnimeChanged, isTrue);

      final withWeight = _prefs(hideAnime: false, movies: _std);
      final combined = restoreDefaultsSummary(withWeight, defaults);
      expect(combined.weightOverrides, 1);
      expect(combined.hideAnimeChanged, isTrue);

      final unchanged = restoreDefaultsSummary(defaults, defaults);
      expect(unchanged.weightOverrides, 0);
      expect(unchanged.hideAnimeChanged, isFalse);
    });

    testWidgets('Restore defaults confirmation describes Hide anime accurately on desktop and TV', (tester) async {
      final api = _FakeApi()..saved = _prefs(hideAnime: false);
      final container = ProviderContainer(
        overrides: [
          recommendationApiProvider.overrideWithValue(api),
          recommendationFeedbackProvider.overrideWith(_EmptyFeedback.new),
          settingsProvider.overrideWith(_MemorySettings.new),
          hasTasteHistoryProvider.overrideWithValue(false),
        ],
      );
      addTearDown(container.dispose);

      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: ThemeData.dark(),
            home: const Scaffold(body: SingleChildScrollView(child: RecommendationsSettingsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();

      final l = AppLocalizationsEn();
      await tester.ensureVisible(find.text(l.recRestoreDefaults));
      await tester.tap(find.text(l.recRestoreDefaults));
      await tester.pumpAndSettle();
      expect(find.text(l.recRestoreConfirmHideAnimeOnly), findsOneWidget);
      await tester.tap(find.widgetWithText(TextButton, l.cancel));
      await tester.pumpAndSettle();
      expect(container.read(recommendationEditorProvider).draft!.hideAnime, isFalse);

      // Add a weight override too: dialog mentions both Hide anime and 1 weight override.
      container.read(recommendationEditorProvider.notifier).setIntoMovies(3);
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text(l.recRestoreDefaults));
      await tester.tap(find.text(l.recRestoreDefaults));
      await tester.pumpAndSettle();
      expect(find.text(l.recRestoreConfirmBodyWithHideAnime(1, 0, 0)), findsOneWidget);
      // Confirm stages defaults without writing until Apply.
      await tester.tap(find.widgetWithText(FilledButton, l.recRestoreDefaults));
      await tester.pumpAndSettle();
      expect(container.read(recommendationEditorProvider).draft!.hideAnime, isTrue);
      expect(container.read(recommendationEditorProvider).dirty, isTrue);
      expect(container.read(recommendationEditorProvider).info!.saved.hideAnime, isFalse);

      // TV side panel also uses the Hide-anime-only message when only Hide anime differs.
      container.read(recommendationEditorProvider.notifier).cancel();
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: container,
          child: MaterialApp(
            localizationsDelegates: AppLocalizations.localizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: ThemeData.dark(),
            home: const Scaffold(body: SingleChildScrollView(child: TvRecommendationsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.ensureVisible(find.text(l.recRestoreDefaults));
      await tester.tap(find.text(l.recRestoreDefaults));
      await tester.pumpAndSettle();
      expect(find.text(l.recRestoreConfirmHideAnimeOnly), findsOneWidget);
    });
  });
}

class _MemorySettings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings();
}

// Bound the failure case so a regression cannot spin forever in maybePop.
class _ExitGuard extends PopEntry<dynamic> {
  _ExitGuard(this.container);
  final ProviderContainer container;
  int blocked = 0;
  @override
  final canPopNotifier = ValueNotifier(true);

  @override
  void onPopInvokedWithResult(bool didPop, dynamic result) {
    if (!didPop && ++blocked >= 2) {
      container.read(recEditorApplyingProvider.notifier).setApplying(true);
    }
  }
}

class _EmptyFeedback extends RecommendationFeedback {
  @override
  Set<String> build() => const {};
}
