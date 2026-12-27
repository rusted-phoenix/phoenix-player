// The desktop app in every language in its smallest window and with large text: on a title's page
// and in Settings no text of the app may be cut off, broken inside a word or pushed out of place.

import 'dart:async';

import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';

import 'support/text_check.dart';
import 'support/title_app.dart';

/// Windows: width, and size of the text.
const _windows = [(980.0, 1.0), (980.0, 1.25), (980.0, 1.5), (980.0, 2.0), (1280.0, 1.5), (1280.0, 2.0)];

final _show = LibraryEntry.show(titleShows.first).stored;

class _Library extends LibraryNotifier {
  @override
  LibraryState build() => LibraryState(
    watchedEpisodes: {for (final e in [1, 2]) episodeWatchedKey(titleShows.first.imdbId, 1, e)},
  );
}

class _Watching extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => [
    for (final (i, episode) in [2, 3].indexed)
      WatchProgressItem(
        key: '${'$i' * 40}:0',
        media: _show,
        season: 1,
        episode: episode,
        positionSecs: 4000,
        durationSecs: 7200,
        updatedAt: 0,
      ),
  ];
}

SourceItem _source(int i, String quality) => SourceItem(
  magnet: 'magnet:?xt=urn:btih:${'$i' * 40}',
  quality: quality,
  height: 1080,
  language: 'en',
  seeds: 1234,
  peers: 12,
  sizeBytes: 24 * 1024 * 1024 * 1024,
  title: 'Sintel $quality',
  provider: 'Example',
);

/// Names of titles, and addresses: those may end in dots.
bool _isData(String text) =>
    text.startsWith('https://') ||
    titleMovies.any((m) => text.startsWith(m.title)) ||
    titleShows.any((s) => text.startsWith(s.title));

void main() {
  setUpAll(loadRealFont);

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('$locale: texts of a title and in Settings can be read whole', (tester) async {
      tester.platformDispatcher.localesTestValue = [locale];
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      final l = lookupAppLocalizations(locale);
      final problems = <String>[];
      final router = await pumpTitleApp(
        tester,
        UiMode.desktop,
        rows: titleMovies,
        watching: _Watching.new,
        sources: SourceResultsItem(
          sources: [_source(0, '2160p'), _source(1, '1080p'), _source(2, '720p')],
          coolingDownHosts: const [],
          webOnlyAddons: const [],
        ),
        episodes: [
          for (final episode in [1, 2, 3])
            EpisodeItem(
              season: 1,
              episode: episode,
              title: 'Pilot',
              overview: 'Something happens.',
              firstAired: 1797000000,
              sources: const [],
            ),
        ],
        extra: <Override>[
          uiModeProvider.overrideWithValue(UiMode.desktop),
          usesTmdbProvider.overrideWithValue(true),
          libraryProvider.overrideWith(_Library.new),
        ],
      );

      Future<void> check(String page) async {
        problems.addAll(
          await textProblemsOnPhones(tester, page, phones: _windows, height: 1600, wholeWords: true, byDesign: _isData),
        );
        tester.view.physicalSize = const Size(1280, 1600);
        tester.platformDispatcher.textScaleFactorTestValue = 1;
        await settleTitles(tester);
      }

      unawaited(router.push('/movie', extra: titleMovies.first));
      await settleTitles(tester);
      expect(find.textContaining('2160p'), findsWidgets);
      await check('/movie');
      router.pop();
      await settleTitles(tester);
      unawaited(router.push('/show', extra: titleShows.first));
      await settleTitles(tester);
      expect(find.text('Pilot'), findsAtLeast(3));
      await check('/show');
      router.pop();
      await settleTitles(tester);
      unawaited(router.push('/settings'));
      await settleTitles(tester);
      for (final section in [
        l.settingsPlayback,
        l.settingsSubtitles,
        l.settingsLanguage,
        l.settingsSourcesAddons,
        l.settingsRecommendations,
        l.settingsAccounts,
        l.settingsBandwidth,
        l.settingsStorage,
        l.settingsUpdates,
        l.settingsAbout,
      ]) {
        await tester.tap(find.text(section).first);
        await settleTitles(tester);
        await check('/settings, $section');
      }
      await finishTitles(tester);
      expect(problems, isEmpty);
    });
  }
}
