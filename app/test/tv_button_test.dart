import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart';

void main() {
  tearDown(() => debugTvUiOverride = null);

  testWidgets('a button row that gains a labelled button does not squeeze it into an icon slot', (tester) async {
    // Details page: Trailer (or Start over) appears once the details load,
    // and the icon-only Favorite button's slot is reused by a labelled one.
    debugTvUiOverride = true;
    Widget row({required bool trailer}) => MaterialApp(
      localizationsDelegates: phoenixLocalizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      theme: phoenixTheme(),
      home: Scaffold(
        body: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            TvButton(icon: Icons.play_arrow_rounded, label: 'Play', onPressed: () {}),
            if (trailer) TvButton(icon: Icons.movie_outlined, label: 'Trailer', onPressed: () {}),
            TvButton(icon: Icons.favorite_border_rounded, tooltip: 'Add to Favorites', onPressed: () {}),
            TvButton(icon: Icons.check_circle_outline_rounded, tooltip: 'Mark watched', onPressed: () {}),
          ],
        ),
      ),
    );
    await tester.pumpWidget(row(trailer: false));
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pumpWidget(row(trailer: true));
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pump(const Duration(milliseconds: 300));
    expect(tester.takeException(), isNull);
    expect(tester.getSize(find.ancestor(of: find.text('Trailer'), matching: find.byType(AnimatedContainer))).width,
        greaterThan(TvButton.height));

    await tester.pumpWidget(row(trailer: false));
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pump(const Duration(milliseconds: 300));
    expect(tester.takeException(), isNull);
  });
}
