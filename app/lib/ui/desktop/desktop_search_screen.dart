import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/browse_providers.dart';
import '../../features/search/application/search_page.dart';
import '../../features/search/presentation/search_actions.dart' show kSearchRoute;
import '../../features/search/presentation/search_known_titles.dart';
import '../../features/search/presentation/search_page_topics.dart';
import '../../l10n/l10n.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';
import 'desktop_browse_screen.dart';
import 'desktop_wallpaper.dart';

/// The search page: movies and series together, two rows each until "Show
/// all" opens the rest in place.
class DesktopSearchScreen extends ConsumerStatefulWidget {
  const DesktopSearchScreen({super.key, required this.query});

  final String query;

  @override
  ConsumerState<DesktopSearchScreen> createState() => _DesktopSearchScreenState();
}

class _DesktopSearchScreenState extends ConsumerState<DesktopSearchScreen> {
  /// Rows of posters shown per kind before "Show all".
  static const _rows = 2;

  /// The kinds that show everything.
  final _all = <BrowseKind>{};

  @override
  void didUpdateWidget(DesktopSearchScreen old) {
    super.didUpdateWidget(old);
    if (old.query != widget.query) _all.clear();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final q = widget.query.trim();
    final results = ref.watch(searchPageProvider(q));
    final first = results.titles.values.expand((t) => t).firstOrNull;

    return CustomScrollView(
      slivers: [
        SliverPadding(
          padding: EdgeInsets.fromLTRB(
            PhoenixMetrics.pageGutter,
            ShellPageInset.of(context),
            PhoenixMetrics.pageGutter,
            6,
          ),
          sliver: SliverToBoxAdapter(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SetShellWallpaper(
                  tab: kSearchRoute,
                  url: first == null ? null : browseFanartOf(first) ?? browsePosterOf(first),
                ),
                PhoenixEyebrow(l.searchEyebrow),
                const SizedBox(height: 4),
                Text(
                  l.searchHeading(q),
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.display,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.8,
                  ),
                ),
              ],
            ),
          ),
        ),
        // On this device, so there at once.
        if (ref.watch(searchPageTopicsProvider(q)) != null)
          SliverPadding(
            padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 14, PhoenixMetrics.pageGutter, 0),
            sliver: SliverToBoxAdapter(
              child: Align(
                alignment: Alignment.centerLeft,
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 640),
                  child: SearchPageTopics(text: q),
                ),
              ),
            ),
          ),
        if (results.loading)
          const SliverFillRemaining(
            hasScrollBody: false,
            child: Center(
              child: SizedBox(
                width: 22,
                height: 22,
                child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textSecondary),
              ),
            ),
          )
        else ...[
          if (results.error != null)
            SliverPadding(
              padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 18, PhoenixMetrics.pageGutter, 0),
              sliver: SliverToBoxAdapter(
                child: Align(
                  alignment: Alignment.centerLeft,
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 640),
                    child: SearchKnownTitles(text: q, results: results),
                  ),
                ),
              ),
            )
          else if (results.isEmpty)
            SliverFillRemaining(
              hasScrollBody: false,
              child: DesktopEmptyState(
                icon: Icons.search_off_rounded,
                title: l.nothingFound,
                hint: l.searchNoResultsHint,
              ),
            ),
          for (final MapEntry(key: kind, value: titles) in results.titles.entries)
            if (titles.isNotEmpty) _section(l, kind, titles),
          const SliverToBoxAdapter(child: SizedBox(height: 40)),
        ],
      ],
    );
  }

  Widget _section(AppLocalizations l, BrowseKind kind, List<Object> titles) {
    final movies = kind == BrowseKind.movies;
    return SliverPadding(
      padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 22, PhoenixMetrics.pageGutter, 0),
      sliver: SliverLayoutBuilder(
        builder: (context, constraints) {
          // Same column count as the grid's delegate below.
          final columns = math.max(1, (constraints.crossAxisExtent / (192 + 18)).ceil());
          final shown = _all.contains(kind) ? titles : titles.take(columns * _rows).toList();
          return SliverMainAxisGroup(
            slivers: [
              SliverToBoxAdapter(
                child: Padding(
                  padding: const EdgeInsets.only(bottom: 14),
                  child: Row(
                    children: [
                      Text(
                        movies ? l.navMovies : l.navSeries,
                        style: const TextStyle(
                          color: PhoenixColors.textPrimary,
                          fontSize: PhoenixType.lead,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      const Spacer(),
                      if (titles.length > shown.length)
                        TextButton.icon(
                          onPressed: () => setState(() => _all.add(kind)),
                          style: phoenixTextButtonStyle(),
                          iconAlignment: IconAlignment.end,
                          icon: const Icon(Icons.expand_more_rounded, size: 16),
                          label: Text(movies ? l.searchShowAllMovies : l.searchShowAllSeries),
                        ),
                    ],
                  ),
                ),
              ),
              SliverGrid.builder(
                gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(
                  maxCrossAxisExtent: 192,
                  childAspectRatio: 166 / 292,
                  crossAxisSpacing: 18,
                  mainAxisSpacing: 26,
                ),
                itemCount: shown.length,
                itemBuilder: (context, i) => buildBrowseCard(context, shown[i]),
              ),
            ],
          );
        },
      ),
    );
  }
}
