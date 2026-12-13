import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/player/presentation/player_screen.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

void main() {
  testWidgets('the Sync tab scrolls in the short panel of a phone on its side', (tester) async {
    double? scale;
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: Scaffold(
          body: Center(
            // The panel's body on a 780x360 phone, below its tabs.
            child: SizedBox(
              width: 356,
              height: 200,
              child: SyncAndStyleTab(
                delaySecs: 0,
                scale: 1,
                onChangeDelay: (_) {},
                onChangeScale: (s) => scale = s,
              ),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull, reason: 'no overflow');
    await tester.scrollUntilVisible(find.text('XL'), 50);
    await tester.tap(find.text('XL'));
    expect(scale, 1.5);
  });
}
