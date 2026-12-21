import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/recommendations.dart';
import '../../../ui/desktop/desktop_settings_screen.dart' show SettingsActionRow, SettingsControlRow;
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_image.dart';
import '../../../ui/theme/phoenix_menu.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../application/recommendation_editor.dart';

/// Settings → Recommendations: how much each signal counts for the personal
/// Home picks, with a live preview. Changes stay a draft until Apply.
class RecommendationsSettingsSection extends ConsumerWidget {
  const RecommendationsSettingsSection({super.key});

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
    return Column(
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
                        label: _scopeLabel(l, scope),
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
                  label: _signalLabel(l, signal),
                  subtitle: _signalDesc(l, signal),
                  value: signalLevel(weights, signal),
                  options: [for (var i = 0; i <= info.maxLevel; i++) i],
                  itemLabel: (v) => _levelLabel(l, v),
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
                itemLabel: (v) => _familiarityLabel(l, v),
                enabled: enabled,
                onChanged: editor.setFamiliarity,
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        _PreviewPanel(state: s),
        const SizedBox(height: 12),
        Container(
          decoration: phoenixPanelDecoration(),
          padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
          child: SettingsActionRow(
            text: Text(info.writable ? _noticeText(l, s.notice) ?? '' : l.recNoticeNewer, style: _mutedStyle),
            actions: [
              OutlinedButton(
                style: phoenixOutlinedButtonStyle(),
                onPressed: enabled ? editor.restoreDefaults : null,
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
        ),
      ],
    );
  }
}

const _mutedStyle = TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small, height: 1.4);

String _scopeLabel(AppLocalizations l, RecScope s) => switch (s) {
  RecScope.shared => l.recScopeShared,
  RecScope.movies => l.recScopeMovies,
  RecScope.shows => l.recScopeShows,
};

String _signalLabel(AppLocalizations l, RecSignal s) => switch (s) {
  RecSignal.themes => l.recSignalThemes,
  RecSignal.genres => l.recSignalGenres,
  RecSignal.makers => l.recSignalMakers,
  RecSignal.cast => l.recSignalCast,
  RecSignal.era => l.recSignalEra,
  RecSignal.rating => l.recSignalRating,
};

String _signalDesc(AppLocalizations l, RecSignal s) => switch (s) {
  RecSignal.themes => l.recSignalThemesDesc,
  RecSignal.genres => l.recSignalGenresDesc,
  RecSignal.makers => l.recSignalMakersDesc,
  RecSignal.cast => l.recSignalCastDesc,
  RecSignal.era => l.recSignalEraDesc,
  RecSignal.rating => l.recSignalRatingDesc,
};

String _levelLabel(AppLocalizations l, int level) => switch (level) {
  0 => l.recLevelOff,
  1 => l.recLevelLess,
  2 => l.recLevelStandard,
  3 => l.recLevelMore,
  _ => l.recLevelMost,
};

String _familiarityLabel(AppLocalizations l, int shift) => switch (shift) {
  <= -2 => l.recFamiliarityLesser2,
  -1 => l.recFamiliarityLesser1,
  0 => l.recLevelStandard,
  1 => l.recFamiliarityPopular1,
  _ => l.recFamiliarityPopular2,
};

/// The line for an editor notice (`null`: nothing to say).
String? _noticeText(AppLocalizations l, String? notice) => switch (notice) {
  null => null,
  'saved' => l.recNoticeSaved,
  'restored' => l.recNoticeRestored,
  'conflict' => l.recNoticeConflict,
  'newer' => l.recNoticeNewer,
  'error' => l.recNoticeError,
  'no_content_signal_movies' || 'no_content_signal_shows' => l.recNoticeNoContent,
  _ => l.recNoticeInvalid,
};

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
    return Padding(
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
    );
  }
}

/// Six picks re-ranked with the draft (Home's frozen candidates).
class _PreviewPanel extends ConsumerWidget {
  const _PreviewPanel({required this.state});

  final RecEditorState state;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final editor = ref.read(recommendationEditorProvider.notifier);
    final picks = state.preview?.picks ?? const <RecPreviewPick>[];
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
          const SizedBox(height: 12),
          if (picks.isEmpty && !state.previewBusy)
            Text(l.recPreviewEmpty, style: _mutedStyle)
          else
            LayoutBuilder(
              builder: (context, c) {
                const gap = 10.0;
                final columns = c.maxWidth < 420 ? 3 : 6;
                final width = (c.maxWidth - gap * (columns - 1)) / columns;
                return Wrap(
                  spacing: gap,
                  runSpacing: gap,
                  children: [
                    for (final p in picks.take(6))
                      SizedBox(
                        width: width,
                        child: _PreviewTile(pick: p),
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
  const _PreviewTile({required this.pick});

  final RecPreviewPick pick;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final title = pick.movie?.title ?? pick.show_?.title ?? '';
    final poster = pick.movie?.poster ?? pick.show_?.poster;
    final reason = pickReasonShort(l, pick.reasonKind, pick.reasonValues, '');
    final dpr = MediaQuery.devicePixelRatioOf(context);
    return Tooltip(
      message: pickReasonLabel(l, pick.reasonKind, pick.reasonValues, title),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          AspectRatio(
            aspectRatio: 2 / 3,
            child: ClipRRect(
              borderRadius: BorderRadius.circular(PhoenixRadius.md),
              child: ColoredBox(
                color: PhoenixColors.glassFill,
                child: poster == null
                    ? const SizedBox.expand()
                    : PhoenixNetworkImage(imageUrl: poster, memCacheWidth: (120 * dpr).round()),
              ),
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
    );
  }
}
