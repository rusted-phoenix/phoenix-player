import 'dart:async';

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../src/rust/api/recommendations.dart';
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
}) => RecPreferences(
  revision: revision ?? p.revision,
  shared: shared ?? p.shared,
  movies: movies == null ? p.movies : movies(),
  shows: shows == null ? p.shows : shows(),
  intoMovies: intoMovies ?? p.intoMovies,
  intoShows: intoShows ?? p.intoShows,
  pinned: pinned ?? p.pinned,
  ignored: ignored ?? p.ignored,
);

/// Counts of what Restore defaults would clear when staged from [draft].
typedef RestoreDefaultsSummary = ({int weightOverrides, int pins, int ignores});

RestoreDefaultsSummary restoreDefaultsSummary(RecPreferences draft, RecPreferences defaults) {
  var weightOverrides = 0;
  if (draft.shared != defaults.shared) weightOverrides++;
  if (draft.movies != null) weightOverrides++;
  if (draft.shows != null) weightOverrides++;
  if (draft.intoMovies != defaults.intoMovies) weightOverrides++;
  if (draft.intoShows != defaults.intoShows) weightOverrides++;
  return (weightOverrides: weightOverrides, pins: draft.pinned.length, ignores: draft.ignored.length);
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
    listEquals(a.pinned, b.pinned) &&
    listEquals(a.ignored, b.ignored);

/// The weights a scope edits ([RecScope.movies] / [RecScope.shows] fall back to
/// shared while they have no override).
RecWeights scopeWeights(RecPreferences p, RecScope scope) => switch (scope) {
  RecScope.shared => p.shared,
  RecScope.movies => p.movies ?? p.shared,
  RecScope.shows => p.shows ?? p.shared,
};

bool scopeOverridden(RecPreferences p, RecScope scope) => switch (scope) {
  RecScope.shared => false,
  RecScope.movies => p.movies != null,
  RecScope.shows => p.shows != null,
};

/// Editor state: what is saved, the unsaved draft, and the latest preview.
class RecEditorState {
  const RecEditorState({
    this.info,
    this.draft,
    this.scope = RecScope.shared,
    this.previewShows = false,
    this.preview,
    this.baselineIds = const [],
    this.previewBusy = false,
    this.applying = false,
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
  final bool previewBusy;
  final bool applying;

  /// `saved`, `conflict`, `newer`, `error`, `restored` or an invalid code.
  final String? notice;
  final Object? loadError;

  bool get ready => info != null && draft != null;

  /// The draft differs from what is saved (the revision doesn't count).
  bool get dirty {
    final i = info, d = draft;
    if (i == null || d == null) return false;
    return !samePreferences(d, i.saved);
  }

  /// Delta of [imdbId] relative to [baselineIds] when dirty (`null` if unchanged
  /// or clean; `0` means new in top 6; positive = moved up; negative = moved down).
  int? rankDelta(String imdbId, int currentIndex) {
    if (!dirty || baselineIds.isEmpty || imdbId.isEmpty) return null;
    final oldIdx = baselineIds.indexOf(imdbId);
    if (oldIdx < 0 || oldIdx >= 6) return 0; // newly entered top 6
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
    bool? previewBusy,
    bool? applying,
    String? Function()? notice,
    Object? Function()? loadError,
  }) => RecEditorState(
    info: info ?? this.info,
    draft: draft ?? this.draft,
    scope: scope ?? this.scope,
    previewShows: previewShows ?? this.previewShows,
    preview: preview == null ? this.preview : preview(),
    baselineIds: baselineIds ?? this.baselineIds,
    previewBusy: previewBusy ?? this.previewBusy,
    applying: applying ?? this.applying,
    notice: notice == null ? this.notice : notice(),
    loadError: loadError == null ? this.loadError : loadError(),
  );
}

/// Drives Settings → Recommendations: edits stay a draft until Apply; the
/// preview re-ranks Home's frozen candidates (latest request wins, nothing is
/// saved or recorded by it).
class RecommendationEditor extends Notifier<RecEditorState> {
  static const debounce = Duration(milliseconds: 250);

  // Read once in build: a Ref can't be used inside onDispose.
  late RecommendationApi _api;
  late RecEditorDirty _dirtyFlag;
  Timer? _timer;
  int _request = 0;
  int? _handle;
  bool _handleShows = false;
  bool _disposed = false;

  @override
  RecEditorState build() {
    _disposed = false;
    _api = ref.read(recommendationApiProvider);
    _dirtyFlag = ref.read(recEditorDirtyProvider.notifier);
    ref.onDispose(() {
      _disposed = true;
      _timer?.cancel();
      final h = _handle;
      if (h != null) _api.end(h);
      _handle = null;
      Future.microtask(() {
        if (_dirtyFlag.ref.mounted) _dirtyFlag.setDirty(false);
      });
    });
    try {
      final info = _api.settings();
      Future.microtask(() => _openPreview(false));
      return RecEditorState(info: info, draft: info.saved);
    } catch (e) {
      logError('recommendation_settings', e);
      return RecEditorState(loadError: e);
    }
  }

  void setScope(RecScope scope) => state = state.copyWith(scope: scope);

  /// Sets [signal] to [level] in the current scope (a movies / series scope
  /// starts its own override from the shared values).
  void setLevel(RecSignal signal, int level) => _editScope((w) => withSignal(w, signal, level));

  void setFamiliarity(int shift) => _editScope((w) => _withWeights(w, familiarity: shift));

  void setRecency(int shift) => _editScope((w) => _withWeights(w, recency: shift));

  void setIntoMovies(int level) {
    final d = state.draft;
    if (d == null) return;
    _setDraft(_withPrefs(d, intoMovies: level));
  }

  void setIntoShows(int level) {
    final d = state.draft;
    if (d == null) return;
    _setDraft(_withPrefs(d, intoShows: level));
  }

  /// Sets one title's history choice in the unsaved draft (`normal`, `pin`, or `ignore`).
  void setTitleAction(String imdbId, String action) {
    final d = state.draft;
    if (d == null) return;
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
    _setDraft(_withPrefs(d, pinned: pinned, ignored: ignored));
  }

  /// Queries the local library history against the current draft's pins/ignores.
  RecHistoryPage history({
    String query = '',
    String kind = 'all',
    String action = 'all',
    int cursor = 0,
    int pageSize = 25,
  }) {
    final d = state.draft;
    return _api.history(
      query: query,
      kind: kind,
      action: action,
      cursor: cursor,
      pageSize: pageSize,
      draftPinned: d?.pinned,
      draftIgnored: d?.ignored,
    );
  }

  /// Re-opens the frozen preview snapshot from current local caches/Home state.
  Future<void> refreshPreview() => _openPreview(state.previewShows);

  /// Makes the current movies / series scope follow shared again.
  void followShared() {
    final d = state.draft;
    if (d == null) return;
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
    if (d == null) return;
    final next = edit(scopeWeights(d, state.scope));
    _setDraft(switch (state.scope) {
      RecScope.shared => _withPrefs(d, shared: next),
      RecScope.movies => _withPrefs(d, movies: () => next),
      RecScope.shows => _withPrefs(d, shows: () => next),
    });
  }

  /// Stages the defaults (weights, per-kind overrides, pins, ignores); Apply saves them.
  void restoreDefaults() {
    final i = state.info;
    if (i == null) return;
    _setDraft(_withPrefs(i.defaults, revision: i.saved.revision), notice: 'restored');
  }

  /// Drops the draft (nothing is written).
  void cancel() {
    final i = state.info;
    if (i == null) return;
    _setDraft(i.saved);
  }

  void _setDraft(RecPreferences draft, {String? notice}) {
    state = state.copyWith(draft: draft, notice: () => notice);
    _dirtyFlag.setDirty(state.dirty);
    _schedulePreview();
  }

  /// Shows series (or movie) picks in the preview.
  Future<void> setPreviewShows(bool shows) async {
    if (shows == state.previewShows && _handle != null) return;
    state = state.copyWith(previewShows: shows, preview: () => null, baselineIds: const []);
    await _openPreview(shows);
  }

  Future<void> _openPreview(bool shows) async {
    final old = _handle;
    _handle = null;
    if (old != null) _api.end(old);
    state = state.copyWith(previewBusy: true);
    try {
      final p = await _api.begin(isShow: shows);
      if (_disposed) {
        _api.end(p.handle);
        return;
      }
      if (state.previewShows != shows) {
        _api.end(p.handle); // the user switched while this was opening
        return;
      }
      _handle = p.handle;
      _handleShows = shows;
      final baseline = [for (final pick in p.picks) previewPickId(pick)];
      state = state.copyWith(preview: () => p, baselineIds: baseline, previewBusy: false);
      if (state.dirty) _schedulePreview(now: true);
    } catch (e) {
      logError('recommendation_preview', e);
      if (!_disposed) state = state.copyWith(previewBusy: false, notice: () => 'error');
    }
  }

  void _schedulePreview({bool now = false}) {
    _timer?.cancel();
    _timer = Timer(now ? Duration.zero : debounce, _runPreview);
  }

  Future<void> _runPreview() async {
    final handle = _handle, draft = state.draft;
    if (handle == null || draft == null || _disposed) return;
    final request = ++_request;
    final shows = _handleShows;
    state = state.copyWith(previewBusy: true);
    try {
      final p = await _api.preview(handle, draft, request);
      if (_disposed || request != _request || shows != state.previewShows) return;
      if (p.status == 'expired') {
        await _openPreview(state.previewShows);
        return;
      }
      state = state.copyWith(
        preview: p.status == 'ok' || p.status == 'no_history' ? () => p : null,
        previewBusy: false,
        notice: p.status == 'invalid' ? () => p.code : null,
      );
    } catch (e) {
      logError('recommendation_preview', e);
      if (!_disposed && request == _request) {
        state = state.copyWith(previewBusy: false, notice: () => 'error');
      }
    }
  }

  /// Saves the draft. On a conflict the newer saved values are loaded and the
  /// draft kept, so the user can apply again on purpose.
  Future<void> apply() async {
    final i = state.info, d = state.draft;
    if (i == null || d == null || state.applying) return;
    state = state.copyWith(applying: true, notice: () => null);
    try {
      final out = await _api.apply(i.saved.revision, d);
      if (_disposed) return;
      final info = _withInfo(i, out.current);
      switch (out.status) {
        case 'saved':
          state = state.copyWith(info: info, draft: out.current, applying: false, notice: () => 'saved');
          _dirtyFlag.setDirty(false);
          ref.read(recommendationPreferencesRevisionProvider.notifier).bump();
          // The saved settings are now the baseline; re-open so the preview
          // shows what Home will show.
          unawaited(_openPreview(state.previewShows));
        case 'conflict':
          state = state.copyWith(
            info: info,
            draft: _withPrefs(d, revision: out.current.revision),
            applying: false,
            notice: () => 'conflict',
          );
        default:
          state = state.copyWith(applying: false, notice: () => out.code ?? out.status);
      }
    } catch (e) {
      logError('recommendation_apply', e);
      if (!_disposed) state = state.copyWith(applying: false, notice: () => 'error');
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
