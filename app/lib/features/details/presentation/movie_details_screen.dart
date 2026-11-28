import 'package:cached_network_image/cached_network_image.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';
import '../../player/presentation/player_screen.dart';
import 'source_picker.dart';

/// Movie page: art, synopsis, torrent choice and Play.
class MovieDetailsScreen extends StatefulWidget {
  const MovieDetailsScreen({super.key, required this.movie});

  final MovieItem movie;

  @override
  State<MovieDetailsScreen> createState() => _MovieDetailsScreenState();
}

class _MovieDetailsScreenState extends State<MovieDetailsScreen> {
  SourceItem? _source;

  @override
  void initState() {
    super.initState();
    _source = catalog.pickBestSource(sources: widget.movie.sources, maxHeight: 1080);
  }

  @override
  Widget build(BuildContext context) {
    final m = widget.movie;
    final theme = Theme.of(context);
    final meta = [
      if (m.year != null) '${m.year}',
      if (m.runtimeMinutes != null) '${m.runtimeMinutes} min',
      if (m.certification != null) m.certification!,
      if (m.rating != null) '★ ${m.rating!.toStringAsFixed(1)}',
    ].join('  ·  ');
    return Scaffold(
      body: CustomScrollView(
        slivers: [
          SliverAppBar(
            expandedHeight: 320,
            pinned: true,
            flexibleSpace: FlexibleSpaceBar(
              title: Text(m.title),
              background: m.fanart == null
                  ? null
                  : CachedNetworkImage(
                      imageUrl: m.fanart!,
                      fit: BoxFit.cover,
                      memCacheWidth: 1280,
                      color: Colors.black45,
                      colorBlendMode: BlendMode.darken,
                      errorWidget: (_, _, _) => const SizedBox.shrink(),
                    ),
            ),
          ),
          SliverPadding(
            padding: const EdgeInsets.all(20),
            sliver: SliverList.list(
              children: [
                Text(meta, style: theme.textTheme.titleMedium),
                const SizedBox(height: 8),
                if (m.genres.isNotEmpty)
                  Wrap(
                    spacing: 6,
                    children: [for (final g in m.genres) Chip(label: Text(g))],
                  ),
                const SizedBox(height: 16),
                Text(m.synopsis, style: theme.textTheme.bodyLarge),
                const SizedBox(height: 24),
                SourcePicker(
                  sources: m.sources,
                  selected: _source,
                  onChanged: (s) => setState(() => _source = s),
                ),
                const SizedBox(height: 16),
                Align(
                  alignment: Alignment.centerLeft,
                  child: FilledButton.icon(
                    icon: const Icon(Icons.play_arrow),
                    label: const Text('Play'),
                    onPressed: _source == null
                        ? null
                        : () => context.push(
                              '/player',
                              extra: PlayRequest(
                                title: m.title,
                                source: _source!,
                                alternatives: widget.movie.sources,
                              ),
                            ),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}
