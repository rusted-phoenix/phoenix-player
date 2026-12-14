import 'package:material_ui/material_ui.dart';

import '../../l10n/l10n.dart';
import 'phoenix_theme.dart';

/// Watched / favorite marks on a poster, the same on desktop, phones and TV:
/// a watched poster is dimmed ([kWatchedPosterDim]) with an accent rim
/// ([watchedPosterRim]), a check badge top-left ([PosterWatchedBadge]) and,
/// bottom-right, the eye and heart ([PosterStateMarks]).

/// Darkens a watched poster. Applied in the image draw itself
/// (`color` + [BlendMode.darken]): a `ColorFiltered` wrapper costs an
/// offscreen layer per card, and the Watched grid is all dimmed.
const kWatchedPosterDim = Color(0x55000000);

/// The accent rim of a watched poster, drawn over the art (drawn underneath,
/// the art's antialiased rounded edge left a thin dark seam along the curve).
BoxDecoration watchedPosterRim(double radius) => BoxDecoration(
  borderRadius: BorderRadius.circular(radius),
  border: Border.all(color: PhoenixColors.borderAccent),
);

/// Small check badge in a watched poster's top-left corner.
class PosterWatchedBadge extends StatelessWidget {
  const PosterWatchedBadge({super.key});

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 3),
      decoration: BoxDecoration(
        color: const Color(0xCC070709),
        borderRadius: BorderRadius.circular(PhoenixRadius.sm),
        border: Border.all(color: PhoenixColors.borderAccent),
      ),
      child: Icon(
        Icons.check_rounded,
        size: 11,
        color: PhoenixColors.accent,
        semanticLabel: context.l10n.navWatched,
      ),
    );
  }
}

/// The eye and heart in a poster's bottom-right corner.
///
/// With callbacks they are buttons (desktop: toggle watched / favorite);
/// without, they only show the state and let taps through to the card
/// (phones and TV, where they are too small to hit or can't be reached).
class PosterStateMarks extends StatelessWidget {
  const PosterStateMarks({
    super.key,
    required this.isWatched,
    required this.isFavorite,
    this.onToggleWatched,
    this.onToggleFavorite,
  });

  final bool isWatched;
  final bool isFavorite;
  final VoidCallback? onToggleWatched;
  final VoidCallback? onToggleFavorite;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        PosterMarkButton(
          icon: isWatched ? Icons.visibility_rounded : Icons.visibility_outlined,
          active: isWatched,
          activeColor: PhoenixColors.accent,
          tooltip: isWatched ? l.markUnwatched : l.markWatched,
          stateLabel: l.navWatched,
          onTap: onToggleWatched,
        ),
        const SizedBox(width: 5),
        PosterMarkButton(
          icon: isFavorite ? Icons.favorite_rounded : Icons.favorite_border_rounded,
          active: isFavorite,
          activeColor: PhoenixColors.favorite,
          tooltip: isFavorite ? l.removeFavorite : l.addToFavoritesTooltip,
          stateLabel: l.navFavorites,
          onTap: onToggleFavorite,
        ),
      ],
    );
  }
}

/// One square mark of [PosterStateMarks]; a button when [onTap] is set.
class PosterMarkButton extends StatefulWidget {
  const PosterMarkButton({
    super.key,
    required this.icon,
    required this.active,
    required this.activeColor,
    required this.tooltip,
    required this.stateLabel,
    this.onTap,
  });

  final IconData icon;
  final bool active;
  final Color activeColor;

  /// What a tap does (desktop button tooltip).
  final String tooltip;

  /// What the mark means when it only shows the state (read by screen readers).
  final String stateLabel;
  final VoidCallback? onTap;

  @override
  State<PosterMarkButton> createState() => _PosterMarkButtonState();
}

class _PosterMarkButtonState extends State<PosterMarkButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final mark = AnimatedContainer(
      duration: const Duration(milliseconds: 110),
      width: 26,
      height: 26,
      decoration: BoxDecoration(
        color: _hovered ? const Color(0xE614161D) : const Color(0xC2070709),
        borderRadius: BorderRadius.circular(PhoenixRadius.sm),
        border: Border.all(
          color: widget.active
              ? widget.activeColor.withValues(alpha: 0.65)
              : const Color(0x2AFFFFFF),
        ),
      ),
      child: Icon(
        widget.icon,
        size: 13,
        color: widget.active
            ? widget.activeColor
            : _hovered
            ? Colors.white
            : const Color(0xCCFFFFFF),
      ),
    );
    final onTap = widget.onTap;
    if (onTap == null) {
      return widget.active ? Semantics(label: widget.stateLabel, child: mark) : ExcludeSemantics(child: mark);
    }
    return Tooltip(
      message: widget.tooltip,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: onTap,
          child: mark,
        ),
      ),
    );
  }
}
