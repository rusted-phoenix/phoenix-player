import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../l10n/l10n.dart';
import 'library_providers.dart';

/// Which titles of Favorites or Watched show.
enum LibraryKind { all, movies, series }

/// How Favorites and Watched are ordered.
enum LibrarySort { recent, title, rating, year }

/// What Favorites or Watched shows, and in which order.
typedef LibraryView = ({LibraryKind kind, LibrarySort sort});

/// The titles of [all] that [view] shows, in its order.
List<LibraryEntry> libraryEntries(Iterable<LibraryEntry> all, LibraryView view) {
  final entries = [
    for (final e in all)
      if (switch (view.kind) {
        LibraryKind.all => true,
        LibraryKind.movies => e.isMovie,
        LibraryKind.series => !e.isMovie,
      })
        e,
  ];
  switch (view.sort) {
    case LibrarySort.recent:
      entries.sort(compareRecentlyAdded);
    case LibrarySort.title:
      entries.sort((a, b) => a.title.toLowerCase().compareTo(b.title.toLowerCase()));
    case LibrarySort.rating:
      entries.sort((a, b) => (b.rating ?? -1).compareTo(a.rating ?? -1));
    case LibrarySort.year:
      entries.sort((a, b) => (b.year ?? 0).compareTo(a.year ?? 0));
  }
  return entries;
}

String librarySortLabel(AppLocalizations l, LibrarySort sort) => switch (sort) {
  LibrarySort.recent => l.librarySortRecent,
  LibrarySort.title => l.librarySortTitle,
  LibrarySort.rating => l.librarySortRating,
  LibrarySort.year => l.sortYear,
};

/// "Movies (12)": a kind with how many titles of [all] it has.
String libraryKindLabel(AppLocalizations l, LibraryKind kind, Iterable<LibraryEntry> all) {
  final movies = all.where((e) => e.isMovie).length;
  return switch (kind) {
    LibraryKind.all => l.filterAllCount(all.length),
    LibraryKind.movies => l.filterMoviesCount(movies),
    LibraryKind.series => l.filterSeriesCount(all.length - movies),
  };
}

/// Holds the [LibraryView] of a page until the app closes.
class LibraryViewNotifier extends Notifier<LibraryView> {
  static const LibraryView _start = (kind: LibraryKind.all, sort: LibrarySort.recent);

  @override
  LibraryView build() => _start;

  void setKind(LibraryKind kind) => state = (kind: kind, sort: state.sort);
  void setSort(LibrarySort sort) => state = (kind: state.kind, sort: sort);

  /// Back to how the page first opens.
  void reset() => state = _start;
}

/// What Watched (`true`) or Favorites (`false`) shows on TV.
final libraryViewProvider = NotifierProvider.family<LibraryViewNotifier, LibraryView, bool>(
  (_) => LibraryViewNotifier(),
);
