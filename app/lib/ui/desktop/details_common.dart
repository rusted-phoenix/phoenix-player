import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/stray_clicks.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/release.dart';
import '../../features/details/presentation/source_picker.dart' show emptySourceHint, formatBytes;
import '../../features/player/presentation/episode_file_picker.dart';
import '../../src/rust/api/catalog.dart' as catalog;
import '../../src/rust/api/stream.dart' as stream_api;
import '../../src/rust/api/types.dart';
import '../mobile/mobile_platform.dart' show openExternalLink;
import '../theme/phoenix_beside_or_below.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';
import 'desktop_media_card.dart';
import '../../l10n/l10n.dart';
import '../../features/player/application/storage_space.dart';
import '../../features/diagnostics/application/error_report.dart';

/// Queues a torrent source in Downloads for background download without
/// opening the player, and displays a sleek Cinema Noir status toast.
Future<void> queueTorrentDownload(
  BuildContext context, {
  required SourceItem source,
  String? fallbackTitle,
  int? season,
  int? episode,
}) async {
  final l = context.l10n;
  // Not the page's `ref`: it fails when the page is left before the torrent answers.
  final app = ProviderScope.containerOf(context, listen: false);
  final messenger = ScaffoldMessenger.maybeOf(context);
  messenger?.hideCurrentSnackBar();
  messenger?.showSnackBar(
    SnackBar(
      duration: Duration(seconds: 2),
      backgroundColor: PhoenixColors.glassPopover,
      behavior: SnackBarBehavior.floating,
      content: Text(
        l.addingToDownloads,
        style: TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
      ),
    ),
  );
  Future<String> queue(int? fileIndex) => stream_api.queueDownload(
    magnet: source.magnet,
    fileHint: source.fileHint,
    season: season,
    episode: episode,
    fileIndex: fileIndex,
  );
  try {
    String name;
    try {
      name = await queue(source.fileIndex);
    } catch (e) {
      // A season pack with no file named for this episode: let the user pick it.
      if (!needsEpisodeFileChoice(e) || !context.mounted) rethrow;
      messenger?.hideCurrentSnackBar();
      final index = await chooseEpisodeFile(context, source.magnet);
      if (index == null) return;
      name = await queue(index);
    }
    app.invalidate(cachedTorrentHashesProvider);
    app.invalidate(cacheStatsProvider);
    if (!context.mounted) return;
    final display = name.trim().isNotEmpty
        ? name.trim()
        : (fallbackTitle ?? source.title ?? l.torrentFallbackName);
    final router = GoRouter.maybeOf(context);
    ScaffoldMessenger.maybeOf(context)
      ?..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          backgroundColor: PhoenixColors.glassPopover,
          behavior: SnackBarBehavior.floating,
          content: Text(
            l.downloadingName(display),
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
          ),
          action: router != null
              ? SnackBarAction(
                  label: l.downloads,
                  textColor: PhoenixColors.accent,
                  onPressed: () => unawaited(router.push('/downloads')),
                )
              : null,
        ),
      );
  } catch (e) {
    if (context.mounted) ScaffoldMessenger.maybeOf(context)?.hideCurrentSnackBar();
    // Not enough space already says what failed.
    reportError(
      'downloads.queue',
      e,
      describe: parseNotEnoughSpace(e) == null ? l.couldNotStartDownload : null,
    );
  }
}

// Shared building blocks for the desktop Movie and Show details screens, so both
// use one design: full-bleed hero stage, editorial section headers, ghost
// actions, filter pills, and the same peer-sorted torrent sources list.

/// Picks the best source via Rust when loaded, with a pure-Dart peer-health
/// fallback matching `phoenix_core::best_source` so widget tests work without FFI.
SourceItem? safePickBestSource(List<SourceItem> sources, int maxHeight) {
  if (sources.isEmpty) return null;
  try {
    return catalog.pickBestSource(sources: sources, maxHeight: maxHeight);
  } catch (_) {
    const heavyRemuxBytes = 20 * 1024 * 1024 * 1024;
    final under = sources.where((s) => s.height <= maxHeight).toList();
    final pool = under.isNotEmpty ? under : sources;
    int health(SourceItem s) {
      final swarm = s.seeds + s.peers;
      final heavyRemux = s.sizeBytes != null && s.sizeBytes! > heavyRemuxBytes;
      if ((s.seeds >= 30 || (s.seeds >= 10 && swarm >= 50)) && (!heavyRemux || s.seeds >= 100)) {
        return 3;
      }
      if (s.seeds >= 10) return 2;
      if (s.seeds > 0) return 1;
      return 0;
    }

    pool.sort((a, b) {
      final h = health(b).compareTo(health(a));
      if (h != 0) return h;
      if (a.height != b.height) return b.height.compareTo(a.height);
      final swarm = (b.seeds + b.peers).compareTo(a.seeds + a.peers);
      if (swarm != 0) return swarm;
      return b.seeds.compareTo(a.seeds);
    });
    return pool.first;
  }
}

/// Merges initial catalog sources with live aggregated provider sources,
/// deduplicates by magnet, and sorts by swarm health (peers/seeds) descending.
List<SourceItem> mergeAndSortSources(List<SourceItem> primary, List<SourceItem> extra) {
  final byMagnet = <String, SourceItem>{};
  for (final s in [...extra, ...primary]) {
    byMagnet.putIfAbsent(s.magnet, () => s);
  }
  final list = byMagnet.values.toList();
  list.sort((a, b) {
    final swarm = (b.seeds + b.peers).compareTo(a.seeds + a.peers);
    if (swarm != 0) return swarm;
    if (b.seeds != a.seeds) return b.seeds.compareTo(a.seeds);
    return b.height.compareTo(a.height);
  });
  return list;
}

/// Display order for a source list: torrents the user has saved progress on
/// (resumable, `>= kMinResumeSecs`) are pinned first, most recently watched first; the
/// rest keep their incoming (peer-sorted) order. Pinning keeps "Resume" on top
/// even when live provider results reshuffle the peer order.
List<SourceItem> pinResumableSources(
  List<SourceItem> sorted,
  Map<String, WatchProgressItem> progressByHash,
) {
  if (progressByHash.isEmpty || sorted.isEmpty) return sorted;
  final matched = <SourceItem, WatchProgressItem>{};
  for (final s in sorted) {
    final hash = extractInfoHash(s.magnet);
    if (hash == null) continue;
    final p = progressByHash[hash];
    if (p != null && p.positionSecs >= kMinResumeSecs) {
      matched[s] = p;
    }
  }
  if (matched.isEmpty) return sorted;
  final pinned = <SourceItem>[];
  final rest = <SourceItem>[];
  for (final s in sorted) {
    if (matched.containsKey(s)) {
      pinned.add(s);
    } else {
      rest.add(s);
    }
  }
  pinned.sort((a, b) => matched[b]!.updatedAt.compareTo(matched[a]!.updatedAt));
  return [...pinned, ...rest];
}

/// The site a source comes from, for its row: a stream addon reports
/// "Addon · Indexer", and the indexer is the part people recognise. Empty when
/// the source names none.
String sourceProviderLabel(SourceItem s) {
  final raw = s.provider ?? '';
  final dot = raw.indexOf(' · ');
  return dot >= 0 ? raw.substring(dot + 3) : raw;
}

/// Swarm counts for a source row: seeds, plus peers only when the source
/// reports them (stream addons give seeds alone, so "0 peers" would be wrong).
List<String> sourceSwarmParts(AppLocalizations l, SourceItem s) => [
  l.seedCount(s.seeds),
  if (s.peers > 0) l.peerCount(s.peers),
];

/// The quality chip the sources list opens on for a preferred max height:
/// the chip at exactly that height, else the highest available below it,
/// else `null` (All) when everything is above the preference.
String? defaultQualityFilter(List<SourceItem> sources, int preferredHeight) {
  SourceItem? best;
  for (final s in sources) {
    if (s.height <= 0 || s.height > preferredHeight) continue;
    if (best == null || s.height > best.height) best = s;
  }
  return best?.quality;
}


/// An explicit resolution label such as `1080p` (vs. a catch-all like `HD`).
final RegExp _explicitQuality = RegExp(r'^\d+p$');

/// Quality labels present in [sources], ordered by height (480p … 2160p).
///
/// Labels can share a height: the catch-all `HD` (resolution not in the name)
/// is reported as 720. Ties go to the explicit `…p` label first, then by name, so
/// the chip row never reorders with the order the sources arrived in.
List<String> qualitiesFor(List<SourceItem> sources) {
  final seen = <String, int>{};
  for (final s in sources) {
    seen.putIfAbsent(s.quality, () => s.height);
  }
  bool explicit(String label) => _explicitQuality.hasMatch(label);
  return seen.keys.toList()
    ..sort((a, b) {
      final byHeight = seen[a]!.compareTo(seen[b]!);
      if (byHeight != 0) return byHeight;
      final ea = explicit(a), eb = explicit(b);
      if (ea != eb) return ea ? -1 : 1;
      return a.compareTo(b);
    });
}

/// The source in [sources] matching the torrent of [latestSaved] (by info-hash).
SourceItem? findResumedSource(List<SourceItem> sources, WatchProgressItem? latestSaved) {
  if (latestSaved == null) return null;
  final target = latestSaved.infoHash?.toLowerCase() ??
      (latestSaved.magnet != null ? extractInfoHash(latestSaved.magnet!) : null);
  if (target == null) return null;
  for (final s in sources) {
    if (extractInfoHash(s.magnet) == target) return s;
  }
  return null;
}

/// What the sources section shows and which torrent the CTAs play.
typedef SourceSelection = ({
  String? activeFilter,
  List<SourceItem> visible,
  SourceItem? selected,
});

/// One selection rule for movies and episodes: until the user taps a chip, the
/// filter opens on the resumed torrent's quality, else Settings → Preferred
/// quality; resumable torrents are pinned first; the selection is the user's
/// pick, else the resumed torrent, else the healthiest torrent (≤ [maxHeight]).
/// Sources that don't fit on the drive ([fits] false) are never picked; when
/// none fits, nothing is selected.
SourceSelection resolveSourceSelection({
  required List<SourceItem> allSources,
  required Map<String, WatchProgressItem> progressByHash,
  required SourceItem? resumedSource,
  required SourceItem? manualSelection,
  required bool filterTouched,
  required String? qualityFilter,
  required int maxHeight,
  bool Function(SourceItem)? fits,
}) {
  bool ok(SourceItem s) => fits == null || fits(s);
  final activeFilter = filterTouched
      ? qualityFilter
      : resumedSource?.quality ?? defaultQualityFilter(allSources, maxHeight);
  final visible = pinResumableSources(
    activeFilter == null
        ? allSources
        : allSources.where((s) => s.quality == activeFilter).toList(),
    progressByHash,
  );
  final SourceItem? selected;
  if (manualSelection != null && ok(manualSelection) && allSources.any((s) => s.magnet == manualSelection.magnet)) {
    selected = manualSelection;
  } else if (resumedSource != null && ok(resumedSource) && visible.contains(resumedSource)) {
    selected = resumedSource;
  } else {
    final pool = (visible.isNotEmpty ? visible : allSources).where(ok).toList();
    selected = safePickBestSource(pool, maxHeight);
  }
  return (activeFilter: activeFilter, visible: visible, selected: selected);
}

/// Gold tracked-caps eyebrow used above every details title and section.
const detailsEyebrowStyle = TextStyle(
  color: PhoenixColors.accent,
  fontSize: PhoenixType.micro,
  fontWeight: FontWeight.w600,
  letterSpacing: 1.4,
);

/// Full-bleed hero shared by Movie and Show details: crisp fanart with
/// readability gradients, 192x288 poster on the 36px rail, gold eyebrow,
/// 42px title, meta line, 3-line synopsis, and an action row.
class DetailsHeroStage extends StatelessWidget {
  const DetailsHeroStage({
    super.key,
    required this.heroArt,
    required this.poster,
    required this.title,
    this.eyebrow,
    required this.meta,
    required this.synopsis,
    this.credits,
    required this.actions,
    this.fallbackIcon = Icons.movie_outlined,
  });

  final String? heroArt;
  final String? poster;
  final String title;
  final String? eyebrow;
  final Widget meta;
  final String synopsis;
  final Widget? credits;
  final List<Widget> actions;
  final IconData fallbackIcon;

  @override
  Widget build(BuildContext context) {
    // Higher only when the text and buttons need it: large text, small window.
    return ConstrainedBox(
      constraints: BoxConstraints(minHeight: credits != null ? 492 : 470),
      child: Stack(
        fit: StackFit.passthrough,
        children: [
          // The art and its text shade fade out over the lower part (mask), so
          // the hero melts into the screen's blurred wallpaper with no edge.
          Positioned.fill(
            child: RepaintBoundary(
              child: ShaderMask(
                blendMode: BlendMode.dstIn,
                shaderCallback: (rect) => const LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  stops: [0.0, 0.5, 0.78, 1.0],
                  colors: [Color(0xFF000000), Color(0xFF000000), Color(0x8C000000), Color(0x00000000)],
                ).createShader(rect),
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    if (heroArt != null)
                      PhoenixNetworkImage(
                        imageUrl: heroArt!,
                        alignment: const Alignment(0.2, -0.25),
                        memCacheWidth: 1600,
                        errorWidget: (_, _, _) => const SizedBox.shrink(),
                      ),
                    // Left-to-right shade so the title stays readable.
                    const DecoratedBox(
                      decoration: BoxDecoration(
                        gradient: LinearGradient(
                          stops: [0.0, 0.45, 0.80, 1.0],
                          colors: [
                            Color(0xE6070709),
                            Color(0x99070709),
                            Color(0x1F070709),
                            Color(0x00070709),
                          ],
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
          Align(
            alignment: Alignment.bottomLeft,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, 80, PhoenixMetrics.pageGutter, 26),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.end,
                children: [
                  SizedBox(
                    width: 192,
                    height: 288,
                    child: Container(
                      decoration: BoxDecoration(
                        borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                        border: Border.all(color: const Color(0x2AFFFFFF)),
                        boxShadow: const [
                          BoxShadow(
                            color: Color(0xBD000000),
                            blurRadius: 36,
                            offset: Offset(0, 18),
                          ),
                        ],
                      ),
                      child: ClipRRect(
                        borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                        child: poster != null
                            ? PhoenixNetworkImage(
                                imageUrl: poster!,
                                memCacheWidth: 420,
                                errorWidget: (_, _, _) => DetailsFallbackArt(icon: fallbackIcon),
                              )
                            : DetailsFallbackArt(icon: fallbackIcon),
                      ),
                    ),
                  ),
                  const SizedBox(width: 32),
                  Expanded(
                    child: Align(
                      alignment: Alignment.bottomLeft,
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          if (eyebrow != null && eyebrow!.isNotEmpty) ...[
                            Text(eyebrow!, style: detailsEyebrowStyle),
                            const SizedBox(height: 7),
                          ],
                          ConstrainedBox(
                            constraints: const BoxConstraints(maxWidth: 780),
                            child: Text(
                              title,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                color: Colors.white,
                                fontSize: PhoenixType.jumbo,
                                fontWeight: FontWeight.w700,
                                letterSpacing: -1.1,
                                height: 1.05,
                              ),
                            ),
                          ),
                          const SizedBox(height: 10),
                          meta,
                          const SizedBox(height: 13),
                          ConstrainedBox(
                            constraints: const BoxConstraints(maxWidth: 680),
                            child: Text(
                              synopsis,
                              maxLines: 3,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                color: Color(0xD6E2E5EC),
                                fontSize: PhoenixType.body,
                                height: 1.55,
                              ),
                            ),
                          ),
                          if (credits != null) ...[
                            const SizedBox(height: 9),
                            ConstrainedBox(
                              constraints: const BoxConstraints(maxWidth: 740),
                              child: credits!,
                            ),
                          ],
                          const SizedBox(height: 18),
                          Wrap(
                            spacing: 10,
                            runSpacing: 10,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: actions,
                          ),
                        ],
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// Dot-separated meta line (`2026 · 173 min · [R] · ★ 8.4`).
class DetailsMetaLine extends StatelessWidget {
  const DetailsMetaLine({super.key, required this.items, this.lead});

  final List<Widget> items;

  /// Stands before the items, without a dot (a movie's "Upcoming").
  final Widget? lead;

  /// Plain meta text (year, runtime, status, network…).
  static Widget text(String s) => Text(
        s,
        style: const TextStyle(
          color: PhoenixColors.textSecondary,
          fontSize: PhoenixType.body,
          fontFeatures: [FontFeature.tabularFigures()],
        ),
      );

  /// Outlined badge (certification).
  static Widget badge(String s) => Container(
        padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1.5),
        decoration: BoxDecoration(
          border: Border.all(color: PhoenixColors.borderMedium),
          borderRadius: BorderRadius.circular(PhoenixRadius.xs),
        ),
        child: Text(
          s,
          style: const TextStyle(
            color: PhoenixColors.textSecondary,
            fontSize: PhoenixType.caption,
            fontWeight: FontWeight.w600,
          ),
        ),
      );

  /// Gold star + rating.
  static Widget rating(double r) => Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Icon(Icons.star_rounded, size: 13, color: PhoenixColors.rating),
          const SizedBox(width: 4),
          Text(
            r.toStringAsFixed(1),
            style: const TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: PhoenixType.small,
              fontWeight: FontWeight.w600,
              fontFeatures: [FontFeature.tabularFigures()],
            ),
          ),
        ],
      );

  /// Clickable IMDb pill that opens the title page in the default browser.
  static Widget imdbLink(String imdbId) => _ImdbLinkBadge(imdbId: imdbId);

  @override
  Widget build(BuildContext context) {
    final parts = <Widget>[];
    for (final item in items) {
      if (parts.isNotEmpty) {
        parts.add(
          const Padding(
            padding: EdgeInsets.symmetric(horizontal: 9),
            child: Text('·', style: TextStyle(color: PhoenixColors.textDim, fontSize: PhoenixType.body)),
          ),
        );
      }
      parts.add(item);
    }
    return Wrap(crossAxisAlignment: WrapCrossAlignment.center, runSpacing: 6, children: [?lead, ...parts]);
  }
}

/// Compact single-line Director/Creator + Starring credits strip for details hero.
class DetailsCreditsLine extends StatelessWidget {
  const DetailsCreditsLine({
    super.key,
    required this.directorLabel,
    required this.directors,
    required this.cast,
  });

  final String directorLabel;
  final List<String> directors;
  final List<String> cast;

  @override
  Widget build(BuildContext context) {
    final dirs = directors.take(2).toList();
    final actors = cast.take(4).toList();
    if (dirs.isEmpty && actors.isEmpty) return const SizedBox.shrink();
    return Text.rich(
      TextSpan(
        style: const TextStyle(fontSize: PhoenixType.small, height: 1.4),
        children: [
          if (dirs.isNotEmpty) ...[
            TextSpan(
              text: '$directorLabel  ',
              style: const TextStyle(
                color: PhoenixColors.textMuted,
                fontWeight: FontWeight.w500,
              ),
            ),
            TextSpan(
              text: dirs.join(', '),
              style: const TextStyle(
                color: PhoenixColors.textSecondary,
                fontWeight: FontWeight.w500,
              ),
            ),
          ],
          if (dirs.isNotEmpty && actors.isNotEmpty)
            const TextSpan(
              text: '   ·   ',
              style: TextStyle(color: PhoenixColors.textDim),
            ),
          if (actors.isNotEmpty) ...[
            TextSpan(
              text: '${context.l10n.starring}  ',
              style: TextStyle(
                color: PhoenixColors.textMuted,
                fontWeight: FontWeight.w500,
              ),
            ),
            TextSpan(
              text: actors.join(', '),
              style: const TextStyle(color: PhoenixColors.textSecondary),
            ),
          ],
        ],
      ),
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
    );
  }
}

class _ImdbLinkBadge extends StatefulWidget {
  const _ImdbLinkBadge({required this.imdbId});

  final String imdbId;

  @override
  State<_ImdbLinkBadge> createState() => _ImdbLinkBadgeState();
}

class _ImdbLinkBadgeState extends State<_ImdbLinkBadge> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: context.l10n.openOnImdb(widget.imdbId),
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: () =>
              unawaited(openExternalLink('https://www.imdb.com/title/${widget.imdbId}/')),
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 110),
            padding: const EdgeInsets.symmetric(horizontal: 6.5, vertical: 2),
            decoration: BoxDecoration(
              color: _hovered ? const Color(0x33E8B959) : const Color(0x1AE8B959),
              borderRadius: BorderRadius.circular(PhoenixRadius.xs),
              border: Border.all(
                color: _hovered ? PhoenixColors.rating : const Color(0x55E8B959),
              ),
            ),
            child: const Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  'IMDb',
                  style: TextStyle(
                    color: PhoenixColors.rating,
                    fontSize: PhoenixType.micro,
                    fontWeight: FontWeight.w700,
                    letterSpacing: 0.3,
                  ),
                ),
                SizedBox(width: 2.5),
                Icon(Icons.open_in_new_rounded, size: 10, color: PhoenixColors.rating),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Editorial section header: gold eyebrow, 18px title, optional inline
/// loading note, and trailing controls (filter pills, rail arrows) on the right.
class DetailsSectionHeader extends StatelessWidget {
  const DetailsSectionHeader({
    super.key,
    required this.eyebrow,
    required this.title,
    this.loadingText,
    this.titleAction,
    this.trailing,
  });

  final String eyebrow;
  final String title;
  final String? loadingText;

  /// Small action shown right after the title (e.g. "Mark season watched").
  final Widget? titleAction;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    // Controls that don't fit beside the title (a series with many seasons) go
    // below it, over the whole width.
    return SizedBox(
      width: double.infinity,
      child: Wrap(
        alignment: WrapAlignment.spaceBetween,
        crossAxisAlignment: WrapCrossAlignment.end,
        spacing: 24,
        runSpacing: 12,
        children: [
          Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(eyebrow, style: detailsEyebrowStyle),
              const SizedBox(height: 3),
              // What has no room beside the title goes below it.
              Wrap(
                crossAxisAlignment: WrapCrossAlignment.center,
                spacing: titleAction != null ? 14 : 12,
                runSpacing: 6,
                children: [
                  Text(
                    title,
                    style: const TextStyle(
                      color: PhoenixColors.textPrimary,
                      fontSize: PhoenixType.title,
                      fontWeight: FontWeight.w600,
                      letterSpacing: -0.3,
                    ),
                  ),
                  ?titleAction,
                  if (loadingText != null)
                    Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        const SizedBox(
                          width: 13,
                          height: 13,
                          child: CircularProgressIndicator(strokeWidth: 1.8, color: PhoenixColors.accent),
                        ),
                        const SizedBox(width: 7),
                        Flexible(
                          child: Text(
                            loadingText!,
                            style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                          ),
                        ),
                      ],
                    ),
                ],
              ),
            ],
          ),
          ?trailing,
        ],
      ),
    );
  }
}

/// "Available Sources" section shared by movies and episodes: header, quality
/// chips (All + each quality), and the torrent list.
class SourcesSection extends ConsumerWidget {
  const SourcesSection({
    super.key,
    required this.status,
    required this.allSources,
    required this.selection,
    required this.loading,
    required this.progressByHash,
    required this.cachedHashes,
    required this.onFilter,
    required this.onSelect,
    required this.onDoubleTapPlay,
    this.onDownload,
  });

  final SourceResultsItem? status;
  final List<SourceItem> allSources;
  final SourceSelection selection;
  final bool loading;
  final Map<String, WatchProgressItem> progressByHash;
  final Set<String> cachedHashes;

  /// Chip tapped: `null` = All.
  final ValueChanged<String?> onFilter;
  final ValueChanged<SourceItem> onSelect;
  final ValueChanged<SourceItem> onDoubleTapPlay;
  final ValueChanged<SourceItem>? onDownload;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final qualities = qualitiesFor(allSources);
    final hasProviders = ref.watch(settingsProvider.select((s) => s.hasConfiguredStreamSources));
    final coolingHosts = status?.coolingDownHosts ?? const <String>[];
    final webOnlyAddons = status?.webOnlyAddons ?? const <String>[];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        DetailsSectionHeader(
          eyebrow: context.l10n.sourcesEyebrow.toUpperCase(),
          title: context.l10n.availableSources(selection.visible.length),
          loadingText: loading ? context.l10n.searchingProviders : null,
          trailing: qualities.length > 1
              ? Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    FilterPill(
                      label: context.l10n.filterAll,
                      active: selection.activeFilter == null,
                      onTap: () => onFilter(null),
                    ),
                    for (final q in qualities) ...[
                      const SizedBox(width: 6),
                      FilterPill(
                        label: q,
                        active: selection.activeFilter == q,
                        onTap: () => onFilter(q),
                      ),
                    ],
                  ],
                )
              : null,
        ),
        const SizedBox(height: 12),
        TorrentSourcesList(
          sources: selection.visible,
          loading: loading && selection.visible.isEmpty,
          selected: selection.selected,
          progressByHash: progressByHash,
          cachedHashes: cachedHashes,
          hasConfiguredProviders: hasProviders,
          coolingDownHosts: coolingHosts,
          webOnlyAddons: webOnlyAddons,
          onConfigureSources: () => unawaited(context.push('/settings')),
          fits: ref.watch(sourceFitsProvider),
          downloadFits: ref.watch(sourceDownloadFitsProvider),
          onSelect: onSelect,
          onDoubleTapPlay: onDoubleTapPlay,
          onDownload: onDownload,
        ),
      ],
    );
  }
}

/// Poster placeholder when artwork is missing or fails to load.
class DetailsFallbackArt extends StatelessWidget {
  const DetailsFallbackArt({super.key, this.icon = Icons.movie_outlined});

  final IconData icon;

  @override
  Widget build(BuildContext context) => ColoredBox(
        color: PhoenixColors.bgElevated,
        child: Center(child: Icon(icon, size: 42, color: Colors.white12)),
      );
}

/// Compact chip used for quality filters and season pickers.
class FilterPill extends StatelessWidget {
  const FilterPill({
    super.key,
    required this.label,
    required this.active,
    required this.onTap,
    this.activeColor,
    this.trailingIcon,
    this.trailingIconColor,
  });

  final String label;
  final bool active;
  final VoidCallback onTap;
  final Color? activeColor;
  final IconData? trailingIcon;
  final Color? trailingIconColor;

  @override
  Widget build(BuildContext context) {
    final color = activeColor ?? PhoenixColors.accent;
    return TvFocusable(
      onActivate: onTap,
      radius: PhoenixRadius.pill,
      child: _buildPill(color),
    );
  }

  Widget _buildPill(Color color) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      child: GestureDetector(
        onTap: onTap,
        // No alignment: an aligned Container grows to fill a Wrap row.
        child: Container(
          constraints: const BoxConstraints(minHeight: 34),
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 2),
          decoration: BoxDecoration(
            color: active ? color.withValues(alpha: 0.24) : PhoenixColors.glassIsland,
            borderRadius: BorderRadius.circular(PhoenixRadius.pill),
            border: Border.all(
              color: active ? color.withValues(alpha: 0.6) : const Color(0x1FFFFFFF),
            ),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Flexible(
                child: Text(
                  label,
                  style: TextStyle(
                    color: active ? Colors.white : PhoenixColors.textSecondary,
                    fontSize: PhoenixType.small,
                    fontWeight: active ? FontWeight.w600 : FontWeight.w500,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
              ),
              if (trailingIcon != null) ...[
                const SizedBox(width: 4),
                Icon(
                  trailingIcon,
                  size: 13,
                  color: trailingIconColor ?? (active ? color : PhoenixColors.textMuted),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

/// Multi-provider torrent list (resumable pinned first, then by peers).
///
/// Not a scroll view of its own: a capped inner list inside the scrolling page
/// grabbed the mouse wheel whenever it passed under the pointer. It shows the
/// first [_collapsedRows] rows (always including the selected one) and a
/// "Show all N sources" row that expands it in place.
class TorrentSourcesList extends StatefulWidget {
  const TorrentSourcesList({
    super.key,
    required this.sources,
    required this.loading,
    required this.selected,
    required this.progressByHash,
    required this.cachedHashes,
    required this.onSelect,
    required this.onDoubleTapPlay,
    this.onDownload,
    this.hasConfiguredProviders = true,
    this.coolingDownHosts = const [],
    this.webOnlyAddons = const [],
    this.onConfigureSources,
    this.fits,
    this.downloadFits,
  });

  final List<SourceItem> sources;
  final bool loading;
  final SourceItem? selected;
  final Map<String, WatchProgressItem> progressByHash;
  final Set<String> cachedHashes;
  final ValueChanged<SourceItem> onSelect;
  final ValueChanged<SourceItem> onDoubleTapPlay;
  final ValueChanged<SourceItem>? onDownload;
  final bool hasConfiguredProviders;
  final List<String> coolingDownHosts;

  /// Addons that answered this query with web links only (debrid or HTTP), which
  /// are skipped; named in the empty state so it says why nothing shows.
  final List<String> webOnlyAddons;
  final VoidCallback? onConfigureSources;

  /// Whether a source fits on the drive; the ones that don't are greyed out
  /// and can't be picked. `null` = all fit.
  final bool Function(SourceItem)? fits;

  /// Whether a source fits as a download (downloads never delete earlier
  /// videos to make room); the download button is hidden when it doesn't.
  /// `null` = all fit.
  final bool Function(SourceItem)? downloadFits;

  @override
  State<TorrentSourcesList> createState() => _TorrentSourcesListState();
}

class _TorrentSourcesListState extends State<TorrentSourcesList> {
  /// Rows shown before "Show all" (about the height of the old capped list).
  static const int _collapsedRows = 8;
  bool _expanded = false;

  @override
  Widget build(BuildContext context) {
    final sources = widget.sources;
    final selected = widget.selected;
    if (widget.loading) {
      return Container(
        height: 84,
        alignment: Alignment.center,
        decoration: phoenixPanelDecoration(),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            SizedBox(
              width: 16,
              height: 16,
              child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.accent),
            ),
            SizedBox(width: 12),
            Text(
              context.l10n.searchingTorrentProviders,
              style: TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
            ),
          ],
        ),
      );
    }

    if (sources.isEmpty) {
      if (!widget.hasConfiguredProviders) {
        return Container(
          padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 18),
          decoration: phoenixPanelDecoration(),
          child: Row(
            children: [
              const Icon(Icons.extension_outlined, size: 22, color: PhoenixColors.accent),
              const SizedBox(width: 14),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      context.l10n.noSourcesConfigured,
                      style: TextStyle(
                        color: PhoenixColors.textPrimary,
                        fontSize: PhoenixType.body,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    SizedBox(height: 3),
                    Text(
                      context.l10n.noSourcesConfiguredHint,
                      style: TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small, height: 1.4),
                    ),
                  ],
                ),
              ),
              if (widget.onConfigureSources != null) ...[
                const SizedBox(width: 14),
                FilledButton(
                  onPressed: widget.onConfigureSources,
                  style: phoenixAccentButtonStyle(),
                  child: Text(context.l10n.configureSources),
                ),
              ],
            ],
          ),
        );
      }

      final hint = emptySourceHint(context.l10n, widget.coolingDownHosts, widget.webOnlyAddons);
      return Container(
        padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 18),
        decoration: phoenixPanelDecoration(),
        child: Text(
          hint,
          style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.body, height: 1.4),
        ),
      );
    }

    final selIndex = selected == null
        ? -1
        : sources.indexWhere((s) => identical(s, selected) || s.magnet == selected.magnet);
    final shown = _expanded
        ? sources.length
        : math.min(sources.length, math.max(_collapsedRows, selIndex + 1));
    final hidden = sources.length - shown;
    return Container(
      decoration: phoenixPanelDecoration(),
      child: ClipRRect(
        borderRadius: BorderRadius.circular(PhoenixRadius.lg),
        child: Column(
          children: [
            for (var i = 0; i < shown; i++) ...[
              if (i > 0) const Divider(height: 1, color: PhoenixColors.borderSubtle),
              _row(sources[i], selected),
            ],
            if (hidden > 0) ...[
              const Divider(height: 1, color: PhoenixColors.borderSubtle),
              _ShowAllRow(
                label: context.l10n.showAllSources(sources.length),
                onTap: () => setState(() => _expanded = true),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _row(SourceItem s, SourceItem? selected) {
    final active = identical(s, selected) || s.magnet == selected?.magnet;
    final hash = extractInfoHash(s.magnet);
    final prog = hash != null ? widget.progressByHash[hash] : null;
    final cached = hash != null && widget.cachedHashes.contains(hash);
    return _TorrentRow(
      source: s,
      active: active,
      resumeSecs: prog != null && prog.positionSecs >= kMinResumeSecs ? prog.positionSecs : null,
      cached: cached,
      tooBig: widget.fits != null && !widget.fits!(s),
      onTap: () => widget.onSelect(s),
      onDoubleTap: () => widget.onDoubleTapPlay(s),
      onDownload: widget.onDownload != null && (widget.downloadFits == null || widget.downloadFits!(s))
          ? () => widget.onDownload!(s)
          : null,
    );
  }
}

/// Last row of a collapsed [TorrentSourcesList]: expands it in place.
class _ShowAllRow extends StatefulWidget {
  const _ShowAllRow({required this.label, required this.onTap});

  final String label;
  final VoidCallback onTap;

  @override
  State<_ShowAllRow> createState() => _ShowAllRowState();
}

class _ShowAllRowState extends State<_ShowAllRow> {
  bool _hover = false;

  @override
  Widget build(BuildContext context) {
    return TvFocusable(
      onActivate: widget.onTap,
      radius: PhoenixRadius.xs,
      onFocusChange: (f) => setState(() => _hover = f),
      child: _buildRow(),
    );
  }

  Widget _buildRow() {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hover = true),
      onExit: (_) => setState(() => _hover = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 110),
          height: 40,
          color: _hover ? PhoenixColors.surfaceControl : Colors.transparent,
          alignment: Alignment.center,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                widget.label,
                style: TextStyle(
                  color: _hover ? PhoenixColors.textPrimary : PhoenixColors.textSecondary,
                  fontSize: PhoenixType.small,
                  fontWeight: FontWeight.w500,
                ),
              ),
              const SizedBox(width: 4),
              Icon(
                Icons.keyboard_arrow_down_rounded,
                size: 16,
                color: _hover ? PhoenixColors.textPrimary : PhoenixColors.textSecondary,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _TorrentRow extends StatefulWidget {
  const _TorrentRow({
    required this.source,
    required this.active,
    this.resumeSecs,
    this.cached = false,
    this.tooBig = false,
    required this.onTap,
    required this.onDoubleTap,
    this.onDownload,
  });

  final SourceItem source;
  final bool active;
  final int? resumeSecs;
  final bool cached;

  /// Doesn't fit on the drive: greyed out, can't be picked or played.
  final bool tooBig;
  final VoidCallback onTap;
  final VoidCallback onDoubleTap;
  final VoidCallback? onDownload;

  @override
  State<_TorrentRow> createState() => _TorrentRowState();
}

class _TorrentRowState extends State<_TorrentRow> {
  bool _hovered = false;
  bool _copied = false;
  Timer? _copiedTimer;
  final _clicks = DoubleClicks();

  @override
  void didUpdateWidget(covariant _TorrentRow oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.source.magnet != widget.source.magnet ||
        oldWidget.source.fileIndex != widget.source.fileIndex) {
      _copiedTimer?.cancel();
      _copied = false;
    }
  }

  @override
  void dispose() {
    _copiedTimer?.cancel();
    super.dispose();
  }

  void _copyMagnet() {
    unawaited(Clipboard.setData(ClipboardData(text: widget.source.magnet)));
    _copiedTimer?.cancel();
    if (mounted) setState(() => _copied = true);
    _copiedTimer = Timer(const Duration(milliseconds: 1600), () {
      if (mounted) setState(() => _copied = false);
    });
  }

  void _handleTap() {
    if (widget.tooBig) return;
    if (_clicks.isSecondOn(('source', widget.source.magnet, widget.source.fileIndex))) {
      widget.onDoubleTap();
    } else {
      widget.onTap();
    }
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.source;
    final label = (s.title != null && s.title!.isNotEmpty)
        ? s.title!
        : '${s.quality} ${s.language?.toUpperCase() ?? ''}'.trim();
    final health = torrentHealthColor(s.seeds);
    final named = sourceProviderLabel(s);
    final providerLabel = named.isEmpty ? 'Torrent' : named;

    // TV remote: OK plays this source at once (a remote has no double-click,
    // and walking back up to Watch Now after picking would be a detour).
    final row = TvFocusable(
      onActivate: widget.tooBig ? null : widget.onDoubleTap,
      radius: PhoenixRadius.xs,
      onFocusChange: (f) => setState(() => _hovered = f),
      child: _buildRow(context, s, label, health, providerLabel),
    );
    if (!widget.tooBig) return row;
    return Tooltip(message: context.l10n.sourceTooBigHint, child: Opacity(opacity: 0.4, child: row));
  }

  Widget _buildRow(BuildContext context, SourceItem s, String label, Color health, String providerLabel) {
    final textSize = MediaQuery.textScalerOf(context);
    double column(double width) => math.max(width, textSize.scale(width));
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: _handleTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 100),
          constraints: const BoxConstraints(minHeight: 42),
          alignment: Alignment.center,
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 4),
          decoration: BoxDecoration(
            color: widget.active
                ? const Color(0x1AEF4A3C)
                : _hovered
                    ? const Color(0x0DFFFFFF)
                    : Colors.transparent,
            border: widget.active
                ? const Border(left: BorderSide(color: PhoenixColors.accent, width: 2.5))
                : null,
          ),
          // Large text puts the facts under the name.
          child: PhoenixBesideOrBelow(
            nameWidth: textSize.scale(160),
            gap: 10,
            belowAtEnd: true,
            name: Row(
              children: [
                Container(
                  width: 6.5,
                  height: 6.5,
                  decoration: BoxDecoration(shape: BoxShape.circle, color: health),
                ),
                const SizedBox(width: 11),
                Expanded(
                  child: Text(
                    label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: widget.active ? Colors.white : PhoenixColors.textPrimary,
                      fontSize: PhoenixType.small,
                      fontWeight: widget.active ? FontWeight.w500 : FontWeight.w400,
                    ),
                  ),
                ),
              ],
            ),
            actions: Wrap(
              alignment: WrapAlignment.end,
              crossAxisAlignment: WrapCrossAlignment.center,
              spacing: 6,
              runSpacing: 4,
              children: [
                if (widget.resumeSecs != null)
                  Container(
                    padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
                    decoration: BoxDecoration(
                      color: PhoenixColors.accentTint,
                      borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                      border: Border.all(color: PhoenixColors.accentDisabled),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        const Icon(Icons.history_rounded, size: 11, color: PhoenixColors.accent),
                        const SizedBox(width: 3),
                        Text(
                          formatTimestamp(widget.resumeSecs!),
                          style: const TextStyle(
                            color: PhoenixColors.accent,
                            fontSize: PhoenixType.micro,
                            fontWeight: FontWeight.w600,
                            fontFeatures: [FontFeature.tabularFigures()],
                          ),
                        ),
                      ],
                    ),
                  ),
                if (widget.tooBig) PhoenixTag(label: context.l10n.sourceTooBig),
                if (widget.cached)
                  Container(
                    padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
                    decoration: BoxDecoration(
                      color: const Color(0x2034C759),
                      borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                      border: Border.all(color: const Color(0x5034C759)),
                    ),
                    child: Text(
                      context.l10n.cachedBadge,
                      style: TextStyle(
                        color: PhoenixColors.healthyGreen,
                        fontSize: PhoenixType.micro,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                if (widget.active)
                  Container(
                    padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
                    decoration: BoxDecoration(
                      color: PhoenixColors.accent,
                      borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                    ),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(Icons.check_rounded, size: 11.5, color: PhoenixColors.accentOn),
                        SizedBox(width: 3),
                        Text(
                          context.l10n.selectedBadge,
                          style: TextStyle(
                            color: PhoenixColors.accentOn,
                            fontSize: PhoenixType.micro,
                            fontWeight: FontWeight.w700,
                          ),
                        ),
                      ],
                    ),
                  ),
                // Neutral provider tag: red is reserved for selection/active state,
                // so a list of red tags no longer reads as a list of warnings.
                PhoenixTag(label: providerLabel),
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    const SizedBox(width: 10),
                    SizedBox(
                      width: column(28),
                      child: Text(
                        (s.language ?? 'EN').toUpperCase(),
                        textAlign: TextAlign.center,
                        style: const TextStyle(
                          color: PhoenixColors.textMuted,
                          fontSize: PhoenixType.caption,
                          fontWeight: FontWeight.w500,
                        ),
                      ),
                    ),
                    const SizedBox(width: 12),
                    SizedBox(
                      width: column(84),
                      child: Text(
                        s.peers > 0 ? '${s.seeds} / ${s.peers}' : context.l10n.seedCount(s.seeds),
                        textAlign: TextAlign.right,
                        style: const TextStyle(
                          color: PhoenixColors.textSecondary,
                          fontSize: PhoenixType.small,
                          fontFeatures: [FontFeature.tabularFigures()],
                        ),
                      ),
                    ),
                    const SizedBox(width: 14),
                    SizedBox(
                      width: column(48),
                      child: Text(
                        s.quality,
                        textAlign: TextAlign.right,
                        style: TextStyle(
                          color: widget.active ? Colors.white : PhoenixColors.textPrimary,
                          fontSize: PhoenixType.small,
                          fontWeight: FontWeight.w600,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
                    ),
                    const SizedBox(width: 14),
                    SizedBox(
                      width: column(66),
                      child: Text(
                        s.sizeBytes != null ? formatBytes(s.sizeBytes!.toDouble()) : '—',
                        textAlign: TextAlign.right,
                        style: const TextStyle(
                          color: PhoenixColors.textMuted,
                          fontSize: PhoenixType.small,
                          fontFeatures: [FontFeature.tabularFigures()],
                        ),
                      ),
                    ),
                    const SizedBox(width: 10),
                    if (widget.onDownload != null)
                      Tooltip(
                        message: context.l10n.download,
                        child: GestureDetector(
                          behavior: HitTestBehavior.opaque,
                          onTap: widget.onDownload,
                          child: Padding(
                            padding: const EdgeInsets.all(5),
                            child: Icon(
                              Icons.download_rounded,
                              size: 15,
                              color: _hovered || widget.active
                                  ? PhoenixColors.textSecondary
                                  : PhoenixColors.textDim,
                            ),
                          ),
                        ),
                      ),
                    Tooltip(
                      message: _copied ? context.l10n.magnetCopied : context.l10n.copyMagnet,
                      child: GestureDetector(
                        behavior: HitTestBehavior.opaque,
                        onTap: _copyMagnet,
                        child: Padding(
                          padding: const EdgeInsets.all(5),
                          child: Icon(
                            _copied ? Icons.check_rounded : Icons.link_rounded,
                      size: 15,
                      color: _copied
                          ? PhoenixColors.healthyGreen
                          : _hovered || widget.active
                              ? PhoenixColors.textSecondary
                              : PhoenixColors.textDim,
                    ),
                  ),
                ),
              ),
                ],
              ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// One poster in a [SimilarTitlesRail] (movie or show), with its actions.
class SimilarRailTitle {
  const SimilarRailTitle({
    required this.imdbId,
    required this.isMovie,
    required this.title,
    required this.year,
    required this.poster,
    required this.rating,
    required this.onTap,
    required this.onToggleFavorite,
    required this.onToggleWatched,
    this.release,
  });

  final String imdbId;
  final bool isMovie;
  final String title;
  final int? year;
  final String? poster;
  final double? rating;
  final MovieRelease? release;
  final VoidCallback onTap;
  final VoidCallback onToggleFavorite;
  final VoidCallback onToggleWatched;
}

/// Full-width "More Like This" rail shared by Movie and Show Details (same
/// 166×292 card scale as Home). The ranking itself is done in Rust
/// (`phoenix-catalog` `similar.rs`); this widget only lays the results out.
class SimilarTitlesRail extends StatefulWidget {
  const SimilarTitlesRail({
    super.key,
    required this.titles,
    required this.loading,
    required this.library,
    this.eyebrow,
    this.title,
  });

  final List<SimilarRailTitle> titles;
  final bool loading;
  final LibraryState library;

  /// Header; More Like This's when `null` (the collection row sets its own).
  final String? eyebrow;
  final String? title;

  @override
  State<SimilarTitlesRail> createState() => _SimilarTitlesRailState();
}

class _SimilarTitlesRailState extends State<SimilarTitlesRail> {
  final _ctrl = ScrollController();

  @override
  void dispose() {
    _ctrl.dispose();
    super.dispose();
  }

  void _scrollBy(double delta) {
    if (!_ctrl.hasClients) return;
    final target = (_ctrl.offset + delta).clamp(0.0, _ctrl.position.maxScrollExtent);
    _ctrl.animateTo(target, duration: const Duration(milliseconds: 260), curve: Curves.easeOut);
  }

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        DetailsSectionHeader(
          eyebrow: (widget.eyebrow ?? context.l10n.similarTitles).toUpperCase(),
          title: widget.title ?? context.l10n.moreLikeThis,
          trailing: widget.titles.isEmpty
              ? null
              : Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    _RailArrow(icon: Icons.chevron_left_rounded, onTap: () => _scrollBy(-620)),
                    const SizedBox(width: 6),
                    _RailArrow(icon: Icons.chevron_right_rounded, onTap: () => _scrollBy(620)),
                  ],
                ),
        ),
        const SizedBox(height: 14),
        if (widget.loading)
          const SizedBox(
            height: 120,
            child: Center(
              child: SizedBox(
                width: 20,
                height: 20,
                child: CircularProgressIndicator(
                  strokeWidth: 2,
                  color: PhoenixColors.textSecondary,
                ),
              ),
            ),
          )
        else
          SizedBox(
            height: 292,
            child: ListView.separated(
              controller: _ctrl,
              scrollDirection: Axis.horizontal,
              scrollCacheExtent: const ScrollCacheExtent.pixels(700),
              clipBehavior: Clip.none,
              itemCount: widget.titles.length,
              separatorBuilder: (_, _) => const SizedBox(width: 16),
              itemBuilder: (_, i) {
                final item = widget.titles[i];
                return SizedBox(
                  width: 166,
                  child: DesktopMediaCard(
                    id: (item.isMovie ? 'movie' : 'show', item.imdbId),
                    title: item.title,
                    subtitle: item.year?.toString() ?? '',
                    poster: item.poster,
                    rating: item.rating,
                    release: item.release,
                    isFavorite: widget.library.isFavorite(item.imdbId),
                    isWatched: widget.library.isWatched(item.imdbId),
                    onTap: item.onTap,
                    onToggleFavorite: item.onToggleFavorite,
                    onToggleWatched: item.onToggleWatched,
                  ),
                );
              },
            ),
          ),
      ],
    );
  }
}

class _RailArrow extends StatefulWidget {
  const _RailArrow({required this.icon, required this.onTap});

  final IconData icon;
  final VoidCallback onTap;

  @override
  State<_RailArrow> createState() => _RailArrowState();
}

class _RailArrowState extends State<_RailArrow> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    // TV: the D-pad scrolls the rail by moving along it.
    if (isTvUi) return const SizedBox.shrink();
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 110),
          width: 30,
          height: 30,
          decoration: BoxDecoration(
            color: _hovered ? const Color(0x1EFFFFFF) : const Color(0x0BFFFFFF),
            borderRadius: BorderRadius.circular(PhoenixRadius.md),
            border: Border.all(
              color: _hovered ? const Color(0x38FFFFFF) : PhoenixColors.borderSubtle,
            ),
          ),
          child: Icon(
            widget.icon,
            size: 17,
            color: _hovered ? Colors.white : PhoenixColors.textSecondary,
          ),
        ),
      ),
    );
  }
}
