import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../app/provider_cache.dart';
import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';

/// A title by its IMDb id.
typedef TitleKey = ({String id, bool isMovie});

/// The full [MovieItem] or [ShowItem] of a title that came without its
/// synopsis (saved titles, some search hits), for the details of a list.
///
/// Only reads: unlike `showDetailProvider` it never marks the episodes of a
/// watched series, so looking at a list cannot change the library.
final titleDetailsProvider = FutureProvider.autoDispose.family<Object, TitleKey>((ref, key) async {
  ref.cacheFor(perTitleCacheDuration);
  if (key.isMovie) return catalog.movieDetail(imdbId: key.id);
  final detail = await catalog.showDetail(imdbId: key.id);
  final show = detail.show_;
  return ShowItem(
    imdbId: show.imdbId,
    title: show.title,
    year: show.year,
    numSeasons: show.numSeasons,
    rating: show.rating,
    poster: show.poster,
    fanart: show.fanart,
    synopsis: detail.synopsis,
  );
});
