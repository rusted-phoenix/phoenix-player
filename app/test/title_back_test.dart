// Back from a title opened in More Like This or a collection returns to the
// title it was opened from, step by step up to the first page.

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/ui/desktop/desktop_media_card.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart' show TvCardRow;

import 'support/title_app.dart';

Future<void> _press(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyEvent(key);
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 400));
}

/// Whether the remote is on a card of the row of titles (not of the episodes).
bool _onTitleCard() {
  final focus = FocusManager.instance.primaryFocus;
  if (focus?.debugLabel != 'tv-row-card') return false;
  final row = focus!.context?.findAncestorWidgetOfExactType<TvCardRow>()?.title;
  return row == 'More like this' || (row?.contains('Open Movies') ?? false);
}

/// Opens [title] from the row of titles at the bottom of the page: a tap, or
/// the remote on TV, where it is the [index]th card.
Future<void> _open(WidgetTester tester, UiMode mode, String title, {required int index}) async {
  if (mode == UiMode.tv) {
    for (var i = 0; i < 8 && !_onTitleCard(); i++) {
      await _press(tester, LogicalKeyboardKey.arrowDown);
    }
    expect(_onTitleCard(), isTrue, reason: 'Down reaches the row');
    for (var i = 0; i < index; i++) {
      await _press(tester, LogicalKeyboardKey.arrowRight);
    }
    await _press(tester, LogicalKeyboardKey.select);
  } else {
    await tester.tap(find.widgetWithText(mode == UiMode.desktop ? DesktopMediaCard : MobilePosterTile, title));
  }
  await settleTitles(tester);
}

/// The Back button of the page, or of the remote on TV.
Future<void> _back(WidgetTester tester, UiMode mode) async {
  switch (mode) {
    case UiMode.tv:
      await tester.binding.handlePopRoute();
    case UiMode.desktop:
      await tester.tap(find.text('Back'));
    case UiMode.mobile:
      await tester.tap(find.byTooltip('Back'));
  }
  await settleTitles(tester);
}

void main() {
  setUpAll(loadRealFont);

  for (final mode in UiMode.values) {
    group('${mode.name}:', () {
      testWidgets('Back goes through the movies opened from More Like This', (tester) async {
        final router = await pumpTitleApp(tester, mode);
        unawaited(router.push('/movie', extra: titleMovies[0]));
        await settleTitles(tester);
        await _open(tester, mode, 'Tears of Steel', index: 0);
        expect(titleOnScreen(tester), 'Tears of Steel');
        await _open(tester, mode, 'Big Buck Bunny', index: 1);
        expect(titleOnScreen(tester), 'Big Buck Bunny');

        await _back(tester, mode);
        expect(titleOnScreen(tester), 'Tears of Steel');
        await _back(tester, mode);
        expect(titleOnScreen(tester), 'Sintel');
        await _back(tester, mode);
        expect(titleOnScreen(tester), 'Home');
        await finishTitles(tester);
      });

      testWidgets('Back returns to the movie whose collection was used', (tester) async {
        final router = await pumpTitleApp(tester, mode, collection: true);
        unawaited(router.push('/movie', extra: titleMovies[0]));
        await settleTitles(tester);
        await _open(tester, mode, 'Big Buck Bunny', index: 1);
        expect(titleOnScreen(tester), 'Big Buck Bunny');

        await _back(tester, mode);
        expect(titleOnScreen(tester), 'Sintel');
        await _back(tester, mode);
        expect(titleOnScreen(tester), 'Home');
        await finishTitles(tester);
      });

      testWidgets('Back goes through the series opened from More Like This', (tester) async {
        final router = await pumpTitleApp(tester, mode);
        unawaited(router.push('/show', extra: titleShows[0]));
        await settleTitles(tester);
        await _open(tester, mode, 'Sister Series', index: 0);
        expect(titleOnScreen(tester), 'Sister Series');
        await _open(tester, mode, 'Distant Series', index: 1);
        expect(titleOnScreen(tester), 'Distant Series');

        await _back(tester, mode);
        expect(titleOnScreen(tester), 'Sister Series');
        await _back(tester, mode);
        expect(titleOnScreen(tester), 'Mini Series');
        await _back(tester, mode);
        expect(titleOnScreen(tester), 'Home');
        await finishTitles(tester);
      });
    });
  }

  testWidgets('tv: Back highlights the poster that was opened', (tester) async {
    final router = await pumpTitleApp(tester, UiMode.tv);
    unawaited(router.push('/movie', extra: titleMovies[0]));
    await settleTitles(tester);
    await _open(tester, UiMode.tv, 'Big Buck Bunny', index: 1);
    expect(titleOnScreen(tester), 'Big Buck Bunny');

    await _back(tester, UiMode.tv);
    expect(titleOnScreen(tester), 'Sintel');
    expect(_onTitleCard(), isTrue);
    // OK opens the same title again.
    await _press(tester, LogicalKeyboardKey.select);
    await settleTitles(tester);
    expect(titleOnScreen(tester), 'Big Buck Bunny');
    await finishTitles(tester);
  });
}
