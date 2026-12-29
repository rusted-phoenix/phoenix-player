// The phone app in every language, on small screens and with large text: every page, sheet and
// Settings category is opened, and no text of the app may be cut off or pushed out of its place.

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/search/application/search_session.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/discover.dart';
import 'package:phoenix/src/rust/api/search.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/window_chrome.dart' show debugDesktopHostOverride;
import 'package:phoenix/ui/mobile/mobile_settings_sections.dart';

import 'support/search_backend.dart';
import 'support/text_check.dart';
import 'support/title_app.dart';

enum _Data { full, empty, broken }

class _Browse extends BrowseNotifier {
  _Browse(super.query, this.data);
  final _Data data;

  @override
  Future<BrowsePage> build() async => switch (data) {
    _Data.broken => throw Exception('dns error'),
    _Data.empty => const BrowsePage(items: [], nextPage: null),
    _Data.full => BrowsePage(items: query.kind == BrowseKind.movies ? titleMovies : titleShows, nextPage: null),
  };
}

class _Library extends LibraryNotifier {
  _Library(this.data);
  final _Data data;

  @override
  LibraryState build() {
    if (data == _Data.empty) return const LibraryState();
    final all = {
      for (final e in [...titleMovies.map(LibraryEntry.movie), ...titleShows.map(LibraryEntry.show)]) e.id: e,
    };
    return LibraryState(favorites: all, watched: {for (final id in ['tt9000001', 'tt9000011']) id: all[id]!});
  }
}

class _Watching extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => [
    WatchProgressItem(
      key: 'a',
      media: LibraryEntry.show(titleShows.first).stored,
      season: 12,
      episode: 24,
      positionSecs: 600,
      durationSecs: 7200,
      updatedAt: 0,
    ),
  ];
}

SourceItem _source(int i, String quality, {String? language}) => SourceItem(
  magnet: 'magnet:?xt=urn:btih:${'$i' * 40}',
  quality: quality,
  height: 1080,
  language: language,
  seeds: 1234,
  peers: 12,
  sizeBytes: 24 * 1024 * 1024 * 1024,
  title: 'Sintel $quality',
  provider: 'Example',
);

/// Names of titles, and what the user typed or added: those may end in dots.
bool _isData(String text) =>
    titleMovies.any((m) => text.startsWith(m.title)) ||
    titleShows.any((s) => text.startsWith(s.title)) ||
    text.startsWith('https://');

void main() {
  setUpAll(loadRealFont);

  for (final locale in AppLocalizations.supportedLocales) {
    for (final data in _Data.values) {
      testWidgets('$locale: every text on a phone can be read whole (${data.name})', (tester) async {
        debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
        debugDesktopHostOverride = false;
        tester.platformDispatcher.localesTestValue = [locale];
        addTearDown(() {
          debugDesktopHostOverride = null;
          tester.platformDispatcher.clearAllTestValues();
        });
        final l = lookupAppLocalizations(locale);
        final full = data == _Data.full;
        final problems = <String>[];

        final router = await pumpTitleApp(
          tester,
          UiMode.mobile,
          rows: titleMovies,
          collection: true,
          watching: _Watching.new,
          feed: HomeFeed(spotlight: titleMovies, topTenMovies: titleMovies, trendingShows: titleShows),
          feedError: data == _Data.broken ? Exception('dns error') : null,
          newEpisodes: [
            NewEpisodeItem(show_: titleShows.first, season: 12, episode: 24, episodeTitle: 'Pilot', moreCount: 2, premiere: false),
          ],
          sources: full
              ? SourceResultsItem(
                  sources: [_source(1, '2160p'), _source(2, '1080p', language: 'German'), _source(3, '720p')],
                  coolingDownHosts: const [],
                  webOnlyAddons: const [],
                )
              : emptySourceResults,
          showGenres: const ['Drama', 'Science Fiction'],
          episodes: [
            for (final season in [0, 1, 12])
              EpisodeItem(season: season, episode: 1, title: 'Pilot', overview: 'Something happens.', sources: const []),
          ],
          extra: <Override>[
            uiModeProvider.overrideWithValue(UiMode.mobile),
            usesTmdbProvider.overrideWithValue(true),
            libraryProvider.overrideWith(() => _Library(data)),
            browseProvider.overrideWith2((q) => _Browse(q, data)),
            genresProvider.overrideWith((ref, kind) async => [
              for (final g in ['Science Fiction', 'Documentary']) GenreItem(key: g, title: g, count: 9),
            ]),
            studiosProvider.overrideWith((ref, kind) async => const [StudioItem(key: 'd', name: 'Walt Disney Pictures')]),
            yearsProvider.overrideWith((ref, kind) async => const ['2026', '1980s']),
            searchThemesProvider.overrideWithValue(const [timeTravel, heist, superhero, silentFilm]),
            searchBackendProvider.overrideWithValue(
              FakeSearchBackend(
                device: (_) => full
                    ? foundHits(
                        yours: [
                          SearchOwnItem(
                            media: storedTitle('Sintel', isMovie: false),
                            reason: SearchOwnReason.inProgress,
                            progress: WatchProgressItem(
                              key: 'x',
                              media: storedTitle('Sintel', isMovie: false),
                              season: 12,
                              episode: 24,
                              positionSecs: 60,
                              durationSecs: 9000,
                              updatedAt: 0,
                            ),
                          ),
                        ],
                      )
                    : foundHits(),
              ),
            ),
          ],
        );

        Future<void> check(String page) async {
          problems.addAll(await textProblemsOnPhones(tester, page, byDesign: _isData));
          tester.view.physicalSize = const Size(393, 2600);
          tester.platformDispatcher.textScaleFactorTestValue = 1;
          await settleTitles(tester);
        }

        Future<void> tap(Finder what) async {
          await tester.tap(what.last);
          await settleTitles(tester);
        }

        Future<void> close() async {
          final navigator = tester.state<NavigatorState>(find.byType(Navigator).first);
          if (navigator.canPop()) navigator.pop();
          await settleTitles(tester);
        }

        Future<void> go(String path) async {
          router.go(path);
          await settleTitles(tester);
        }

        for (final page in ['/home', '/movies', '/shows', '/search', '/favorites', '/watched']) {
          await go(page);
          await check(page);
        }
        if (full) {
          await go('/movies');
          for (final chip in [sortLabel(l, SortBy.popular, tmdb: true), l.filterAllYears, l.filterAllStudios]) {
            await tap(find.text(chip));
            await check('/movies, $chip');
            await close();
          }
          unawaited(router.push('/settings'));
          await settleTitles(tester);
          final categories = tester.widget<MobileSettingsSections>(find.byType(MobileSettingsSections)).sections;
          for (final category in categories) {
            await tap(find.text(category.title));
            await tester.pump(const Duration(seconds: 1));
            await check('/settings, ${category.title}');
          }
          await close();
        }
        if (data != _Data.broken) {
          await go('/search');
          await tester.enterText(find.byType(TextField), 'heist');
          await settleTitles(tester);
          await check('/search with text');
          await tester.testTextInput.receiveAction(TextInputAction.search);
          await settleTitles(tester);
          await check('/search/results');
          await go('/home');
          unawaited(router.push('/movie', extra: titleMovies.first));
          await settleTitles(tester);
          await check('/movie');
          await close();
          unawaited(router.push('/show', extra: titleShows.first));
          await settleTitles(tester);
          await check('/show');
          await tap(find.textContaining('Pilot'));
          await check('/show, an episode');
          await close();
          await close();
        }
        await finishTitles(tester);
        debugDefaultTargetPlatformOverride = null;
        expect(problems.join('\n'), isEmpty);
      });
    }
  }
}
