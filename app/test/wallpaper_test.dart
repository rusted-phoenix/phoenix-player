import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/ui/theme/phoenix_glass.dart';

void main() {
  testWidgets('The background can go back to a colour that still fades out', (tester) async {
    Future<void> show(Color tint) async {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: PhoenixWallpaper(tint: tint, child: const SizedBox()),
        ),
      );
      await tester.pump(const Duration(milliseconds: 100));
      expect(tester.takeException(), isNull);
    }

    const red = Color(0xFF331111);
    const blue = Color(0xFF111133);
    for (final tint in [red, blue, red, blue, red]) {
      await show(tint);
    }
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
  });
}
