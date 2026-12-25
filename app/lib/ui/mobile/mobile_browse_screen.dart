import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/browse_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../features/browse/application/release.dart';
import '../../src/rust/api/types.dart';
import '../desktop/desktop_browse_screen.dart'
    show BrowseEndListener, browseFanartOf, browsePosterOf, openLibraryEntry;
import '../desktop/desktop_wallpaper.dart' show SetShellWallpaper;
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';
import 'mobile_glass_header.dart';
import 'mobile_home_screen.dart';
import 'mobile_shell.dart' show mobileDockClearance;
import 'mobile_widgets.dart';
import '../../l10n/l10n.dart';

/// iOS-first Liquid Glass browse screen (Movies / Series) with floating glass
/// search pill, sort selector, scrollable genre capsules, and 3-column poster grid.
class MobileBrowseScreen extends ConsumerStatefulWidget {
  const MobileBrowseScreen({super.key, required this.kind});

  final BrowseKind kind;

  @override
  ConsumerState<MobileBrowseScreen> createState() => _MobileBrowseScreenState();
}

class _MobileBrowseScreenState extends ConsumerState<MobileBrowseScreen> {
  final _searchCtrl = TextEditingController();

  @override
  void initState() {
    super.initState();
    _searchCtrl.text = ref.read(browseFilterProvider(widget.kind)).keywords;
  }

  @override
  void dispose() {
    _searchCtrl.dispose();
    super.dispose();
  }

  /// A choice as a bottom sheet (thumb-reachable, matches the other sheets).
  /// Answers null when dismissed.
  Future<T?> _pickOption<T>({
    required String title,
    required List<T> options,
    required String Function(T) label,
    required T current,
  }) {
    return showModalBottomSheet<T>(
      context: context,
      // Root navigator: tab screens live under the floating dock, which would
      // otherwise cover the bottom of the sheet.
      useRootNavigator: true,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: Colors.transparent,
      elevation: 0,
      builder: (sheetContext) {
        // Fixed heights, so a short list's sheet ends right under its last row.
        final text = MediaQuery.textScalerOf(sheetContext);
        final titleHeight = 24 + text.scale(PhoenixType.title) * 1.2;
        final rowHeight = math.max(56.0, 16 + text.scale(24));
        const bottomGap = 8.0;
        return MobileListSheet(
          contentHeight: titleHeight + rowHeight * options.length + bottomGap,
          builder: (context, controller) => Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Container(
                height: titleHeight,
                padding: const EdgeInsets.fromLTRB(kMobilePagePadding, 16, kMobilePagePadding, 8),
                child: MobileSectionTitle(title),
              ),
              Expanded(
                child: ListView.builder(
                  controller: controller,
                  padding: EdgeInsets.only(bottom: bottomGap + MediaQuery.paddingOf(context).bottom),
                  itemExtent: rowHeight,
                  itemCount: options.length,
                  itemBuilder: (context, i) {
                    final o = options[i];
                    return ListTile(
                      contentPadding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
                      title: Text(
                        label(o),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: o == current ? PhoenixColors.accent : PhoenixColors.textPrimary,
                          fontWeight: o == current ? FontWeight.w700 : FontWeight.w500,
                        ),
                      ),
                      trailing: o == current ? const Icon(Icons.check_rounded, color: PhoenixColors.accent) : null,
                      onTap: () => Navigator.of(sheetContext).pop(o),
                    );
                  },
                ),
              ),
            ],
          ),
        );
      },
    );
  }

  Future<void> _pickSort(SortBy current, {required bool tmdb}) async {
    final l = context.l10n;
    final picked = await _pickOption<SortBy>(
      title: l.sortBy,
      options: browseSorts(tmdb: tmdb),
      label: (s) => sortLabel(l, s, tmdb: tmdb),
      current: current,
    );
    if (picked != null && picked != current && mounted) {
      ref.read(browseFilterProvider(widget.kind).notifier).setSort(picked);
    }
  }

  /// TMDB's Studio menu: All studios, the big studios and networks.
  Future<void> _pickStudio(List<StudioItem> studios, String? current) async {
    final l = context.l10n;
    // A dismissed sheet answers null, so All studios travels as ''.
    final picked = await _pickOption<String>(
      title: l.sortStudio,
      options: ['', for (final s in studios) s.key],
      label: (k) => studioNameOf(k, studios) ?? l.filterAllStudios,
      current: current ?? '',
    );
    if (picked != null && mounted) {
      ref.read(browseFilterProvider(widget.kind).notifier).setStudio(picked.isEmpty ? null : picked);
    }
  }

  /// TMDB's year menu: All years, recent years, decades.
  Future<void> _pickYear(List<String> years, String? current) async {
    final l = context.l10n;
    // A dismissed sheet answers null, so All years travels as ''.
    final picked = await _pickOption<String>(
      title: l.sortYear,
      options: ['', ...years],
      label: (y) => yearLabel(l, y.isEmpty ? null : y),
      current: current ?? '',
    );
    if (picked != null && mounted) {
      ref.read(browseFilterProvider(widget.kind).notifier).setYear(picked.isEmpty ? null : picked);
    }
  }

  @override
  Widget build(BuildContext context) {
    final filter = ref.watch(browseFilterProvider(widget.kind));
    final tmdb = ref.watch(usesTmdbProvider);
    final query = filter.toQuery(widget.kind, tmdb: tmdb);
    final sort = filter.sortFor(tmdb: tmdb);
    final page = ref.watch(browseProvider(query));
    final genres = ref.watch(genresProvider(widget.kind)).value ?? const <GenreItem>[];
    final years = ref.watch(yearsProvider(widget.kind)).value ?? const <String>[];
    // TMDB: null is All years. Legacy's Newest shows one year: the picked
    // one, else the newest the catalog has.
    final year = tmdb ? query.year : query.year ?? years.firstOrNull;
    final studios = tmdb ? ref.watch(studiosProvider(widget.kind)).value ?? const <StudioItem>[] : const <StudioItem>[];
    final studioName = studioNameOf(query.studio, studios);
    final l = context.l10n;
    final title = widget.kind == BrowseKind.movies ? l.navMovies : l.navSeries;
    final first = page.value?.items.firstOrNull;

    // The grid scrolls under the header, which frosts over it.
    return MobileGlassHeaderPage(
      header: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          // The first title's art is this tab's blurred wallpaper.
          SetShellWallpaper(
            tab: widget.kind == BrowseKind.movies ? '/movies' : '/shows',
            url: first == null ? null : browseFanartOf(first) ?? browsePosterOf(first),
          ),
          Padding(
            padding: const EdgeInsets.fromLTRB(kMobilePagePadding, 12, kMobilePagePadding, 12),
            child: Row(
              children: [
                Expanded(child: MobilePageTitle(title)),
                const SizedBox(width: 12),
                MobilePillButton(
                  icon: Icons.sort_rounded,
                  iconColor: PhoenixColors.accent,
                  label: sortLabel(l, sort, tmdb: tmdb),
                  onTap: () => _pickSort(sort, tmdb: tmdb),
                ),
                const SizedBox(width: 8),
                const MobileSettingsButton(),
              ],
            ),
          ),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
            child: _MobileSearchBar(
              controller: _searchCtrl,
              hintText: widget.kind == BrowseKind.movies ? l.searchMoviesHint : l.searchSeriesHint,
              showClear: filter.keywords.isNotEmpty || _searchCtrl.text.isNotEmpty,
              onChanged: (_) => setState(() {}),
              onSubmitted: (v) =>
                  ref.read(browseFilterProvider(widget.kind).notifier).setKeywords(v.trim()),
              onClear: () {
                _searchCtrl.clear();
                ref.read(browseFilterProvider(widget.kind).notifier).clearSearch();
              },
            ),
          ),
          // Legacy's Newest takes a year instead of a genre (a year is required: no "All").
          if (!tmdb && filter.showsYear(tmdb: false) && years.isNotEmpty) ...[
            const SizedBox(height: 12),
            MobileChipStrip(
              padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
              children: [
                for (final y in years)
                  MobileChip(
                    label: y,
                    active: y == year,
                    onTap: () => ref.read(browseFilterProvider(widget.kind).notifier).setYear(y),
                  ),
              ],
            ),
          ] else if (filter.showsGenres(tmdb: tmdb) && (genres.isNotEmpty || tmdb)) ...[
            const SizedBox(height: 12),
            MobileChipStrip(
              padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
              children: [
                // TMDB: every sort takes a year or decade too, picked from a sheet.
                if (tmdb)
                  MobileChip(
                    label: yearLabel(l, year),
                    active: year != null,
                    trailingIcon: Icons.expand_more_rounded,
                    onTap: () => _pickYear(years, year),
                  ),
                if (studios.isNotEmpty)
                  MobileChip(
                    label: studioName ?? l.filterAllStudios,
                    active: studioName != null,
                    trailingIcon: Icons.expand_more_rounded,
                    onTap: () => _pickStudio(studios, query.studio),
                  ),
                MobileChip(
                  label: l.filterAll,
                  active: filter.genre == null,
                  onTap: () => ref.read(browseFilterProvider(widget.kind).notifier).setGenre(null),
                ),
                for (final g in genres)
                  MobileChip(
                    label: genreLabel(l, g.title),
                    active: filter.genre == g.key,
                    onTap: () => ref
                        .read(browseFilterProvider(widget.kind).notifier)
                        .setGenre(filter.genre == g.key ? null : g.key),
                  ),
              ],
            ),
          ],
          const SizedBox(height: 12),
        ],
      ),
      body: (context, headerHeight) => page.when(
        loading: () => Padding(
          padding: EdgeInsets.only(top: headerHeight),
          child: const Center(child: CircularProgressIndicator(color: PhoenixColors.accent)),
        ),
        error: (e, _) => Padding(
          padding: EdgeInsets.only(top: headerHeight),
          child: MobileLoadError(error: e, onRetry: () => ref.invalidate(browseProvider(query))),
        ),
        data: (p) => p.items.isEmpty
            ? Padding(
                padding: EdgeInsets.only(top: headerHeight),
                child: MobileStateMessage(
                  icon: Icons.search_off_rounded,
                  title: l.nothingFound,
                  message: l.nothingFoundHint,
                ),
              )
            : BrowseEndListener(
                ahead: (_) => 700,
                onNearEnd: () => ref.read(browseProvider(query).notifier).loadMore(),
                child: GridView.builder(
                  keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
                  padding: EdgeInsets.fromLTRB(
                    kMobilePagePadding,
                    headerHeight,
                    kMobilePagePadding,
                    math.max(
                      mobileDockClearance(context),
                      MediaQuery.viewInsetsOf(context).bottom + 20,
                    ),
                  ),
                  gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(
                    crossAxisCount: 3,
                    childAspectRatio: 0.58,
                    crossAxisSpacing: 12,
                    mainAxisSpacing: 14,
                  ),
                  itemCount: p.items.length,
                  itemBuilder: (context, i) => switch (p.items[i]) {
                    MovieItem m => MobilePosterTile(
                      title: m.title,
                      poster: m.poster,
                      rating: m.rating,
                      release: m.comesOut,
                      imdbId: m.imdbId,
                      onTap: () => context.push('/movie', extra: m),
                    ),
                    ShowItem s => MobilePosterTile(
                      title: s.title,
                      poster: s.poster,
                      rating: s.rating,
                      imdbId: s.imdbId,
                      onTap: () => context.push('/show', extra: s),
                    ),
                    _ => const SizedBox.shrink(),
                  },
                ),
              ),
      ),
    );
  }
}

/// iOS-first Liquid Glass Library screen with Favorites / Watched segmented control.
class MobileLibraryScreen extends ConsumerStatefulWidget {
  const MobileLibraryScreen({super.key, this.initialWatched = false});

  final bool initialWatched;

  @override
  ConsumerState<MobileLibraryScreen> createState() => _MobileLibraryScreenState();
}

class _MobileLibraryScreenState extends ConsumerState<MobileLibraryScreen> {
  late bool _watched = widget.initialWatched;

  @override
  Widget build(BuildContext context) {
    final library = ref.watch(libraryProvider);
    // Newest first, like desktop's default Library sort.
    final entries = (_watched ? library.watched.values : library.favorites.values).toList()
      ..sort(compareRecentlyAdded);

    // The grid scrolls under the header, which frosts over it.
    return MobileGlassHeaderPage(
      header: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          // Wallpaper: the newest title's art (Favorites and Watched share the tab).
          SetShellWallpaper(
            tab: '/favorites',
            url: entries.isEmpty
                ? null
                : entries.first.stored.fanart ?? entries.first.stored.poster,
          ),
          Padding(
            padding: const EdgeInsets.fromLTRB(kMobilePagePadding, 12, kMobilePagePadding, 12),
            child: Row(
              children: [
                Expanded(child: MobilePageTitle(context.l10n.library)),
                const SizedBox(width: 12),
                const MobileSettingsButton(),
              ],
            ),
          ),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding),
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: PhoenixColors.glassIsland,
                borderRadius: BorderRadius.circular(PhoenixRadius.md),
                border: Border.all(color: PhoenixGlass.rim),
              ),
              child: Padding(
                padding: const EdgeInsets.all(4),
                child: Row(
                  children: [
                    Expanded(
                      child: _SegmentButton(
                        label: context.l10n.navFavorites,
                        active: !_watched,
                        onTap: () => setState(() => _watched = false),
                      ),
                    ),
                    Expanded(
                      child: _SegmentButton(
                        label: context.l10n.navWatched,
                        active: _watched,
                        onTap: () => setState(() => _watched = true),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
          const SizedBox(height: 16),
        ],
      ),
      body: (context, headerHeight) => entries.isEmpty
          ? Padding(
              padding: EdgeInsets.only(top: headerHeight),
              child: MobileStateMessage(
                icon: _watched ? Icons.visibility_outlined : Icons.favorite_border_rounded,
                title: _watched
                    ? context.l10n.libraryEmptyWatched
                    : context.l10n.libraryEmptyFavorites,
                message: _watched
                    ? context.l10n.mobileLibraryEmptyWatchedHint
                    : context.l10n.mobileLibraryEmptyFavoritesHint,
              ),
            )
          : GridView.builder(
              padding: EdgeInsets.fromLTRB(
                kMobilePagePadding,
                headerHeight + 4,
                kMobilePagePadding,
                mobileDockClearance(context),
              ),
              gridDelegate: const SliverGridDelegateWithFixedCrossAxisCount(
                crossAxisCount: 3,
                childAspectRatio: 0.58,
                crossAxisSpacing: 12,
                mainAxisSpacing: 14,
              ),
              itemCount: entries.length,
              itemBuilder: (context, i) {
                final e = entries[i];
                return MobilePosterTile(
                  title: e.title,
                  poster: e.poster,
                  rating: e.rating,
                  release: e.stored.comesOut,
                  imdbId: e.id,
                  onTap: () => openLibraryEntry(context, e),
                );
              },
            ),
    );
  }
}

class _MobileSearchBar extends StatefulWidget {
  const _MobileSearchBar({
    required this.controller,
    required this.hintText,
    required this.showClear,
    required this.onChanged,
    required this.onSubmitted,
    required this.onClear,
  });

  final TextEditingController controller;
  final String hintText;
  final bool showClear;
  final ValueChanged<String> onChanged;
  final ValueChanged<String> onSubmitted;
  final VoidCallback onClear;

  @override
  State<_MobileSearchBar> createState() => _MobileSearchBarState();
}

class _MobileSearchBarState extends State<_MobileSearchBar> {
  final _focus = FocusNode();
  bool _focused = false;

  @override
  void initState() {
    super.initState();
    _focus.addListener(_onFocusChange);
  }

  void _onFocusChange() {
    if (mounted) setState(() => _focused = _focus.hasFocus);
  }

  @override
  void dispose() {
    _focus.removeListener(_onFocusChange);
    _focus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: _focus.requestFocus,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 140),
        height: 46,
        padding: EdgeInsets.only(left: 14, right: widget.showClear ? 4 : 14),
        decoration: BoxDecoration(
          color: PhoenixColors.glassIsland,
          borderRadius: BorderRadius.circular(PhoenixRadius.md),
          border: Border.all(color: _focused ? PhoenixColors.borderStrong : PhoenixGlass.rim),
        ),
        child: Row(
          children: [
            Icon(
              Icons.search_rounded,
              size: 20,
              color: _focused ? PhoenixColors.textSecondary : PhoenixColors.textMuted,
            ),
            const SizedBox(width: 10),
            Expanded(
              child: TextField(
                focusNode: _focus,
                controller: widget.controller,
                style: const TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: PhoenixType.bodyLarge,
                ),
                textInputAction: TextInputAction.search,
                onChanged: widget.onChanged,
                onSubmitted: widget.onSubmitted,
                decoration: InputDecoration(
                  isCollapsed: true,
                  hintText: widget.hintText,
                  hintStyle: const TextStyle(
                    color: PhoenixColors.textMuted,
                    fontSize: PhoenixType.bodyLarge,
                  ),
                  border: InputBorder.none,
                  contentPadding: EdgeInsets.zero,
                ),
              ),
            ),
            if (widget.showClear)
              IconButton(
                tooltip: context.l10n.clearSearch,
                icon: const Icon(Icons.close_rounded, size: 19, color: PhoenixColors.textMuted),
                onPressed: widget.onClear,
              ),
          ],
        ),
      ),
    );
  }
}

class _SegmentButton extends StatelessWidget {
  const _SegmentButton({required this.label, required this.active, required this.onTap});

  final String label;
  final bool active;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: onTap,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 180),
        curve: Curves.easeOutCubic,
        padding: const EdgeInsets.symmetric(vertical: 10),
        decoration: BoxDecoration(
          // Lit like an active island control on desktop.
          color: active ? const Color(0x24FFFFFF) : Colors.transparent,
          borderRadius: BorderRadius.circular(PhoenixRadius.sm),
        ),
        child: Text(
          label,
          textAlign: TextAlign.center,
          style: TextStyle(
            color: active ? PhoenixColors.textPrimary : PhoenixColors.textSecondary,
            fontSize: PhoenixType.body,
            fontWeight: active ? FontWeight.w600 : FontWeight.w500,
          ),
        ),
      ),
    );
  }
}
