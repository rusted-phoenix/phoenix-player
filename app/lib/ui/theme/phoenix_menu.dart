import 'package:material_ui/material_ui.dart';

import 'phoenix_focus.dart';
import 'phoenix_glass.dart';
import 'phoenix_theme.dart';

/// One row of a [PhoenixMenuButton] / [showPhoenixMenu] list.
class PhoenixMenuItem<T> {
  /// A choosable row.
  const PhoenixMenuItem({required T this.value, required this.label, this.icon, this.enabled = true})
      : _kind = _ItemKind.item;

  /// A small caps group label (not choosable).
  const PhoenixMenuItem.header(this.label)
      : value = null,
        icon = null,
        enabled = false,
        _kind = _ItemKind.header;

  /// A muted line of text (not choosable), e.g. "nothing installed".
  const PhoenixMenuItem.note(this.label)
      : value = null,
        icon = null,
        enabled = false,
        _kind = _ItemKind.note;

  /// A hairline between groups.
  const PhoenixMenuItem.divider()
      : value = null,
        label = '',
        icon = null,
        enabled = false,
        _kind = _ItemKind.divider;

  final T? value;
  final String label;
  final IconData? icon;
  final bool enabled;
  final _ItemKind _kind;
}

enum _ItemKind { item, header, note, divider }

/// Opens a frosted glass menu under (or above, when there is no room) the
/// widget of [context] and returns the chosen value, or null when dismissed.
///
/// The selected row carries a check mark; [width] is the minimum menu width
/// (the anchor's width when [matchAnchorWidth]).
Future<T?> showPhoenixMenu<T>({
  required BuildContext context,
  required List<PhoenixMenuItem<T>> items,
  T? selected,
  double width = 180,
  bool matchAnchorWidth = false,
}) {
  final box = context.findRenderObject()! as RenderBox;
  final navigator = Navigator.of(context);
  final overlay = navigator.overlay!.context.findRenderObject()! as RenderBox;
  final anchor = Rect.fromPoints(
    box.localToGlobal(Offset.zero, ancestor: overlay),
    box.localToGlobal(box.size.bottomRight(Offset.zero), ancestor: overlay),
  );
  return navigator.push(
    _PhoenixMenuRoute<T>(
      anchor: anchor,
      items: items,
      selected: selected,
      minWidth: matchAnchorWidth ? anchor.width : width,
      barrierLabel: MaterialLocalizations.of(context).modalBarrierDismissLabel,
    ),
  );
}

/// Makes [child] open a frosted glass menu of [items] on click.
class PhoenixMenuButton<T> extends StatelessWidget {
  const PhoenixMenuButton({
    super.key,
    required this.items,
    required this.onSelected,
    required this.child,
    this.selected,
    this.tooltip,
    this.width = 180,
    this.matchAnchorWidth = false,
    this.onFocusChange,
    this.focusRing = true,
  });

  final List<PhoenixMenuItem<T>> items;
  final ValueChanged<T> onSelected;
  final Widget child;
  final T? selected;
  final String? tooltip;
  final double width;
  final bool matchAnchorWidth;

  /// TV: called when the remote's focus enters or leaves the button.
  final ValueChanged<bool>? onFocusChange;

  /// TV: false when the button draws its own focus look.
  final bool focusRing;

  @override
  Widget build(BuildContext context) {
    return Builder(
      builder: (anchorContext) {
        Future<void> open() async {
          final v = await showPhoenixMenu<T>(
            context: anchorContext,
            items: items,
            selected: selected,
            width: width,
            matchAnchorWidth: matchAnchorWidth,
          );
          if (v != null) onSelected(v);
        }

        Widget button = MouseRegion(
          cursor: SystemMouseCursors.click,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: open,
            child: child,
          ),
        );
        if (tooltip != null) button = Tooltip(message: tooltip!, child: button);
        // TV remote: OK opens the menu.
        return TvFocusable(
          onActivate: open,
          onFocusChange: onFocusChange,
          ring: focusRing,
          child: button,
        );
      },
    );
  }
}

class _PhoenixMenuRoute<T> extends PopupRoute<T> {
  _PhoenixMenuRoute({
    required this.anchor,
    required this.items,
    required this.selected,
    required this.minWidth,
    required this.barrierLabel,
  });

  final Rect anchor;
  final List<PhoenixMenuItem<T>> items;
  final T? selected;
  final double minWidth;

  PhoenixMenuItem<T>? get _firstChoosable {
    for (final item in items) {
      if (item._kind == _ItemKind.item && item.enabled) return item;
    }
    return null;
  }

  @override
  final String barrierLabel;

  @override
  Color? get barrierColor => null;

  @override
  bool get barrierDismissible => true;

  @override
  Duration get transitionDuration => const Duration(milliseconds: 140);

  @override
  Widget buildPage(BuildContext context, Animation<double> animation, Animation<double> secondaryAnimation) {
    final media = MediaQuery.of(context);
    return CustomSingleChildLayout(
      delegate: _MenuLayout(anchor: anchor, padding: media.padding),
      child: FadeTransition(
        opacity: CurvedAnimation(parent: animation, curve: Curves.easeOut),
        child: ScaleTransition(
          alignment: Alignment.topCenter,
          scale: Tween(begin: 0.97, end: 1.0).animate(CurvedAnimation(parent: animation, curve: Curves.easeOut)),
          child: ConstrainedBox(
            constraints: BoxConstraints(minWidth: minWidth, maxWidth: 360),
            child: IntrinsicWidth(
              child: PhoenixFrost(
                radius: PhoenixRadius.lg,
                sigma: 30,
                dark: true,
                child: Material(
                  type: MaterialType.transparency,
                  child: SingleChildScrollView(
                    padding: const EdgeInsets.all(6),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        for (final item in items)
                          switch (item._kind) {
                            _ItemKind.divider => const Padding(
                                padding: EdgeInsets.symmetric(vertical: 5, horizontal: 6),
                                child: SizedBox(height: 1, child: ColoredBox(color: Color(0x1AFFFFFF))),
                              ),
                            _ItemKind.header => Padding(
                                padding: const EdgeInsets.fromLTRB(10, 8, 10, 4),
                                child: Text(
                                  item.label.toUpperCase(),
                                  style: const TextStyle(
                                    color: PhoenixColors.textMuted,
                                    fontSize: PhoenixType.micro,
                                    fontWeight: FontWeight.w700,
                                    letterSpacing: 1.2,
                                  ),
                                ),
                              ),
                            _ItemKind.note => Padding(
                                padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
                                child: Text(
                                  item.label,
                                  style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                                ),
                              ),
                            _ItemKind.item => _MenuRow(
                                label: item.label,
                                icon: item.icon,
                                enabled: item.enabled,
                                selected: item.value == selected,
                                // TV: the remote starts on the current choice
                                // (or the first one when nothing is chosen).
                                autofocus: item.value == selected ||
                                    (selected == null && identical(item, _firstChoosable)),
                                onTap: () => Navigator.of(context).pop(item.value),
                              ),
                          },
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Puts the menu 6 px under the anchor, left-aligned with it; above the anchor
/// when it does not fit below; always inside the window.
class _MenuLayout extends SingleChildLayoutDelegate {
  _MenuLayout({required this.anchor, required this.padding});

  final Rect anchor;
  final EdgeInsets padding;

  static const _gap = 6.0;
  static const _margin = 8.0;

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) {
    final below = constraints.maxHeight - anchor.bottom - _gap - _margin - padding.bottom;
    final above = anchor.top - _gap - _margin - padding.top;
    final maxH = below >= 220 || below >= above ? below : above;
    return BoxConstraints(maxWidth: constraints.maxWidth - 2 * _margin, maxHeight: maxH.clamp(80.0, double.infinity));
  }

  @override
  Offset getPositionForChild(Size size, Size childSize) {
    final fitsBelow = anchor.bottom + _gap + childSize.height <= size.height - _margin - padding.bottom;
    final y = fitsBelow ? anchor.bottom + _gap : anchor.top - _gap - childSize.height;
    final x = anchor.left.clamp(_margin, size.width - childSize.width - _margin);
    return Offset(x, y.clamp(_margin + padding.top, size.height - childSize.height - _margin));
  }

  @override
  bool shouldRelayout(_MenuLayout old) => old.anchor != anchor || old.padding != padding;
}

class _MenuRow extends StatefulWidget {
  const _MenuRow({
    required this.label,
    required this.icon,
    required this.enabled,
    required this.selected,
    required this.onTap,
    this.autofocus = false,
  });

  final String label;
  final IconData? icon;
  final bool enabled;
  final bool selected;
  final VoidCallback onTap;
  final bool autofocus;

  @override
  State<_MenuRow> createState() => _MenuRowState();
}

class _MenuRowState extends State<_MenuRow> {
  bool _hover = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.enabled;
    final strong = widget.selected || (_hover && enabled);
    return TvFocusable(
      onActivate: enabled ? widget.onTap : null,
      autofocus: widget.autofocus && enabled,
      onFocusChange: (f) => setState(() => _hover = f),
      child: _buildRow(enabled, strong),
    );
  }

  Widget _buildRow(bool enabled, bool strong) {
    return MouseRegion(
      cursor: enabled ? SystemMouseCursors.click : MouseCursor.defer,
      onEnter: (_) => setState(() => _hover = true),
      onExit: (_) => setState(() => _hover = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: enabled ? widget.onTap : null,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 90),
          height: 36,
          padding: const EdgeInsets.only(left: 8, right: 14),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(PhoenixRadius.md),
            color: _hover && enabled ? const Color(0x1AFFFFFF) : const Color(0x00FFFFFF),
          ),
          child: Row(
            children: [
              SizedBox(
                width: 22,
                child: widget.selected ? const Icon(Icons.check_rounded, size: 15, color: PhoenixColors.accent) : null,
              ),
              if (widget.icon != null) ...[
                Icon(widget.icon, size: 16, color: strong ? PhoenixColors.textPrimary : PhoenixColors.textSecondary),
                const SizedBox(width: 9),
              ],
              Flexible(
                child: Text(
                  widget.label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: !enabled
                        ? PhoenixColors.textDim
                        : strong
                            ? PhoenixColors.textPrimary
                            : PhoenixColors.textSecondary,
                    fontSize: PhoenixType.body,
                    fontWeight: widget.selected ? FontWeight.w600 : FontWeight.w500,
                    fontFeatures: const [FontFeature.tabularFigures()],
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
