import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../src/rust/api/types.dart';
import '../theme/phoenix_focus.dart';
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

  // TV remote focus. The whole pill gets one ring outside it (a white ring on
  // the white button would not show) and the half that is not focused dims.
  bool _leftFocus = false;
  bool _rightFocus = false;

  /// The half of the pill the remote is not on.
  static const _dimmed = Color(0xFFB9B9C0);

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
    final leftColor = _rightFocus
        ? _dimmed
        : (_leftHover || _leftFocus) && enabled
            ? PhoenixColors.ctaPrimaryHover
            : PhoenixColors.ctaPrimary;
    final rightColor = _leftFocus
        ? _dimmed
        : (_rightHover || _rightFocus)
            ? PhoenixColors.ctaPrimaryHover
            : PhoenixColors.ctaPrimary;
    return TvFocusRing(
      focused: _leftFocus || _rightFocus,
      outside: true,
      child: _buildPill(context, players, selected, enabled, effectiveLabel, leftColor, rightColor),
    );
  }

  Widget _buildPill(
    BuildContext context,
    List<CastDeviceItem> players,
    CastDeviceItem? selected,
    bool enabled,
    String effectiveLabel,
    Color leftColor,
    Color rightColor,
  ) {
    return Opacity(
      opacity: enabled ? 1.0 : 0.45,
      child: ClipRRect(
        borderRadius: BorderRadius.circular(PhoenixRadius.md),
        child: ColoredBox(
          color: PhoenixColors.ctaPrimary,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              // Left primary CTA. TV: the remote starts here when a page opens.
              TvFocusable(
                onActivate: enabled ? () => widget.onPlay!(selected) : null,
                autofocus: true,
                ring: false,
                onFocusChange: (f) => setState(() => _leftFocus = f),
                child: MouseRegion(
                  cursor: enabled ? SystemMouseCursors.click : SystemMouseCursors.basic,
                  onEnter: (_) => setState(() => _leftHover = true),
                  onExit: (_) => setState(() => _leftHover = false),
                  child: GestureDetector(
                    onTap: enabled ? () => widget.onPlay!(selected) : null,
                    child: AnimatedContainer(
                      duration: const Duration(milliseconds: 110),
                      height: PhoenixMetrics.heroButtonHeight,
                      padding: const EdgeInsets.symmetric(horizontal: 16),
                      color: leftColor,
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
                focusRing: false,
                onFocusChange: (f) => setState(() => _rightFocus = f),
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
                    color: rightColor,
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
