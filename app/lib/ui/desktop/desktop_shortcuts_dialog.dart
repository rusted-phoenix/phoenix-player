import 'package:material_ui/material_ui.dart';

import '../theme/phoenix_theme.dart';

/// Shows a Cinema Noir keyboard & mouse shortcuts cheatsheet modal.
Future<void> showKeyboardShortcutsDialog(BuildContext context) {
  return showDialog<void>(
    context: context,
    barrierColor: const Color(0xBA000000),
    builder: (ctx) => const _KeyboardShortcutsDialog(),
  );
}

class _KeyboardShortcutsDialog extends StatelessWidget {
  const _KeyboardShortcutsDialog();

  static const _navigation = <(List<String>, String)>[
    (['Esc'], 'Go back or close panel / dialog'),
    (['Mouse Back'], 'Navigate back to previous screen'),
    (['Ctrl', 'F'], 'Search Movies or Series'),
    (['Ctrl', ','], 'Open Settings'),
    (['?'], 'Toggle this shortcuts reference'),
  ];

  static const _playback = <(List<String>, String)>[
    (['Space'], 'Play / Pause'),
    (['←', '→'], 'Seek backward / forward 10 seconds'),
    (['Shift', '←/→'], 'Seek backward / forward 1 minute'),
    (['Ctrl', '←/→'], 'Seek backward / forward 10 minutes'),
    (['↑', '↓'], 'Volume up / down (or scroll wheel)'),
    (['M'], 'Mute / Unmute'),
    (['F'], 'Toggle fullscreen (or double-click video)'),
    (['C'], 'Toggle video crop-to-fill / fit'),
    (['J', 'K', 'L'], 'Playback speed slower / 1× / faster'),
  ];

  static const _subtitles = <(List<String>, String)>[
    (['V'], 'Quick-toggle subtitles on / off'),
    (['G', 'H'], 'Subtitle timing sync −0.5s / +0.5s'),
    (['Drag & Drop'], 'Drop .srt / .vtt / .ass onto player, or .torrent anywhere'),
  ];

  @override
  Widget build(BuildContext context) {
    return Dialog(
      backgroundColor: const Color(0xFF101117),
      surfaceTintColor: Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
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
                  const Expanded(
                    child: Text(
                      'Keyboard & Mouse Shortcuts',
                      style: TextStyle(
                        color: PhoenixColors.textPrimary,
                        fontSize: 16,
                        fontWeight: FontWeight.w600,
                        letterSpacing: -0.2,
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: 'Close (Esc)',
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
                    const _ShortcutGroup(title: 'NAVIGATION', rows: _navigation),
                    const SizedBox(height: 20),
                    const _ShortcutGroup(title: 'VIDEO PLAYER', rows: _playback),
                    const SizedBox(height: 20),
                    const _ShortcutGroup(title: 'SUBTITLES & TORRENTS', rows: _subtitles),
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
            fontSize: 10.5,
            fontWeight: FontWeight.w600,
            letterSpacing: 1.3,
          ),
        ),
        const SizedBox(height: 8),
        Container(
          decoration: BoxDecoration(
            color: PhoenixColors.bgElevated,
            borderRadius: BorderRadius.circular(10),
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
                            fontSize: 12.5,
                          ),
                        ),
                      ),
                      const SizedBox(width: 14),
                      Wrap(
                        spacing: 5,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: [
                          for (final k in rows[i].$1) _KeyCap(label: k),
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
        color: const Color(0x16FFFFFF),
        borderRadius: BorderRadius.circular(5),
        border: Border.all(color: PhoenixColors.borderMedium),
      ),
      child: Text(
        label,
        style: const TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: 11,
          fontWeight: FontWeight.w600,
          fontFeatures: [FontFeature.tabularFigures()],
        ),
      ),
    );
  }
}
