import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/discover.dart' as discover;
import '../application/browse_providers.dart';
import '../application/library_providers.dart';

/// A Home studio or network row's "See all": Movies or Series filtered to it.
void openStudioBrowse(BuildContext context, WidgetRef ref, discover.StudioRow row) {
  final kind = row.network ? BrowseKind.shows : BrowseKind.movies;
  ref.read(browseFilterProvider(kind).notifier).showStudio(row.key, row.name);
  context.go(row.network ? '/shows' : '/movies');
}
