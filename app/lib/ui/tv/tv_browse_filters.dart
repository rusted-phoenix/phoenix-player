import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/library_view.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/types.dart';
import '../theme/phoenix_theme.dart';
import 'tv_settings_rows.dart';
import 'tv_widgets.dart';

/// Opens the filters of a TV list in a side panel. A choice applies at once,
/// to the list behind the panel; Back closes it.
Future<void> showTvBrowseFilters(BuildContext context, BrowseKind kind) =>
    showTvSidePanel<void>(context, builder: (_) => _Filters(kind: kind));

/// Opens the filters of Favorites or Watched, like [showTvBrowseFilters].
Future<void> showTvLibraryFilters(BuildContext context, {required bool watched}) =>
    showTvSidePanel<void>(context, builder: (_) => _LibraryFilters(watched: watched));

/// Movies or series, and the order.
class _LibraryFilters extends ConsumerWidget {
  const _LibraryFilters({required this.watched});

  final bool watched;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final view = ref.watch(libraryViewProvider(watched));
    final notifier = ref.read(libraryViewProvider(watched).notifier);
    final all = ref.watch(libraryProvider.select((s) => watched ? s.watched : s.favorites)).values;
    return _FiltersPanel(
      rows: [
        TvChoiceRow<LibraryKind>(
          key: const ValueKey('type'),
          autofocus: true,
          panelWidth: kTvSidePanelWidth,
          title: l.libraryType,
          value: view.kind,
          options: LibraryKind.values,
          label: (kind) => libraryKindLabel(l, kind, all),
          onChanged: notifier.setKind,
        ),
        TvChoiceRow<LibrarySort>(
          key: const ValueKey('sort'),
          panelWidth: kTvSidePanelWidth,
          title: l.sortBy,
          value: view.sort,
          options: LibrarySort.values,
          label: (sort) => librarySortLabel(l, sort),
          onChanged: notifier.setSort,
        ),
      ],
      onReset: notifier.reset,
    );
  }
}

/// Sort, genre, year and studio: those this list can be filtered by (the same
/// rules as on desktop and phones, see [BrowseFilterState]).
class _Filters extends ConsumerWidget {
  const _Filters({required this.kind});

  final BrowseKind kind;

  /// "All" in the lists below, where null means the panel was closed.
  static const _all = '';

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final filter = ref.watch(browseFilterProvider(kind));
    final notifier = ref.read(browseFilterProvider(kind).notifier);
    final tmdb = ref.watch(usesTmdbProvider);
    final genres = ref.watch(genresProvider(kind)).value ?? const <GenreItem>[];
    final years = ref.watch(yearsProvider(kind)).value ?? const <String>[];
    final studios = tmdb ? ref.watch(studiosProvider(kind)).value ?? const <StudioItem>[] : const <StudioItem>[];
    String? picked(String key) => key == _all ? null : key;

    final rows = <Widget>[
      TvChoiceRow<SortBy>(
        key: const ValueKey('sort'),
        autofocus: true,
        panelWidth: kTvSidePanelWidth,
        title: l.sortBy,
        value: filter.sortFor(tmdb: tmdb),
        options: browseSorts(tmdb: tmdb),
        label: (s) => sortLabel(l, s, tmdb: tmdb),
        onChanged: notifier.setSort,
      ),
      if (genres.isNotEmpty && filter.showsGenres(tmdb: tmdb))
        TvChoiceRow<String>(
          key: const ValueKey('genre'),
          panelWidth: kTvSidePanelWidth,
          title: l.genre,
          value: filter.genre ?? _all,
          options: [_all, for (final g in genres) g.key],
          label: (key) {
            final genre = genres.where((g) => g.key == key).firstOrNull;
            return key == _all ? l.filterAll : genreLabel(l, genre?.title ?? key);
          },
          onChanged: (key) => notifier.setGenre(picked(key)),
        ),
      if (years.isNotEmpty && filter.showsYear(tmdb: tmdb))
        TvChoiceRow<String>(
          key: const ValueKey('year'),
          panelWidth: kTvSidePanelWidth,
          title: l.sortYear,
          // Legacy's Newest always shows one year, the newest by default.
          value: filter.yearFor(tmdb: tmdb) ?? (tmdb ? _all : years.first),
          options: [if (tmdb) _all, ...years],
          label: (year) => yearLabel(l, picked(year)),
          onChanged: (year) => notifier.setYear(picked(year)),
        ),
      if (studios.isNotEmpty)
        TvChoiceRow<String>(
          key: const ValueKey('studio'),
          panelWidth: kTvSidePanelWidth,
          title: l.sortStudio,
          value: filter.studio ?? _all,
          options: [_all, for (final s in studios) s.key],
          label: (key) => studioNameOf(picked(key), studios) ?? l.filterAllStudios,
          onChanged: (key) => notifier.setStudio(picked(key)),
        ),
      // Picked in the search; OK removes it.
      if (filter.toQuery(kind, tmdb: tmdb).theme case final theme?)
        TvActionRow(
          key: const ValueKey('theme'),
          title: '${l.removeTheme}: ${themeLabel(l, theme) ?? theme}',
          icon: Icons.close_rounded,
          onPressed: () => notifier.setTheme(null),
        ),
    ];
    return _FiltersPanel(rows: rows, onReset: notifier.reset);
  }
}

/// The panel's title, its [rows] and Reset.
class _FiltersPanel extends StatelessWidget {
  const _FiltersPanel({required this.rows, required this.onReset});

  final List<Widget> rows;
  final VoidCallback onReset;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final all = [
      ...rows,
      TvActionRow(
        key: const ValueKey('reset'),
        title: l.reset,
        icon: Icons.restart_alt_rounded,
        onPressed: onReset,
      ),
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          l.filters,
          style: const TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: PhoenixType.heading,
            fontWeight: FontWeight.w700,
          ),
        ),
        const SizedBox(height: 18),
        Expanded(
          child: TvListClip(
            child: SingleChildScrollView(
              clipBehavior: Clip.none,
              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (final (i, row) in all.indexed)
                    Padding(key: row.key, padding: EdgeInsets.only(top: i > 0 ? 8 : 0), child: row),
                ],
              ),
            ),
          ),
        ),
      ],
    );
  }
}
