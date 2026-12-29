import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/close_own_route.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/details/presentation/source_picker.dart' show emptySourceHint, formatBytes;
import '../../features/player/application/device_decoders.dart';
import '../../features/player/application/storage_space.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/types.dart';
import '../desktop/details_common.dart' show pinResumableSources, qualitiesFor, sourceProviderLabel;
import '../theme/phoenix_theme.dart';
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// What the TV sources panel lists. The details page keeps it current while
/// the panel is open, so streams that are still arriving show up.
class TvSourcesData {
  const TvSourcesData({
    required this.title,
    required this.sources,
    required this.progressByHash,
    required this.cachedHashes,
    required this.loading,
    this.status,
    this.selected,
  });

  /// The movie or episode.
  final String title;
  final List<SourceItem> sources;
  final Map<String, WatchProgressItem> progressByHash;
  final Set<String> cachedHashes;
  final bool loading;
  final SourceResultsItem? status;

  /// What Play would use: it gets the focus when the panel opens.
  final SourceItem? selected;
}

/// The "Sources · N" side panel of the TV details pages: quality chips over
/// every stream, resumable ones first. OK plays a stream; Back closes the
/// panel. There is no download here: like phones, the TV has no Downloads page.
Future<void> showTvSourcesPanel(
  BuildContext context, {
  required ValueListenable<TvSourcesData> data,
  required ValueChanged<SourceItem> onPlay,
}) {
  var handled = false;
  return showTvSidePanel<void>(
    context,
    // Room for every quality in one line.
    width: 480,
    builder: (panelContext) => _TvSourcesPanel(
      data: data,
      onPlay: (s) {
        if (handled) return;
        handled = true;
        closeOwnRoute(panelContext);
        onPlay(s);
      },
    ),
  );
}

class _TvSourcesPanel extends ConsumerStatefulWidget {
  const _TvSourcesPanel({required this.data, required this.onPlay});

  final ValueListenable<TvSourcesData> data;
  final ValueChanged<SourceItem> onPlay;

  @override
  ConsumerState<_TvSourcesPanel> createState() => _TvSourcesPanelState();
}

class _TvSourcesPanelState extends ConsumerState<_TvSourcesPanel> {
  /// Quality chip; null = All.
  String? _filter;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final fits = ref.watch(sourceFitsProvider);
    final decodes = ref.watch(sourceDecodesProvider);
    return ValueListenableBuilder<TvSourcesData>(
      valueListenable: widget.data,
      builder: (context, d, _) {
        final qualities = qualitiesFor(d.sources);
        final filter = qualities.contains(_filter) ? _filter : null;
        final visible = pinResumableSources(
          filter == null ? d.sources : d.sources.where((s) => s.quality == filter).toList(),
          d.progressByHash,
        );
        // Focus starts on what Play would use, else on the first source that plays.
        final focusIndex = d.selected == null
            ? visible.indexWhere((s) => fits(s) && decodes(s))
            : visible.indexWhere((s) => s.magnet == d.selected!.magnet);
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              l.tvChooseSource,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.heading,
                fontWeight: FontWeight.w700,
              ),
            ),
            const SizedBox(height: 6),
            Text(
              l.tvSourcesSubtitle(d.title),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
            ),
            if (qualities.length > 1) ...[
              const SizedBox(height: 14),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  TvChip(label: l.filterAll, active: filter == null, onPressed: () => setState(() => _filter = null)),
                  for (final q in qualities)
                    TvChip(label: q, active: filter == q, onPressed: () => setState(() => _filter = q)),
                ],
              ),
            ],
            const SizedBox(height: 14),
            Expanded(
              child: visible.isEmpty
                  ? _Empty(loading: d.loading, status: d.status)
                  : TvListClip(
                      child: _SourceList(
                        count: visible.length,
                        first: focusIndex < 0 ? 0 : focusIndex,
                        playable: (i) => fits(visible[i]) && decodes(visible[i]),
                        row: (i, node) => _SourceRow(
                          source: visible[i],
                          focusNode: node,
                          autofocus: i == (focusIndex < 0 ? 0 : focusIndex),
                          progress: d.progressByHash[extractInfoHash(visible[i].magnet)],
                          cached: d.cachedHashes.contains(extractInfoHash(visible[i].magnet)),
                          tooBig: !fits(visible[i]),
                          cantDecode: !decodes(visible[i]),
                          onPlay: () => widget.onPlay(visible[i]),
                        ),
                      ),
                    ),
            ),
            const SizedBox(height: 14),
            TvKeyHints(
              hints: [
                TvKeyHint(l.tvKeyOk, l.play),
                TvKeyHint(l.back, l.close),
              ],
            ),
          ],
        );
      },
    );
  }
}

/// The rows of the sources, built as they come into view. The remote skips the
/// ones that don't play here and starts on [first]; both can lie beyond what is
/// built, so the list goes there itself.
class _SourceList extends StatefulWidget {
  const _SourceList({required this.count, required this.first, required this.playable, required this.row});

  final int count;
  final int first;
  final bool Function(int index) playable;
  final Widget Function(int index, FocusNode node) row;

  @override
  State<_SourceList> createState() => _SourceListState();
}

class _SourceListState extends State<_SourceList> {
  static const _gap = 8.0;
  static const _padding = 4.0;

  final _scroll = ScrollController();
  final _nodes = <FocusNode>[];

  @override
  void initState() {
    super.initState();
    _startOnFirst();
  }

  @override
  void didUpdateWidget(_SourceList old) {
    super.didUpdateWidget(old);
    _startOnFirst();
  }

  @override
  void dispose() {
    _scroll.dispose();
    for (final n in _nodes) {
      n.dispose();
    }
    super.dispose();
  }

  FocusNode _node(int i) {
    while (_nodes.length <= i) {
      _nodes.add(FocusNode(debugLabel: 'tv-source'));
    }
    return _nodes[i];
  }

  bool _isBuilt(int i) => i < _nodes.length && (_nodes[i].context?.mounted ?? false);

  /// A row in view takes the focus by itself.
  void _startOnFirst() => WidgetsBinding.instance.addPostFrameCallback((_) {
    if (!mounted || widget.first >= widget.count || _isBuilt(widget.first)) return;
    if (widget.playable(widget.first) && FocusScope.of(context).focusedChild == null) _goTo(widget.first);
  });

  void _goTo(int i) {
    if (!_isBuilt(i)) {
      // Every row has the same height. The scroll position itself doesn't know
      // yet about rows that were just added.
      final built = _nodes.where((n) => n.context?.mounted ?? false).firstOrNull?.context?.size;
      if (built == null || !_scroll.hasClients) return;
      final view = _scroll.position.viewportDimension;
      final step = built.height + _gap;
      final end = math.max(0.0, widget.count * step - _gap + 2 * _padding - view);
      _scroll.jumpTo((_padding + i * step - (view - built.height) / 2).clamp(0.0, end));
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _isBuilt(i)) _nodes[i].requestFocus();
      });
      return;
    }
    _nodes[i].requestFocus();
  }

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    final step = switch (event.logicalKey) {
      LogicalKeyboardKey.arrowDown => 1,
      LogicalKeyboardKey.arrowUp => -1,
      _ => 0,
    };
    final from = _nodes.indexWhere((n) => n.hasFocus);
    if (step == 0 || event is KeyUpEvent || from < 0) return KeyEventResult.ignored;
    var to = from + step;
    while (to >= 0 && to < widget.count && !widget.playable(to)) {
      to += step;
    }
    // Past the ends: the qualities above.
    if (to < 0 || to >= widget.count) return KeyEventResult.ignored;
    _goTo(to);
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) => Focus(
    canRequestFocus: false,
    skipTraversal: true,
    onKeyEvent: _onKey,
    child: ListView.separated(
      controller: _scroll,
      clipBehavior: Clip.none,
      padding: const EdgeInsets.symmetric(vertical: _padding),
      itemCount: widget.count,
      separatorBuilder: (_, _) => const SizedBox(height: _gap),
      itemBuilder: (_, i) => widget.row(i, _node(i)),
    ),
  );
}

class _Empty extends ConsumerWidget {
  const _Empty({required this.loading, required this.status});

  final bool loading;
  final SourceResultsItem? status;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final hasProviders = ref.watch(settingsProvider.select((s) => s.hasConfiguredStreamSources));
    final cooling = status?.coolingDownHosts ?? const <String>[];
    final webOnly = status?.webOnlyAddons ?? const <String>[];
    final String text;
    if (loading) {
      text = l.searchingProviders;
    } else if (!hasProviders) {
      text = '${l.noSourcesConfigured}\n${l.noSourcesConfiguredMobileHint}';
    } else {
      text = emptySourceHint(l, cooling, webOnly);
    }
    return Padding(
      padding: const EdgeInsets.only(top: 12),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (loading) ...[
            const SizedBox(
              width: 16,
              height: 16,
              child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textSecondary),
            ),
            const SizedBox(width: 12),
          ],
          Expanded(
            child: Text(
              text,
              style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.bodyLarge, height: 1.45),
            ),
          ),
        ],
      ),
    );
  }
}

class _SourceRow extends StatelessWidget {
  const _SourceRow({
    required this.source,
    required this.focusNode,
    required this.autofocus,
    required this.progress,
    required this.cached,
    required this.onPlay,
    this.tooBig = false,
    this.cantDecode = false,
  });

  final SourceItem source;
  final FocusNode focusNode;
  final bool autofocus;
  final WatchProgressItem? progress;
  final bool cached;
  final VoidCallback onPlay;

  /// Doesn't fit on the device: greyed out, OK does nothing.
  final bool tooBig;

  /// The TV has no hardware decoder for its video: greyed out, OK does nothing.
  final bool cantDecode;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = source;
    final title = (s.title != null && s.title!.trim().isNotEmpty)
        ? s.title!.trim()
        : '${s.quality} ${s.language?.toUpperCase() ?? ''}'.trim();
    final provider = sourceProviderLabel(s);
    final resume = progress != null && progress!.positionSecs >= kMinResumeSecs ? progress!.positionSecs : null;
    final details = [
      l.seedCount(s.seeds),
      if (s.sizeBytes != null && s.sizeBytes! > 0) formatBytes(s.sizeBytes!.toDouble()),
      if (provider.isNotEmpty) provider,
      if (cantDecode) l.sourceCantDecode,
      if (tooBig) l.sourceTooBig,
    ].join(' · ');
    final disabled = tooBig || cantDecode;
    final row = TvPanelRow(
      autofocus: autofocus,
      focusNode: focusNode,
      height: 54,
      title: title,
      onPressed: disabled ? null : onPlay,
      leading: (focused) => Container(
        width: 58,
        height: 26,
        alignment: Alignment.center,
        decoration: BoxDecoration(
          borderRadius: BorderRadius.circular(PhoenixRadius.sm),
          border: Border.all(color: focused ? TvColors.textOnLight : PhoenixColors.borderStrong, width: 1.5),
        ),
        child: Text(
          s.quality,
          maxLines: 1,
          style: TextStyle(
            color: focused ? PhoenixColors.ctaPrimaryOn : PhoenixColors.textPrimary,
            fontSize: PhoenixType.body,
            fontWeight: FontWeight.w900,
          ),
        ),
      ),
      subtitle: Row(
        children: [
          Container(
            width: 7,
            height: 7,
            decoration: BoxDecoration(shape: BoxShape.circle, color: torrentHealthColor(s.seeds)),
          ),
          const SizedBox(width: 6),
          Expanded(child: Text(details, maxLines: 1, overflow: TextOverflow.ellipsis)),
        ],
      ),
      trailing: resume == null && !cached
          ? null
          : (focused) => Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                if (resume != null)
                  _Badge(label: l.resumeAt(formatTimestamp(resume)), color: PhoenixColors.accent, filled: true),
                if (resume != null && cached) const SizedBox(width: 6),
                if (cached)
                  _Badge(
                    label: l.cachedBadge,
                    color: focused ? TvColors.textOnLight : PhoenixColors.healthyGreen,
                    filled: false,
                  ),
              ],
            ),
    );
    return disabled ? Opacity(opacity: 0.4, child: row) : row;
  }
}

class _Badge extends StatelessWidget {
  const _Badge({required this.label, required this.color, required this.filled});

  final String label;
  final Color color;
  final bool filled;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: filled ? color : null,
        borderRadius: BorderRadius.circular(PhoenixRadius.sm),
        border: filled ? null : Border.all(color: color),
      ),
      child: Text(
        label,
        style: TextStyle(
          color: filled ? PhoenixColors.accentOn : color,
          fontSize: PhoenixType.small,
          fontWeight: FontWeight.w700,
        ),
      ),
    );
  }
}
