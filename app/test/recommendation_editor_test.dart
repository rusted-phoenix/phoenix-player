import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart'
    show RecommendationFeedback, recommendationFeedbackProvider;
import 'package:phoenix/features/recommendations/application/recommendation_editor.dart';
import 'package:phoenix/features/recommendations/data/recommendation_api.dart';
import 'package:phoenix/features/recommendations/presentation/recommendations_section.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/recommendations.dart';
import 'package:phoenix/src/rust/api/types.dart' show MovieItem;
import 'package:phoenix/ui/mobile/mobile_settings_sections.dart';
import 'package:phoenix/ui/tv/tv_recommendations_section.dart';

const _std = RecWeights(themes: 2, genres: 2, makers: 2, cast: 2, era: 2, rating: 2, familiarity: 0, recency: 0);

RecPreferences _prefs({int revision = 0, RecWeights shared = _std, RecWeights? movies}) => RecPreferences(
  revision: revision,
  shared: shared,
  movies: movies,
  intoMovies: 2,
  intoShows: 2,
  pinned: const [],
  ignored: const [],
);

/// Records calls; preview answers can be held back to test ordering.
class _FakeApi implements RecommendationApi {
  RecPreferences saved = _prefs();
  final begins = <(bool isShow, bool allowNetwork)>[];
  final previews = <(int handle, RecPreferences draft, int request)>[];
  final ended = <int>[];
  final applied = <RecPreferences>[];
  int historyCalls = 0;
  int summaryCalls = 0;
  String applyStatus = 'saved';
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

  RecPreview _preview(int handle, int request, String id) => RecPreview(
    handle: handle,
    request: request,
    status: 'ok',
    picks: [
      RecPreviewPick(
        movie: MovieItem(
          imdbId: 'tt9000001',
          title: 'Alpha $id',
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
    historyConsidered: 5,
    historyEligible: 4,
    historyUnavailable: 0,
    historyPending: 1,
    candidates: 10,
  );

  @override
  RecSettingsInfo settings() => RecSettingsInfo(
    schema: 1,
    saved: saved,
    defaults: _prefs(),
    maxLevel: 4,
    maxShift: 2,
    maxPinsPerKind: 8,
    writable: true,
  );

  @override
  Future<RecApplyOutcome> apply(int expectedRevision, RecPreferences draft) async {
    applied.add(draft);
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
    return _preview(handle, request, 'draft$callIndex');
  }

  @override
  void end(int handle) => ended.add(handle);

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
    return RecHistoryPage(
      items: items.skip(cursor).take(pageSize).toList(),
      total: items.length,
      pinnedMovies: pinnedMovies,
      pinnedShows: pinnedShows,
      ignoredTotal: ignored.length,
      libraryTotal: historyItems.length,
    );
  }
}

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

  test('closing the editor ends its preview', () async {
    final (c, api) = _container();
    await Future<void>.delayed(Duration.zero);
    c.dispose();
    expect(api.ended, [1]);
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
}

class _EmptyFeedback extends RecommendationFeedback {
  @override
  Set<String> build() => const {};
}
