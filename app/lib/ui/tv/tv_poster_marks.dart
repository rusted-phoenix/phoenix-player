import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../theme/phoenix_poster_marks.dart';
import '../theme/phoenix_theme.dart';

/// Watched and favorite marks over a TV poster (Home and the lists).
class TvPosterMarks extends ConsumerWidget {
  const TvPosterMarks({super.key, required this.id});

  final String id;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final (watched, favorite) = ref.watch(
      libraryProvider.select((l) => (l.isWatched(id), l.isFavorite(id))),
    );
    if (!watched && !favorite) return const SizedBox.shrink();
    return Stack(
      fit: StackFit.expand,
      children: [
        if (watched) ...[
          // A plain overlay here: TvArt draws the image (see kWatchedPosterDim).
          const ColoredBox(color: kWatchedPosterDim),
          DecoratedBox(decoration: watchedPosterRim(PhoenixRadius.sm)),
          const Positioned(top: 8, left: 8, child: PosterWatchedBadge()),
        ],
        Positioned(
          right: 8,
          bottom: 8,
          child: PosterStateMarks(isWatched: watched, isFavorite: favorite),
        ),
      ],
    );
  }
}
