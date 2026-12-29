// A saved movie is looked up before its page opens. The page only opens while
// the user still waits for it, and once.

import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart' show openLibraryEntry;
import 'package:phoenix/ui/desktop/desktop_home_screen.dart' show DesktopHomeScreen;

import 'support/title_app.dart';

class _Api implements RustLibApi {
  final asked = <String, List<Completer<MovieItem>>>{};

  void answer(MovieItem movie) {
    for (final waiting in asked.remove(movie.imdbId) ?? const <Completer<MovieItem>>[]) {
      waiting.complete(movie);
    }
  }

  @override
  Future<MovieItem> crateApiCatalogMovieDetail({required String imdbId}) {
    final waiting = Completer<MovieItem>();
    (asked[imdbId] ??= []).add(waiting);
    return waiting.future;
  }

  @override
  List<String> crateApiDiscoverHiddenRecommendations() => const [];

  @override
  List<String> crateApiDiscoverNewEpisodesHidden() => const [];

  @override
  dynamic noSuchMethod(Invocation invocation) => throw StateError('not mocked');
}

LibraryEntry _saved(MovieItem m) => LibraryEntry.fromStored(
  StoredMediaItem(imdbId: m.imdbId, isMovie: true, title: m.title, numSeasons: 0, addedAt: 0),
);

void main() {
  final api = _Api();
  setUpAll(() => RustLib.initMock(api: api));

  final [sintel, tears, _] = titleMovies;

  BuildContext home(WidgetTester tester) => tester.element(find.byType(DesktopHomeScreen));

  testWidgets('a saved movie opens once it is looked up', (tester) async {
    await pumpTitleApp(tester, UiMode.desktop);
    unawaited(openLibraryEntry(home(tester), _saved(sintel)));
    await settleTitles(tester);
    expect(titleOnScreen(tester), 'Home');
    api.answer(sintel);
    await settleTitles(tester);
    expect(titleOnScreen(tester), 'Sintel');
    await finishTitles(tester);
  });

  testWidgets('a second click does not open it twice', (tester) async {
    final router = await pumpTitleApp(tester, UiMode.desktop);
    unawaited(openLibraryEntry(home(tester), _saved(sintel)));
    unawaited(openLibraryEntry(home(tester), _saved(sintel)));
    api.answer(sintel);
    await settleTitles(tester);
    expect(titleOnScreen(tester), 'Sintel');
    router.pop();
    await settleTitles(tester);
    expect(titleOnScreen(tester), 'Home');
    await finishTitles(tester);
  });

  testWidgets('the title clicked last is the one that opens', (tester) async {
    final router = await pumpTitleApp(tester, UiMode.desktop);
    unawaited(openLibraryEntry(home(tester), _saved(sintel)));
    unawaited(openLibraryEntry(home(tester), _saved(tears)));
    api.answer(tears);
    await settleTitles(tester);
    api.answer(sintel);
    await settleTitles(tester);
    expect(titleOnScreen(tester), 'Tears of Steel');
    router.pop();
    await settleTitles(tester);
    expect(titleOnScreen(tester), 'Home');
    await finishTitles(tester);
  });

  testWidgets('it does not open over what the user went on to', (tester) async {
    final router = await pumpTitleApp(tester, UiMode.desktop);
    unawaited(openLibraryEntry(home(tester), _saved(sintel)));
    await tester.pump();
    router.go('/favorites');
    await settleTitles(tester);
    api.answer(sintel);
    await settleTitles(tester);
    expect(router.state.uri.path, '/favorites');
    await finishTitles(tester);
  });
}
