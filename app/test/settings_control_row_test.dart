import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/ui/desktop/desktop_settings_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

void main() {
  Future<void> pumpRow(WidgetTester tester, double width) => tester.pumpWidget(
    Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: width,
          child: const SettingsControlRow(
            text: SizedBox(key: Key('text'), height: 40),
            control: SizedBox(key: Key('control'), height: 40),
          ),
        ),
      ),
    ),
  );

  testWidgets('Settings dropdowns sit beside the text on wide screens', (tester) async {
    await pumpRow(tester, 800);
    final text = tester.getRect(find.byKey(const Key('text')));
    final control = tester.getRect(find.byKey(const Key('control')));
    expect(control.width, PhoenixMetrics.settingsDropdownWidth);
    expect(control.top, text.top);
    expect(control.left, greaterThan(text.right));
  });

  testWidgets('Settings dropdowns go full width under the text on phones', (tester) async {
    // A 411 dp phone: 16 dp page margins and 18 dp row padding leave 343 dp.
    await pumpRow(tester, 343);
    final text = tester.getRect(find.byKey(const Key('text')));
    final control = tester.getRect(find.byKey(const Key('control')));
    expect(text.width, 343);
    expect(control.width, 343);
    expect(control.top, greaterThan(text.bottom));
  });

  test('stacks only when the text would get less room than the control', () {
    const w = PhoenixMetrics.settingsDropdownWidth;
    expect(SettingsControlRow.stacks(w * 2 + 16), isFalse);
    expect(SettingsControlRow.stacks(w * 2 + 15), isTrue);
  });
}
