import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';

/// Full show detail (seasons + episodes) by IMDb id, shared by the desktop and
/// mobile show screens.
final showDetailProvider = FutureProvider.family<ShowDetail, String>(
  (ref, imdbId) => catalog.showDetail(imdbId: imdbId),
);
