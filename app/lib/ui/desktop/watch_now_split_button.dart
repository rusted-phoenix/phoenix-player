import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../src/rust/api/types.dart';
import '../theme/phoenix_menu.dart';
import '../theme/phoenix_theme.dart';
import '../../l10n/l10n.dart';

/// Split Watch Now button:
/// - Left side: primary white CTA (`Watch Now` / `Resume` / `Watch in VLC`)
/// - Right attached dropdown: switch between Built-in Player (`libmpv`) and
///   locally installed external players (`VLC`, `mpv`), completely separate from
///   network Cast (`Chromecast` / `DLNA`).
class WatchNowSplitButton extends ConsumerStatefulWidget {
  const WatchNowSplitButton({super.key, required this.label, required this.onPlay});

  final String label;
  final void Function(CastDeviceItem? externalPlayer)? onPlay;

  @override
  ConsumerState<WatchNowSplitButton> createState() => _WatchNowSplitButtonState();
}

class _WatchNowSplitButtonState extends ConsumerState<WatchNowSplitButton> {
  bool _leftHover = false;
  bool _rightHover = false;

  @override
  Widget build(BuildContext context) {
    final players = ref.watch(externalPlayersProvider);
    final selected = ref.watch(selectedExternalPlayerProvider);
    final enabled = widget.onPlay != null;

    final effectiveLabel = selected == null
        ? widget.label
        : '${widget.label} · ${selected.name.replaceAll(' Media Player', '')}';

    // One continuous pill: both halves share the base tone and only the hovered
    // half brightens, so the split reads as a single control with a hairline.
    return Opacity(
      opacity: enabled ? 1.0 : 0.45,
      child: ClipRRect(
        borderRadius: BorderRadius.circular(PhoenixRadius.md),
        child: ColoredBox(
          color: PhoenixColors.ctaPrimary,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              // Left primary CTA
              MouseRegion(
                cursor: enabled ? SystemMouseCursors.click : SystemMouseCursors.basic,
                onEnter: (_) => setState(() => _leftHover = true),
                onExit: (_) => setState(() => _leftHover = false),
                child: GestureDetector(
                  onTap: enabled ? () => widget.onPlay!(selected) : null,
                  child: AnimatedContainer(
                    duration: const Duration(milliseconds: 110),
                    height: PhoenixMetrics.heroButtonHeight,
                    padding: const EdgeInsets.symmetric(horizontal: 16),
                    color: _leftHover && enabled
                        ? PhoenixColors.ctaPrimaryHover
                        : PhoenixColors.ctaPrimary,
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(
                          selected == null ? Icons.play_arrow_rounded : Icons.open_in_new_rounded,
                          size: selected == null ? 18 : 15,
                          color: PhoenixColors.ctaPrimaryOn,
                        ),
                        const SizedBox(width: 6),
                        Text(
                          effectiveLabel,
                          style: const TextStyle(
                            color: PhoenixColors.ctaPrimaryOn,
                            fontSize: PhoenixType.body,
                            fontWeight: FontWeight.w600,
                            letterSpacing: -0.1,
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
              // Short inset hairline instead of a full-height cut.
              const SizedBox(
                width: 1,
                height: PhoenixMetrics.heroButtonHeight,
                child: Center(
                  child: SizedBox(
                    width: 1,
                    height: 18,
                    child: ColoredBox(color: Color(0x1F0A0A0D)),
                  ),
                ),
              ),
              // Right player selector chevron
              PhoenixMenuButton<String>(
                tooltip: context.l10n.choosePlayerTooltip,
                width: 220,
                selected: selected?.id ?? '__builtin__',
                onSelected: (id) {
                  final notifier = ref.read(selectedExternalPlayerProvider.notifier);
                  if (id == '__builtin__') {
                    notifier.select(null);
                  } else {
                    final match = players.where((p) => p.id == id).firstOrNull;
                    notifier.select(match);
                  }
                },
                items: [
                  PhoenixMenuItem.header(context.l10n.playbackEngine),
                  PhoenixMenuItem(
                    value: '__builtin__',
                    label: context.l10n.builtInPlayer,
                    icon: Icons.play_circle_outline_rounded,
                  ),
                  if (players.isNotEmpty) const PhoenixMenuItem.divider(),
                  for (final p in players) PhoenixMenuItem(value: p.id, label: p.name, icon: Icons.open_in_new_rounded),
                  if (players.isEmpty) PhoenixMenuItem.note(context.l10n.noExternalPlayers),
                ],
                child: MouseRegion(
                  cursor: SystemMouseCursors.click,
                  onEnter: (_) => setState(() => _rightHover = true),
                  onExit: (_) => setState(() => _rightHover = false),
                  child: AnimatedContainer(
                    duration: const Duration(milliseconds: 110),
                    width: 32,
                    height: PhoenixMetrics.heroButtonHeight,
                    color: _rightHover ? PhoenixColors.ctaPrimaryHover : PhoenixColors.ctaPrimary,
                    child: const Icon(
                      Icons.keyboard_arrow_down_rounded,
                      size: 18,
                      color: PhoenixColors.ctaPrimaryOn,
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
