import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';
import '../../player/presentation/player_screen.dart';

final showDetailProvider = FutureProvider.family<ShowDetail, String>(
  (ref, imdbId) => catalog.showDetail(imdbId: imdbId),
);

/// Show page: seasons and episodes, tap an episode to play.
class ShowDetailsScreen extends ConsumerStatefulWidget {
  const ShowDetailsScreen({super.key, required this.show});

  final ShowItem show;

  @override
  ConsumerState<ShowDetailsScreen> createState() => _ShowDetailsScreenState();
}

class _ShowDetailsScreenState extends ConsumerState<ShowDetailsScreen> {
  int? _season;

  @override
  Widget build(BuildContext context) {
    final detail = ref.watch(showDetailProvider(widget.show.imdbId));
    return Scaffold(
      appBar: AppBar(title: Text(widget.show.title)),
      body: detail.when(
        loading: () => const Center(child: CircularProgressIndicator()),
        error: (e, _) => Center(child: Text('$e')),
        data: (d) {
          final seasons = {for (final e in d.episodes) e.season}.toList()..sort();
          if (seasons.isEmpty) return const Center(child: Text('No episodes yet'));
          final season = _season ?? seasons.last;
          final episodes = d.episodes.where((e) => e.season == season).toList()
            ..sort((a, b) => a.episode.compareTo(b.episode));
          return ListView(
            padding: const EdgeInsets.all(16),
            children: [
              Text(d.synopsis, style: Theme.of(context).textTheme.bodyLarge),
              const SizedBox(height: 16),
              Wrap(
                spacing: 8,
                children: [
                  for (final s in seasons)
                    ChoiceChip(
                      label: Text(s == 0 ? 'Specials' : 'Season $s'),
                      selected: s == season,
                      onSelected: (_) => setState(() => _season = s),
                    ),
                ],
              ),
              const SizedBox(height: 8),
              for (final e in episodes) _EpisodeTile(show: widget.show, episode: e),
            ],
          );
        },
      ),
    );
  }
}

class _EpisodeTile extends StatelessWidget {
  const _EpisodeTile({required this.show, required this.episode});

  final ShowItem show;
  final EpisodeItem episode;

  @override
  Widget build(BuildContext context) {
    final best = catalog.pickBestSource(sources: episode.sources, maxHeight: 1080);
    final code = 'S${episode.season.toString().padLeft(2, '0')}'
        'E${episode.episode.toString().padLeft(2, '0')}';
    return ListTile(
      leading: Text(code),
      title: Text(episode.title.isEmpty ? code : episode.title),
      subtitle: Text(
        episode.overview,
        maxLines: 2,
        overflow: TextOverflow.ellipsis,
      ),
      trailing: best == null ? null : Text(best.quality),
      enabled: best != null,
      onTap: best == null
          ? null
          : () => context.push(
                '/player',
                extra: PlayRequest(
                  title: '${show.title} · $code',
                  source: best,
                  season: episode.season,
                  episode: episode.episode,
                  alternatives: episode.sources,
                ),
              ),
    );
  }
}
