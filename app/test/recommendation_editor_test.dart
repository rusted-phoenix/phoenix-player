import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/recommendations/application/recommendation_editor.dart';
import 'package:phoenix/features/recommendations/data/recommendation_api.dart';
import 'package:phoenix/features/recommendations/presentation/recommendations_section.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/recommendations.dart';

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
  final previews = <(int handle, RecPreferences draft, int request)>[];
  final ended = <int>[];
  final applied = <RecPreferences>[];
  String applyStatus = 'saved';
  int _handles = 0;

  /// When set, previews for these request numbers wait on the completer.
  final held = <int, Completer<void>>{};

  RecPreview _preview(int handle, int request, String id) => RecPreview(
    handle: handle,
    request: request,
    status: 'ok',
    picks: [
      RecPreviewPick(
        reasonKind: 'genres',
        reasonValues: [id],
      ),
    ],
    historySelected: 3,
    historyProfiled: 3,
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
  Future<RecPreview> begin({required bool isShow}) async => _preview(++_handles, 0, 'saved');

  @override
  Future<RecPreview> preview(int handle, RecPreferences draft, int request) async {
    previews.add((handle, draft, request));
    final wait = held[request];
    if (wait != null) await wait.future;
    return _preview(handle, request, 'draft$request');
  }

  @override
  void end(int handle) => ended.add(handle);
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

  test('an older preview answering late does not replace a newer one', () async {
    final api = _FakeApi()..held[1] = Completer<void>();
    final (c, _) = _container(api);
    addTearDown(c.dispose);
    await Future<void>.delayed(Duration.zero);
    final editor = c.read(recommendationEditorProvider.notifier);

    editor.setLevel(RecSignal.themes, 4);
    await _settle(); // request 1, held
    editor.setLevel(RecSignal.themes, 0);
    await _settle(); // request 2 answers
    expect(c.read(recommendationEditorProvider).preview?.picks.single.reasonValues, ['draft2']);

    api.held[1]!.complete();
    await Future<void>.delayed(Duration.zero);
    expect(c.read(recommendationEditorProvider).preview?.picks.single.reasonValues, ['draft2']);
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

  testWidgets('the section shows the rows and enables Apply only for a change', (tester) async {
    final api = _FakeApi();
    await tester.pumpWidget(
      ProviderScope(
        overrides: [recommendationApiProvider.overrideWithValue(api)],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: const Scaffold(
            body: SingleChildScrollView(child: SizedBox(width: 900, child: RecommendationsSettingsSection())),
          ),
        ),
      ),
    );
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
    ]) {
      expect(find.text(label), findsOneWidget, reason: label);
    }
    FilledButton apply() => tester.widget<FilledButton>(find.widgetWithText(FilledButton, l.recApply));
    expect(apply().onPressed, isNull);

    await tester.tap(find.text(l.recRestoreDefaults));
    await tester.pump();
    // Defaults equal the saved values here, so there is still nothing to apply.
    expect(apply().onPressed, isNull);
    await tester.pump(const Duration(milliseconds: 300));
  });
}
