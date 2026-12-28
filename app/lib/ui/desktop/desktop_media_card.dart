import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../app/stray_clicks.dart';
import '../../features/browse/application/release.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_poster_marks.dart';
import '../theme/phoenix_theme.dart';
import '../tv/tv_widgets.dart' show TvAction, showTvActions;
import '../../l10n/l10n.dart';

/// Decode width (physical px) of grid posters; [warmUpPosters] uses the same
/// value so warmed images are cache hits for the cards.
const kPosterDecodeWidth = 360;

/// Editorial Cinema Noir poster card (Apple TV+ / Infuse / Criterion aesthetic):
/// razor-crisp 2:3 poster frame with subtle specular 3D micro-tilt, translucent
/// hover quick-actions tucked cleanly inside the frame, and borderless
/// typography underneath (zero heavy boxed footer chrome).
class DesktopMediaCard extends StatefulWidget {
  const DesktopMediaCard({
    super.key,
    required this.id,
    required this.title,
    required this.subtitle,
    required this.poster,
    required this.rating,
    required this.isFavorite,
    required this.isWatched,
    required this.onTap,
    required this.onToggleFavorite,
    required this.onToggleWatched,
    this.release,
    this.posterOnly = false,
    this.subtitleTooltip,
  });

  /// Stable media identity for stray-click protection (distinct even when
  /// two titles share a name and have identical or missing artwork).
  final Object id;
  final String title;
  final String subtitle;

  /// Shown on hover over [subtitle] (its long form, e.g. a full pick reason).
  final String? subtitleTooltip;
  final String? poster;
  final double? rating;

  /// When a movie comes out: until then the poster says "Upcoming".
  final MovieRelease? release;
  final bool isFavorite;
  final bool isWatched;
  final VoidCallback onTap;
  final VoidCallback onToggleFavorite;
  final VoidCallback onToggleWatched;
  final bool posterOnly;

  @override
  State<DesktopMediaCard> createState() => _DesktopMediaCardState();
}

class _DesktopMediaCardState extends State<DesktopMediaCard> {
  bool _hovered = false;

  void _showTvActions() {
    final l = context.l10n;
    unawaited(
      showTvActions(
        context,
        title: widget.title,
        actions: [
          TvAction(
            icon: Icons.info_outline_rounded,
            label: l.details,
            onSelected: widget.onTap,
          ),
          TvAction(
            icon: widget.isFavorite
                ? Icons.favorite_rounded
                : Icons.favorite_border_rounded,
            iconColor: widget.isFavorite ? PhoenixColors.favorite : null,
            label: widget.isFavorite ? l.removeFromFavorites : l.addToFavorites,
            onSelected: widget.onToggleFavorite,
          ),
          TvAction(
            icon: widget.isWatched
                ? Icons.check_circle_rounded
                : Icons.check_circle_outline_rounded,
            label: widget.isWatched ? l.markUnwatched : l.markWatched,
            onSelected: widget.onToggleWatched,
          ),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) =>
      ClickTarget(widget.id, child: _card(context));

  Widget _card(BuildContext context) {
    // The rim keeps its colour on hover: a bright 1 px line around a tilted
    // card aliased and crawled along the edge.
    final borderColor = widget.isWatched
        ? PhoenixColors.borderAccent
        : PhoenixColors.glassRim;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Expanded(
          child: TiltCard3D(
            onTap: widget.onTap,
            // TV: the heart and eye can't be reached with the remote, so
            // holding OK offers them (as on the TV Home cards).
            onLongActivate: isTvUi ? _showTvActions : null,
            borderRadius: PhoenixRadius.lg,
            maxTilt: 0.045,
            hoverScale: 1.024,
            onHoverChanged: (v) => setState(() => _hovered = v),
            child: Container(
              // Rim on top of the clipped art: drawn underneath, the art's antialiased
              // rounded edge left a thin dark seam along the curve.
              foregroundDecoration: BoxDecoration(
                borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                border: Border.all(color: borderColor),
              ),
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                color: PhoenixColors.bgElevated,
                boxShadow: _hovered
                    ? const [
                        BoxShadow(
                          color: Color(0x99000000),
                          blurRadius: 24,
                          offset: Offset(0, 12),
                        ),
                      ]
                    : const [
                        BoxShadow(
                          color: Color(0x45000000),
                          blurRadius: 12,
                          offset: Offset(0, 6),
                        ),
                      ],
              ),
              child: ClipRRect(
                borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    _PosterImage(
                      url: widget.poster,
                      dimmed: widget.isWatched && !_hovered,
                    ),
                    // Subtle hover scrim
                    AnimatedOpacity(
                      duration: const Duration(milliseconds: 140),
                      opacity: _hovered ? 1 : 0,
                      child: const DecoratedBox(
                        decoration: BoxDecoration(
                          gradient: LinearGradient(
                            begin: Alignment.topCenter,
                            end: Alignment.bottomCenter,
                            stops: [0.0, 0.55, 1.0],
                            colors: [
                              Color(0x28000000),
                              Color(0x00000000),
                              Color(0xBA050608),
                            ],
                          ),
                        ),
                      ),
                    ),
                    // Minimal center frosted play disc on hover
                    Center(
                      child: AnimatedScale(
                        duration: const Duration(milliseconds: 150),
                        curve: Curves.easeOutCubic,
                        scale: _hovered ? 1.0 : 0.84,
                        child: AnimatedOpacity(
                          duration: const Duration(milliseconds: 140),
                          // TV: OK opens the details page, so no play hint.
                          opacity: _hovered && !isTvUi ? 1 : 0,
                          child: Container(
                            width: 44,
                            height: 44,
                            decoration: BoxDecoration(
                              shape: BoxShape.circle,
                              color: const Color(0xCC0A0B0F),
                              border: Border.all(
                                color: const Color(0x52FFFFFF),
                              ),
                            ),
                            child: const Icon(
                              Icons.play_arrow_rounded,
                              color: Colors.white,
                              size: 24,
                            ),
                          ),
                        ),
                      ),
                    ),
                    // Subtle watched badge top-left
                    if (widget.isWatched)
                      const Positioned(
                        top: 8,
                        left: 8,
                        child: PosterWatchedBadge(),
                      ),
                    if (widget.rating != null)
                      Positioned(
                        top: 8,
                        right: 8,
                        child: RatingPill(rating: widget.rating!),
                      ),
                    // Quick actions appear cleanly on hover (or if favorited/watched)
                    PosterBottomMarks(
                      inset: 8,
                      release: widget.release,
                      marks: AnimatedOpacity(
                        duration: const Duration(milliseconds: 140),
                        // TV: the remote can't reach them; they only show the state.
                        opacity:
                            (_hovered && !isTvUi) ||
                                widget.isFavorite ||
                                widget.isWatched
                            ? 1
                            : 0,
                        child: PosterStateMarks(
                          isWatched: widget.isWatched,
                          isFavorite: widget.isFavorite,
                          onToggleWatched: widget.onToggleWatched,
                          onToggleFavorite: widget.onToggleFavorite,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
        if (!widget.posterOnly) ...[
          const SizedBox(height: 9),
          Text(
            widget.title,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(
              color: _hovered ? Colors.white : PhoenixColors.textPrimary,
              fontSize: PhoenixType.body,
              fontWeight: FontWeight.w500,
              letterSpacing: -0.1,
              height: 1.2,
            ),
          ),
          const SizedBox(height: 2.5),
          _withTooltip(
            widget.subtitleTooltip,
            Text(
              widget.subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                color: PhoenixColors.textMuted,
                fontSize: PhoenixType.caption,
                fontFeatures: [FontFeature.tabularFigures()],
                height: 1.15,
              ),
            ),
          ),
        ],
      ],
    );
  }
}

class _PosterImage extends StatelessWidget {
  const _PosterImage({required this.url, required this.dimmed});

  final String? url;
  final bool dimmed;

  @override
  Widget build(BuildContext context) {
    if (url == null) return const _PosterPlaceholder();
    // Dimmed in the image draw itself (see kWatchedPosterDim).
    return PhoenixNetworkImage(
      imageUrl: url!,
      memCacheWidth: kPosterDecodeWidth,
      color: dimmed ? kWatchedPosterDim : null,
      colorBlendMode: dimmed ? BlendMode.darken : null,
      errorWidget: (_, _, _) => const _PosterPlaceholder(),
    );
  }
}

class _PosterPlaceholder extends StatelessWidget {
  const _PosterPlaceholder();

  @override
  Widget build(BuildContext context) {
    return const ColoredBox(
      color: PhoenixColors.glassPopover,
      child: Center(
        child: Icon(Icons.movie_outlined, color: Colors.white12, size: 28),
      ),
    );
  }
}

Widget _withTooltip(String? message, Widget child) =>
    message == null || message.isEmpty
    ? child
    : Tooltip(
        message: message,
        waitDuration: const Duration(milliseconds: 400),
        child: child,
      );
