import 'package:material_ui/material_ui.dart';

import '../theme/phoenix_theme.dart';
import '../../l10n/l10n.dart';

/// Shows a Cinema Noir keyboard & mouse shortcuts cheatsheet modal.
///
/// Key lists use `'+'` between a modifier and its key and `'/'` between
/// alternatives; both render as plain separators, everything else as a keycap.
Future<void> showKeyboardShortcutsDialog(BuildContext context) {
  return showDialog<void>(
    context: context,
    builder: (ctx) => const _KeyboardShortcutsDialog(),
  );
}

class _KeyboardShortcutsDialog extends StatelessWidget {
  const _KeyboardShortcutsDialog();

  static List<(List<String>, String)> _navigation(AppLocalizations l) => [
        (['Esc'], l.shortcutBack),
        ([l.keyMouseBack], l.shortcutMouseBack),
        ([l.keyCtrl, '+', 'F'], l.shortcutSearch),
        ([l.keyCtrl, '+', ','], l.shortcutSettings),
        (['?'], l.shortcutToggleHelp),
      ];

  static List<(List<String>, String)> _playback(AppLocalizations l) => [
        ([l.keySpace], l.shortcutPlayPause),
        (['←', '/', '→'], l.shortcutSeek10s),
        ([l.keyShift, '+', '←', '/', '→'], l.shortcutSeek1m),
        ([l.keyCtrl, '+', '←', '/', '→'], l.shortcutSeek10m),
        (['↑', '/', '↓'], l.shortcutVolume),
        (['M'], l.shortcutMute),
        (['F'], l.shortcutFullscreen),
        (['C'], l.shortcutCrop),
        (['J', '/', 'K', '/', 'L'], l.shortcutSpeed),
      ];

  static List<(List<String>, String)> _subtitles(AppLocalizations l) => [
        (['V'], l.shortcutSubtitlesToggle),
        (['G', '/', 'H'], l.shortcutSubtitleSync),
        ([l.keyDragDrop], l.shortcutDragDrop),
      ];

  @override
  Widget build(BuildContext context) {
    return Dialog(
      backgroundColor: PhoenixColors.bgElevated,
      surfaceTintColor: Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(PhoenixRadius.xl),
        side: const BorderSide(color: PhoenixColors.borderMedium),
      ),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 620, maxHeight: 680),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(22, 18, 14, 14),
              child: Row(
                children: [
                  const Icon(
                    Icons.keyboard_alt_outlined,
                    size: 18,
                    color: PhoenixColors.accent,
                  ),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Text(
                      context.l10n.shortcutsTitle,
                      style: TextStyle(
                        color: PhoenixColors.textPrimary,
                        fontSize: PhoenixType.lead,
                        fontWeight: FontWeight.w600,
                        letterSpacing: -0.2,
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: context.l10n.closeEsc,
                    icon: const Icon(
                      Icons.close_rounded,
                      size: 18,
                      color: PhoenixColors.textSecondary,
                    ),
                    onPressed: () => Navigator.of(context).pop(),
                  ),
                ],
              ),
            ),
            const Divider(height: 1, color: PhoenixColors.borderSubtle),
            Flexible(
              child: SingleChildScrollView(
                padding: const EdgeInsets.fromLTRB(22, 18, 22, 22),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    _ShortcutGroup(
                      title: context.l10n.shortcutsNavigation.toUpperCase(),
                      rows: _navigation(context.l10n),
                    ),
                    const SizedBox(height: 20),
                    _ShortcutGroup(
                      title: context.l10n.shortcutsVideoPlayer.toUpperCase(),
                      rows: _playback(context.l10n),
                    ),
                    const SizedBox(height: 20),
                    _ShortcutGroup(
                      title: context.l10n.shortcutsSubtitlesTorrents.toUpperCase(),
                      rows: _subtitles(context.l10n),
                    ),
                  ],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _ShortcutGroup extends StatelessWidget {
  const _ShortcutGroup({required this.title, required this.rows});

  final String title;
  final List<(List<String>, String)> rows;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          title,
          style: const TextStyle(
            color: PhoenixColors.accent,
            fontSize: PhoenixType.micro,
            fontWeight: FontWeight.w600,
            letterSpacing: 1.3,
          ),
        ),
        const SizedBox(height: 8),
        Container(
          decoration: BoxDecoration(
            color: PhoenixColors.bgElevated,
            borderRadius: BorderRadius.circular(PhoenixRadius.lg),
            border: Border.all(color: PhoenixColors.borderSubtle),
          ),
          child: Column(
            children: [
              for (var i = 0; i < rows.length; i++) ...[
                if (i > 0) const Divider(height: 1, color: PhoenixColors.borderSubtle),
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 9),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(
                          rows[i].$2,
                          style: const TextStyle(
                            color: PhoenixColors.textPrimary,
                            fontSize: PhoenixType.small,
                          ),
                        ),
                      ),
                      const SizedBox(width: 14),
                      Wrap(
                        spacing: 5,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: [
                          for (final k in rows[i].$1)
                            if (k == '+' || k == '/')
                              Text(
                                k,
                                style: const TextStyle(
                                  color: PhoenixColors.textMuted,
                                  fontSize: PhoenixType.caption,
                                ),
                              )
                            else
                              _KeyCap(label: k),
                        ],
                      ),
                    ],
                  ),
                ),
              ],
            ],
          ),
        ),
      ],
    );
  }
}

class _KeyCap extends StatelessWidget {
  const _KeyCap({required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 3),
      decoration: BoxDecoration(
        color: PhoenixColors.surfaceControlHover,
        borderRadius: BorderRadius.circular(PhoenixRadius.sm),
        border: Border.all(color: PhoenixColors.borderMedium),
      ),
      child: Text(
        label,
        style: const TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: PhoenixType.caption,
          fontWeight: FontWeight.w600,
          fontFeatures: [FontFeature.tabularFigures()],
        ),
      ),
    );
  }
}
