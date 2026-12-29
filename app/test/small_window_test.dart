// The smallest window of the desktop app, and one a little bigger, up to the largest text Windows
// offers: pages that load, have nothing to show or can't load keep everything in its place.

import 'dart:async';

import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/window_chrome.dart';

import 'support/text_check.dart';
import 'support/title_app.dart';

const _windows = [Size(980, 640), Size(1100, 700), Size(1344, 832)];
const _scales = [1.0, 1.5, 2.25];

/// Movies has nothing to show, Series can't be loaded.
class _Browse extends BrowseNotifier {
  _Browse(super.query);

  @override
  Future<BrowsePage> build() async => query.kind == BrowseKind.shows
      ? throw Exception('dns error')
      : const BrowsePage(items: [], nextPage: null);
}

/// Three downloads, and a torrent with a film in it.
class _Torrents implements RustLibApi {
  @override
  Future<List<ManagedTorrentItem>> crateApiStreamListActiveTorrents() async => [
    for (final (i, state) in ['live', 'paused', 'error'].indexed)
      ManagedTorrentItem(
        torrentId: i,
        infoHash: '$i' * 40,
        name: 'Sintel $i',
        state: state,
        downloadedBytes: 12 * 1024 * 1024 * 1024,
        totalBytes: 24 * 1024 * 1024 * 1024,
        downloadBps: 12e6,
        uploadBps: 1e6,
        peersLive: 24,
        peersSeen: 480,
        files: const [],
      ),
  ];

  @override
  Future<TorrentListingItem> crateApiStreamListTorrentFiles({required String magnetOrPath}) async =>
      const TorrentListingItem(
        name: 'Sintel',
        files: [TorrentFileItem(index: 0, path: 'Sintel.mkv', size: 24 * 1024 * 1024 * 1024)],
      );

  @override
  List<String> crateApiDiscoverHiddenRecommendations() => const [];

  @override
  List<String> crateApiDiscoverNewEpisodesHidden() => const [];

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

void main() {
  setUpAll(loadRealFont);
  setUpAll(() => RustLib.initMock(api: _Torrents()));

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('$locale: a small window with large text', (tester) async {
      tester.platformDispatcher.localesTestValue = [locale];
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      final problems = <String>[];
      final router = await pumpTitleApp(
        tester,
        UiMode.desktop,
        feedError: Exception('dns error'),
        sources: Completer<SourceResultsItem>().future,
        extra: <Override>[
          uiModeProvider.overrideWithValue(UiMode.desktop),
          usesTmdbProvider.overrideWithValue(true),
          browseProvider.overrideWith2(_Browse.new),
        ],
      );

      Future<void> check(String page) async {
        for (final window in _windows) {
          for (final scale in _scales) {
            tester.view.physicalSize = window;
            tester.platformDispatcher.textScaleFactorTestValue = scale;
            await settleTitles(tester);
            final bar = find.byWidgetPredicate((w) => w is DesktopDetailTopBar && w.title != null);
            if (bar.evaluate().isEmpty) continue;
            final name = find.descendant(of: bar, matching: find.text(tester.widget<DesktopDetailTopBar>(bar).title!));
            final buttons = find.descendant(of: bar, matching: find.byType(DesktopWindowIsland));
            final gap = tester.getRect(buttons).left - tester.getRect(name).right;
            if (gap < 12) problems.add('$page at $window, text x$scale: ${gap.round()} px from its name to the X');
          }
          problems.addAll(
            await textProblemsOnPhones(
              tester,
              '$page, ${window.height.round()} high',
              phones: [for (final scale in _scales) (window.width, scale)],
              height: window.height,
              // Tests draw the outlined buttons there in a font twice as wide as the real ones.
              wholeWords: !page.startsWith('/downloads'),
              // The hint in the empty field, which the button beside it says too.
              byDesign: (text) => text == lookupAppLocalizations(locale).magnetInputHint,
            ),
          );
        }
        tester.view.physicalSize = const Size(1280, 1600);
        tester.platformDispatcher.textScaleFactorTestValue = 1;
        await settleTitles(tester);
      }

      for (final page in ['/home', '/movies', '/shows', '/favorites', '/watched', '/downloads']) {
        router.go(page);
        await settleTitles(tester);
        await check(page);
      }
      final l = lookupAppLocalizations(locale);
      await tester.enterText(find.byType(TextField), 'magnet:?');
      await tester.tap(find.text(l.inspectFiles));
      await settleTitles(tester);
      expect(find.text('Sintel.mkv'), findsOneWidget);
      await check('/downloads, with a list of files');
      router.go('/home');
      unawaited(router.push('/movie', extra: titleMovies.first));
      await settleTitles(tester);
      expect(find.text(l.searchingProviders), findsOneWidget);
      await check('/movie, while its sources load');
      router.pop();
      await settleTitles(tester);
      unawaited(router.push('/show', extra: titleShows.first));
      await settleTitles(tester);
      await check('/show, while its sources load');
      await finishTitles(tester);
      expect(problems.join('\n'), isEmpty);
    });
  }
}
