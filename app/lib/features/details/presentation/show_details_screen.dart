import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../app/provider_cache.dart';
import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';
import '../../browse/application/library_providers.dart';

/// Full show detail (seasons + episodes) by IMDb id, shared by the desktop and
/// mobile show screens.
///
/// A show marked watched before its episodes followed the show's mark has none
/// of them marked: opening it marks its aired episodes too.
final showDetailProvider = FutureProvider.autoDispose.family<ShowDetail, String>(
  (ref, imdbId) async {
    ref.cacheFor(perTitleCacheDuration);
    final detail = await catalog.showDetail(imdbId: imdbId);
    final library = ref.read(libraryProvider);
    final prefix = '${imdbId.trim()}:';
    if (library.isWatched(imdbId) && !library.watchedEpisodes.any((k) => k.startsWith(prefix))) {
      unawaited(ref.read(libraryProvider.notifier).fillShowEpisodes(imdbId));
    }
    return detail;
  },
);
