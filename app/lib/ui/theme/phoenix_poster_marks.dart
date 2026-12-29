import 'dart:math';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:intl/intl.dart' show DateFormat;
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/release.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/types.dart';
import 'phoenix_focus.dart';
import 'phoenix_theme.dart';

/// Watched / favorite marks on a poster, the same on desktop, phones and TV:
/// a watched poster is dimmed ([kWatchedPosterDim]) with an accent rim
/// ([watchedPosterRim]), a check badge top-left ([PosterWatchedBadge]) and,
/// bottom-right, the eye and heart ([PosterStateMarks]). A movie that isn't out
/// yet says so bottom-left ([UpcomingBadge]).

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

/// "Upcoming" on a movie that isn't out yet; nothing on every other title.
///
/// On posters a small dark pill, readable on any art. [dated] is the larger one
/// beside a movie's name (its page, featured cards): it adds the release date
/// when the exact day is known.
class UpcomingBadge extends ConsumerWidget {
  const UpcomingBadge({super.key, required this.release, this.dated = false, this.padding = EdgeInsets.zero});

  final MovieRelease? release;
  final bool dated;

  /// Space around the badge, only there when the badge is.
  final EdgeInsets padding;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final movie = this.release;
    final release = movie == null ? null : watchRelease(ref, movie);
    if (release == null || !isUpcoming(release, ref.watch(todayProvider))) return const SizedBox.shrink();
    final l = context.l10n;
    final day = dated ? releaseDate(release) : null;
    final label = Text(
      day == null ? l.upcoming : l.upcomingOn(DateFormat.yMMMd(l.localeName).format(day)),
      maxLines: 1,
      style: TextStyle(
        color: PhoenixColors.textPrimary,
        fontSize: dated
            ? PhoenixType.small
            : isTvUi
            ? PhoenixType.caption
            : PhoenixType.micro,
        fontWeight: FontWeight.w700,
        letterSpacing: 0.1,
        height: 1.1,
      ),
    );
    return Padding(
      padding: padding,
      // Longer in some languages than a small poster is wide.
      child: FittedBox(
        fit: BoxFit.scaleDown,
        alignment: Alignment.centerLeft,
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: const Color(0xD9070709),
            borderRadius: BorderRadius.circular(PhoenixRadius.pill),
            border: Border.all(color: const Color(0x4DFFFFFF)),
          ),
          child: Padding(
            padding: dated
                ? const EdgeInsets.symmetric(horizontal: 10, vertical: 5)
                : const EdgeInsets.symmetric(horizontal: 8, vertical: 4.5),
            child: dated
                ? Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const Icon(Icons.event_rounded, size: 13, color: PhoenixColors.textPrimary),
                      const SizedBox(width: 6),
                      label,
                    ],
                  )
                : label,
          ),
        ),
      ),
    );
  }
}

/// [UpcomingBadge] with the date for a movie's own page. A movie that is or was
/// new lately may have come with an old date or none: its details tell.
class UpcomingMovieBadge extends ConsumerWidget {
  const UpcomingMovieBadge({super.key, required this.movie, this.padding = EdgeInsets.zero});

  final MovieItem movie;
  final EdgeInsets padding;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (!releaseIsSettled(movie, ref.watch(todayProvider))) {
      watchMovieDetails(ref, movie.imdbId, listed: movie.release);
    }
    return UpcomingBadge(release: movie.comesOut, dated: true, padding: padding);
  }
}

/// The marks along a poster's bottom edge: "Upcoming" on the left, [marks]
/// (eye and heart) on the right. On a poster too narrow for both, "Upcoming"
/// stands above them. The room for [marks] is kept even while they are faded
/// out, so nothing moves on hover.
class PosterBottomMarks extends StatelessWidget {
  const PosterBottomMarks({super.key, required this.inset, this.release, this.marks});

  /// Distance from the poster's edges.
  final double inset;
  final MovieRelease? release;
  final Widget? marks;

  @override
  Widget build(BuildContext context) => CustomMultiChildLayout(
    delegate: _BottomMarksLayout(inset),
    children: [
      if (release != null) LayoutId(id: _Mark.upcoming, child: UpcomingBadge(release: release)),
      if (marks != null) LayoutId(id: _Mark.state, child: marks!),
    ],
  );
}

enum _Mark { upcoming, state }

class _BottomMarksLayout extends MultiChildLayoutDelegate {
  _BottomMarksLayout(this.inset);

  final double inset;

  static const _gap = 6.0;

  @override
  void performLayout(Size size) {
    final room = BoxConstraints(maxWidth: max(0, size.width - 2 * inset), maxHeight: size.height);
    var state = Size.zero;
    if (hasChild(_Mark.state)) {
      state = layoutChild(_Mark.state, room);
      positionChild(_Mark.state, Offset(size.width - inset - state.width, size.height - inset - state.height));
    }
    if (!hasChild(_Mark.upcoming)) return;
    final badge = layoutChild(_Mark.upcoming, room);
    final beside = state == Size.zero || badge.width + _gap + state.width <= room.maxWidth;
    // Beside the eye and heart: centred on them.
    final up = beside ? max(0.0, (state.height - badge.height) / 2) : state.height + _gap;
    positionChild(_Mark.upcoming, Offset(inset, size.height - inset - up - badge.height));
  }

  @override
  bool shouldRelayout(_BottomMarksLayout oldDelegate) => oldDelegate.inset != inset;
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

  static const double size = 26;

  @override
  State<PosterMarkButton> createState() => _PosterMarkButtonState();
}

class _PosterMarkButtonState extends State<PosterMarkButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final mark = AnimatedContainer(
      duration: const Duration(milliseconds: 110),
      width: PosterMarkButton.size,
      height: PosterMarkButton.size,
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
