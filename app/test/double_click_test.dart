// The second click of a double-click on a poster lands on the page the first one opened.
// It must not press what is there, such as Mark watched.

import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:phoenix/app/double_click.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';

import 'support/clicks.dart';
import 'support/title_app.dart';
import 'support/tv_app.dart' show browsePage, tvMovies;

class _Library extends LibraryNotifier {
  final watched = <String>[];
  final favorites = <String>[];

  @override
  LibraryState build() => const LibraryState();

  @override
  Future<void> toggleWatched(LibraryEntry entry) async => watched.add(entry.id);

  @override
  Future<void> toggleFavorite(LibraryEntry entry) async => favorites.add(entry.id);
}

class _Browse extends BrowseNotifier {
  _Browse(super.query);

  @override
  Future<BrowsePage> build() async => browsePage(tvMovies(60));

  @override
  Future<void> loadMore() async {}
}

/// Milliseconds from click to click, around the 500 that Windows starts with.
const _within = [100, 200, 300, 325, 350, 400, 450, 490, 500];
const _apart = [550, 700];

void main() {
  late _Library library;
  setUp(() => library = _Library());

  Future<GoRouter> open(WidgetTester tester, UiMode mode, {int doubleClick = 500, String path = '/movies'}) async {
    systemDoubleClick(doubleClick);
    final router = await pumpTitleApp(
      tester,
      mode,
      rows: titleMovies,
      extra: <Override>[
        libraryProvider.overrideWith(() => library),
        browseProvider.overrideWith2(_Browse.new),
        yearsProvider.overrideWith((ref, kind) async => const []),
        genresProvider.overrideWith((ref, kind) async => const []),
        studiosProvider.overrideWith((ref, kind) async => const []),
      ],
    );
    if (path != '/home') {
      router.go(path);
      await settleTitles(tester);
    }
    return router;
  }

  /// Where [label] is on the page of a movie.
  Future<Offset> placeOf(WidgetTester tester, GoRouter router, String label) async {
    unawaited(router.push('/movie', extra: titleMovies.first));
    await settleTitles(tester);
    final at = tester.getCenter(find.text(label));
    router.pop();
    await settleTitles(tester);
    return at;
  }

  String page(GoRouter router) => router.routerDelegate.currentConfiguration.last.matchedLocation;

  group('on a poster of Movies, at the place of', () {
    for (final (label, changed) in [
      ('Mark watched', () => library.watched),
      ('Add to Favorites', () => library.favorites),
    ]) {
      for (final gap in [..._within, ..._apart]) {
        testWidgets('$label, $gap ms apart', (tester) async {
          final router = await open(tester, UiMode.desktop);
          final at = await placeOf(tester, router, label);
          await clicksAt(tester, at, gap: gap);
          expect(page(router), '/movie');
          expect(changed(), hasLength(gap > 500 ? 1 : 0));
          await finishTitles(tester);
        });
      }
    }

    testWidgets('Mark watched, on a computer set to slow double-clicks', (tester) async {
      final router = await open(tester, UiMode.desktop, doubleClick: 900);
      final at = await placeOf(tester, router, 'Mark watched');
      await clicksAt(tester, at, gap: 850);
      expect(library.watched, isEmpty);
      await finishTitles(tester);
    });

    testWidgets('Mark watched, on a computer set to quick double-clicks', (tester) async {
      final router = await open(tester, UiMode.desktop, doubleClick: 200);
      final at = await placeOf(tester, router, 'Mark watched');
      await clicksAt(tester, at, gap: 250);
      expect(library.watched, hasLength(1), reason: 'two clicks to this computer');
      await finishTitles(tester);
    });

    testWidgets('Mark watched, five times in a row', (tester) async {
      final router = await open(tester, UiMode.desktop);
      final at = await placeOf(tester, router, 'Mark watched');
      await clicksAt(tester, at, gap: 220, times: 5);
      expect(library.watched, isEmpty);
      await finishTitles(tester);
    });
  });

  testWidgets('anything else on the new page works at once', (tester) async {
    final router = await open(tester, UiMode.desktop);
    final favorite = await placeOf(tester, router, 'Add to Favorites');
    final watched = await placeOf(tester, router, 'Mark watched');
    await clickAt(tester, favorite);
    await tester.pump(const Duration(milliseconds: 60));
    expect(page(router), '/movie');
    await clickAt(tester, watched);
    expect(library.watched, hasLength(1));
    expect(library.favorites, isEmpty);
    await finishTitles(tester);
  });

  for (final gap in [120, 300, 450]) {
    testWidgets('on a title of More like this opens one title, $gap ms apart', (tester) async {
      final router = await open(tester, UiMode.desktop, path: '/home');
      unawaited(router.push('/movie', extra: titleMovies.first));
      await settleTitles(tester);
      await clicksAt(tester, const Offset(125, 780), gap: gap);
      await settleTitles(tester);
      expect(titleOnScreen(tester), 'Tears of Steel');
      await finishTitles(tester);
    });

    testWidgets('on Back leaves only the page, $gap ms apart', (tester) async {
      final router = await open(tester, UiMode.desktop);
      unawaited(router.push('/movie', extra: titleMovies.first));
      await settleTitles(tester);
      await clicksAt(tester, tester.getCenter(find.text('Back')), gap: gap);
      await settleTitles(tester);
      expect(page(router), '/movies', reason: 'Home is where Back was');
      await finishTitles(tester);
    });
  }

  testWidgets('quick clicks on Back go back one page each', (tester) async {
    final router = await open(tester, UiMode.desktop);
    for (final movie in titleMovies) {
      unawaited(router.push('/movie', extra: movie));
      await settleTitles(tester);
    }
    await clicksAt(tester, tester.getCenter(find.text('Back')), gap: 180);
    await settleTitles(tester);
    expect(titleOnScreen(tester), 'Sintel');
    await finishTitles(tester);
  });

  // Android's time, and a finger never hits the same spot twice.
  for (final gap in [100, 200, 300, 450]) {
    testWidgets('of a finger on a poster of a phone, $gap ms apart', (tester) async {
      await open(tester, UiMode.mobile, doubleClick: 300, path: '/home');
      // The first poster of a row of Home, and of More like this on its page.
      await clicksAt(
        tester,
        const Offset(75, 860),
        gap: gap,
        kind: PointerDeviceKind.touch,
        drift: const Offset(8, 12),
      );
      await settleTitles(tester);
      expect(titleOnScreen(tester), gap > 300 ? 'Tears of Steel' : 'Sintel');
      await finishTitles(tester);
    });
  }
}

/// The double-click time the computer is set to.
void systemDoubleClick(int ms) {
  debugDoubleClickTime = Duration(milliseconds: ms);
  addTearDown(() => debugDoubleClickTime = null);
}
