import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/types.dart';
import '../application/browse_providers.dart';
import 'poster_card.dart';

export '../application/browse_providers.dart' show BrowseKind;

/// Poster grid with search, for movies or shows.
class BrowseScreen extends ConsumerStatefulWidget {
  const BrowseScreen({super.key, required this.kind});

  final BrowseKind kind;

  @override
  ConsumerState<BrowseScreen> createState() => _BrowseScreenState();
}

class _BrowseScreenState extends ConsumerState<BrowseScreen> {
  final _searchCtrl = TextEditingController();
  String _keywords = '';
  SortBy _sort = SortBy.trending;
  String? _genre;

  BrowseQuery get _query =>
      (kind: widget.kind, keywords: _keywords, sort: _sort, genre: _genre);

  @override
  void dispose() {
    _searchCtrl.dispose();
    super.dispose();
  }

  bool _onScroll(ScrollNotification n) {
    if (n.metrics.pixels > n.metrics.maxScrollExtent - 800) {
      ref.read(browseProvider(_query).notifier).loadMore();
    }
    return false;
  }

  void _clearSearch() {
    _searchCtrl.clear();
    setState(() => _keywords = '');
  }

  @override
  Widget build(BuildContext context) {
    final page = ref.watch(browseProvider(_query));
    final genres = ref.watch(genresProvider(widget.kind)).value ?? const <GenreItem>[];
    return Scaffold(
      appBar: AppBar(
        title: SizedBox(
          height: 44,
          child: SearchBar(
            controller: _searchCtrl,
            hintText: widget.kind == BrowseKind.movies ? 'Search movies' : 'Search shows',
            leading: const Icon(Icons.search),
            trailing: [
              if (_keywords.isNotEmpty || _searchCtrl.text.isNotEmpty)
                IconButton(
                  icon: const Icon(Icons.close),
                  tooltip: 'Clear search',
                  onPressed: _clearSearch,
                ),
            ],
            onChanged: (_) => setState(() {}),
            onSubmitted: (v) => setState(() => _keywords = v),
          ),
        ),
        actions: [
          PopupMenuButton<SortBy>(
            icon: const Icon(Icons.sort),
            initialValue: _sort,
            onSelected: (s) => setState(() => _sort = s),
            itemBuilder: (_) => [
              for (final s in SortBy.values) PopupMenuItem(value: s, child: Text(_sortLabel(s))),
            ],
          ),
        ],
      ),
      body: Column(
        children: [
          if (genres.isNotEmpty)
            SizedBox(
              height: 48,
              child: ListView.separated(
                scrollDirection: Axis.horizontal,
                padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 6),
                itemCount: genres.length + 1,
                separatorBuilder: (_, _) => const SizedBox(width: 8),
                itemBuilder: (_, i) {
                  if (i == 0) {
                    return ChoiceChip(
                      label: const Text('All'),
                      selected: _genre == null,
                      onSelected: (_) => setState(() => _genre = null),
                    );
                  }
                  final g = genres[i - 1];
                  return ChoiceChip(
                    label: Text(g.title),
                    selected: _genre == g.key,
                    onSelected: (_) => setState(() => _genre = _genre == g.key ? null : g.key),
                  );
                },
              ),
            ),
          Expanded(
            child: page.when(
              loading: () => const Center(child: CircularProgressIndicator()),
              error: (e, _) => _ErrorView(
                message: '$e',
                onRetry: () => ref.invalidate(browseProvider(_query)),
              ),
              data: (p) => p.items.isEmpty
                  ? const Center(child: Text('Nothing found'))
                  : NotificationListener<ScrollNotification>(
                      onNotification: _onScroll,
                      child: GridView.builder(
                        padding: const EdgeInsets.all(16),
                        gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
                          maxCrossAxisExtent: 180,
                          childAspectRatio: 0.55,
                          crossAxisSpacing: 16,
                          mainAxisSpacing: 16,
                        ),
                        itemCount: p.items.length,
                        itemBuilder: (context, i) => _card(context, p.items[i]),
                      ),
                    ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _card(BuildContext context, Object item) {
    return switch (item) {
      MovieItem m => PosterCard(
          title: m.title,
          subtitle: m.year?.toString() ?? '',
          poster: m.poster,
          rating: m.rating,
          onTap: () => context.push('/movie', extra: m),
        ),
      ShowItem s => PosterCard(
          title: s.title,
          subtitle: [
            if (s.year != null) '${s.year}',
            '${s.numSeasons} ${s.numSeasons == 1 ? 'season' : 'seasons'}',
          ].join(' · '),
          poster: s.poster,
          rating: s.rating,
          onTap: () => context.push('/show', extra: s),
        ),
      _ => const SizedBox.shrink(),
    };
  }
}

String _sortLabel(SortBy s) => switch (s) {
      SortBy.trending => 'Trending',
      SortBy.popularity => 'Popular',
      SortBy.lastAdded => 'Last added',
      SortBy.year => 'Year',
      SortBy.title => 'Title',
      SortBy.rating => 'Rating',
    };

class _ErrorView extends StatelessWidget {
  const _ErrorView({required this.message, required this.onRetry});

  final String message;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Icon(Icons.cloud_off, size: 48),
          const SizedBox(height: 12),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 32),
            child: Text(message, textAlign: TextAlign.center),
          ),
          const SizedBox(height: 12),
          FilledButton(onPressed: onRetry, child: const Text('Retry')),
        ],
      ),
    );
  }
}
