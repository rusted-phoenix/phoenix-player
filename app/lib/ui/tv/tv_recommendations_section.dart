import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart' show recommendationFeedbackProvider;
import '../../features/recommendations/application/recommendation_editor.dart';
import '../../features/recommendations/presentation/recommendations_section.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/recommendations.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_theme.dart';
import 'tv_settings_screen.dart' show TvActionRow, TvChoiceRow;
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// Android TV Settings → Recommendations: native D-pad rows for scope,
/// weights, familiarity, recency, cross-kind influence, local history Pin /
/// Ignore choices, and a compact six-card preview.
///
/// Left/Right steps discrete values directly on each row (Left at the lowest
/// step falls through to the Settings section list); OK opens the full side
/// panel chooser. Apply/Cancel/Restore sit right below the scope so the remote
/// never has to traverse every poster to save.
class TvRecommendationsSection extends ConsumerStatefulWidget {
  const TvRecommendationsSection({super.key});

  @override
  ConsumerState<TvRecommendationsSection> createState() => _TvRecommendationsSectionState();
}

class _TvRecommendationsSectionState extends ConsumerState<TvRecommendationsSection> {
  int _focusedPreview = 0;

  Future<void> _confirmRestore(RecPreferences draft, RecPreferences defaults, RecommendationEditor editor) async {
    final l = context.l10n;
    final summary = restoreDefaultsSummary(draft, defaults);
    if (summary.weightOverrides == 0 && summary.pins == 0 && summary.ignores == 0) {
      editor.restoreDefaults();
      return;
    }
    final ok = await showTvSidePanel<bool>(
      context,
      width: 400,
      builder: (panelCtx) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            l.recRestoreConfirmTitle,
            style: const TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: PhoenixType.heading,
              fontWeight: FontWeight.w700,
            ),
          ),
          const SizedBox(height: 12),
          Text(
            l.recRestoreConfirmBody(summary.weightOverrides, summary.pins, summary.ignores),
            style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.4),
          ),
          const SizedBox(height: 20),
          TvPanelRow(title: l.cancel, autofocus: true, onPressed: () => Navigator.of(panelCtx).pop(false)),
          const SizedBox(height: 8),
          TvPanelRow(
            title: l.recRestoreDefaults,
            icon: Icons.restart_alt_rounded,
            onPressed: () => Navigator.of(panelCtx).pop(true),
          ),
        ],
      ),
    );
    if (ok == true) editor.restoreDefaults();
  }

  Future<void> _openHistoryPanel(bool enabled, int maxPins) async {
    await showTvSidePanel<void>(
      context,
      width: 460,
      builder: (_) => _TvHistoryPanel(enabled: enabled, maxPins: maxPins),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = ref.watch(recommendationEditorProvider);
    final editor = ref.read(recommendationEditorProvider.notifier);
    final hidden = ref.watch(recommendationFeedbackProvider);
    final info = s.info, draft = s.draft;
    if (info == null || draft == null) {
      return Text(
        l.recNoticeError,
        style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
      );
    }
    final enabled = info.writable && !s.applying;
    final weights = scopeWeights(draft, s.scope);
    final overridden = scopeOverridden(draft, s.scope);
    final summary = s.historySummary;
    final pinnedMovies = summary?.pinnedMovies ?? 0;
    final pinnedShows = summary?.pinnedShows ?? 0;
    final ignoredTotal = summary?.ignoredTotal ?? draft.ignored.length;
    final notice = info.writable ? recNoticeText(l, s.notice, maxPins: info.maxPinsPerKind) : l.recNoticeNewer;
    final picks = [
      for (final p in s.preview?.picks ?? const <RecPreviewPick>[])
        if (!hidden.contains(previewPickId(p))) p,
    ];
    final clampedPreviewIdx = picks.isEmpty ? 0 : _focusedPreview.clamp(0, picks.length.clamp(1, 6) - 1);
    final focusedPick = picks.isEmpty ? null : picks[clampedPreviewIdx];
    final focusedFullReason = focusedPick == null
        ? null
        : pickReasonLabel(
            l,
            focusedPick.reasonKind,
            focusedPick.reasonValues,
            focusedPick.movie?.title ?? focusedPick.show_?.title ?? '',
          );

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (notice != null) ...[
          Text(
            notice,
            style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small),
          ),
          const SizedBox(height: 10),
        ],
        // Apply / Cancel / Restore sit right at the top so the remote never
        // has to traverse all controls and posters to save changes.
        if (s.dirty || s.applying) ...[
          TvActionRow(
            title: l.recApply,
            subtitle: l.recPreviewHint,
            icon: Icons.check_rounded,
            onPressed: enabled ? () => unawaited(editor.apply()) : null,
          ),
          const SizedBox(height: 10),
          TvActionRow(
            title: l.cancel,
            icon: Icons.close_rounded,
            onPressed: enabled ? editor.cancel : null,
          ),
          const SizedBox(height: 10),
        ],
        TvChoiceRow<RecScope>(
          title: l.recScopeShared,
          subtitle: s.scope == RecScope.shared
              ? null
              : (overridden ? l.recScopeOwn : l.recScopeFollowsShared),
          value: s.scope,
          options: RecScope.values,
          label: (sc) => recScopeLabel(l, sc),
          onChanged: editor.setScope,
        ),
        if (s.scope != RecScope.shared && overridden) ...[
          const SizedBox(height: 10),
          TvActionRow(
            title: l.recFollowShared,
            icon: Icons.link_rounded,
            onPressed: enabled ? editor.followShared : null,
          ),
        ],
        const SizedBox(height: 10),
        for (final signal in RecSignal.values) ...[
          _TvStepRow(
            title: recSignalLabel(l, signal),
            subtitle: recSignalDesc(l, signal),
            value: signalLevel(weights, signal),
            options: [for (var i = 0; i <= info.maxLevel; i++) i],
            label: (v) => recLevelLabel(l, v),
            enabled: enabled,
            onChanged: (v) => editor.setLevel(signal, v),
          ),
          const SizedBox(height: 10),
        ],
        _TvStepRow(
          title: l.recFamiliarity,
          subtitle: l.recFamiliarityDesc,
          value: weights.familiarity,
          options: [for (var i = -info.maxShift; i <= info.maxShift; i++) i],
          label: (v) => recFamiliarityLabel(l, v),
          enabled: enabled,
          onChanged: editor.setFamiliarity,
        ),
        const SizedBox(height: 10),
        _TvStepRow(
          title: l.recRecency,
          subtitle: l.recRecencyDesc,
          value: weights.recency,
          options: [for (var i = -info.maxShift; i <= info.maxShift; i++) i],
          label: (v) => recRecencyLabel(l, v),
          enabled: enabled,
          onChanged: editor.setRecency,
        ),
        const SizedBox(height: 10),
        _TvStepRow(
          title: l.recIntoMovies,
          subtitle: l.recIntoMoviesDesc,
          value: draft.intoMovies,
          options: [for (var i = 0; i <= info.maxLevel; i++) i],
          label: (v) => recLevelLabel(l, v),
          enabled: enabled,
          onChanged: editor.setIntoMovies,
        ),
        const SizedBox(height: 10),
        _TvStepRow(
          title: l.recIntoShows,
          subtitle: l.recIntoShowsDesc,
          value: draft.intoShows,
          options: [for (var i = 0; i <= info.maxLevel; i++) i],
          label: (v) => recLevelLabel(l, v),
          enabled: enabled,
          onChanged: editor.setIntoShows,
        ),
        const SizedBox(height: 10),
        TvActionRow(
          title: l.recHistoryTitle,
          subtitle: l.recHistoryCounts(
            pinnedMovies,
            pinnedShows,
            info.maxPinsPerKind,
            ignoredTotal,
          ),
          icon: Icons.tune_rounded,
          onPressed: () => unawaited(_openHistoryPanel(enabled, info.maxPinsPerKind)),
        ),
        const SizedBox(height: 10),
        TvActionRow(
          title: l.recRestoreDefaults,
          icon: Icons.restart_alt_rounded,
          onPressed: enabled ? () => unawaited(_confirmRestore(draft, info.defaults, editor)) : null,
        ),
        const SizedBox(height: 16),
        TvChoiceRow<bool>(
          title: l.recPreview,
          subtitle: l.recPreviewHint,
          value: s.previewShows,
          options: const [false, true],
          label: (shows) => shows ? l.recScopeShows : l.recScopeMovies,
          onChanged: (shows) => unawaited(editor.setPreviewShows(shows)),
        ),
        const SizedBox(height: 10),
        TvActionRow(
          title: l.recPreviewRefresh,
          icon: Icons.refresh_rounded,
          onPressed: s.previewBusy ? null : () => unawaited(editor.refreshPreview()),
        ),
        const SizedBox(height: 12),
        if (picks.isEmpty && !s.previewBusy)
          Text(
            l.recPreviewEmpty,
            style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small),
          )
        else ...[
          if (focusedFullReason != null && focusedFullReason.isNotEmpty) ...[
            Text(
              focusedFullReason,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
            ),
            const SizedBox(height: 8),
          ],
          SizedBox(
            height: 156,
            child: ListView.separated(
              scrollDirection: Axis.horizontal,
              clipBehavior: Clip.none,
              itemCount: picks.length.clamp(0, 6),
              separatorBuilder: (_, _) => const SizedBox(width: 12),
              itemBuilder: (context, i) => _TvPreviewPoster(
                pick: picks[i],
                rankDelta: s.rankDelta(previewPickId(picks[i]), i),
                onFocused: () => setState(() => _focusedPreview = i),
              ),
            ),
          ),
        ],
      ],
    );
  }
}

/// A TV choice row where Left/Right step directly through discrete options
/// (and Left at the minimum value falls through to the Settings nav list),
/// while OK opens the full chooser side panel.
class _TvStepRow extends StatelessWidget {
  const _TvStepRow({
    required this.title,
    required this.subtitle,
    required this.value,
    required this.options,
    required this.label,
    required this.enabled,
    required this.onChanged,
  });

  final String title;
  final String subtitle;
  final int value;
  final List<int> options;
  final String Function(int) label;
  final bool enabled;
  final ValueChanged<int> onChanged;

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (!enabled || event is KeyUpEvent) return KeyEventResult.ignored;
    final idx = options.indexOf(value);
    if (idx < 0) return KeyEventResult.ignored;
    if (event.logicalKey == LogicalKeyboardKey.arrowRight && idx + 1 < options.length) {
      onChanged(options[idx + 1]);
      return KeyEventResult.handled;
    }
    if (event.logicalKey == LogicalKeyboardKey.arrowLeft && idx > 0) {
      onChanged(options[idx - 1]);
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) => Focus(
    skipTraversal: true,
    onKeyEvent: _onKey,
    child: TvChoiceRow<int>(
      title: title,
      subtitle: subtitle,
      value: value,
      options: options,
      label: label,
      onChanged: enabled ? onChanged : (_) {},
    ),
  );
}

class _TvPreviewPoster extends StatefulWidget {
  const _TvPreviewPoster({required this.pick, required this.onFocused, this.rankDelta});

  final RecPreviewPick pick;
  final VoidCallback onFocused;
  final int? rankDelta;

  @override
  State<_TvPreviewPoster> createState() => _TvPreviewPosterState();
}

class _TvPreviewPosterState extends State<_TvPreviewPoster> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final title = widget.pick.movie?.title ?? widget.pick.show_?.title ?? '';
    final poster = widget.pick.movie?.poster ?? widget.pick.show_?.poster;
    final dpr = MediaQuery.devicePixelRatioOf(context);
    final deltaLabel = switch (widget.rankDelta) {
      null => null,
      0 => l.recPreviewNew,
      > 0 => l.recPreviewMovedUp(widget.rankDelta!),
      _ => l.recPreviewMovedDown(widget.rankDelta!.abs()),
    };
    return Focus(
      onFocusChange: (f) {
        setState(() => _focused = f);
        if (f) widget.onFocused();
      },
      child: SizedBox(
        width: 96,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            TvCardFrame(
              focused: _focused,
              size: const Size(96, 128),
              child: Stack(
                fit: StackFit.expand,
                children: [
                  ColoredBox(
                    color: PhoenixColors.glassFill,
                    child: poster == null
                        ? const SizedBox.expand()
                        : PhoenixNetworkImage(imageUrl: poster, memCacheWidth: (96 * dpr).round()),
                  ),
                  if (deltaLabel != null)
                    Positioned(
                      top: 4,
                      left: 4,
                      child: Container(
                        padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 2),
                        decoration: BoxDecoration(
                          color: PhoenixColors.bg.withValues(alpha: 0.85),
                          borderRadius: BorderRadius.circular(PhoenixRadius.xs),
                        ),
                        child: Text(
                          deltaLabel,
                          style: const TextStyle(
                            color: PhoenixColors.textPrimary,
                            fontSize: PhoenixType.micro,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ),
            const SizedBox(height: 6),
            Text(
              title,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                color: _focused ? PhoenixColors.textPrimary : PhoenixColors.textSecondary,
                fontSize: PhoenixType.caption,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _TvHistoryPanel extends ConsumerStatefulWidget {
  const _TvHistoryPanel({required this.enabled, required this.maxPins});

  final bool enabled;
  final int maxPins;

  @override
  ConsumerState<_TvHistoryPanel> createState() => _TvHistoryPanelState();
}

class _TvHistoryPanelState extends ConsumerState<_TvHistoryPanel> {
  String _actionFilter = 'all';

  Future<void> _pickAction(RecHistoryItem item, RecommendationEditor editor) async {
    final l = context.l10n;
    final picked = await showTvSidePanel<String>(
      context,
      width: 340,
      builder: (ctx) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            item.title.isNotEmpty ? item.title : item.imdbId,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: PhoenixType.heading,
              fontWeight: FontWeight.w700,
            ),
          ),
          const SizedBox(height: 16),
          for (final choice in [
            ('normal', l.recHistoryActionNormal),
            ('pin', l.recHistoryActionPin),
            ('ignore', l.recHistoryActionIgnore),
          ]) ...[
            TvPanelRow(
              title: choice.$2,
              autofocus: item.action == choice.$1,
              trailing: item.action == choice.$1
                  ? (f) => Icon(
                      Icons.check_rounded,
                      size: 20,
                      color: f ? PhoenixColors.ctaPrimaryOn : PhoenixColors.accent,
                    )
                  : null,
              onPressed: () => Navigator.of(ctx).pop(choice.$1),
            ),
            const SizedBox(height: 8),
          ],
        ],
      ),
    );
    if (picked != null && picked != item.action) {
      editor.setTitleAction(item.imdbId, picked);
    }
  }

  int _loadSeq = 0;
  RecHistoryPage? _page;
  bool _loading = true;
  String? _loadedKey;

  @override
  void initState() {
    super.initState();
    Future.microtask(_loadPage);
  }

  Future<void> _loadPage() async {
    final seq = ++_loadSeq;
    if (mounted) setState(() => _loading = true);
    try {
      final editor = ref.read(recommendationEditorProvider.notifier);
      final page = await editor.history(action: _actionFilter, pageSize: 40);
      if (!mounted || seq != _loadSeq) return;
      setState(() {
        _page = page;
        _loading = false;
      });
    } catch (_) {
      if (!mounted || seq != _loadSeq) return;
      setState(() => _loading = false);
    }
  }

  void _setFilter(String filter) {
    setState(() => _actionFilter = filter);
    unawaited(_loadPage());
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = ref.watch(recommendationEditorProvider);
    final editor = ref.read(recommendationEditorProvider.notifier);
    final draft = s.draft;
    final draftKey = '${draft?.pinned.join(",") ?? ""}|${draft?.ignored.join(",") ?? ""}';
    if (_loadedKey != null && _loadedKey != draftKey) {
      _loadedKey = draftKey;
      Future.microtask(_loadPage);
    }
    _loadedKey ??= draftKey;
    final page = _page;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          l.recHistoryTitle,
          style: const TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: PhoenixType.heading,
            fontWeight: FontWeight.w700,
          ),
        ),
        const SizedBox(height: 6),
        Text(
          l.recHistoryCounts(
            page?.pinnedMovies ?? s.historySummary?.pinnedMovies ?? 0,
            page?.pinnedShows ?? s.historySummary?.pinnedShows ?? 0,
            widget.maxPins,
            page?.ignoredTotal ?? s.historySummary?.ignoredTotal ?? draft?.ignored.length ?? 0,
          ),
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small),
        ),
        const SizedBox(height: 12),
        Wrap(
          spacing: 8,
          children: [
            TvChip(
              label: l.recHistoryFilterAll,
              active: _actionFilter == 'all',
              autofocus: true,
              onPressed: () => _setFilter('all'),
            ),
            TvChip(
              label: l.recHistoryFilterPinned,
              active: _actionFilter == 'pin',
              onPressed: () => _setFilter('pin'),
            ),
            TvChip(
              label: l.recHistoryFilterIgnored,
              active: _actionFilter == 'ignore',
              onPressed: () => _setFilter('ignore'),
            ),
          ],
        ),
        const SizedBox(height: 12),
        Expanded(
          child: page == null && _loading
              ? const Center(child: SizedBox(width: 24, height: 24, child: CircularProgressIndicator(strokeWidth: 2)))
              : (page == null || page.items.isEmpty)
                  ? Center(
                      child: Text(
                        l.recHistoryNoMatches,
                        style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
                      ),
                    )
                  : ListView.separated(
                      clipBehavior: Clip.none,
                      padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 4),
                      itemCount: page.items.length,
                      separatorBuilder: (_, _) => const SizedBox(height: 8),
                      itemBuilder: (context, i) {
                        final item = page.items[i];
                    final actionLabel = switch (item.action) {
                      'pin' => l.recHistoryActionPin,
                      'ignore' => l.recHistoryActionIgnore,
                      _ => l.recHistoryActionNormal,
                    };
                    return TvPanelRow(
                      title: item.title.isNotEmpty ? item.title : item.imdbId,
                      subtitle: Text(
                        [
                          recHistoryOriginLabel(l, item.origin),
                          if (item.hidden) l.recHistoryHiddenBadge,
                        ].join(' · '),
                      ),
                      trailing: (focused) => Text(
                        actionLabel,
                        style: TextStyle(
                          color: focused ? TvColors.textOnLight : PhoenixColors.textSecondary,
                          fontSize: PhoenixType.small,
                        ),
                      ),
                      onPressed: widget.enabled ? () => unawaited(_pickAction(item, editor)) : null,
                    );
                  },
                ),
        ),
      ],
    );
  }
}
