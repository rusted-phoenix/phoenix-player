import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../features/diagnostics/presentation/phoenix_error_text.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/types.dart';
import 'tv_browse_filters.dart';
import 'tv_movie_screen.dart' show showTvTitleActions;
import 'tv_title_page.dart';
import 'tv_widgets.dart';

/// The Movies and Series lists on Android TV: a [TvTitlePage] with one Filters
/// button.
class TvBrowseScreen extends ConsumerStatefulWidget {
  const TvBrowseScreen({super.key, required this.kind});

  final BrowseKind kind;

  @override
  ConsumerState<TvBrowseScreen> createState() => _TvBrowseScreenState();
}

class _TvBrowseScreenState extends ConsumerState<TvBrowseScreen> {
  final _filtersNode = FocusNode(debugLabel: 'tv-filters');
  final _retryNode = FocusNode(debugLabel: 'tv-retry');
  final _loadMoreNode = FocusNode(debugLabel: 'tv-load-more');

  @override
  void dispose() {
    _filtersNode.dispose();
    _retryNode.dispose();
    _loadMoreNode.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final kind = widget.kind;
    final filter = ref.watch(browseFilterProvider(kind));
    final tmdb = ref.watch(usesTmdbProvider);
    final query = filter.toQuery(kind, tmdb: tmdb);
    final config = watchBrowseConfig(ref, query);
    final page = resolveBrowsePage(ref.watch(browseProvider(query)), config);
    final activePage = page.whenOrNull(data: (p) => p);
    final years = ref.watch(yearsProvider(kind)).value ?? const <String>[];
    final studios = tmdb ? ref.watch(studiosProvider(kind)).value ?? const <StudioItem>[] : const <StudioItem>[];
    final items = activePage?.items ?? const <Object>[];
    final needsManualMore = activePage != null && activePage.needsManualLoadMore;
    final loadMoreFailed = activePage?.loadMoreFailed ?? false;

    return TvTitlePage(
      list: (query, config),
      paginationKey: page,
      sections: [
        TvTitleSection(
          items: items,
          tile: items.isNotEmpty && needsManualMore
              ? TvTitleTile(
                  icon: loadMoreFailed ? Icons.refresh_rounded : Icons.expand_more_rounded,
                  label: loadMoreFailed ? l.retry : l.browseLoadMore,
                  onPressed: () => ref.read(browseProvider(query).notifier).loadMoreManually(),
                )
              : null,
        ),
      ],
      headerNode: _filtersNode,
      header: TvListHeader(
        title: kind == BrowseKind.movies ? l.navMovies : l.navSeries,
        button: TvButton(
          focusNode: _filtersNode,
          icon: Icons.filter_list_rounded,
          label: l.filters,
          onPressed: () => showTvBrowseFilters(context, kind),
        ),
        caption: browseHeading(
          l,
          filter,
          tmdb: tmdb,
          year: tmdb ? query.year : query.year ?? years.firstOrNull,
          studioName: studioNameOf(query.studio, studios),
        ),
      ),
      placeholder: page.when(
        loading: () => const TvListLoading(),
        error: (e, _) => TvListMessage(
          icon: Icons.cloud_off_rounded,
          message: PhoenixErrorText.error(e, source: 'browse', center: true),
          button: TvButton(
            focusNode: _retryNode,
            icon: Icons.refresh_rounded,
            label: l.retry,
            onPressed: () {
              _retryNode.unfocus();
              ref.invalidate(browseProvider(query));
            },
          ),
        ),
        data: (p) => TvListMessage.text(
          icon: Icons.search_off_rounded,
          title: l.nothingFound,
          hint: l.nothingFoundHint,
          button: p.needsManualLoadMore
              ? TvButton(
                  focusNode: _loadMoreNode,
                  icon: p.loadMoreFailed ? Icons.refresh_rounded : Icons.expand_more_rounded,
                  label: p.loadMoreFailed ? l.retry : l.browseLoadMore,
                  onPressed: () => ref.read(browseProvider(query).notifier).loadMoreManually(),
                )
              : null,
        ),
      ),
      emptyFocus: page.when(
        loading: () => null,
        error: (_, _) => _retryNode,
        data: (p) => p.needsManualLoadMore ? _loadMoreNode : _filtersNode,
      ),
      onNearEnd: () => ref.read(browseProvider(query).notifier).loadMore(),
      onOpen: (item) => context.push(item is MovieItem ? '/movie' : '/show', extra: item),
      onActions: (item) => showTvTitleActions(
        context,
        ref,
        item is MovieItem ? LibraryEntry.movie(item) : LibraryEntry.show(item as ShowItem),
      ),
    );
  }
}
