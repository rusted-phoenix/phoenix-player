import 'package:material_ui/material_ui.dart';

import '../../app/shortcut_keys.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';
import '../../l10n/l10n.dart';

/// Shows a Cinema Noir keyboard & mouse shortcuts cheatsheet modal.
///
/// Key lists use `'+'` between a modifier and its key and `'/'` between
/// alternatives; both render as plain separators, everything else as a keycap.
/// Modifiers follow the platform (⌘ / ⇧ on macOS, `shortcut_keys.dart`).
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
        (shortcutCaps(shortcutModifierLabel(l), ['S', '/', 'F']), l.shortcutSearch),
        (shortcutCaps(shortcutModifierLabel(l), [',']), l.shortcutSettings),
        (['?'], l.shortcutToggleHelp),
      ];

  static List<(List<String>, String)> _playback(AppLocalizations l) => [
        ([l.keySpace], l.shortcutPlayPause),
        (['←', '/', '→'], l.shortcutSeek10s),
        (shortcutCaps(shiftKeyLabel(l), ['←', '/', '→']), l.shortcutSeek1m),
        (shortcutCaps(shortcutModifierLabel(l), ['←', '/', '→']), l.shortcutSeek10m),
        (['↑', '/', '↓'], l.shortcutVolume),
        (['M'], l.shortcutMute),
        (['F'], l.shortcutFullscreen),
        (['C'], l.shortcutCrop),
        (['J', '/', 'K', '/', 'L'], l.shortcutSpeed),
        (['I'], l.shortcutPlaybackStats),
      ];

  static List<(List<String>, String)> _subtitles(AppLocalizations l) => [
        (['V'], l.shortcutSubtitlesToggle),
        (['G', '/', 'H'], l.shortcutSubtitleSync),
        ([l.keyDragDrop], l.shortcutDragDrop),
      ];

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return PhoenixGlassDialog(
      icon: Icons.keyboard_alt_outlined,
      title: l.shortcutsTitle,
      closeTooltip: l.closeEsc,
      maxWidth: 620,
      maxHeight: 680,
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(22, 8, 22, 22),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            _ShortcutGroup(title: l.shortcutsNavigation, rows: _navigation(l)),
            const SizedBox(height: 20),
            _ShortcutGroup(title: l.shortcutsVideoPlayer, rows: _playback(l)),
            const SizedBox(height: 20),
            _ShortcutGroup(title: l.shortcutsSubtitlesTorrents, rows: _subtitles(l)),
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
        PhoenixEyebrow(title),
        const SizedBox(height: 10),
        Container(
          decoration: phoenixInsetDecoration(),
          child: Column(
            children: [
              for (var i = 0; i < rows.length; i++) ...[
                if (i > 0) const Divider(height: 1, color: Color(0x0DFFFFFF)),
                Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 10),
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
                              PhoenixKeyCap(label: k),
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

/// A key as it looks on a keyboard.
class PhoenixKeyCap extends StatelessWidget {
  const PhoenixKeyCap({super.key, required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    return Container(
      constraints: const BoxConstraints(minWidth: 26),
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
      alignment: Alignment.center,
      decoration: BoxDecoration(
        color: const Color(0x14FFFFFF),
        borderRadius: BorderRadius.circular(PhoenixRadius.sm),
        border: Border.all(color: const Color(0x24FFFFFF)),
        // A hard dark edge under the cap, like a real key.
        boxShadow: const [BoxShadow(color: Color(0x66000000), offset: Offset(0, 1.5))],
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
