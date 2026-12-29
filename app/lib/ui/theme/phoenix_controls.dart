import 'package:material_ui/material_ui.dart';

import 'phoenix_focus.dart';
import 'phoenix_glass.dart';
import 'phoenix_text_measure.dart';
import 'phoenix_theme.dart';

/// Gap between an island's rim and its 40 px controls (island = 52 px).
const double kIslandInset = (PhoenixMetrics.islandHeight - PhoenixMetrics.controlHeight) / 2;

/// Fill of a control inside an island: lit when active, a touch on hover.
Color _controlFill({required bool active, required bool hovered, required bool enabled}) {
  if (active) return const Color(0x24FFFFFF);
  if (hovered && enabled) return const Color(0x14FFFFFF);
  return const Color(0x00FFFFFF);
}

/// Content colour of a control inside an island.
Color _controlInk({required bool active, required bool hovered, required bool enabled}) {
  if (!enabled) return PhoenixColors.textDim;
  if (active || hovered) return Colors.white;
  return const Color(0xFFC4C8D0);
}

/// The one floating glass group for controls: the top-bar islands, the page
/// bar's Back and window buttons, the player's control groups. 52 px tall,
/// dark glass over a real blur, 40 px controls inside.
class PhoenixIsland extends StatelessWidget {
  const PhoenixIsland({super.key, required this.children, this.gap = 2});

  final List<Widget> children;

  /// Space between the controls.
  final double gap;

  @override
  Widget build(BuildContext context) {
    return PhoenixGlass(
      tone: GlassTone.island,
      radius: PhoenixRadius.lg,
      blur: true,
      shadow: false,
      padding: const EdgeInsets.all(kIslandInset),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (var i = 0; i < children.length; i++) ...[
            if (i > 0 && gap > 0) SizedBox(width: gap),
            children[i],
          ],
        ],
      ),
    );
  }
}

/// Square icon control for islands, dialog headers and cards: no frame of its
/// own, a soft fill on hover, a brighter one when [active].
class PhoenixIconButton extends StatefulWidget {
  const PhoenixIconButton({
    super.key,
    required this.icon,
    this.tooltip,
    this.onTap,
    this.active = false,
    this.size = PhoenixMetrics.controlHeight,
    this.iconSize = 20,
    this.child,
  });

  final IconData icon;
  final String? tooltip;

  /// Null = disabled.
  final VoidCallback? onTap;

  /// Lit while what it opens is open (or the mode it toggles is on).
  final bool active;

  /// Square side (40 in islands, 34 in dialog headers and cards).
  final double size;
  final double iconSize;

  /// Replaces the icon (e.g. a progress spinner).
  final Widget? child;

  @override
  State<PhoenixIconButton> createState() => _PhoenixIconButtonState();
}

class _PhoenixIconButtonState extends State<PhoenixIconButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.onTap != null;
    Widget button = MouseRegion(
      cursor: enabled ? SystemMouseCursors.click : MouseCursor.defer,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 110),
          width: widget.size,
          height: widget.size,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(PhoenixRadius.md),
            color: _controlFill(active: widget.active, hovered: _hovered, enabled: enabled),
          ),
          child: widget.child ??
              Icon(
                widget.icon,
                size: widget.iconSize,
                color: _controlInk(active: widget.active, hovered: _hovered, enabled: enabled),
              ),
        ),
      ),
    );
    if (widget.tooltip != null) button = Tooltip(message: widget.tooltip!, child: button);
    // TV remote: focus lights it like a hover.
    return TvFocusable(
      onActivate: widget.onTap,
      onFocusChange: (f) => setState(() => _hovered = f),
      child: button,
    );
  }
}

/// Label control for islands (nav tabs, Back, Audio & subtitles, playback
/// speed): same fills as [PhoenixIconButton], optional leading [icon].
class PhoenixTextButton extends StatefulWidget {
  const PhoenixTextButton({
    super.key,
    required this.label,
    this.icon,
    this.onTap,
    this.active = false,
    this.enabled = true,
    this.tooltip,
    this.focusNode,
  });

  final String label;
  final IconData? icon;

  /// TV only: lets the page hand the remote's focus to this button.
  final FocusNode? focusNode;

  /// Tap handler; may be null when a parent handles the tap (a menu button).
  final VoidCallback? onTap;
  final bool active;

  /// Greyed out when false.
  final bool enabled;
  final String? tooltip;

  @override
  State<PhoenixTextButton> createState() => _PhoenixTextButtonState();
}

class _PhoenixTextButtonState extends State<PhoenixTextButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.enabled;
    final ink = _controlInk(active: widget.active, hovered: _hovered, enabled: enabled);
    Widget button = MouseRegion(
      cursor: enabled ? SystemMouseCursors.click : MouseCursor.defer,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: enabled ? widget.onTap : null,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 110),
          height: PhoenixMetrics.controlHeight,
          constraints: const BoxConstraints(minWidth: PhoenixMetrics.controlHeight),
          padding: EdgeInsets.only(left: widget.icon != null ? 10 : 14, right: 14),
          // No `alignment`: it would stretch the button to the full width of a
          // Wrap / Column; the fixed height already centres the row.
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(PhoenixRadius.md),
            color: _controlFill(active: widget.active, hovered: _hovered, enabled: enabled),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (widget.icon != null) ...[
                Icon(widget.icon, size: 18, color: ink),
                const SizedBox(width: 7),
              ],
              // The largest text of the system is a little higher than the button.
              FittedBox(
                fit: BoxFit.scaleDown,
                child: Text(
                  widget.label,
                  style: TextStyle(
                    color: ink,
                    fontSize: PhoenixType.body,
                    fontWeight: widget.active ? FontWeight.w600 : FontWeight.w500,
                    letterSpacing: -0.1,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
    if (widget.tooltip != null) button = Tooltip(message: widget.tooltip!, child: button);
    return TvFocusable(
      onActivate: enabled ? widget.onTap : null,
      focusNode: widget.focusNode,
      onFocusChange: (f) => setState(() => _hovered = f),
      child: button,
    );
  }
}

/// A glass button standing on its own (not inside an island): the detail
/// page actions, rail arrows. Same glass as the islands, its own rim.
class PhoenixGlassButton extends StatefulWidget {
  const PhoenixGlassButton({
    super.key,
    this.icon,
    this.label,
    required this.onTap,
    this.iconColor,
    this.height = PhoenixMetrics.heroButtonHeight,
    this.tooltip,
  }) : assert(icon != null || label != null);

  final IconData? icon;

  /// Null = a square icon-only button.
  final String? label;
  final VoidCallback onTap;
  final Color? iconColor;
  final double height;
  final String? tooltip;

  @override
  State<PhoenixGlassButton> createState() => _PhoenixGlassButtonState();
}

class _PhoenixGlassButtonState extends State<PhoenixGlassButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final label = widget.label;
    Widget button = MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 110),
          height: label == null ? widget.height : null,
          width: label == null ? widget.height : null,
          constraints: label == null ? null : BoxConstraints(minHeight: widget.height),
          padding: label == null ? null : const EdgeInsets.symmetric(horizontal: 15, vertical: 4),
          // Centre only the square icon-only button; with a label an alignment
          // would stretch it across a Wrap.
          alignment: label == null ? Alignment.center : null,
          decoration: BoxDecoration(
            color: _hovered ? const Color(0x8C1C1A20) : PhoenixColors.glassIsland,
            borderRadius: BorderRadius.circular(PhoenixRadius.md),
            border: Border.all(color: _hovered ? const Color(0x3DFFFFFF) : PhoenixGlass.rim),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (widget.icon != null)
                Icon(
                  widget.icon,
                  size: label == null ? 18 : 16,
                  color: widget.iconColor ?? (_hovered ? Colors.white : const Color(0xFFC4C8D0)),
                ),
              if (widget.icon != null && label != null) const SizedBox(width: 7),
              if (label != null)
                Flexible(
                  child: Text(
                    label,
                    style: const TextStyle(
                      color: PhoenixColors.textPrimary,
                      fontSize: PhoenixType.body,
                      fontWeight: FontWeight.w500,
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
    if (widget.tooltip != null) button = Tooltip(message: widget.tooltip!, child: button);
    return TvFocusable(
      onActivate: widget.onTap,
      onFocusChange: (f) => setState(() => _hovered = f),
      child: button,
    );
  }
}

/// A dot in [color] and what it stands for ("Connected"). The dot stays at the first line of a
/// longer text.
class PhoenixStatusLine extends StatelessWidget {
  const PhoenixStatusLine({super.key, required this.text, required this.color});

  final String text;
  final Color color;

  static const _style = TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small);

  @override
  Widget build(BuildContext context) => Row(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      SizedBox(
        height: phoenixTextHeight(context, '0', _style, double.infinity),
        child: Center(
          child: Container(
            width: 6,
            height: 6,
            decoration: BoxDecoration(shape: BoxShape.circle, color: color),
          ),
        ),
      ),
      const SizedBox(width: 6),
      Flexible(child: Text(text, style: _style)),
    ],
  );
}
