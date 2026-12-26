import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/types.dart';
import '../../../ui/desktop/desktop_browse_screen.dart' show loadStoredMovie;
import '../../../ui/desktop/desktop_home_screen.dart' show resumeWatchProgress;
import '../../browse/application/browse_providers.dart';
import '../../browse/application/library_providers.dart';
import '../../diagnostics/application/error_report.dart';
import '../application/search_session.dart';
import '../application/search_topics.dart';

/// Route of the search page on desktop and TV.
const kSearchRoute = '/home/search';

/// Route of the phone's Search tab.
const kMobileSearchRoute = '/search';

/// Address of the search page for [text].
String searchPageLocation(UiMode mode, String text) => Uri(
  path: mode == UiMode.mobile ? '$kMobileSearchRoute/results' : kSearchRoute,
  queryParameters: {'q': text},
).toString();

/// Opens what [row] stands for; [page] is the chosen page of a theme, genre
/// or studio. [leave] runs right before the app goes there (the desktop closes
/// its window). Ends when the user is back from a title's page, or after
/// telling them that it couldn't be loaded.
Future<void> openSearchRow(
  BuildContext context,
  WidgetRef ref,
  SearchRow row, {
  BrowseKind? page,
  VoidCallback? leave,
}) async {
  switch (row) {
    case SearchResumeRow(:final progress) when progress.magnet?.isNotEmpty ?? false:
      leave?.call();
      resumeWatchProgress(context, ref, progress);
    case SearchTopicRow(:final topic):
      leave?.call();
      openSearchTopic(context, ref, topic, page ?? topic.pages.first);
    case SearchPageRow(:final text):
      leave?.call();
      context.go(searchPageLocation(ref.read(uiModeProvider), text));
    default:
      final title = await loadSearchTitle(ref, row);
      if (title == null || !context.mounted) return;
      leave?.call();
      await context.push(title is MovieItem ? '/movie' : '/show', extra: title);
  }
}

/// Movies or Series with only [topic] as the filter.
void openSearchTopic(BuildContext context, WidgetRef ref, SearchTopic topic, BrowseKind page) {
  ref
      .read(browseFilterProvider(page).notifier)
      .showOnly(
        theme: topic.kind == SearchTopicKind.theme ? topic.key : null,
        genre: topic.kind == SearchTopicKind.genre ? topic.key : null,
        studio: topic.kind == SearchTopicKind.studio ? topic.key : null,
      );
  context.go(page == BrowseKind.movies ? '/movies' : '/shows');
}

/// The library entry of a title row, for its actions (Favorites, Watched).
Future<LibraryEntry?> loadSearchEntry(WidgetRef ref, SearchRow row) async {
  final stored = _storedOf(row);
  if (stored != null) return LibraryEntry.fromStored(stored);
  return switch (await loadSearchTitle(ref, row)) {
    MovieItem m => LibraryEntry.movie(m),
    ShowItem s => LibraryEntry.show(s),
    _ => null,
  };
}

/// What a title row says about its title; `null` without an IMDb id.
StoredMediaItem? _storedOf(SearchRow row) => switch (row) {
  SearchResumeRow(:final progress) => progress.media,
  SearchOwnRow(:final own) => own.media,
  SearchTitleRow(:final title) when title.imdbId != null => StoredMediaItem(
    imdbId: title.imdbId!,
    isMovie: title.isMovie,
    title: title.title,
    year: title.year,
    numSeasons: 0,
    poster: title.poster,
    addedAt: 0,
  ),
  _ => null,
};

/// The [MovieItem] or [ShowItem] of a title row, `null` after telling the user
/// that it couldn't be loaded.
Future<Object?> loadSearchTitle(WidgetRef ref, SearchRow row) async {
  if (row case SearchTitleRow(:final item?)) return item;
  final container = ProviderScope.containerOf(ref.context, listen: false);
  final stored = _storedOf(row);
  if (stored != null) {
    return stored.isMovie ? loadStoredMovie(container, stored) : LibraryEntry.fromStored(stored).show;
  }
  if (row case SearchTitleRow(:final title) when title.tmdbId != null) {
    final backend = container.read(searchBackendProvider);
    try {
      return title.isMovie ? await backend.movie(title.tmdbId!) : await backend.show(title.tmdbId!);
    } catch (e) {
      reportError('browse', e, describe: (reason) => currentL10n.couldNotLoadTitle(title.title, reason));
    }
  }
  return null;
}
