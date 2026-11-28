/// Picks the next torrent to try when the playing one stalls.
library;

import '../../../src/rust/api/types.dart' show SourceItem;
import '../../browse/application/library_providers.dart' show extractInfoHash;

String _key(SourceItem s) => extractInfoHash(s.magnet) ?? s.magnet.trim();

/// Best other source for the same title/episode, or `null` when none is left.
///
/// Skips [current] and everything in [tried] (info-hashes, or magnets without one),
/// drops dead (0-seed) torrents when live ones exist, and asks [pick] (the app's
/// best-source ranking) for the best one no higher than the current quality.
SourceItem? pickFallbackSource({
  required SourceItem current,
  required List<SourceItem> alternatives,
  required Set<String> tried,
  required SourceItem? Function(List<SourceItem> pool, int maxHeight) pick,
}) {
  final skip = {...tried, _key(current)};
  final seen = <String>{};
  final pool = <SourceItem>[];
  for (final s in alternatives) {
    final k = _key(s);
    if (skip.contains(k) || !seen.add(k)) continue;
    pool.add(s);
  }
  if (pool.isEmpty) return null;
  final live = pool.where((s) => s.seeds > 0).toList();
  final candidates = live.isNotEmpty ? live : pool;
  return pick(candidates, current.height > 0 ? current.height : 1080);
}

/// The key [pickFallbackSource] uses to remember a tried source.
String sourceKey(SourceItem s) => _key(s);
