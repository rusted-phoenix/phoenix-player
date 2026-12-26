// The second click of a double-click on a poster lands on the page it opened.

import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';

import 'support/title_app.dart';

class _Library extends LibraryNotifier {
  _Library(this.marked);

  final List<String> marked;

  @override
  LibraryState build() => const LibraryState();

  @override
  Future<void> toggleWatched(LibraryEntry entry) async => marked.add(entry.id);
}

void main() {
  testWidgets('it does not press a button there', (tester) async {
    final marked = <String>[];
    final router = await pumpTitleApp(
      tester,
      UiMode.desktop,
      extra: [libraryProvider.overrideWith(() => _Library(marked))],
    );
    final movie = titleMovies.first;
    unawaited(router.push('/movie', extra: movie));
    await tester.pump(const Duration(milliseconds: 16));
    await tester.pump(const Duration(milliseconds: 16));
    Future<void> click() => tester.tapAt(tester.getCenter(find.text('Mark watched')));

    // From the first click on: quick, normal and slow double-clicks.
    for (final gap in [60, 100, 100]) {
      await tester.pump(Duration(milliseconds: gap));
      await click();
      await tester.pump();
      expect(marked, isEmpty);
    }
    await tester.pump(const Duration(milliseconds: 100));
    await click();
    await tester.pump();
    expect(marked, [movie.imdbId], reason: 'a click of its own');
    await finishTitles(tester);
  });
}
