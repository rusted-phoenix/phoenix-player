import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/cast/presentation/cast_picker_dialog.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

void main() {
  testWidgets(
    'the cast picker lists devices without a Material warning, and picks one',
    (tester) async {
      tester.view.physicalSize = const Size(1280, 900);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      const tv = CastDeviceItem(
        id: 'chromecast:tv',
        name: 'Living Room TV',
        kind: 'chromecast',
        address: '192.168.1.50:8009',
        model: 'Smart TV Pro',
      );
      CastDeviceItem? picked;
      await tester.pumpWidget(
        MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () async => picked = await showCastPickerDialog(
                  context,
                  discover: () async => [tv],
                ),
                child: const Text('open'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('open'));
      await tester.pumpAndSettle();
      // A row on the dialog's tinted glass needs its own Material, or Flutter warns
      // ("ListTile background color or ink splashes may be invisible").
      expect(tester.takeException(), isNull);
      expect(find.text('Living Room TV'), findsOneWidget);
      await tester.tap(find.text('Living Room TV'));
      await tester.pumpAndSettle();
      expect(picked?.id, 'chromecast:tv');
    },
  );
}
