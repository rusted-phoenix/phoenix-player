import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/library_view.dart';
import '../../l10n/l10n.dart';
import '../desktop/desktop_browse_screen.dart' show openLibraryEntry;
import 'tv_browse_filters.dart';
import 'tv_movie_screen.dart' show showTvTitleActions;
import 'tv_title_page.dart';
import 'tv_widgets.dart';

/// Favorites and Watched on Android TV: a [TvTitlePage] of the user's own
/// titles, with movies or series only and the order behind Filters.
class TvLibraryScreen extends ConsumerStatefulWidget {
  const TvLibraryScreen({super.key, required this.watched});

  final bool watched;

  @override
  ConsumerState<TvLibraryScreen> createState() => _TvLibraryScreenState();
}

class _TvLibraryScreenState extends ConsumerState<TvLibraryScreen> {
  final _filtersNode = FocusNode(debugLabel: 'tv-filters');
  final _browseNode = FocusNode(debugLabel: 'tv-browse-movies');

  @override
  void dispose() {
    _filtersNode.dispose();
    _browseNode.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final watched = widget.watched;
    final all = ref.watch(libraryProvider.select((s) => watched ? s.watched : s.favorites)).values;
    final view = ref.watch(libraryViewProvider(watched));
    final title = watched ? l.navWatched : l.navFavorites;

    return TvTitlePage(
      list: view,
      sections: [TvTitleSection(items: libraryEntries(all, view))],
      headerNode: _filtersNode,
      header: all.isEmpty
          ? TvListHeader(title: title)
          : TvListHeader(
              title: title,
              button: TvButton(
                focusNode: _filtersNode,
                icon: Icons.filter_list_rounded,
                label: l.filters,
                onPressed: () => showTvLibraryFilters(context, watched: watched),
              ),
              caption: '${libraryKindLabel(l, view.kind, all)} · ${librarySortLabel(l, view.sort)}',
            ),
      placeholder: all.isEmpty
          // Not a dead end: offer the way to something worth saving.
          ? TvListMessage.text(
              icon: watched ? Icons.check_circle_outline_rounded : Icons.favorite_border_rounded,
              title: watched ? l.libraryEmptyWatched : l.libraryEmptyFavorites,
              hint: watched ? l.libraryEmptyWatchedHint : l.libraryEmptyFavoritesHint,
              button: TvButton(
                focusNode: _browseNode,
                icon: Icons.movie_outlined,
                label: l.libraryBrowseMovies,
                onPressed: () => context.go('/movies'),
              ),
            )
          : TvListMessage.text(
              icon: Icons.filter_list_off_rounded,
              title: view.kind == LibraryKind.movies ? l.libraryNoMoviesIn(title) : l.libraryNoSeriesIn(title),
            ),
      emptyFocus: all.isEmpty ? _browseNode : _filtersNode,
      onOpen: (item) => openLibraryEntry(context, item as LibraryEntry),
      onActions: (item) => showTvTitleActions(context, ref, item as LibraryEntry),
    );
  }
}
