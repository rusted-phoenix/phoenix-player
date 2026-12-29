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

  Future<void> pumpActionRow(WidgetTester tester, double width, {double text = 1}) => tester.pumpWidget(
    MediaQuery(
      data: MediaQueryData(textScaler: TextScaler.linear(text)),
      child: Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: width,
            child: const SettingsActionRow(
              // Fills the width it is offered, like wrapping text would.
              text: SizedBox(key: Key('text'), width: double.infinity, height: 40),
              actions: [
                SizedBox(key: Key('a'), width: 110, height: 36),
                SizedBox(key: Key('b'), width: 190, height: 36),
              ],
            ),
          ),
        ),
      ),
    ),
  );

  testWidgets('Settings buttons sit beside the text on wide screens', (tester) async {
    await pumpActionRow(tester, 800);
    final text = tester.getRect(find.byKey(const Key('text')));
    final a = tester.getRect(find.byKey(const Key('a')));
    final b = tester.getRect(find.byKey(const Key('b')));
    expect(a.top, text.top + 2);
    expect(a.left, greaterThan(text.right));
    expect(b.left, a.right + 8);
    expect(text.width, 800 - 16 - 110 - 8 - 190);
  });

  testWidgets('Settings buttons go under the text on phones, not squeezing it', (tester) async {
    await pumpActionRow(tester, 343);
    final text = tester.getRect(find.byKey(const Key('text')));
    final a = tester.getRect(find.byKey(const Key('a')));
    final b = tester.getRect(find.byKey(const Key('b')));
    expect(text.width, 343);
    expect(a.top, greaterThan(text.bottom));
    expect(a.left, 0);
    // Natural widths, side by side while they fit.
    expect(a.width, 110);
    expect(b.left, a.right + 8);
  });

  testWidgets('Settings buttons go under the text when large text makes them wide', (tester) async {
    for (final (scale, below) in [(1.0, false), (1.25, false), (2.0, true)]) {
      await pumpActionRow(tester, 600, text: scale);
      final text = tester.getRect(find.byKey(const Key('text')));
      final a = tester.getRect(find.byKey(const Key('a')));
      expect(a.top > text.bottom, below, reason: 'text size $scale');
    }
  });

  test('stacks only when the text would get less room than the control', () {
    const w = PhoenixMetrics.settingsDropdownWidth;
    expect(SettingsControlRow.stacks(w * 2 + 16), isFalse);
    expect(SettingsControlRow.stacks(w * 2 + 15), isTrue);
  });
}
