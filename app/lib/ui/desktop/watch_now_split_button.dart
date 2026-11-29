import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../src/rust/api/types.dart';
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
              PopupMenuButton<String>(
                tooltip: context.l10n.choosePlayerTooltip,
                offset: const Offset(0, 42),
                color: PhoenixColors.glassPopover,
                onSelected: (id) {
                  final notifier = ref.read(selectedExternalPlayerProvider.notifier);
                  if (id == '__builtin__') {
                    notifier.select(null);
                  } else {
                    final match = players.where((p) => p.id == id).firstOrNull;
                    notifier.select(match);
                  }
                },
                itemBuilder: (_) => [
                  PopupMenuItem<String>(
                    enabled: false,
                    height: 28,
                    child: Text(
                      context.l10n.playbackEngine.toUpperCase(),
                      style: TextStyle(
                        color: PhoenixColors.textDim,
                        fontSize: PhoenixType.micro,
                        fontWeight: FontWeight.w600,
                        letterSpacing: 1.1,
                      ),
                    ),
                  ),
                  PopupMenuItem<String>(
                    value: '__builtin__',
                    height: PhoenixMetrics.heroButtonHeight,
                    child: Row(
                      children: [
                        SizedBox(
                          width: 18,
                          child: selected == null
                              ? const Icon(
                                  Icons.check_rounded,
                                  size: 15,
                                  color: PhoenixColors.accent,
                                )
                              : null,
                        ),
                        const SizedBox(width: 6),
                        const Icon(
                          Icons.play_circle_outline_rounded,
                          size: 16,
                          color: PhoenixColors.textPrimary,
                        ),
                        const SizedBox(width: 8),
                        Text(
                          context.l10n.builtInPlayer,
                          style: TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.body),
                        ),
                      ],
                    ),
                  ),
                  if (players.isNotEmpty) const PopupMenuDivider(height: 8),
                  for (final p in players)
                    PopupMenuItem<String>(
                      value: p.id,
                      height: PhoenixMetrics.heroButtonHeight,
                      child: Row(
                        children: [
                          SizedBox(
                            width: 18,
                            child: selected?.id == p.id
                                ? const Icon(
                                    Icons.check_rounded,
                                    size: 15,
                                    color: PhoenixColors.accent,
                                  )
                                : null,
                          ),
                          const SizedBox(width: 6),
                          const Icon(
                            Icons.open_in_new_rounded,
                            size: 15,
                            color: PhoenixColors.accent,
                          ),
                          const SizedBox(width: 8),
                          Text(
                            p.name,
                            style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.body),
                          ),
                        ],
                      ),
                    ),
                  if (players.isEmpty)
                    PopupMenuItem<String>(
                      enabled: false,
                      height: 34,
                      child: Text(
                        context.l10n.noExternalPlayers,
                        style: TextStyle(color: PhoenixColors.textDim, fontSize: PhoenixType.small),
                      ),
                    ),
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
