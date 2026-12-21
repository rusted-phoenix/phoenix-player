import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../src/rust/api/recommendations.dart' as rust;

/// Settings → Recommendations as the editor needs it, behind an interface so
/// tests can use a fake. Rust validates; nothing here interprets the values.
abstract class RecommendationApi {
  /// Saved preferences, defaults and limits.
  rust.RecSettingsInfo settings();

  /// Saves [draft] if the saved revision is still [expectedRevision].
  Future<rust.RecApplyOutcome> apply(int expectedRevision, rust.RecPreferences draft);

  /// Opens a frozen preview of movie or series picks (Home's picks with the
  /// saved preferences).
  Future<rust.RecPreview> begin({required bool isShow});

  /// Re-ranks an open preview for [draft]; [request] is echoed back.
  Future<rust.RecPreview> preview(int handle, rust.RecPreferences draft, int request);

  /// Closes a preview (safe to call twice).
  void end(int handle);

  /// Lists local library history (and stale pinned/ignored ids) for the History
  /// choices editor. Purely local (zero network calls).
  rust.RecHistoryPage history({
    String query = '',
    String kind = 'all',
    String action = 'all',
    int cursor = 0,
    int pageSize = 25,
    List<String>? draftPinned,
    List<String>? draftIgnored,
  });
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
  Future<rust.RecPreview> begin({required bool isShow}) => rust.beginRecommendationPreview(isShow: isShow);

  @override
  Future<rust.RecPreview> preview(int handle, rust.RecPreferences draft, int request) =>
      rust.previewRecommendations(handle: handle, draft: draft, request: request);

  @override
  void end(int handle) => rust.endRecommendationPreview(handle: handle);

  @override
  rust.RecHistoryPage history({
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
}

final recommendationApiProvider = Provider<RecommendationApi>((ref) => const BridgeRecommendationApi());
