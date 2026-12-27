// What fades from one title to the next (the TV's big heading and its picture, the heading over a
// list) when the user goes back before the first one has faded out.

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/ui/tv/tv_home_screen.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart';

import 'support/title_app.dart';

void main() {
  setUpAll(loadRealFont);

  /// Right, left, right, left, faster than the fade.
  Future<void> toAndFro(WidgetTester tester) async {
    for (final key in [
      LogicalKeyboardKey.arrowRight,
      LogicalKeyboardKey.arrowLeft,
      LogicalKeyboardKey.arrowRight,
      LogicalKeyboardKey.arrowLeft,
    ]) {
      await tester.sendKeyEvent(key);
      await tester.pump(const Duration(milliseconds: 40));
      expect(tester.takeException(), isNull);
    }
    await settleTitles(tester);
    expect(tester.takeException(), isNull);
  }

  testWidgets('TV Home: the heading of the title the remote comes back to', (tester) async {
    await pumpTitleApp(tester, UiMode.tv, rows: titleMovies);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await settleTitles(tester);
    await toAndFro(tester);
    expect(find.byType(TvHomeScreen), findsOneWidget);
    await finishTitles(tester);
  });

  testWidgets('TV: the heading over Favorites', (tester) async {
    final router = await pumpTitleApp(tester, UiMode.tv, rows: titleMovies, extra: [libraryProvider.overrideWith(_Saved.new)]);
    router.go('/favorites');
    await settleTitles(tester);
    await toAndFro(tester);
    await finishTitles(tester);
  });

  testWidgets('TV: the big picture behind the heading', (tester) async {
    for (final url in ['a', 'b', 'a', 'b', 'a']) {
      await tester.pumpWidget(
        Directionality(textDirection: TextDirection.ltr, child: TvHeroBackdrop(url: 'https://images.example.test/$url.jpg')),
      );
      await tester.pump(const Duration(milliseconds: 60));
      expect(tester.takeException(), isNull);
    }
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 1));
  });
}

class _Saved extends LibraryNotifier {
  @override
  LibraryState build() => LibraryState(favorites: {for (final m in titleMovies) m.imdbId: LibraryEntry.movie(m)});
}
