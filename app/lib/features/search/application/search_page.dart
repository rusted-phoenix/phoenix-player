import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../l10n/l10n.dart';
import '../../browse/application/browse_providers.dart';
import 'search_session.dart';
import 'search_topics.dart';

/// What the search page shows for a text.
class SearchPageResults {
  const SearchPageResults({this.loading = false, this.titles = const {}, this.error, this.known = const []});

  /// The answer isn't there yet.
  final bool loading;

  /// [MovieItem]s and [ShowItem]s the metadata source found.
  final Map<BrowseKind, List<Object>> titles;

  /// Why it could not answer (completely).
  final Object? error;

  /// What this device knows of the kinds that failed.
  final List<SearchRow> known;

  bool get isEmpty => known.isEmpty && titles.values.every((t) => t.isEmpty);
}

/// The search page for a text: movies and series, shown once both are there.
final searchPageProvider = Provider.autoDispose.family<SearchPageResults, String>((ref, text) {
  final pages = {for (final kind in BrowseKind.values) kind: ref.watch(browseProvider(searchQuery(kind, text)))};
  if (pages.values.any((p) => !p.hasValue && !p.hasError)) return const SearchPageResults(loading: true);
  final failed = {for (final MapEntry(:key, :value) in pages.entries) if (value.hasError) key: value.error};
  final known = <SearchRow>[];
  if (failed.isNotEmpty) {
    final device = ref.watch(searchOnDeviceProvider(text));
    if (!device.hasValue && !device.hasError) return const SearchPageResults(loading: true);
    bool missing(bool isMovie) => failed.containsKey(isMovie ? BrowseKind.movies : BrowseKind.shows);
    if (device.value case final hits?) {
      known.addAll([
        for (final own in hits.yours) if (missing(own.media.isMovie)) SearchOwnRow(own),
        for (final title in [...hits.movies, ...hits.shows]) if (missing(title.isMovie)) SearchTitleRow(title),
      ]);
    }
  }
  return SearchPageResults(
    titles: {
      for (final MapEntry(:key, :value) in pages.entries)
        if (!failed.containsKey(key)) key: value.value?.items ?? const [],
    },
    error: failed.values.firstOrNull,
    known: known,
  );
});

/// The themes, genres and studios a search page's text names, as while typing;
/// `null` without one.
final searchPageTopicsProvider = Provider.autoDispose.family<SearchSection?, String>((ref, text) {
  final topics = matchTopics(ref.watch(searchTopicsProvider), text, currentL10n);
  return topics.isEmpty ? null : SearchSection(SearchSectionKind.topics, [for (final t in topics) SearchTopicRow(t)]);
});

/// Asks again for what failed.
void retrySearchPage(WidgetRef ref, String text) {
  for (final kind in BrowseKind.values) {
    final page = browseProvider(searchQuery(kind, text));
    if (ref.read(page).hasError) ref.invalidate(page);
  }
}
