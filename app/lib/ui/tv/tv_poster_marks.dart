import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/release.dart';
import '../theme/phoenix_poster_marks.dart';
import '../theme/phoenix_theme.dart';

/// Watched, favorite and upcoming marks over a TV poster (Home and the lists).
class TvPosterMarks extends ConsumerWidget {
  const TvPosterMarks({super.key, required this.id, this.release, this.hasArt = true});

  final String id;
  final MovieRelease? release;

  /// Without art the title stands at the bottom, so "Upcoming" goes to the top.
  final bool hasArt;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final (watched, favorite) = ref.watch(
      libraryProvider.select((l) => (l.isWatched(id), l.isFavorite(id))),
    );
    if (!watched && !favorite && release == null) return const SizedBox.shrink();
    return Stack(
      fit: StackFit.expand,
      children: [
        if (watched) ...[
          // A plain overlay here: TvArt draws the image (see kWatchedPosterDim).
          const ColoredBox(color: kWatchedPosterDim),
          DecoratedBox(decoration: watchedPosterRim(PhoenixRadius.sm)),
          const Positioned(top: 8, left: 8, child: PosterWatchedBadge()),
        ],
        if (!hasArt) TvTopUpcoming(release: release, top: watched ? 34 : 8),
        PosterBottomMarks(
          inset: 8,
          release: hasArt ? release : null,
          marks: watched || favorite ? PosterStateMarks(isWatched: watched, isFavorite: favorite) : null,
        ),
      ],
    );
  }
}

/// A card's title in place of the art it has none of. With an [id] it stands
/// above the eye and heart that [TvPosterMarks] shows for that title.
class TvCardTitle extends ConsumerWidget {
  const TvCardTitle({super.key, required this.title, this.id});

  final String title;
  final String? id;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final id = this.id;
    final marked = id != null && ref.watch(libraryProvider.select((l) => l.isWatched(id) || l.isFavorite(id)));
    return Padding(
      padding: EdgeInsets.fromLTRB(10, 10, 10, marked ? 8 + PosterMarkButton.size + 6 : 10),
      child: Align(
        alignment: Alignment.bottomLeft,
        child: Text(
          title,
          maxLines: 3,
          overflow: TextOverflow.ellipsis,
          style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.body, fontWeight: FontWeight.w700),
        ),
      ),
    );
  }
}

/// "Upcoming" in the top-left corner, for cards with their title at the bottom.
class TvTopUpcoming extends StatelessWidget {
  const TvTopUpcoming({super.key, required this.release, this.top = 8});

  final MovieRelease? release;
  final double top;

  @override
  Widget build(BuildContext context) => Padding(
    padding: EdgeInsets.fromLTRB(8, top, 8, 0),
    child: Align(alignment: Alignment.topLeft, child: UpcomingBadge(release: release)),
  );
}
