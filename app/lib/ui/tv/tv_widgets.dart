import 'dart:async';

import 'package:flutter/rendering.dart' show RenderAbstractViewport;
import 'package:material_ui/material_ui.dart';

import '../../app/close_own_route.dart';
import '../../l10n/l10n.dart';
import '../theme/phoenix_fade.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_theme.dart';
import 'tv_theme.dart';

/// Network artwork that tries the next URL in [urls] when one fails to load.
class TvArt extends StatelessWidget {
  const TvArt({super.key, required this.urls, required this.memCacheWidth, this.alignment = Alignment.center});

  final List<String> urls;
  final int memCacheWidth;
  final Alignment alignment;

  @override
  Widget build(BuildContext context) {
    if (urls.isEmpty) return const SizedBox.expand();
    return PhoenixNetworkImage(
      imageUrl: urls.first,
      memCacheWidth: memCacheWidth,
      alignment: alignment,
      errorWidget: (_, _, _) => TvArt(urls: urls.sublist(1), memCacheWidth: memCacheWidth, alignment: alignment),
    );
  }
}

/// Artwork at the top right of a TV page that melts into the page on the
/// left and at the bottom; it cross-fades when [url] changes.
///
/// The artwork itself fades out (an alpha mask), so the shell's wallpaper
/// shows through: painting a solid page colour over its edges left a darker
/// band with a visible edge, because the wallpaper is lighter and tinted.
class TvHeroBackdrop extends StatelessWidget {
  const TvHeroBackdrop({super.key, required this.url, this.fallback});

  final String? url;

  /// Shown when [url] does not load (some backdrops are missing upstream).
  final String? fallback;

  /// How far up from the bottom edge the artwork fades in (logical pixels).
  static const double _bottomFade = 200;

  @override
  Widget build(BuildContext context) {
    final u = url;
    return RepaintBoundary(
      child: ShaderMask(
        blendMode: BlendMode.dstIn,
        shaderCallback: (rect) => const LinearGradient(
          stops: [0.0, 0.3, 0.72],
          colors: [Color(0x00FFFFFF), Color(0x26FFFFFF), Color(0xFFFFFFFF)],
        ).createShader(rect),
        child: ShaderMask(
          blendMode: BlendMode.dstIn,
          shaderCallback: (rect) => LinearGradient(
            begin: Alignment.bottomCenter,
            end: Alignment.topCenter,
            stops: [
              (0.08 * _bottomFade / rect.height).clamp(0.0, 1.0),
              (_bottomFade / rect.height).clamp(0.0, 1.0),
            ],
            colors: const [Color(0x00FFFFFF), Color(0xFFFFFFFF)],
          ).createShader(rect),
          child: AnimatedSwitcher(
            duration: const Duration(milliseconds: 280),
            layoutBuilder: fadingLayers,
            child: u == null
                ? const SizedBox.expand(key: ValueKey('none'))
                : SizedBox.expand(
                    key: ValueKey(u),
                    child: TvArt(urls: [u, ?fallback], memCacheWidth: 1400, alignment: Alignment.topCenter),
                  ),
          ),
        ),
      ),
    );
  }
}

/// A TV pill button: translucent at rest, white with dark text while it has
/// the remote's focus. Without [label] it is a round icon button.
class TvButton extends StatefulWidget {
  const TvButton({
    super.key,
    required this.icon,
    required this.onPressed,
    this.label,
    this.tooltip,
    this.iconColor,
    this.autofocus = false,
    this.focusNode,
    this.onLongPress,
    this.labelOnFocus = false,
  });

  final IconData icon;
  final String? label;

  /// Round icon button at rest that shows its [label] only while focused
  /// (rows that would not fit with every label, like the player's).
  final bool labelOnFocus;

  /// Spoken name of an icon-only button.
  final String? tooltip;
  final Color? iconColor;

  /// Null = disabled (the remote skips it).
  final VoidCallback? onPressed;
  final VoidCallback? onLongPress;
  final bool autofocus;
  final FocusNode? focusNode;

  /// Height of every TV button.
  static const double height = 38;

  @override
  State<TvButton> createState() => _TvButtonState();
}

class _TvButtonState extends State<TvButton> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.onPressed != null;
    final fg = _focused ? PhoenixColors.ctaPrimaryOn : (enabled ? PhoenixColors.textPrimary : PhoenixColors.textMuted);
    final label = widget.labelOnFocus && !_focused ? null : widget.label;
    return Semantics(
      button: true,
      enabled: enabled,
      label: widget.label ?? widget.tooltip,
      excludeSemantics: true,
      child: GestureDetector(
        onTap: widget.onPressed,
        onLongPress: widget.onLongPress,
        child: TvFocusable(
          focusNode: widget.focusNode,
          autofocus: widget.autofocus,
          ring: false,
          scrollIntoView: false,
          onActivate: widget.onPressed,
          onLongActivate: widget.onLongPress,
          onFocusChange: (f) => setState(() => _focused = f),
          child: AnimatedScale(
            scale: _focused ? TvMetrics.focusScale : 1,
            duration: const Duration(milliseconds: 140),
            curve: Curves.easeOutCubic,
            child: AnimatedContainer(
              // Rows that gain or lose a button (Start over, Trailer) hand
              // this state to a button of the other kind: a fixed icon-only
              // width can't animate to "fit the label", so switch, don't tween.
              key: ValueKey(widget.label == null && !widget.labelOnFocus),
              duration: const Duration(milliseconds: 140),
              height: TvButton.height,
              // A button that grows a label on focus has no fixed width to
              // animate from (that tween squeezes the label mid-way).
              width: label == null && !widget.labelOnFocus ? TvButton.height : null,
              constraints: widget.labelOnFocus ? const BoxConstraints(minWidth: TvButton.height) : null,
              padding: label == null ? EdgeInsets.zero : const EdgeInsets.symmetric(horizontal: 18),
              decoration: BoxDecoration(
                color: _focused ? Colors.white : TvColors.button,
                borderRadius: BorderRadius.circular(PhoenixRadius.md),
                boxShadow: _focused
                    ? const [BoxShadow(color: Color(0xA6000000), blurRadius: 28, offset: Offset(0, 12))]
                    : null,
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                mainAxisAlignment: MainAxisAlignment.center,
                children: [
                  Icon(widget.icon, size: 18, color: _focused ? fg : (widget.iconColor ?? fg)),
                  if (label != null) ...[
                    const SizedBox(width: 8),
                    Text(
                      label,
                      maxLines: 1,
                      style: TextStyle(
                        color: fg,
                        fontSize: PhoenixType.bodyLarge,
                        fontWeight: _focused ? FontWeight.w700 : FontWeight.w500,
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// A chip of a TV filter row: red when [active], white while focused.
class TvChip extends StatefulWidget {
  const TvChip({super.key, required this.label, required this.active, required this.onPressed, this.autofocus = false});

  final String label;
  final bool active;
  final VoidCallback? onPressed;
  final bool autofocus;

  @override
  State<TvChip> createState() => _TvChipState();
}

class _TvChipState extends State<TvChip> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final Color bg;
    final Color fg;
    if (_focused) {
      bg = Colors.white;
      fg = PhoenixColors.ctaPrimaryOn;
    } else if (widget.active) {
      bg = PhoenixColors.accent;
      fg = PhoenixColors.accentOn;
    } else {
      bg = TvColors.chip;
      fg = TvColors.textSoft;
    }
    return Semantics(
      button: true,
      selected: widget.active,
      label: widget.label,
      excludeSemantics: true,
      child: GestureDetector(
        onTap: widget.onPressed,
        child: TvFocusable(
          ring: false,
          scrollIntoView: false,
          autofocus: widget.autofocus,
          onActivate: widget.onPressed,
          onFocusChange: (f) => setState(() => _focused = f),
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 120),
            height: 28,
            padding: const EdgeInsets.symmetric(horizontal: 14),
            decoration: BoxDecoration(color: bg, borderRadius: BorderRadius.circular(PhoenixRadius.pill)),
            // As wide as its label: the container's own alignment would fill
            // the whole line of a Wrap.
            child: Center(
              widthFactor: 1,
              child: Text(
                widget.label,
                style: TextStyle(color: fg, fontSize: PhoenixType.body, fontWeight: FontWeight.w600),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Cuts a scrolling list off at its top and bottom edge only, so rows never
/// run into the title above or the key hints below, while a focused row may
/// still grow and cast its shadow past the sides. The list itself must not
/// clip ([Clip.none]).
class TvListClip extends StatelessWidget {
  const TvListClip({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) => ClipRect(clipper: const _TopBottomClipper(), child: child);
}

class _TopBottomClipper extends CustomClipper<Rect> {
  const _TopBottomClipper();

  @override
  Rect getClip(Size size) => Rect.fromLTRB(-TvMetrics.safeRight, 0, size.width + TvMetrics.safeRight, size.height);

  @override
  Rect getApproximateClipRect(Size size) => getClip(size);

  @override
  bool shouldReclip(_TopBottomClipper old) => false;
}

/// One "key → what it does" hint, e.g. `[OK] Play`.
class TvKeyHint {
  const TvKeyHint(this.key, this.action);

  final String key;
  final String action;
}

/// A row of remote key hints at the bottom of a TV screen or panel.
class TvKeyHints extends StatelessWidget {
  const TvKeyHints({super.key, required this.hints});

  final List<TvKeyHint> hints;

  @override
  Widget build(BuildContext context) {
    return Wrap(
      spacing: 16,
      runSpacing: 6,
      children: [
        for (final h in hints)
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(PhoenixRadius.xs),
                  border: Border.all(color: PhoenixColors.textMuted),
                ),
                child: Text(
                  h.key,
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.small,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
              const SizedBox(width: 6),
              Text(h.action, style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small)),
            ],
          ),
      ],
    );
  }
}

/// Scrolls the page so this section is in view whenever the remote's focus
/// enters it: [top] sections go to the very top, others are brought up until
/// their bottom edge is above the screen's safe margin.
class TvSection extends StatelessWidget {
  const TvSection({super.key, required this.child, this.top = false});

  final Widget child;
  final bool top;

  @override
  Widget build(BuildContext context) {
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onFocusChange: (focused) {
        if (!focused) return;
        final position = Scrollable.maybeOf(context)?.position;
        if (position == null) return;
        if (top) {
          position.animateTo(0, duration: const Duration(milliseconds: 240), curve: Curves.easeOutCubic);
        } else {
          final box = context.findRenderObject();
          if (box == null) return;
          final end = RenderAbstractViewport.of(box).getOffsetToReveal(box, 1).offset + TvMetrics.safeBottom;
          final target = end.clamp(position.minScrollExtent, position.maxScrollExtent);
          if (target <= position.pixels) return;
          position.animateTo(target, duration: const Duration(milliseconds: 240), curve: Curves.easeOutCubic);
        }
      },
      child: child,
    );
  }
}

/// A titled row of cards for TV details pages (More like this, episodes).
///
/// Left/Right moves along the row, which slides so the focused card stays at
/// the left edge; OK calls [onActivate], holding OK [onLongActivate].
class TvCardRow extends StatefulWidget {
  const TvCardRow({
    super.key,
    required this.title,
    required this.itemCount,
    required this.cardSize,
    required this.cardBuilder,
    required this.onActivate,
    this.onLongActivate,
    this.captionBuilder,
    this.captionHeight = 0,
    this.semanticLabel,
    this.initialIndex = 0,
    this.inset = TvMetrics.detailsInset,
  });

  final String title;
  final int itemCount;
  final Size cardSize;

  /// The card's artwork (laid out at [cardSize]); [focused] while it has focus.
  final Widget Function(BuildContext context, int index, bool focused) cardBuilder;

  /// Text under a card, [captionHeight] tall.
  final Widget Function(BuildContext context, int index, bool focused)? captionBuilder;
  final double captionHeight;
  final String Function(int index)? semanticLabel;
  final ValueChanged<int> onActivate;
  final ValueChanged<int>? onLongActivate;

  /// The card the row starts scrolled to.
  final int initialIndex;

  /// Left edge of the title and first card.
  final double inset;

  @override
  State<TvCardRow> createState() => _TvCardRowState();
}

class _TvCardRowState extends State<TvCardRow> {
  late final _scroll = ScrollController(initialScrollOffset: widget.initialIndex * _step);
  final _nodes = <FocusNode>[];
  int? _focused;

  /// The card the row slid to last; the remote comes back to it.
  late int _last = widget.initialIndex;

  double get _step => widget.cardSize.width + TvMetrics.cardGap;

  FocusNode _node(int i) {
    while (_nodes.length <= i) {
      _nodes.add(FocusNode(debugLabel: 'tv-row-card'));
    }
    return _nodes[i];
  }

  @override
  void dispose() {
    _scroll.dispose();
    for (final n in _nodes) {
      n.dispose();
    }
    super.dispose();
  }

  void _onFocus(int i, bool focused) {
    // Coming into the row from above or below lands on the card it slid to
    // last (like a TV launcher row), not on whatever card is under the cursor.
    if (focused && _focused == null && i != _last && _last < widget.itemCount) {
      final back = _node(_last);
      if (back.context != null && back.canRequestFocus) {
        back.requestFocus();
        return;
      }
    }
    if (!focused) {
      // Moving along the row, the next card gains focus right after this one
      // loses it: only call the row unfocused when no card has it any more.
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _focused == i && !_nodes.any((n) => n.hasFocus)) setState(() => _focused = null);
      });
      return;
    }
    setState(() => _focused = i);
    _last = i;
    if (!_scroll.hasClients) return;
    final target = (i * _step).clamp(0.0, _scroll.position.maxScrollExtent);
    _scroll.animateTo(target, duration: const Duration(milliseconds: 220), curve: Curves.easeOutCubic);
  }

  @override
  Widget build(BuildContext context) {
    final size = widget.cardSize;
    final rowActive = _focused != null;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Padding(
          padding: EdgeInsets.only(left: widget.inset),
          child: Text(
            widget.title,
            style: TextStyle(
              color: rowActive ? PhoenixColors.textPrimary : TvColors.textSoft,
              fontSize: PhoenixType.lead,
              fontWeight: FontWeight.w700,
            ),
          ),
        ),
        const SizedBox(height: 12),
        SizedBox(
          height: size.height + widget.captionHeight,
          child: ListView.separated(
            controller: _scroll,
            scrollDirection: Axis.horizontal,
            physics: const NeverScrollableScrollPhysics(),
            clipBehavior: Clip.none,
            padding: EdgeInsets.only(left: widget.inset, right: TvMetrics.safeRight),
            itemCount: widget.itemCount,
            separatorBuilder: (_, _) => const SizedBox(width: TvMetrics.cardGap),
            itemBuilder: (context, i) {
              final focused = _focused == i;
              final caption = widget.captionBuilder;
              return SizedBox(
                width: size.width,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Semantics(
                      button: true,
                      label: widget.semanticLabel?.call(i),
                      child: GestureDetector(
                        onTap: () => widget.onActivate(i),
                        onLongPress: widget.onLongActivate == null ? null : () => widget.onLongActivate!(i),
                        child: TvFocusable(
                          focusNode: _node(i),
                          ring: false,
                          scrollIntoView: false,
                          onActivate: () => widget.onActivate(i),
                          onLongActivate: widget.onLongActivate == null ? null : () => widget.onLongActivate!(i),
                          onFocusChange: (f) => _onFocus(i, f),
                          child: TvCardFrame(
                            focused: focused,
                            dim: rowActive ? 0.72 : 0.6,
                            size: size,
                            child: widget.cardBuilder(context, i, focused),
                          ),
                        ),
                      ),
                    ),
                    if (caption != null)
                      SizedBox(height: widget.captionHeight, child: caption(context, i, focused)),
                  ],
                ),
              );
            },
          ),
        ),
      ],
    );
  }
}

/// The look of a TV card: dimmed at rest; focused it grows, casts a shadow
/// and gets a ring just outside.
class TvCardFrame extends StatelessWidget {
  const TvCardFrame({super.key, required this.focused, required this.size, required this.child, this.dim = 0.72});

  final bool focused;
  final Size size;
  final Widget child;

  /// Opacity when not focused.
  final double dim;

  @override
  Widget build(BuildContext context) {
    final radius = BorderRadius.circular(PhoenixRadius.sm);
    return AnimatedOpacity(
      opacity: focused ? 1 : dim,
      duration: const Duration(milliseconds: 140),
      child: AnimatedScale(
        scale: focused ? TvMetrics.focusScale : 1,
        duration: const Duration(milliseconds: 140),
        curve: Curves.easeOutCubic,
        child: DecoratedBox(
          decoration: BoxDecoration(
            borderRadius: radius,
            boxShadow: focused ? const [BoxShadow(color: Color(0xBF000000), blurRadius: 32, offset: Offset(0, 14))] : null,
          ),
          child: TvFocusRing(
            focused: focused,
            radius: PhoenixRadius.sm,
            outside: true,
            child: ClipRRect(
              borderRadius: radius,
              child: SizedBox.fromSize(
                size: size,
                child: ColoredBox(color: PhoenixColors.bgElevated, child: child),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Scrolls [controller] by [by] pixels, as far as it goes: how the remote
/// reads on where there is no further control to move to.
void tvScrollBy(ScrollController controller, double by) {
  if (!controller.hasClients) return;
  final position = controller.position;
  final to = (position.pixels + by).clamp(position.minScrollExtent, position.maxScrollExtent);
  if (to == position.pixels) return;
  unawaited(controller.animateTo(to, duration: const Duration(milliseconds: 200), curve: Curves.easeOutCubic));
}

/// Width of a TV side panel.
const double kTvSidePanelWidth = 430;

/// Opens [builder] in a panel that slides in from the right edge over the
/// dimmed page. Back closes it.
Future<T?> showTvSidePanel<T>(BuildContext context, {
  required WidgetBuilder builder,
  double width = kTvSidePanelWidth,
}) {
  return showGeneralDialog<T>(
    context: context,
    barrierDismissible: true,
    barrierLabel: context.l10n.close,
    barrierColor: TvColors.panelScrim,
    transitionDuration: const Duration(milliseconds: 220),
    pageBuilder: (context, _, _) => Align(
      alignment: Alignment.centerRight,
      child: Material(
        color: PhoenixColors.bgSurface,
        elevation: 24,
        child: SizedBox(
          width: width,
          height: double.infinity,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(28, TvMetrics.safeTop, TvMetrics.safeRight, TvMetrics.safeBottom),
            child: builder(context),
          ),
        ),
      ),
    ),
    transitionBuilder: (context, animation, _, child) => SlideTransition(
      position: Tween(begin: const Offset(0.35, 0), end: Offset.zero).animate(
        CurvedAnimation(parent: animation, curve: Curves.easeOutCubic),
      ),
      child: FadeTransition(opacity: animation, child: child),
    ),
  );
}

/// One entry of a TV quick-actions panel.
class TvAction {
  const TvAction({required this.icon, required this.label, required this.onSelected, this.iconColor});

  final IconData icon;
  final String label;
  final Color? iconColor;
  final VoidCallback onSelected;
}

/// Quick actions for a card (what holding OK opens): a side panel listing
/// [actions]; picking one closes the panel, then runs it.
Future<void> showTvActions(BuildContext context, {required String title, required List<TvAction> actions}) {
  return showTvSidePanel<void>(
    context,
    width: 380,
    builder: (panelContext) => Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          title,
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
          style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.heading, fontWeight: FontWeight.w700),
        ),
        const SizedBox(height: 20),
        for (final (i, a) in actions.indexed) ...[
          if (i > 0) const SizedBox(height: 10),
          TvPanelRow(
            icon: a.icon,
            iconColor: a.iconColor,
            title: a.label,
            autofocus: i == 0,
            onPressed: () {
              final route = ModalRoute.of(panelContext);
              if (route == null || !route.isCurrent) return;
              closeOwnRoute(panelContext);
              a.onSelected();
            },
          ),
        ],
      ],
    ),
  );
}

/// A full-width row of a TV side panel: white while focused.
class TvPanelRow extends StatefulWidget {
  const TvPanelRow({
    super.key,
    required this.title,
    required this.onPressed,
    this.icon,
    this.iconColor,
    this.subtitle,
    this.leading,
    this.trailing,
    this.onLongPress,
    this.autofocus = false,
    this.focusNode,
    this.height = 46,
  });

  final String title;
  final IconData? icon;
  final Color? iconColor;
  final Widget? subtitle;

  /// Shown instead of [icon]; gets whether the row is focused.
  final Widget Function(bool focused)? leading;
  final Widget Function(bool focused)? trailing;
  final VoidCallback? onPressed;
  final VoidCallback? onLongPress;
  final bool autofocus;
  final FocusNode? focusNode;
  final double height;

  @override
  State<TvPanelRow> createState() => _TvPanelRowState();
}

class _TvPanelRowState extends State<TvPanelRow> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final fg = _focused ? PhoenixColors.ctaPrimaryOn : PhoenixColors.textPrimary;
    return Semantics(
      button: true,
      label: widget.title,
      child: GestureDetector(
        onTap: widget.onPressed,
        onLongPress: widget.onLongPress,
        child: TvFocusable(
          ring: false,
          autofocus: widget.autofocus,
          focusNode: widget.focusNode,
          onActivate: widget.onPressed,
          onLongActivate: widget.onLongPress,
          onFocusChange: (f) => setState(() => _focused = f),
          child: AnimatedScale(
            scale: _focused ? 1.03 : 1,
            duration: const Duration(milliseconds: 140),
            curve: Curves.easeOutCubic,
            child: AnimatedContainer(
              duration: const Duration(milliseconds: 140),
              constraints: BoxConstraints(minHeight: widget.height),
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
              decoration: BoxDecoration(
                color: _focused ? Colors.white : TvColors.panelRow,
                borderRadius: BorderRadius.circular(PhoenixRadius.md),
                boxShadow: _focused
                    ? const [BoxShadow(color: Color(0x99000000), blurRadius: 24, offset: Offset(0, 10))]
                    : null,
              ),
              child: Row(
                children: [
                  if (widget.leading != null) ...[
                    widget.leading!(_focused),
                    const SizedBox(width: 12),
                  ] else if (widget.icon != null) ...[
                    Icon(widget.icon, size: 20, color: _focused ? fg : (widget.iconColor ?? fg)),
                    const SizedBox(width: 12),
                  ],
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Text(
                          widget.title,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            color: fg,
                            fontSize: PhoenixType.bodyLarge,
                            fontWeight: _focused ? FontWeight.w700 : FontWeight.w500,
                          ),
                        ),
                        if (widget.subtitle != null) ...[
                          const SizedBox(height: 3),
                          DefaultTextStyle.merge(
                            style: TextStyle(
                              color: _focused ? TvColors.textOnLight : PhoenixColors.textSecondary,
                              fontSize: PhoenixType.small,
                            ),
                            child: widget.subtitle!,
                          ),
                        ],
                      ],
                    ),
                  ),
                  if (widget.trailing != null) ...[const SizedBox(width: 10), widget.trailing!(_focused)],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// After this frame, puts the remote's focus on [node] when nothing on the
/// screen has it (a page whose Play button stayed disabled).
void tvFocusIfNothingFocused(BuildContext context, FocusNode node) {
  if (!isTvUi) return;
  WidgetsBinding.instance.addPostFrameCallback((_) {
    final primary = FocusManager.instance.primaryFocus;
    final lost = primary == null || primary is FocusScopeNode;
    if (lost && context.mounted && isOnTopScreen(context) && node.context != null && node.canRequestFocus) {
      node.requestFocus();
    }
  });
}
