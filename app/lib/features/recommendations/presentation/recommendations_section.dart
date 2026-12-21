import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/recommendations.dart';
import '../../../ui/desktop/desktop_settings_screen.dart' show SettingsActionRow, SettingsControlRow;
import '../../../ui/mobile/mobile_widgets.dart' show MobileGlassSheet;
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_image.dart';
import '../../../ui/theme/phoenix_menu.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../browse/application/library_providers.dart' show recommendationFeedbackProvider;
import '../application/recommendation_editor.dart';

/// Shared label helpers reused by desktop, phone, and TV Recommendations UIs.
String recScopeLabel(AppLocalizations l, RecScope s) => switch (s) {
  RecScope.shared => l.recScopeShared,
  RecScope.movies => l.recScopeMovies,
  RecScope.shows => l.recScopeShows,
};

String recSignalLabel(AppLocalizations l, RecSignal s) => switch (s) {
  RecSignal.themes => l.recSignalThemes,
  RecSignal.genres => l.recSignalGenres,
  RecSignal.makers => l.recSignalMakers,
  RecSignal.cast => l.recSignalCast,
  RecSignal.era => l.recSignalEra,
  RecSignal.rating => l.recSignalRating,
};

String recSignalDesc(AppLocalizations l, RecSignal s) => switch (s) {
  RecSignal.themes => l.recSignalThemesDesc,
  RecSignal.genres => l.recSignalGenresDesc,
  RecSignal.makers => l.recSignalMakersDesc,
  RecSignal.cast => l.recSignalCastDesc,
  RecSignal.era => l.recSignalEraDesc,
  RecSignal.rating => l.recSignalRatingDesc,
};

String recLevelLabel(AppLocalizations l, int level) => switch (level) {
  0 => l.recLevelOff,
  1 => l.recLevelLess,
  2 => l.recLevelStandard,
  3 => l.recLevelMore,
  _ => l.recLevelMost,
};

String recFamiliarityLabel(AppLocalizations l, int shift) => switch (shift) {
  <= -2 => l.recFamiliarityLesser2,
  -1 => l.recFamiliarityLesser1,
  0 => l.recLevelStandard,
  1 => l.recFamiliarityPopular1,
  _ => l.recFamiliarityPopular2,
};

String recRecencyLabel(AppLocalizations l, int shift) => switch (shift) {
  <= -2 => l.recRecencyLongTerm2,
  -1 => l.recRecencyLongTerm1,
  0 => l.recLevelStandard,
  1 => l.recRecencyRecent1,
  _ => l.recRecencyRecent2,
};

String recHistoryOriginLabel(AppLocalizations l, String origin) => switch (origin) {
  'favorite' => l.recHistoryOriginFavorite,
  'watched' => l.recHistoryOriginWatched,
  'episodes' => l.recHistoryOriginEpisodes,
  'in_progress' => l.recHistoryOriginProgress,
  _ => l.recHistoryOriginStale,
};

/// The line for an editor notice (`null`: nothing to say).
String? recNoticeText(AppLocalizations l, String? notice, {int maxPins = 8}) => switch (notice) {
  null => null,
  'saved' => l.recNoticeSaved,
  'restored' => l.recNoticeRestored,
  'conflict' => l.recNoticeConflict,
  'newer' => l.recNoticeNewer,
  'error' => l.recNoticeError,
  'no_content_signal_movies' || 'no_content_signal_shows' => l.recNoticeNoContent,
  'too_many_pins_movies' => l.recNoticeTooManyPinsMovies(maxPins),
  'too_many_pins_shows' => l.recNoticeTooManyPinsShows(maxPins),
  'too_many_choices' => l.recNoticeTooManyChoices,
  _ => l.recNoticeInvalid,
};

/// Confirms before discarding unsaved recommendation draft edits.
Future<bool> confirmDiscardRecommendationDraft(BuildContext context) async {
  final l = context.l10n;
  final discard = await showDialog<bool>(
    context: context,
    builder: (ctx) => PhoenixGlassAlert(
      title: Text(
        l.recDiscardTitle,
        style: const TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: PhoenixType.lead,
          fontWeight: FontWeight.w600,
        ),
      ),
      content: Text(
        l.recDiscardBody,
        style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.45),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.of(ctx).pop(false),
          style: phoenixTextButtonStyle(),
          child: Text(l.recKeepEditing),
        ),
        FilledButton(
          onPressed: () => Navigator.of(ctx).pop(true),
          style: phoenixAccentButtonStyle(),
          child: Text(l.recDiscardAction),
        ),
      ],
    ),
  );
  return discard ?? false;
}

/// Settings → Recommendations: how much each signal counts for the personal
/// Home picks, recency, cross-kind influence, local history Pin/Ignore choices,
/// and a live frozen preview. Changes stay a draft until Apply.
class RecommendationsSettingsSection extends ConsumerWidget {
  const RecommendationsSettingsSection({super.key});

  Future<void> _confirmRestore(
    BuildContext context,
    RecPreferences draft,
    RecPreferences defaults,
    RecommendationEditor editor,
  ) async {
    final l = context.l10n;
    final summary = restoreDefaultsSummary(draft, defaults);
    if (summary.weightOverrides == 0 && summary.pins == 0 && summary.ignores == 0) {
      editor.restoreDefaults();
      return;
    }
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => PhoenixGlassAlert(
        title: Text(
          l.recRestoreConfirmTitle,
          style: const TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: PhoenixType.lead,
            fontWeight: FontWeight.w600,
          ),
        ),
        content: Text(
          l.recRestoreConfirmBody(summary.weightOverrides, summary.pins, summary.ignores),
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.45),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            style: phoenixTextButtonStyle(),
            child: Text(l.cancel),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            style: phoenixAccentButtonStyle(),
            child: Text(l.recRestoreDefaults),
          ),
        ],
      ),
    );
    if (ok == true) editor.restoreDefaults();
  }

  Future<void> _openHistoryEditor(BuildContext context, bool enabled) async {
    final narrow = MediaQuery.sizeOf(context).width < 680;
    if (narrow) {
      await showModalBottomSheet<void>(
        context: context,
        isScrollControlled: true,
        backgroundColor: Colors.transparent,
        builder: (_) => MobileGlassSheet(
          child: SizedBox(
            height: MediaQuery.sizeOf(context).height * 0.78,
            child: _HistoryEditorContent(enabled: enabled),
          ),
        ),
      );
      return;
    }
    await showDialog<void>(
      context: context,
      builder: (ctx) => Dialog(
        backgroundColor: Colors.transparent,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 660, maxHeight: 620),
          child: Container(
            decoration: phoenixPanelDecoration(),
            padding: const EdgeInsets.all(20),
            child: _HistoryEditorContent(enabled: enabled),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final s = ref.watch(recommendationEditorProvider);
    final editor = ref.read(recommendationEditorProvider.notifier);
    final info = s.info, draft = s.draft;
    if (info == null || draft == null) {
      return Text(l.recNoticeError, style: _mutedStyle);
    }
    final enabled = info.writable && !s.applying;
    final weights = scopeWeights(draft, s.scope);
    final overridden = scopeOverridden(draft, s.scope);
    final historySummary = editor.history(pageSize: 1);

    final controlsColumn = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          decoration: phoenixPanelDecoration(),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(18, 14, 18, 10),
                child: Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    for (final scope in RecScope.values)
                      _ToggleButton(
                        label: recScopeLabel(l, scope),
                        selected: s.scope == scope,
                        onPressed: () => editor.setScope(scope),
                      ),
                  ],
                ),
              ),
              if (s.scope != RecScope.shared)
                Padding(
                  padding: const EdgeInsets.fromLTRB(18, 0, 18, 10),
                  child: Row(
                    children: [
                      Expanded(child: Text(overridden ? l.recScopeOwn : l.recScopeFollowsShared, style: _mutedStyle)),
                      if (overridden)
                        TextButton(
                          style: phoenixTextButtonStyle(foregroundColor: PhoenixColors.textMuted),
                          onPressed: enabled ? editor.followShared : null,
                          child: Text(l.recFollowShared),
                        ),
                    ],
                  ),
                ),
              for (final signal in RecSignal.values) ...[
                const Divider(height: 1, color: PhoenixColors.borderSubtle),
                _ChoiceRow(
                  label: recSignalLabel(l, signal),
                  subtitle: recSignalDesc(l, signal),
                  value: signalLevel(weights, signal),
                  options: [for (var i = 0; i <= info.maxLevel; i++) i],
                  itemLabel: (v) => recLevelLabel(l, v),
                  enabled: enabled,
                  onChanged: (v) => editor.setLevel(signal, v),
                ),
              ],
              const Divider(height: 1, color: PhoenixColors.borderSubtle),
              _ChoiceRow(
                label: l.recFamiliarity,
                subtitle: l.recFamiliarityDesc,
                value: weights.familiarity,
                options: [for (var i = -info.maxShift; i <= info.maxShift; i++) i],
                itemLabel: (v) => recFamiliarityLabel(l, v),
                enabled: enabled,
                onChanged: editor.setFamiliarity,
              ),
              const Divider(height: 1, color: PhoenixColors.borderSubtle),
              _ChoiceRow(
                label: l.recRecency,
                subtitle: l.recRecencyDesc,
                value: weights.recency,
                options: [for (var i = -info.maxShift; i <= info.maxShift; i++) i],
                itemLabel: (v) => recRecencyLabel(l, v),
                enabled: enabled,
                onChanged: editor.setRecency,
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        Container(
          decoration: phoenixPanelDecoration(),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              _ChoiceRow(
                label: l.recIntoMovies,
                subtitle: l.recIntoMoviesDesc,
                value: draft.intoMovies,
                options: [for (var i = 0; i <= info.maxLevel; i++) i],
                itemLabel: (v) => recLevelLabel(l, v),
                enabled: enabled,
                onChanged: editor.setIntoMovies,
              ),
              const Divider(height: 1, color: PhoenixColors.borderSubtle),
              _ChoiceRow(
                label: l.recIntoShows,
                subtitle: l.recIntoShowsDesc,
                value: draft.intoShows,
                options: [for (var i = 0; i <= info.maxLevel; i++) i],
                itemLabel: (v) => recLevelLabel(l, v),
                enabled: enabled,
                onChanged: editor.setIntoShows,
              ),
              const Divider(height: 1, color: PhoenixColors.borderSubtle),
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
                child: SettingsActionRow(
                  text: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        l.recHistoryTitle,
                        style: const TextStyle(
                          color: PhoenixColors.textPrimary,
                          fontSize: PhoenixType.body,
                          fontWeight: FontWeight.w500,
                        ),
                      ),
                      const SizedBox(height: 2),
                      Text(l.recHistorySubtitle, style: _mutedStyle),
                      const SizedBox(height: 4),
                      Text(
                        l.recHistoryCounts(
                          historySummary.pinnedMovies,
                          historySummary.pinnedShows,
                          info.maxPinsPerKind,
                          historySummary.ignoredTotal,
                        ),
                        style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.caption),
                      ),
                    ],
                  ),
                  actions: [
                    OutlinedButton(
                      style: phoenixOutlinedButtonStyle(),
                      onPressed: () => unawaited(_openHistoryEditor(context, enabled)),
                      child: Text(l.recHistoryManage),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ],
    );

    final actionBar = Container(
      decoration: phoenixPanelDecoration(),
      padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
      child: SettingsActionRow(
        text: Text(
          info.writable ? recNoticeText(l, s.notice, maxPins: info.maxPinsPerKind) ?? '' : l.recNoticeNewer,
          style: _mutedStyle,
        ),
        actions: [
          OutlinedButton(
            style: phoenixOutlinedButtonStyle(),
            onPressed: enabled ? () => unawaited(_confirmRestore(context, draft, info.defaults, editor)) : null,
            child: Text(l.recRestoreDefaults),
          ),
          OutlinedButton(
            style: phoenixOutlinedButtonStyle(),
            onPressed: enabled && s.dirty ? editor.cancel : null,
            child: Text(l.cancel),
          ),
          FilledButton(
            style: phoenixAccentButtonStyle(),
            onPressed: enabled && s.dirty ? editor.apply : null,
            child: s.applying
                ? const SizedBox(
                    width: 14,
                    height: 14,
                    child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textPrimary),
                  )
                : Text(l.recApply),
          ),
        ],
      ),
    );

    return LayoutBuilder(
      builder: (context, constraints) {
        final sideBySide = constraints.maxWidth >= 860;
        if (sideBySide) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(flex: 3, child: controlsColumn),
                  const SizedBox(width: 16),
                  Expanded(flex: 2, child: _PreviewPanel(state: s, compactColumns: 2)),
                ],
              ),
              const SizedBox(height: 12),
              actionBar,
            ],
          );
        }
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            controlsColumn,
            const SizedBox(height: 12),
            _PreviewPanel(state: s),
            const SizedBox(height: 12),
            actionBar,
          ],
        );
      },
    );
  }
}

const _mutedStyle = TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small, height: 1.4);

class _ToggleButton extends StatelessWidget {
  const _ToggleButton({required this.label, required this.selected, required this.onPressed});

  final String label;
  final bool selected;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) => selected
      ? FilledButton(style: phoenixAccentButtonStyle(height: 32), onPressed: onPressed, child: Text(label))
      : OutlinedButton(style: phoenixOutlinedButtonStyle(height: 32), onPressed: onPressed, child: Text(label));
}

class _ChoiceRow extends StatelessWidget {
  const _ChoiceRow({
    required this.label,
    required this.subtitle,
    required this.value,
    required this.options,
    required this.itemLabel,
    required this.enabled,
    required this.onChanged,
  });

  final String label;
  final String subtitle;
  final int value;
  final List<int> options;
  final String Function(int) itemLabel;
  final bool enabled;
  final ValueChanged<int> onChanged;

  @override
  Widget build(BuildContext context) {
    final field = Container(
      height: PhoenixMetrics.controlHeight,
      padding: const EdgeInsets.only(left: 12, right: 8),
      decoration: BoxDecoration(
        color: PhoenixColors.glassFill,
        borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
        border: Border.all(color: PhoenixColors.glassRimStrong),
      ),
      child: Row(
        children: [
          Expanded(
            child: Text(
              itemLabel(value),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                color: enabled ? PhoenixColors.textPrimary : PhoenixColors.textMuted,
                fontSize: PhoenixType.small,
              ),
            ),
          ),
          const Icon(Icons.keyboard_arrow_down_rounded, size: 16, color: PhoenixColors.textMuted),
        ],
      ),
    );
    return Semantics(
      label: '$label: ${itemLabel(value)}',
      enabled: enabled,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
        child: SettingsControlRow(
          text: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                label,
                style: const TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: PhoenixType.body,
                  fontWeight: FontWeight.w500,
                ),
              ),
              const SizedBox(height: 2),
              Text(
                subtitle,
                style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
              ),
            ],
          ),
          control: enabled
              ? PhoenixMenuButton<int>(
                  selected: value,
                  matchAnchorWidth: true,
                  onSelected: onChanged,
                  items: [for (final o in options) PhoenixMenuItem(value: o, label: itemLabel(o))],
                  child: field,
                )
              : field,
        ),
      ),
    );
  }
}

/// Six picks re-ranked with the draft (Home's frozen candidates).
class _PreviewPanel extends ConsumerWidget {
  const _PreviewPanel({required this.state, this.compactColumns});

  final RecEditorState state;
  final int? compactColumns;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final editor = ref.read(recommendationEditorProvider.notifier);
    final hidden = ref.watch(recommendationFeedbackProvider);
    final preview = state.preview;
    final picks = [
      for (final p in preview?.picks ?? const <RecPreviewPick>[])
        if (!hidden.contains(previewPickId(p))) p,
    ];
    final coverageText = preview != null && preview.historyEligible > 0
        ? (preview.historyPending > 0
              ? l.recPreviewCoveragePending(
                  preview.historyProfiled,
                  preview.historyEligible,
                  preview.historyPending,
                )
              : l.recPreviewCoverage(preview.historyProfiled, preview.historyEligible))
        : null;
    return Container(
      decoration: phoenixPanelDecoration(),
      padding: const EdgeInsets.fromLTRB(18, 14, 18, 16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Text(
                l.recPreview,
                style: const TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: PhoenixType.bodyLarge,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(width: 10),
              if (state.previewBusy)
                const SizedBox(
                  width: 12,
                  height: 12,
                  child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textMuted),
                ),
              const Spacer(),
              _ToggleButton(
                label: l.recScopeMovies,
                selected: !state.previewShows,
                onPressed: () => editor.setPreviewShows(false),
              ),
              const SizedBox(width: 8),
              _ToggleButton(
                label: l.recScopeShows,
                selected: state.previewShows,
                onPressed: () => editor.setPreviewShows(true),
              ),
            ],
          ),
          const SizedBox(height: 6),
          Text(l.recPreviewHint, style: _mutedStyle),
          if (coverageText != null) ...[
            const SizedBox(height: 4),
            Text(coverageText, style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.caption)),
          ],
          const SizedBox(height: 12),
          if (picks.isEmpty && !state.previewBusy)
            Text(l.recPreviewEmpty, style: _mutedStyle)
          else
            LayoutBuilder(
              builder: (context, c) {
                const gap = 10.0;
                final columns = compactColumns ?? (c.maxWidth < 420 ? 3 : 6);
                final width = (c.maxWidth - gap * (columns - 1)) / columns;
                return Wrap(
                  spacing: gap,
                  runSpacing: gap,
                  children: [
                    for (var i = 0; i < picks.length && i < 6; i++)
                      SizedBox(
                        width: width,
                        child: _PreviewTile(
                          pick: picks[i],
                          rankDelta: state.rankDelta(previewPickId(picks[i]), i),
                        ),
                      ),
                  ],
                );
              },
            ),
        ],
      ),
    );
  }
}

class _PreviewTile extends StatelessWidget {
  const _PreviewTile({required this.pick, this.rankDelta});

  final RecPreviewPick pick;
  final int? rankDelta;

  Future<void> _showFullReason(BuildContext context, String title, String fullReason) async {
    final l = context.l10n;
    await showDialog<void>(
      context: context,
      builder: (ctx) => PhoenixGlassAlert(
        title: Text(
          title,
          style: const TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: PhoenixType.lead,
            fontWeight: FontWeight.w600,
          ),
        ),
        content: Text(
          fullReason,
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.45),
        ),
        actions: [
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(),
            style: phoenixAccentButtonStyle(),
            child: Text(l.close),
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final title = pick.movie?.title ?? pick.show_?.title ?? '';
    final poster = pick.movie?.poster ?? pick.show_?.poster;
    final reason = pickReasonShort(l, pick.reasonKind, pick.reasonValues, '');
    final fullReason = pickReasonLabel(l, pick.reasonKind, pick.reasonValues, title);
    final dpr = MediaQuery.devicePixelRatioOf(context);
    final deltaLabel = switch (rankDelta) {
      null => null,
      0 => l.recPreviewNew,
      > 0 => l.recPreviewMovedUp(rankDelta!),
      _ => l.recPreviewMovedDown(rankDelta!.abs()),
    };
    return Semantics(
      button: true,
      label: [title, ?deltaLabel, fullReason].join('. '),
      child: Tooltip(
        message: fullReason,
        child: InkWell(
          borderRadius: BorderRadius.circular(PhoenixRadius.md),
          onTap: fullReason.isEmpty ? null : () => unawaited(_showFullReason(context, title, fullReason)),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              AspectRatio(
                aspectRatio: 2 / 3,
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    ClipRRect(
                      borderRadius: BorderRadius.circular(PhoenixRadius.md),
                      child: ColoredBox(
                        color: PhoenixColors.glassFill,
                        child: poster == null
                            ? const SizedBox.expand()
                            : PhoenixNetworkImage(imageUrl: poster, memCacheWidth: (120 * dpr).round()),
                      ),
                    ),
                    if (deltaLabel != null)
                      Positioned(
                        top: 6,
                        left: 6,
                        child: Container(
                          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
                          decoration: BoxDecoration(
                            color: PhoenixColors.bg.withValues(alpha: 0.82),
                            borderRadius: BorderRadius.circular(PhoenixRadius.xs),
                            border: Border.all(color: PhoenixColors.glassRimStrong),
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
                style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
              ),
              if (reason.isNotEmpty)
                Text(
                  reason,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.caption),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Local-library History choices editor (search, kind & action filters, Pin/Ignore).
class _HistoryEditorContent extends ConsumerStatefulWidget {
  const _HistoryEditorContent({required this.enabled});

  final bool enabled;

  @override
  ConsumerState<_HistoryEditorContent> createState() => _HistoryEditorContentState();
}

class _HistoryEditorContentState extends ConsumerState<_HistoryEditorContent> {
  final _searchCtrl = TextEditingController();
  String _query = '';
  String _kind = 'all';
  String _action = 'all';
  int _pageSize = 30;

  @override
  void dispose() {
    _searchCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = ref.watch(recommendationEditorProvider);
    final editor = ref.read(recommendationEditorProvider.notifier);
    final info = s.info;
    final maxPins = info?.maxPinsPerKind ?? 8;
    final page = editor.history(
      query: _query,
      kind: _kind,
      action: _action,
      pageSize: _pageSize,
    );
    final allCount = editor.history(pageSize: 1).total;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(
              child: Text(
                l.recHistoryTitle,
                style: const TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: PhoenixType.heading,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
            IconButton(
              onPressed: () => Navigator.of(context).pop(),
              icon: const Icon(Icons.close_rounded, color: PhoenixColors.textSecondary),
              tooltip: l.close,
            ),
          ],
        ),
        Text(
          l.recHistoryCounts(page.pinnedMovies, page.pinnedShows, maxPins, page.ignoredTotal),
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small),
        ),
        const SizedBox(height: 4),
        Text(l.recHistoryHiddenNote, style: _mutedStyle),
        const SizedBox(height: 12),
        TextField(
          controller: _searchCtrl,
          onChanged: (v) => setState(() => _query = v),
          style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.body),
          decoration: InputDecoration(
            hintText: l.recHistorySearchHint,
            hintStyle: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
            prefixIcon: const Icon(Icons.search_rounded, size: 18, color: PhoenixColors.textMuted),
            isDense: true,
            filled: true,
            fillColor: PhoenixColors.glassFill,
            border: OutlineInputBorder(
              borderRadius: BorderRadius.circular(PhoenixRadius.md),
              borderSide: const BorderSide(color: PhoenixColors.glassRimStrong),
            ),
            enabledBorder: OutlineInputBorder(
              borderRadius: BorderRadius.circular(PhoenixRadius.md),
              borderSide: const BorderSide(color: PhoenixColors.glassRimStrong),
            ),
          ),
        ),
        const SizedBox(height: 10),
        Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            _ToggleButton(
              label: l.recHistoryFilterAll,
              selected: _kind == 'all',
              onPressed: () => setState(() => _kind = 'all'),
            ),
            _ToggleButton(
              label: l.recScopeMovies,
              selected: _kind == 'movie',
              onPressed: () => setState(() => _kind = 'movie'),
            ),
            _ToggleButton(
              label: l.recScopeShows,
              selected: _kind == 'show',
              onPressed: () => setState(() => _kind = 'show'),
            ),
            const SizedBox(width: 8),
            _ToggleButton(
              label: l.recHistoryFilterAll,
              selected: _action == 'all',
              onPressed: () => setState(() => _action = 'all'),
            ),
            _ToggleButton(
              label: l.recHistoryFilterPinned,
              selected: _action == 'pin',
              onPressed: () => setState(() => _action = 'pin'),
            ),
            _ToggleButton(
              label: l.recHistoryFilterIgnored,
              selected: _action == 'ignore',
              onPressed: () => setState(() => _action = 'ignore'),
            ),
          ],
        ),
        const SizedBox(height: 12),
        const Divider(height: 1, color: PhoenixColors.borderSubtle),
        Expanded(
          child: page.items.isEmpty
              ? Center(
                  child: Text(
                    allCount == 0 ? l.recHistoryEmpty : l.recHistoryNoMatches,
                    style: _mutedStyle,
                  ),
                )
              : ListView.separated(
                  padding: const EdgeInsets.symmetric(vertical: 8),
                  itemCount: page.items.length + (page.nextCursor != null ? 1 : 0),
                  separatorBuilder: (_, _) => const Divider(height: 1, color: PhoenixColors.borderSubtle),
                  itemBuilder: (context, i) {
                    if (i >= page.items.length) {
                      return Center(
                        child: TextButton(
                          onPressed: () => setState(() => _pageSize += 30),
                          child: Text(l.recHistoryLoadMore),
                        ),
                      );
                    }
                    final item = page.items[i];
                    final displayTitle = item.title.isNotEmpty ? item.title : item.imdbId;
                    final meta = [
                      if (item.knownKind) item.isShow ? l.recScopeShows : l.recScopeMovies,
                      recHistoryOriginLabel(l, item.origin),
                      if (item.hidden) l.recHistoryHiddenBadge,
                    ].join(' · ');
                    return Padding(
                      padding: const EdgeInsets.symmetric(vertical: 8),
                      child: Row(
                        children: [
                          Expanded(
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.start,
                              children: [
                                Text(
                                  displayTitle,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: const TextStyle(
                                    color: PhoenixColors.textPrimary,
                                    fontSize: PhoenixType.body,
                                    fontWeight: FontWeight.w500,
                                  ),
                                ),
                                const SizedBox(height: 2),
                                Text(meta, style: _mutedStyle),
                              ],
                            ),
                          ),
                          const SizedBox(width: 8),
                          Wrap(
                            spacing: 6,
                            children: [
                              _ToggleButton(
                                label: l.recHistoryActionNormal,
                                selected: item.action == 'normal',
                                onPressed: widget.enabled
                                    ? () => editor.setTitleAction(item.imdbId, 'normal')
                                    : () {},
                              ),
                              _ToggleButton(
                                label: l.recHistoryActionPin,
                                selected: item.action == 'pin',
                                onPressed: widget.enabled
                                    ? () => editor.setTitleAction(item.imdbId, 'pin')
                                    : () {},
                              ),
                              _ToggleButton(
                                label: l.recHistoryActionIgnore,
                                selected: item.action == 'ignore',
                                onPressed: widget.enabled
                                    ? () => editor.setTitleAction(item.imdbId, 'ignore')
                                    : () {},
                              ),
                            ],
                          ),
                        ],
                      ),
                    );
                  },
                ),
        ),
      ],
    );
  }
}
