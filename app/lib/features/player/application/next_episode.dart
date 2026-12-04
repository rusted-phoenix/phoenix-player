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

/// The next episode found by [lookUpNextEpisode]: the episode, the torrent to play it
/// from and every torrent offered for it (stall fallbacks).
typedef NextEpisodePick = ({EpisodeItem episode, SourceItem source, List<SourceItem> sources});

/// Looks up the episode after `season`/`episode` and picks its torrent.
///
/// The lookups take a while, and the player may close or move on meanwhile, so
/// [stillWanted] is asked after each one; once it says no, nothing else runs.
/// [readFits] (the free-space check) is read only then, because reading a closed
/// page's providers throws.
Future<NextEpisodePick?> lookUpNextEpisode({
  required int season,
  required int episode,
  required SourceItem current,
  required int nowUnixSecs,
  required Future<List<EpisodeItem>> Function() loadEpisodes,
  required Future<List<SourceItem>> Function(EpisodeItem next) loadSources,
  required bool Function() stillWanted,
  required bool Function(SourceItem) Function() readFits,
  required SourceItem? Function(List<SourceItem> pool, int maxHeight) pick,
}) async {
  final episodes = await loadEpisodes();
  if (!stillWanted()) return null;
  final next = nextEpisodeAfter(episodes, season, episode, nowUnixSecs: nowUnixSecs);
  if (next == null) return null;
  final sources = await loadSources(next);
  if (!stillWanted()) return null;
  final fits = readFits();
  final source = pickNextEpisodeSource(
    sources: sources,
    current: current,
    // The next episode must fit too (counting what this one frees once done).
    pick: (pool, maxHeight) => pick(pool.where(fits).toList(), maxHeight),
  );
  if (source == null) return null;
  return (episode: next, source: source, sources: sources);
}
