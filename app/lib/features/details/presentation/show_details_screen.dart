import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../app/provider_cache.dart';
import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';

/// Full show detail (seasons + episodes) by IMDb id, shared by the desktop and
/// mobile show screens.
final showDetailProvider = FutureProvider.autoDispose.family<ShowDetail, String>(
  (ref, imdbId) {
    ref.cacheFor(perTitleCacheDuration);
    return catalog.showDetail(imdbId: imdbId);
  },
);
