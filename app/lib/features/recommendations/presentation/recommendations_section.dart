import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../app/close_own_route.dart';
import '../../../app/stray_clicks.dart';
import '../../../l10n/l10n.dart';
import '../../../src/rust/api/recommendations.dart';
import '../../../ui/desktop/desktop_settings_screen.dart' show SettingsActionRow, SettingsControlRow;
import '../../../ui/mobile/mobile_widgets.dart' show MobileListSheet, MobileSectionTitle, kMobilePagePadding;
import '../../../ui/theme/phoenix_beside_or_below.dart';
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_image.dart';
import '../../../ui/theme/phoenix_menu.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../browse/application/library_providers.dart' show libraryProgressProvider, recommendationFeedbackProvider;
import '../application/recommendation_editor.dart';

/// Shared label helpers reused by desktop, phone, and TV Recommendations UIs.
String recScopeLabel(AppLocalizations l, RecScope s) => switch (s) {
  RecScope.shared => l.recScopeShared,
  RecScope.movies => l.recScopeMovies,
  RecScope.shows => l.recScopeShows,
};

String? recScopeHint(AppLocalizations l, RecPreferences draft, RecScope scope) {
  if (scope != RecScope.shared) {
    return scopeOverridden(draft, scope) ? l.recScopeOwn : l.recScopeFollowsShared;
  }
  return switch ((draft.movies != null, draft.shows != null)) {
    (true, true) => l.recSharedNeither,
    (true, false) => l.recSharedSeriesOnly,
    (false, true) => l.recSharedMoviesOnly,
    (false, false) => null,
  };
}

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

/// What to say about "Forget seen picks" once it was used.
String? seenPicksNotice(AppLocalizations l, SeenPicks s) => switch (s) {
  SeenPicks.idle || SeenPicks.forgetting => null,
  SeenPicks.forgotten => l.recSeenPicksForgotten,
  SeenPicks.failed => l.recSeenPicksFailed,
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
          onPressed: () => closeOwnRoute(ctx, false),
          style: phoenixTextButtonStyle(),
          child: Text(l.recKeepEditing),
        ),
        FilledButton(
          onPressed: () => closeOwnRoute(ctx, true),
          style: phoenixAccentButtonStyle(),
          child: Text(l.recDiscardAction),
        ),
      ],
    ),
  );
  return discard ?? false;
}

/// Confirmation message for Restore defaults, keeping Hide anime separate from
/// recommendation weight overrides.
String recRestoreConfirmMessage(AppLocalizations l, RestoreDefaultsSummary summary) {
  final hasWeightsOrHistory = summary.weightOverrides > 0 || summary.pins > 0 || summary.ignores > 0;
  if (summary.hideAnimeChanged && !hasWeightsOrHistory) {
    return l.recRestoreConfirmHideAnimeOnly;
  }
  if (summary.hideAnimeChanged) {
    return l.recRestoreConfirmBodyWithHideAnime(summary.weightOverrides, summary.pins, summary.ignores);
  }
  return l.recRestoreConfirmBody(summary.weightOverrides, summary.pins, summary.ignores);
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
    if (summary.weightOverrides == 0 && summary.pins == 0 && summary.ignores == 0 && !summary.hideAnimeChanged) {
      editor.restoreDefaults();
      return;
    }
    if (!(ModalRoute.isCurrentOf(context) ?? true)) return;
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
          recRestoreConfirmMessage(l, summary),
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.45),
        ),
        actions: [
          TextButton(
            onPressed: () => closeOwnRoute(ctx, false),
            style: phoenixTextButtonStyle(),
            child: Text(l.cancel),
          ),
          FilledButton(
            onPressed: () => closeOwnRoute(ctx, true),
            style: phoenixAccentButtonStyle(),
            child: Text(l.recRestoreDefaults),
          ),
        ],
      ),
    );
    if (ok == true) editor.restoreDefaults();
  }

  Future<void> _openHistoryEditor(BuildContext context, bool enabled) async {
    if (!(ModalRoute.isCurrentOf(context) ?? true)) return;
    final narrow = MediaQuery.sizeOf(context).width < 680;
    if (narrow) {
      await showModalBottomSheet<void>(
        context: context,
        isScrollControlled: true,
        useSafeArea: true,
        backgroundColor: Colors.transparent,
        elevation: 0,
        builder: (_) => MobileListSheet(
          builder: (_, controller) => _HistoryEditorContent(enabled: enabled, sheetController: controller),
        ),
      );
      return;
    }
    await showDialog<void>(
      context: context,
      builder: (_) => PhoenixGlassDialog(
        icon: Icons.history_rounded,
        title: context.l10n.recHistoryTitle,
        closeTooltip: context.l10n.close,
        maxWidth: 660,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(22, 0, 22, 12),
          child: _HistoryEditorContent(enabled: enabled),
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
    final summary = s.historySummary;
    final pinnedMovies = summary?.pinnedMovies ?? 0;
    final pinnedShows = summary?.pinnedShows ?? 0;
    final ignoredTotal = summary?.ignoredTotal ?? draft.ignored.length;

    final controlsColumn = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          decoration: phoenixPanelDecoration(),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 12),
            child: PhoenixBesideOrBelow(
              lines: null,
              gap: 12,
              belowAtEnd: true,
              name: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    l.recHideAnime,
                    style: const TextStyle(
                      color: PhoenixColors.textPrimary,
                      fontSize: PhoenixType.body,
                      fontWeight: FontWeight.w500,
                    ),
                  ),
                  const SizedBox(height: 2),
                  Text(l.recHideAnimeDesc, style: _mutedStyle),
                ],
              ),
              actions: Semantics(
                label: l.recHideAnime,
                toggled: draft.hideAnime,
                child: Switch(
                  key: const ValueKey('rec-hide-anime-switch'),
                  value: draft.hideAnime,
                  onChanged: enabled ? editor.setHideAnime : null,
                ),
              ),
            ),
          ),
        ),
        const SizedBox(height: 12),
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
              if (recScopeHint(l, draft, s.scope) case final hint?)
                Padding(
                  padding: const EdgeInsets.fromLTRB(18, 0, 18, 10),
                  child: Row(
                    children: [
                      Expanded(child: Text(hint, style: _mutedStyle)),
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
                  label: l.recHistoryTitle,
                  text: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(l.recHistoryTitle, style: SettingsActionRow.labelStyle),
                      const SizedBox(height: 2),
                      Text(l.recHistorySubtitle, style: _mutedStyle),
                      const SizedBox(height: 4),
                      Text(
                        l.recHistoryCounts(
                          pinnedMovies,
                          pinnedShows,
                          info.maxPinsPerKind,
                          ignoredTotal,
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
              const Divider(height: 1, color: PhoenixColors.borderSubtle),
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
                child: SettingsActionRow(
                  label: l.recSeenPicks,
                  text: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(l.recSeenPicks, style: SettingsActionRow.labelStyle),
                      const SizedBox(height: 2),
                      Text(l.recSeenPicksDesc, style: _mutedStyle),
                      if (seenPicksNotice(l, s.seenPicks) case final notice?) ...[
                        const SizedBox(height: 4),
                        Text(
                          notice,
                          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.caption),
                        ),
                      ],
                    ],
                  ),
                  actions: [
                    OutlinedButton(
                      style: phoenixOutlinedButtonStyle(),
                      onPressed: s.seenPicks == SeenPicks.forgetting ? null : () => unawaited(editor.forgetSeenPicks()),
                      child: Text(l.recSeenPicksForget),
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
      constraints: const BoxConstraints(minHeight: PhoenixMetrics.controlHeight),
      padding: const EdgeInsets.fromLTRB(12, 4, 8, 4),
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
/// Changes across the full Home row, even when the first six covers stay put.
class RecPreviewChanges extends StatelessWidget {
  const RecPreviewChanges({super.key, required this.state, required this.picks});

  final RecEditorState state;
  final List<RecPreviewPick> picks;

  @override
  Widget build(BuildContext context) {
    final changes = state.previewChanges(picks);
    if (changes == null) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Text(
        context.l10n.recPreviewChanges(picks.length, changes.added, changes.moved),
        style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
      ),
    );
  }
}

/// Release year on the poster, below the rank change and clear of long titles.
class RecPreviewYear extends StatelessWidget {
  const RecPreviewYear({super.key, required this.pick});

  final RecPreviewPick pick;

  @override
  Widget build(BuildContext context) {
    final year = pick.movie?.year ?? pick.show_?.year;
    if (year == null || year <= 0) return const SizedBox.shrink();
    return Positioned(
      bottom: 4,
      left: 4,
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 2),
        decoration: BoxDecoration(
          color: PhoenixColors.bg.withValues(alpha: 0.85),
          borderRadius: BorderRadius.circular(PhoenixRadius.xs),
        ),
        child: Text(
          '$year',
          style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.micro),
        ),
      ),
    );
  }
}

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
    // The preview is only worked out again every so often; count along meanwhile.
    final live = ref.watch(libraryProgressProvider);
    final known = preview == null
        ? 0
        : live != null && live.total == preview.historyEligible
        ? math.max(live.known, preview.historyProfiled)
        : preview.historyProfiled;
    final coverageText = preview != null && preview.historyEligible > 0
        ? (preview.historyPending > 0
              ? l.recPreviewCoveragePending(
                  known,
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
          // The buttons go below the title where both don't fit (small phones).
          Wrap(
            alignment: WrapAlignment.spaceBetween,
            crossAxisAlignment: WrapCrossAlignment.center,
            runSpacing: 6,
            children: [
              Row(
                mainAxisSize: MainAxisSize.min,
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
                ],
              ),
              Wrap(
                spacing: 4,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  IconButton(
                    onPressed: state.previewBusy ? null : () => unawaited(editor.refreshPreview()),
                    icon: const Icon(Icons.refresh_rounded, size: 18, color: PhoenixColors.textSecondary),
                    tooltip: l.recPreviewRefresh,
                    visualDensity: VisualDensity.compact,
                  ),
                  Wrap(
                    spacing: 8,
                    runSpacing: 6,
                    children: [
                      _ToggleButton(
                        label: l.recScopeMovies,
                        selected: !state.previewShows,
                        onPressed: () => editor.setPreviewShows(false),
                      ),
                      _ToggleButton(
                        label: l.recScopeShows,
                        selected: state.previewShows,
                        onPressed: () => editor.setPreviewShows(true),
                      ),
                    ],
                  ),
                ],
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
          RecPreviewChanges(state: state, picks: picks),
          if (picks.isEmpty && !state.previewBusy)
            Wrap(
              spacing: 10,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: [
                Text(
                  state.previewCold ? l.recPreviewCold : l.recPreviewEmpty,
                  style: _mutedStyle,
                ),
                if (state.previewCold)
                  TextButton(
                    style: phoenixTextButtonStyle(foregroundColor: PhoenixColors.textPrimary),
                    onPressed: () => unawaited(editor.refreshPreview()),
                    child: Text(l.recPreviewRefresh),
                  ),
              ],
            )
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
            onPressed: () => closeOwnRoute(ctx),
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
                            : PhoenixCachedPoster(imageUrl: poster),
                      ),
                    ),
                    RecPreviewYear(pick: pick),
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

/// Titles the history list starts with, and adds per Show more.
const _historyStep = 30;

/// Local-library History choices editor (search, kind & action filters, Pin/Ignore).
class _HistoryEditorContent extends ConsumerStatefulWidget {
  const _HistoryEditorContent({required this.enabled, this.sheetController});

  final bool enabled;

  /// The list's scroll controller in the phone sheet. Null in the desktop
  /// dialog, which brings its own title, close button and margins.
  final ScrollController? sheetController;

  @override
  ConsumerState<_HistoryEditorContent> createState() => _HistoryEditorContentState();
}

class _HistoryEditorContentState extends ConsumerState<_HistoryEditorContent> {
  final _searchCtrl = TextEditingController();
  String _query = '';
  String _kind = 'all';
  String _action = 'all';
  int _shown = _historyStep;
  Timer? _searchDebounce;
  int _loadSeq = 0;
  RecHistoryPage? _page;
  bool _loading = true;
  String? _loadedKey;

  @override
  void initState() {
    super.initState();
    Future.microtask(_loadPage);
  }

  @override
  void dispose() {
    _searchDebounce?.cancel();
    _searchCtrl.dispose();
    super.dispose();
  }

  Future<void> _loadPage() async {
    final seq = ++_loadSeq;
    if (mounted) setState(() => _loading = true);
    try {
      final editor = ref.read(recommendationEditorProvider.notifier);
      final page = await editor.historyUpTo(_shown, query: _query, kind: _kind, action: _action);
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

  void _scheduleSearch(String value) {
    _query = value;
    _searchDebounce?.cancel();
    _searchDebounce = Timer(const Duration(milliseconds: 180), () {
      if (mounted) unawaited(_loadPage());
    });
  }

  void _updateFilter({String? kind, String? action, int? shown}) {
    setState(() {
      if (kind != null) _kind = kind;
      if (action != null) _action = action;
      if (shown != null) _shown = shown;
    });
    unawaited(_loadPage());
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = ref.watch(recommendationEditorProvider);
    final editor = ref.read(recommendationEditorProvider.notifier);
    final info = s.info;
    final draft = s.draft;
    final maxPins = info?.maxPinsPerKind ?? 8;
    final draftKey = '${draft?.pinned.join(",") ?? ""}|${draft?.ignored.join(",") ?? ""}';
    if (_loadedKey != null && _loadedKey != draftKey) {
      _loadedKey = draftKey;
      Future.microtask(_loadPage);
    }
    _loadedKey ??= draftKey;
    final page = _page;
    final allCount = page?.libraryTotal ?? 0;
    final phone = widget.sheetController != null;
    final controls = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          l.recHistoryCounts(
            page?.pinnedMovies ?? s.historySummary?.pinnedMovies ?? 0,
            page?.pinnedShows ?? s.historySummary?.pinnedShows ?? 0,
            maxPins,
            page?.ignoredTotal ?? s.historySummary?.ignoredTotal ?? draft?.ignored.length ?? 0,
          ),
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small),
        ),
        const SizedBox(height: 4),
        Text(l.recHistoryHiddenNote, style: _mutedStyle),
        const SizedBox(height: 12),
        TextField(
          controller: _searchCtrl,
          autocorrect: false,
          onChanged: _scheduleSearch,
          style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.body),
          decoration: InputDecoration(
            hintText: l.recHistorySearchHint,
            hintMaxLines: 3,
            maintainHintSize: false,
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
        // Two filters that switch on and off; with none on, everything shows.
        // Pinned and Ignored sit above the rows' Pin and Ignore buttons.
        Wrap(
          alignment: WrapAlignment.spaceBetween,
          spacing: 16,
          runSpacing: 8,
          children: [
            Wrap(
              spacing: 6,
              children: [
                for (final (kind, label) in [('movie', l.recScopeMovies), ('show', l.recScopeShows)])
                  _ToggleButton(
                    label: label,
                    selected: _kind == kind,
                    onPressed: () => _updateFilter(kind: _kind == kind ? 'all' : kind),
                  ),
              ],
            ),
            Wrap(
              spacing: 6,
              children: [
                for (final (action, label) in [
                  ('pin', l.recHistoryFilterPinned),
                  ('ignore', l.recHistoryFilterIgnored),
                ])
                  _ToggleButton(
                    label: label,
                    selected: _action == action,
                    onPressed: () => _updateFilter(action: _action == action ? 'all' : action),
                  ),
              ],
            ),
          ],
        ),
      ],
    );
    final list = page == null && _loading
        ? const Center(child: SizedBox(width: 24, height: 24, child: CircularProgressIndicator(strokeWidth: 2)))
        : (page == null || page.items.isEmpty)
        ? Center(
            child: Text(
              allCount == 0 ? l.recHistoryEmpty : l.recHistoryNoMatches,
              style: _mutedStyle,
            ),
          )
        : ListView.separated(
            controller: widget.sheetController,
            keyboardDismissBehavior: phone
                ? ScrollViewKeyboardDismissBehavior.onDrag
                : ScrollViewKeyboardDismissBehavior.manual,
            padding: phone
                ? EdgeInsets.fromLTRB(
                    kMobilePagePadding,
                    8,
                    kMobilePagePadding,
                    8 + MediaQuery.paddingOf(context).bottom,
                  )
                : const EdgeInsets.symmetric(vertical: 8),
            itemCount: page.items.length + (page.nextCursor != null ? 1 : 0),
            separatorBuilder: (_, _) => const Divider(height: 1, color: PhoenixColors.borderSubtle),
            itemBuilder: (context, i) => i < page.items.length
                ? ClickTarget(
                    (page.items[i].isShow, page.items[i].imdbId),
                    child: _historyRow(l, page.items[i], editor, phone: phone),
                  )
                : Center(
                    child: TextButton(
                      onPressed: () => _updateFilter(shown: _shown + _historyStep),
                      child: Text(l.recHistoryLoadMore),
                    ),
                  ),
          );
    const divider = Divider(height: 1, color: PhoenixColors.borderSubtle);
    if (!phone) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [controls, const SizedBox(height: 12), divider, Expanded(child: list)],
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          // The close button's own padding lines its icon up with the margin.
          padding: const EdgeInsets.only(left: kMobilePagePadding, right: 8),
          child: Row(
            children: [
              Expanded(child: MobileSectionTitle(l.recHistoryTitle)),
              IconButton(
                onPressed: () => closeOwnRoute(context),
                icon: const Icon(Icons.close_rounded, color: PhoenixColors.textSecondary),
                tooltip: l.close,
              ),
            ],
          ),
        ),
        Padding(padding: const EdgeInsets.symmetric(horizontal: kMobilePagePadding), child: controls),
        const SizedBox(height: 12),
        divider,
        Expanded(
          child: Padding(
            // The part of the list the keyboard leaves free.
            padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom),
            child: list,
          ),
        ),
      ],
    );
  }

  Widget _historyRow(
    AppLocalizations l,
    RecHistoryItem item,
    RecommendationEditor editor, {
    required bool phone,
  }) {
    final meta = [
      if (item.knownKind) item.isShow ? l.recScopeShows : l.recScopeMovies,
      recHistoryOriginLabel(l, item.origin),
      if (item.hidden) l.recHistoryHiddenBadge,
    ].join(' · ');
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 8),
      child: PhoenixBesideOrBelow(
        lines: null,
        gap: phone ? 12 : 8,
        name: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              item.title.isNotEmpty ? item.title : item.imdbId,
              maxLines: phone ? 2 : 1,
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
        actions: Wrap(
          spacing: 6,
          runSpacing: 6,
          children: [
            // A phone has no room for a third button beside the title: there,
            // Pin and Ignore switch off again instead.
            for (final (action, label) in [
              if (!phone) ('normal', l.recHistoryActionNormal),
              ('pin', l.recHistoryActionPin),
              ('ignore', l.recHistoryActionIgnore),
            ])
              _ToggleButton(
                label: label,
                selected: item.action == action,
                onPressed: widget.enabled
                    ? () => editor.setTitleAction(
                        item.imdbId,
                        phone && item.action == action ? 'normal' : action,
                      )
                    : () {},
              ),
          ],
        ),
      ),
    );
  }
}
