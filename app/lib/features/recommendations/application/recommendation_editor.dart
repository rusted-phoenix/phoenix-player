import 'dart:async';
import 'dart:math' show min;

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../src/rust/api/recommendations.dart';
import '../../../src/rust/frb_generated.dart' show RustLib;
import '../../browse/application/library_providers.dart'
    show
        libraryLearnedProvider,
        recommendationFeedbackProvider,
        recommendedMoviesProvider,
        recommendedShowsProvider,
        similarMoviesProvider,
        similarShowsProvider;
import '../../browse/application/metadata_source.dart' show usesTmdbProvider;
import '../../browse/application/pick_activity.dart';
import '../../browse/application/release.dart';
import '../../diagnostics/application/error_report.dart';
import '../data/recommendation_api.dart';

/// Bumped after preferences are saved, so the personal Home rows re-rank.
class RecommendationPreferencesRevision extends Notifier<int> {
  @override
  int build() => 0;

  void bump() => state = state + 1;
}

final recommendationPreferencesRevisionProvider = NotifierProvider<RecommendationPreferencesRevision, int>(
  RecommendationPreferencesRevision.new,
);

/// Bumped after an Apply that changes series discovery filtering (`hideAnime`),
/// so open Series browse grids and Home Trending Series reload.
class SeriesFilterRevision extends Notifier<int> {
  @override
  int build() => 0;

  void bump() => state = state + 1;
}

final seriesFilterRevisionProvider = NotifierProvider<SeriesFilterRevision, int>(
  SeriesFilterRevision.new,
);

/// Tracks whether an open Recommendations editor currently has unsaved draft
/// edits, so Settings navigation can confirm before discarding without
/// instantiating [recommendationEditorProvider] prematurely.
class RecEditorDirty extends Notifier<bool> {
  @override
  bool build() => false;

  void setDirty(bool value) {
    if (state != value) state = value;
  }
}

final recEditorDirtyProvider = NotifierProvider<RecEditorDirty, bool>(RecEditorDirty.new);

/// Tracks whether an Apply write is currently in flight so navigation waits.
class RecEditorApplying extends Notifier<bool> {
  @override
  bool build() => false;

  void setApplying(bool value) {
    if (state != value) state = value;
  }
}

final recEditorApplyingProvider = NotifierProvider<RecEditorApplying, bool>(RecEditorApplying.new);

/// Which weights the editor shows.
enum RecScope { shared, movies, shows }

/// One adjustable signal.
enum RecSignal { themes, genres, makers, cast, era, rating }

int signalLevel(RecWeights w, RecSignal s) => switch (s) {
  RecSignal.themes => w.themes,
  RecSignal.genres => w.genres,
  RecSignal.makers => w.makers,
  RecSignal.cast => w.cast,
  RecSignal.era => w.era,
  RecSignal.rating => w.rating,
};

RecWeights _withWeights(
  RecWeights w, {
  int? themes,
  int? genres,
  int? makers,
  int? cast,
  int? era,
  int? rating,
  int? familiarity,
  int? recency,
}) => RecWeights(
  themes: themes ?? w.themes,
  genres: genres ?? w.genres,
  makers: makers ?? w.makers,
  cast: cast ?? w.cast,
  era: era ?? w.era,
  rating: rating ?? w.rating,
  familiarity: familiarity ?? w.familiarity,
  recency: recency ?? w.recency,
);

RecWeights withSignal(RecWeights w, RecSignal s, int level) => switch (s) {
  RecSignal.themes => _withWeights(w, themes: level),
  RecSignal.genres => _withWeights(w, genres: level),
  RecSignal.makers => _withWeights(w, makers: level),
  RecSignal.cast => _withWeights(w, cast: level),
  RecSignal.era => _withWeights(w, era: level),
  RecSignal.rating => _withWeights(w, rating: level),
};

RecPreferences _withPrefs(
  RecPreferences p, {
  int? revision,
  RecWeights? shared,
  RecWeights? Function()? movies,
  RecWeights? Function()? shows,
  int? intoMovies,
  int? intoShows,
  List<String>? pinned,
  List<String>? ignored,
  bool? hideAnime,
}) => RecPreferences(
  revision: revision ?? p.revision,
  shared: shared ?? p.shared,
  movies: movies == null ? p.movies : movies(),
  shows: shows == null ? p.shows : shows(),
  intoMovies: intoMovies ?? p.intoMovies,
  intoShows: intoShows ?? p.intoShows,
  pinned: pinned ?? p.pinned,
  ignored: ignored ?? p.ignored,
  hideAnime: hideAnime ?? p.hideAnime,
);

/// Counts of what Restore defaults would clear when staged from [draft].
///
/// [hideAnimeChanged] is tracked separately from [weightOverrides] because
/// Hide anime is a visibility preference rather than a recommendation weight.
typedef RestoreDefaultsSummary = ({
  int weightOverrides,
  int pins,
  int ignores,
  bool hideAnimeChanged,
});

RestoreDefaultsSummary restoreDefaultsSummary(RecPreferences draft, RecPreferences defaults) {
  var weightOverrides = 0;
  if (draft.shared != defaults.shared) weightOverrides++;
  if (draft.movies != null) weightOverrides++;
  if (draft.shows != null) weightOverrides++;
  if (draft.intoMovies != defaults.intoMovies) weightOverrides++;
  if (draft.intoShows != defaults.intoShows) weightOverrides++;
  return (
    weightOverrides: weightOverrides,
    pins: draft.pinned.length,
    ignores: draft.ignored.length,
    hideAnimeChanged: draft.hideAnime != defaults.hideAnime,
  );
}

String previewPickId(RecPreviewPick p) => p.movie?.imdbId ?? p.show_?.imdbId ?? '';

/// Same preferences, ignoring the revision (the generated `==` compares the
/// id lists by identity).
bool samePreferences(RecPreferences a, RecPreferences b) =>
    a.shared == b.shared &&
    a.movies == b.movies &&
    a.shows == b.shows &&
    a.intoMovies == b.intoMovies &&
    a.intoShows == b.intoShows &&
    a.hideAnime == b.hideAnime &&
    listEquals(a.pinned, b.pinned) &&
    listEquals(a.ignored, b.ignored);

/// The weights a scope edits ([RecScope.movies] / [RecScope.shows] fall back to
/// shared while they have no override).
RecWeights scopeWeights(RecPreferences p, RecScope scope) => switch (scope) {
  RecScope.shared => p.shared,
  RecScope.movies => p.movies ?? p.shared,
  RecScope.shows => p.shows ?? p.shared,
};

// More Like This only uses rating emphasis above Standard and four content
// signals. Saving unrelated Home settings should leave an open row in place.
bool _similarityChanged(RecPreferences before, RecPreferences after, RecScope scope) {
  final a = scopeWeights(before, scope);
  final b = scopeWeights(after, scope);
  return a.themes != b.themes ||
      a.genres != b.genres ||
      a.makers != b.makers ||
      a.cast != b.cast ||
      a.rating.clamp(2, 4) != b.rating.clamp(2, 4) ||
      !listEquals(before.pinned, after.pinned) ||
      !listEquals(before.ignored, after.ignored);
}

bool scopeOverridden(RecPreferences p, RecScope scope) => switch (scope) {
  RecScope.shared => false,
  RecScope.movies => p.movies != null,
  RecScope.shows => p.shows != null,
};

/// Where "Forget seen picks" stands.
enum SeenPicks { idle, forgetting, forgotten, failed }

/// Editor state: what is saved, the unsaved draft, and the latest preview.
class RecEditorState {
  const RecEditorState({
    this.info,
    this.draft,
    this.scope = RecScope.shared,
    this.previewShows = false,
    this.preview,
    this.baselineIds = const [],
    this.historySummary,
    this.previewBusy = false,
    this.applying = false,
    this.seenPicks = SeenPicks.idle,
    this.notice,
    this.loadError,
  });

  final RecSettingsInfo? info;
  final RecPreferences? draft;
  final RecScope scope;

  /// The preview shows series picks (else movies).
  final bool previewShows;
  final RecPreview? preview;

  /// Pick ids of the baseline preview (with saved settings) for diff badges.
  final List<String> baselineIds;

  /// Asynchronously loaded O(pins) history summary counts for the section row.
  final RecHistorySummary? historySummary;
  final bool previewBusy;
  final bool applying;
  final SeenPicks seenPicks;

  /// `saved`, `conflict`, `newer`, `error`, `restored` or an invalid code.
  final String? notice;
  final Object? loadError;

  bool get ready => info != null && draft != null;

  /// There is something to learn from, but Home hasn't found titles to rank yet.
  bool get previewCold {
    final p = preview;
    return p != null && p.candidates == 0 && p.historyConsidered > 0;
  }

  /// The draft differs from what is saved (the revision doesn't count).
  bool get dirty {
    final i = info, d = draft;
    if (i == null || d == null) return false;
    return !samePreferences(d, i.saved);
  }

  /// Compare all ranked picks, including the ones below the six visible posters.
  ({int added, int moved})? previewChanges(List<RecPreviewPick> picks) {
    if (!dirty || previewBusy || preview == null || preview!.request == 0 || picks.isEmpty) return null;
    var added = 0, moved = 0;
    for (var i = 0; i < picks.length; i++) {
      final old = baselineIds.indexOf(previewPickId(picks[i]));
      if (old < 0) {
        added++;
      } else if (old != i) {
        moved++;
      }
    }
    return (added: added, moved: moved);
  }

  /// Delta of [imdbId] relative to [baselineIds] when dirty (`null` if unchanged
  /// or clean; `0` means new in the full list; positive = moved up; negative = moved down).
  int? rankDelta(String imdbId, int currentIndex) {
    if (!dirty || imdbId.isEmpty) return null;
    final oldIdx = baselineIds.indexOf(imdbId);
    if (oldIdx < 0) return 0;
    final diff = oldIdx - currentIndex;
    return diff == 0 ? null : diff;
  }

  RecEditorState copyWith({
    RecSettingsInfo? info,
    RecPreferences? draft,
    RecScope? scope,
    bool? previewShows,
    RecPreview? Function()? preview,
    List<String>? baselineIds,
    RecHistorySummary? Function()? historySummary,
    bool? previewBusy,
    bool? applying,
    SeenPicks? seenPicks,
    String? Function()? notice,
    Object? Function()? loadError,
  }) => RecEditorState(
    info: info ?? this.info,
    draft: draft ?? this.draft,
    scope: scope ?? this.scope,
    previewShows: previewShows ?? this.previewShows,
    preview: preview == null ? this.preview : preview(),
    baselineIds: baselineIds ?? this.baselineIds,
    historySummary: historySummary == null ? this.historySummary : historySummary(),
    previewBusy: previewBusy ?? this.previewBusy,
    applying: applying ?? this.applying,
    seenPicks: seenPicks ?? this.seenPicks,
    notice: notice == null ? this.notice : notice(),
    loadError: loadError == null ? this.loadError : loadError(),
  );
}

/// Drives Settings → Recommendations: edits stay a draft until Apply; the
/// preview re-ranks Home's frozen cached candidates (latest request wins,
/// bounded concurrency, zero automatic network calls, nothing saved or
/// recorded by it).
class RecommendationEditor extends Notifier<RecEditorState> {
  static const debounce = Duration(milliseconds: 250);

  // Read once in build: a Ref can't be used inside onDispose.
  late RecommendationApi _api;
  late RecEditorDirty _dirtyFlag;
  late RecEditorApplying _applyingFlag;
  void Function()? _releaseKeepAlive;
  Timer? _timer;
  int _openEpoch = 0;
  int _request = 0;
  int _summaryEpoch = 0;
  int? _handle;
  bool _handleShows = false;
  bool _rerankInFlight = false;
  bool _rerankQueued = false;
  bool _retryingExpired = false;
  bool _disposed = false;

  /// Movies the open preview was ranked again for ([_leaveOutUpcoming]).
  final _turnedUpcoming = <String>{};

  void _syncLifecycleFlags({required bool dirty, required bool applying}) {
    _dirtyFlag.setDirty(dirty);
    _applyingFlag.setApplying(applying);
    if (dirty || applying) {
      _releaseKeepAlive ??= ref.keepAlive().close;
    } else {
      _releaseKeepAlive?.call();
      _releaseKeepAlive = null;
    }
  }

  @override
  RecEditorState build() {
    _disposed = false;
    _openEpoch = 0;
    _request = 0;
    _summaryEpoch = 0;
    _rerankInFlight = false;
    _rerankQueued = false;
    _retryingExpired = false;
    _api = ref.read(recommendationApiProvider);
    _dirtyFlag = ref.read(recEditorDirtyProvider.notifier);
    _applyingFlag = ref.read(recEditorApplyingProvider.notifier);
    // More of the library is known: re-open quietly, keeping what is shown.
    ref.listen(libraryLearnedProvider, (_, _) {
      if (!_disposed) unawaited(_openPreview(state.previewShows, allowNetwork: false));
    });
    ref.listen(freshReleasesProvider, (_, _) => _leaveOutUpcoming());
    if (RustLib.instance.initialized) {
      ref.listen(recommendationFeedbackProvider, (_, _) => invalidatePreview());
      ref.listen(usesTmdbProvider, (_, _) => invalidatePreview());
    }
    ref.onDispose(() {
      _disposed = true;
      _openEpoch++;
      _request++;
      _summaryEpoch++;
      _timer?.cancel();
      _timer = null;
      _rerankInFlight = false;
      _rerankQueued = false;
      final h = _handle;
      if (h != null) _api.end(h);
      _handle = null;
      _releaseKeepAlive?.call();
      _releaseKeepAlive = null;
      Future.microtask(() {
        if (_dirtyFlag.ref.mounted) _dirtyFlag.setDirty(false);
        if (_applyingFlag.ref.mounted) _applyingFlag.setApplying(false);
      });
    });
    try {
      final info = _api.settings();
      Future.microtask(() {
        if (_disposed) return;
        if (_openEpoch == 0) unawaited(_openPreview(state.previewShows, allowNetwork: false));
        unawaited(_loadHistorySummary(info.saved));
      });
      return RecEditorState(info: info, draft: info.saved);
    } catch (e) {
      logError('recommendation_settings', e);
      return RecEditorState(loadError: e);
    }
  }

  /// Drops any stale preview content and re-opens strictly from local caches
  /// (called when hidden titles, seen picks, or metadata provider changes).
  void invalidatePreview() {
    if (_disposed) return;
    state = state.copyWith(preview: () => null, baselineIds: const []);
    unawaited(_openPreview(state.previewShows, allowNetwork: false));
    final d = state.draft;
    if (d != null) unawaited(_loadHistorySummary(d));
  }

  void setScope(RecScope scope) {
    state = state.copyWith(scope: scope);
    if (scope != RecScope.shared && state.previewShows != (scope == RecScope.shows)) {
      unawaited(setPreviewShows(scope == RecScope.shows));
    }
  }

  /// Sets [signal] to [level] in the current scope (a movies / series scope
  /// starts its own override from the shared values).
  void setLevel(RecSignal signal, int level) => _editScope((w) => withSignal(w, signal, level));

  void setFamiliarity(int shift) => _editScope((w) => _withWeights(w, familiarity: shift));

  void setRecency(int shift) => _editScope((w) => _withWeights(w, recency: shift));

  void setIntoMovies(int level) {
    final d = state.draft;
    if (d == null || state.applying) return;
    _setDraft(_withPrefs(d, intoMovies: level));
  }

  void setIntoShows(int level) {
    final d = state.draft;
    if (d == null || state.applying) return;
    _setDraft(_withPrefs(d, intoShows: level));
  }

  void setHideAnime(bool value) {
    final d = state.draft;
    if (d == null || state.applying || d.hideAnime == value) return;
    _setDraft(_withPrefs(d, hideAnime: value));
  }

  /// Sets one title's history choice in the unsaved draft (`normal`, `pin`, or `ignore`).
  void setTitleAction(String imdbId, String action) {
    final d = state.draft;
    if (d == null || state.applying) return;
    final id = imdbId.trim();
    if (id.isEmpty) return;
    final pinned = [for (final p in d.pinned) if (p != id) p];
    final ignored = [for (final g in d.ignored) if (g != id) g];
    if (action == 'pin') {
      pinned.add(id);
      pinned.sort();
    } else if (action == 'ignore') {
      ignored.add(id);
      ignored.sort();
    }
    final next = _withPrefs(d, pinned: pinned, ignored: ignored);
    _setDraft(next);
    unawaited(_loadHistorySummary(next));
  }

  /// The first [count] titles of the history list. One answer holds at most
  /// 100, so a longer list is read in several, all against the same draft.
  Future<RecHistoryPage> historyUpTo(
    int count, {
    String query = '',
    String kind = 'all',
    String action = 'all',
  }) async {
    final d = state.draft;
    final items = <RecHistoryItem>[];
    while (true) {
      final page = await _api.history(
        query: query,
        kind: kind,
        action: action,
        cursor: items.length,
        pageSize: min(count - items.length, 100),
        draftPinned: d?.pinned,
        draftIgnored: d?.ignored,
      );
      items.addAll(page.items);
      if (page.items.isEmpty || page.nextCursor == null || items.length >= count) {
        return RecHistoryPage(
          items: items,
          total: page.total,
          nextCursor: page.nextCursor,
          pinnedMovies: page.pinnedMovies,
          pinnedShows: page.pinnedShows,
          ignoredTotal: page.ignoredTotal,
          libraryTotal: page.libraryTotal,
        );
      }
    }
  }

  Future<void> _loadHistorySummary(RecPreferences draft) async {
    final epoch = ++_summaryEpoch;
    try {
      final sum = await _api.historySummary(draftPinned: draft.pinned, draftIgnored: draft.ignored);
      if (_disposed || epoch != _summaryEpoch) return;
      state = state.copyWith(historySummary: () => sum);
    } catch (_) {
      // Summary is non-fatal; counts refresh when the History editor opens.
    }
  }

  /// Explicitly refreshes the frozen preview snapshot from the catalog (the
  /// ONLY path allowed to issue network requests when caches are cold).
  Future<void> refreshPreview() => _openPreview(state.previewShows, allowNetwork: true);

  /// Makes the current movies / series scope follow shared again.
  void followShared() {
    final d = state.draft;
    if (d == null || state.applying) return;
    switch (state.scope) {
      case RecScope.shared:
        return;
      case RecScope.movies:
        _setDraft(_withPrefs(d, movies: () => null));
      case RecScope.shows:
        _setDraft(_withPrefs(d, shows: () => null));
    }
  }

  void _editScope(RecWeights Function(RecWeights) edit) {
    final d = state.draft;
    if (d == null || state.applying) return;
    final current = scopeWeights(d, state.scope);
    final next = edit(current);
    if (next == current) return; // Don't create an override for an unchanged level.
    _setDraft(switch (state.scope) {
      RecScope.shared => _withPrefs(d, shared: next),
      RecScope.movies => _withPrefs(d, movies: () => next),
      RecScope.shows => _withPrefs(d, shows: () => next),
    });
  }

  /// Stages the defaults (weights, per-kind overrides, pins, ignores); Apply saves them.
  void restoreDefaults() {
    final i = state.info;
    if (i == null || state.applying) return;
    final next = _withPrefs(i.defaults, revision: i.saved.revision);
    _setDraft(next, notice: 'restored');
    unawaited(_loadHistorySummary(next));
  }

  /// Drops the draft (nothing is written) and releases the keep-alive hold.
  void cancel() {
    final i = state.info;
    if (i == null || state.applying) return;
    _setDraft(i.saved);
    unawaited(_loadHistorySummary(i.saved));
  }

  /// Discards unsaved edits when leaving Settings after user confirmation.
  void discard() {
    final i = state.info;
    _timer?.cancel();
    _timer = null;
    _request++;
    _rerankQueued = false;
    if (i != null && !_disposed) {
      state = state.copyWith(draft: i.saved, notice: () => null);
    }
    _syncLifecycleFlags(dirty: false, applying: false);
  }

  void _setDraft(RecPreferences draft, {String? notice}) {
    // Follow the row that actually changed, including shared edits when
    // the other row has its own settings. Keep the selected tab for both.
    final old = state.draft!;
    final moviesChanged = old.intoMovies != draft.intoMovies ||
        (old.movies ?? old.shared) != (draft.movies ?? draft.shared);
    final showsChanged = old.intoShows != draft.intoShows ||
        old.hideAnime != draft.hideAnime ||
        (old.shows ?? old.shared) != (draft.shows ?? draft.shared);
    _request++;
    _retryingExpired = false;
    state = state.copyWith(draft: draft, notice: () => notice);
    _syncLifecycleFlags(dirty: state.dirty, applying: state.applying);
    if (moviesChanged != showsChanged && state.previewShows != showsChanged) {
      unawaited(setPreviewShows(showsChanged));
    } else {
      _schedulePreview();
    }
  }

  /// Shows series (or movie) picks in the preview (cache-only, zero requests).
  Future<void> setPreviewShows(bool shows) async {
    if (shows == state.previewShows && _handle != null) return;
    state = state.copyWith(previewShows: shows, preview: () => null, baselineIds: const []);
    await _openPreview(shows, allowNetwork: false);
  }

  Future<void> _openPreview(bool shows, {required bool allowNetwork, bool retryingExpired = false}) async {
    _retryingExpired = retryingExpired;
    final epoch = ++_openEpoch;
    _request++;
    _timer?.cancel();
    _timer = null;
    _rerankQueued = false;
    _turnedUpcoming.clear();
    final old = _handle;
    _handle = null;
    if (old != null) _api.end(old);
    state = state.copyWith(previewBusy: true);
    try {
      final p = await _api.begin(isShow: shows, allowNetwork: allowNetwork);
      if (_disposed || epoch != _openEpoch || state.previewShows != shows) {
        if (p.handle != 0) _api.end(p.handle);
        return;
      }
      if (p.status == 'expired') {
        if (p.handle != 0) _api.end(p.handle);
        state = state.copyWith(preview: () => null, baselineIds: const [], previewBusy: false);
        return;
      }
      _handle = p.handle;
      _handleShows = shows;
      final baseline = [for (final pick in p.picks) previewPickId(pick)];
      state = state.copyWith(preview: () => p, baselineIds: baseline, previewBusy: false);
      if (state.dirty) _schedulePreview(now: true);
      _leaveOutUpcoming();
    } catch (e) {
      logError('recommendation_preview', e);
      if (!_disposed && epoch == _openEpoch) {
        state = state.copyWith(previewBusy: false, notice: () => 'error');
      }
    }
  }

  /// A shown movie turned out not to be out yet, maybe while the preview was on
  /// its way: Rust leaves it out when it ranks again. Once per movie.
  void _leaveOutUpcoming() {
    final picks = _disposed ? null : state.preview?.picks;
    if (picks == null || _handle == null) return;
    final fresh = ref.read(freshReleasesProvider.notifier);
    final today = ref.read(todayProvider);
    final upcoming = {
      for (final pick in picks)
        if (pick.movie case final movie? when isUpcoming(fresh.of(movie), today)) movie.imdbId,
    };
    if (upcoming.difference(_turnedUpcoming).isEmpty) return;
    _turnedUpcoming.addAll(upcoming);
    _triggerPreview();
  }

  void _schedulePreview({bool now = false}) {
    _timer?.cancel();
    _timer = Timer(now ? Duration.zero : debounce, _triggerPreview);
  }

  void _triggerPreview() {
    if (_disposed) return;
    if (_rerankInFlight) {
      _rerankQueued = true;
      return;
    }
    unawaited(_runPreview());
  }

  Future<void> _runPreview() async {
    final handle = _handle, draft = state.draft;
    if (handle == null || draft == null || _disposed) return;
    final epoch = _openEpoch;
    final request = ++_request;
    final shows = _handleShows;
    _rerankInFlight = true;
    _rerankQueued = false;
    state = state.copyWith(previewBusy: true);
    try {
      final p = await _api.preview(handle, draft, request);
      if (_disposed || epoch != _openEpoch || handle != _handle || request != _request || shows != state.previewShows) {
        return;
      }
      if (p.status == 'expired') {
        if (!_retryingExpired) {
          await _openPreview(state.previewShows, allowNetwork: false, retryingExpired: true);
        } else {
          _api.end(handle);
          _handle = null;
          _rerankQueued = false;
          state = state.copyWith(preview: () => null, baselineIds: const [], previewBusy: false);
        }
        return;
      }
      state = state.copyWith(
        preview: p.status == 'ok' || p.status == 'no_history' ? () => p : null,
        previewBusy: false,
        notice: p.status == 'invalid' ? () => p.code : null,
      );
      _leaveOutUpcoming();
    } catch (e) {
      logError('recommendation_preview', e);
      if (!_disposed && epoch == _openEpoch && handle == _handle && request == _request) {
        state = state.copyWith(previewBusy: false, notice: () => 'error');
      }
    } finally {
      _rerankInFlight = false;
      if (!_disposed && _rerankQueued) {
        _rerankQueued = false;
        unawaited(_runPreview());
      }
    }
  }

  /// Saves the draft. On a conflict the newer saved values are loaded and the
  /// draft kept, so the user can apply again on purpose.
  Future<void> apply() async {
    final i = state.info, d = state.draft;
    if (i == null || d == null || state.applying) return;
    // Invalidate any pending debounced/in-flight draft preview right away so a
    // late response from the old handle can never overwrite the applied state.
    _timer?.cancel();
    _timer = null;
    _request++;
    _rerankQueued = false;
    state = state.copyWith(applying: true, previewBusy: false, notice: () => null);
    _syncLifecycleFlags(dirty: state.dirty, applying: true);
    try {
      final out = await _api.apply(i.saved.revision, d);
      if (_disposed) return;
      final info = _withInfo(i, out.current);
      switch (out.status) {
        case 'saved':
          final seriesFilterChanged = i.saved.hideAnime != out.current.hideAnime;
          state = state.copyWith(info: info, draft: out.current, applying: false, notice: () => 'saved');
          _syncLifecycleFlags(dirty: false, applying: false);
          ref.read(recommendationPreferencesRevisionProvider.notifier).bump();
          if (_similarityChanged(i.saved, out.current, RecScope.movies)) {
            ref.invalidate(similarMoviesProvider);
          }
          if (seriesFilterChanged || _similarityChanged(i.saved, out.current, RecScope.shows)) {
            ref.invalidate(similarShowsProvider);
          }
          if (seriesFilterChanged) {
            ref.read(seriesFilterRevisionProvider.notifier).bump();
          }
          unawaited(_loadHistorySummary(out.current));
          // Re-open strictly from local cache so the saved settings become the
          // new baseline without firing extra network requests.
          unawaited(_openPreview(state.previewShows, allowNetwork: false));
        case 'conflict':
          final merged = _withPrefs(d, revision: out.current.revision);
          state = state.copyWith(
            info: info,
            draft: merged,
            applying: false,
            notice: () => 'conflict',
          );
          _syncLifecycleFlags(dirty: state.dirty, applying: false);
          // A conflict also changes the saved baseline used for rank deltas.
          unawaited(_openPreview(state.previewShows, allowNetwork: false));
        default:
          state = state.copyWith(applying: false, notice: () => out.code ?? out.status);
          _syncLifecycleFlags(dirty: state.dirty, applying: false);
          _schedulePreview(now: true);
      }
    } catch (e) {
      logError('recommendation_apply', e);
      if (!_disposed) {
        state = state.copyWith(applying: false, notice: () => 'error');
        _syncLifecycleFlags(dirty: state.dirty, applying: false);
        _schedulePreview(now: true);
      }
    }
  }

  /// Forgets which Top picks were seen or opened. Takes effect at once; the
  /// draft isn't touched.
  Future<void> forgetSeenPicks() async {
    if (state.seenPicks == SeenPicks.forgetting) return;
    // Home has to rank again even if Settings closes before this is done.
    final hold = ref.keepAlive();
    state = state.copyWith(seenPicks: SeenPicks.forgetting);
    try {
      // Cards noted but not written yet, before and during the write.
      await pickActivity.discard();
      await _api.forgetSeenPicks();
      await pickActivity.discard();
      if (_disposed) return;
      state = state.copyWith(seenPicks: SeenPicks.forgotten);
      ref.invalidate(recommendedMoviesProvider);
      ref.invalidate(recommendedShowsProvider);
      invalidatePreview();
    } catch (e) {
      logError('settings.seen_picks', e);
      if (!_disposed) state = state.copyWith(seenPicks: SeenPicks.failed);
    } finally {
      hold.close();
    }
  }

  RecSettingsInfo _withInfo(RecSettingsInfo i, RecPreferences saved) => RecSettingsInfo(
    schema: i.schema,
    saved: saved,
    defaults: i.defaults,
    maxLevel: i.maxLevel,
    maxShift: i.maxShift,
    maxPinsPerKind: i.maxPinsPerKind,
    writable: i.writable,
  );
}

final recommendationEditorProvider = NotifierProvider.autoDispose<RecommendationEditor, RecEditorState>(
  RecommendationEditor.new,
);
