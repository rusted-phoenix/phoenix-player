import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../src/rust/api/discover.dart' as discover;
import '../../../src/rust/api/recommendations.dart' as rust;

/// Settings → Recommendations as the editor needs it, behind an interface so
/// tests can use a fake. Rust validates; nothing here interprets the values.
abstract class RecommendationApi {
  /// Saved preferences, defaults and limits.
  rust.RecSettingsInfo settings();

  /// Saves [draft] if the saved revision is still [expectedRevision].
  Future<rust.RecApplyOutcome> apply(int expectedRevision, rust.RecPreferences draft);

  /// Opens a frozen preview of movie or series picks.
  ///
  /// When [allowNetwork] is `false` (default when opening Settings, switching
  /// preview tabs, or re-opening after Apply), strictly uses cached data with
  /// zero network requests. Pass `allowNetwork: true` only for an explicit
  /// user-triggered refresh.
  Future<rust.RecPreview> begin({required bool isShow, bool allowNetwork = false});

  /// Re-ranks an open preview for [draft]; [request] is echoed back.
  Future<rust.RecPreview> preview(int handle, rust.RecPreferences draft, int request);

  /// Closes a preview (safe to call twice).
  void end(int handle);

  /// Lightweight O(pins) summary counts backed by the revision-cached index.
  Future<rust.RecHistorySummary> historySummary({
    List<String>? draftPinned,
    List<String>? draftIgnored,
  });

  /// Lists local library history (and stale pinned/ignored ids) asynchronously
  /// from the revision-cached index (zero network calls).
  Future<rust.RecHistoryPage> history({
    String query = '',
    String kind = 'all',
    String action = 'all',
    int cursor = 0,
    int pageSize = 25,
    List<String>? draftPinned,
    List<String>? draftIgnored,
  });

  /// Forgets which Top picks were seen or opened on this device.
  Future<void> forgetSeenPicks();
}

/// The real bridge.
class BridgeRecommendationApi implements RecommendationApi {
  const BridgeRecommendationApi();

  @override
  rust.RecSettingsInfo settings() => rust.recommendationSettings();

  @override
  Future<rust.RecApplyOutcome> apply(int expectedRevision, rust.RecPreferences draft) =>
      rust.applyRecommendationPreferences(expectedRevision: expectedRevision, draft: draft);

  @override
  Future<rust.RecPreview> begin({required bool isShow, bool allowNetwork = false}) =>
      rust.beginRecommendationPreview(isShow: isShow, allowNetwork: allowNetwork);

  @override
  Future<rust.RecPreview> preview(int handle, rust.RecPreferences draft, int request) =>
      rust.previewRecommendations(handle: handle, draft: draft, request: request);

  @override
  void end(int handle) => rust.endRecommendationPreview(handle: handle);

  @override
  Future<rust.RecHistorySummary> historySummary({
    List<String>? draftPinned,
    List<String>? draftIgnored,
  }) => rust.recommendationHistorySummary(
    draftPinned: draftPinned,
    draftIgnored: draftIgnored,
  );

  @override
  Future<rust.RecHistoryPage> history({
    String query = '',
    String kind = 'all',
    String action = 'all',
    int cursor = 0,
    int pageSize = 25,
    List<String>? draftPinned,
    List<String>? draftIgnored,
  }) => rust.recommendationHistory(
    query: query,
    kind: kind,
    action: action,
    cursor: cursor,
    pageSize: pageSize,
    draftPinned: draftPinned,
    draftIgnored: draftIgnored,
  );

  @override
  Future<void> forgetSeenPicks() => discover.forgetSeenPicks();
}

final recommendationApiProvider = Provider<RecommendationApi>((ref) => const BridgeRecommendationApi());
