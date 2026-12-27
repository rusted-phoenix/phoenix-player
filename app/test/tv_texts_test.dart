// The TV app in every language with the text sizes a TV offers: no text of the app may be cut off
// on Home, in the lists, on a title's page and in Settings.

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';

import 'support/text_check.dart';
import 'support/title_app.dart';

/// Android TV's text sizes, on its 960 x 540 screen.
const _screens = [(960.0, 1.0), (960.0, 1.15), (960.0, 1.3)];

class _Watching extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => [
    WatchProgressItem(
      key: 'a',
      media: LibraryEntry.show(titleShows.first).stored,
      season: 1,
      episode: 1,
      positionSecs: 600,
      durationSecs: 7200,
      updatedAt: 0,
    ),
  ];
}

bool _isTitle(String text) =>
    titleMovies.any((m) => text.startsWith(m.title)) || titleShows.any((s) => text.startsWith(s.title));

void main() {
  setUpAll(loadRealFont);

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('$locale: every text on a TV can be read whole', (tester) async {
      tester.platformDispatcher.localesTestValue = [locale];
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      final problems = <String>{};
      final router = await pumpTitleApp(
        tester,
        UiMode.tv,
        rows: titleMovies,
        watching: _Watching.new,
        extra: [usesTmdbProvider.overrideWithValue(true)],
      );

      Future<void> check(String page) async {
        problems.addAll(await textProblemsOnPhones(tester, page, phones: _screens, height: 540, byDesign: _isTitle));
        tester.platformDispatcher.textScaleFactorTestValue = 1;
        await settleTitles(tester);
      }

      Future<void> press(LogicalKeyboardKey key) async {
        await tester.sendKeyEvent(key);
        await tester.pump(const Duration(milliseconds: 400));
      }

      for (final page in ['/home', '/favorites', '/watched']) {
        router.go(page);
        await settleTitles(tester);
        await check(page);
      }
      unawaited(router.push('/movie', extra: titleMovies.first));
      await settleTitles(tester);
      await check('/movie');
      router.pop();
      await settleTitles(tester);
      unawaited(router.push('/show', extra: titleShows.first));
      await settleTitles(tester);
      await check('/show');
      router.pop();
      await settleTitles(tester);
      unawaited(router.push('/settings'));
      await settleTitles(tester);
      // Down the list of sections; each shows its rows beside it.
      for (var section = 0; section < 10; section++) {
        await check('/settings, section ${section + 1}');
        await press(LogicalKeyboardKey.arrowDown);
      }
      await finishTitles(tester);
      expect(problems, isEmpty);
    });
  }
}
