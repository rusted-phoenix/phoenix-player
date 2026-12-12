import '../../../src/rust/api/types.dart';
import 'library_providers.dart';

/// Most cards the TV home screen's Watch Next row gets (the row mixes all apps).
const kWatchNextLimit = 10;

/// The TV home screen's Watch Next row for the app's Continue Watching [items]
/// (newest first, as the store lists them): one entry per movie or episode,
/// keyed like its card, for `WatchNext.sync` on the Android side.
List<Map<String, Object?>> watchNextEntries(List<WatchProgressItem> items, {int limit = kWatchNextLimit}) {
  return [
    for (final p in continueWatchingCards(items).take(limit))
      {
        'key': progressScopeKey(p),
        'title': p.media.title,
        'isMovie': p.media.isMovie,
        'season': p.season,
        'episode': p.episode,
        // The row's tiles are wide: the backdrop fits them, the poster is the fallback.
        'image': _nonEmpty(p.media.fanart) ?? _nonEmpty(p.media.poster),
        'wide': _nonEmpty(p.media.fanart) != null,
        'positionMs': p.positionSecs * 1000,
        'durationMs': p.durationSecs * 1000,
        'updatedAtMs': p.updatedAt * 1000,
      },
  ];
}

/// The card [key] (as in [watchNextEntries]) points at, or null when it's gone.
WatchProgressItem? watchNextCard(List<WatchProgressItem> items, String key) {
  for (final p in continueWatchingCards(items)) {
    if (progressScopeKey(p) == key) return p;
  }
  return null;
}

String? _nonEmpty(String? s) => s == null || s.isEmpty ? null : s;
