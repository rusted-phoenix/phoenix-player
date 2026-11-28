/// Finds the episode after the one playing and the torrent to fetch it from.
///
/// The catalog lists episodes without torrents (sources come from the user's stream
/// addons, fetched per episode), so the player resolves the next episode itself.
library;

import '../../../src/rust/api/types.dart' show EpisodeItem, SourceItem;
import '../../browse/application/library_providers.dart' show extractInfoHash;

/// `S01E02`.
String episodeLabel(int season, int episode) =>
    'S${season.toString().padLeft(2, '0')}E${episode.toString().padLeft(2, '0')}';

/// The first aired, non-special episode after `season`/`episode`, or `null`.
///
/// Crosses into the next season. [nowUnixSecs] decides what has aired (episodes
/// without an air date count as aired).
EpisodeItem? nextEpisodeAfter(
  List<EpisodeItem> episodes,
  int season,
  int episode, {
  required int nowUnixSecs,
}) {
  EpisodeItem? best;
  for (final e in episodes) {
    if (e.season <= 0) continue;
    final after = e.season > season || (e.season == season && e.episode > episode);
    if (!after) continue;
    final aired = e.firstAired;
    if (aired != null && aired > nowUnixSecs) continue;
    if (best == null ||
        e.season < best.season ||
        (e.season == best.season && e.episode < best.episode)) {
      best = e;
    }
  }
  return best;
}

/// The torrent for the next episode: the same torrent as [current] when it has the
/// episode too (season pack, no new swarm), else the best one no higher than the
/// current quality via [pick].
SourceItem? pickNextEpisodeSource({
  required List<SourceItem> sources,
  required SourceItem current,
  required SourceItem? Function(List<SourceItem> pool, int maxHeight) pick,
}) {
  if (sources.isEmpty) return null;
  final hash = extractInfoHash(current.magnet);
  if (hash != null) {
    for (final s in sources) {
      if (extractInfoHash(s.magnet) == hash) return s;
    }
  }
  return pick(sources, current.height > 0 ? current.height : 1080);
}
