import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/tv/tv_keyboard.dart';

void main() {
  setUp(() => debugTvUiOverride = true);
  tearDown(() => debugTvUiOverride = null);

  Future<TextEditingController> pumpKeyboard(
    WidgetTester tester, {
    String text = '',
    VoidCallback? onDone,
    VoidCallback? onSystemKeyboard,
    List<String>? changes,
  }) async {
    tester.view.physicalSize = const Size(1920, 1080);
    tester.view.devicePixelRatio = 2;
    addTearDown(tester.view.reset);
    final controller = TextEditingController(text: text);
    addTearDown(controller.dispose);
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        actions: tvAppActions,
        home: Material(
          child: Align(
            alignment: Alignment.bottomCenter,
            child: TvKeyboard(
              controller: controller,
              label: 'Name',
              onDone: onDone ?? () {},
              onSystemKeyboard: onSystemKeyboard,
              onChanged: changes?.add,
            ),
          ),
        ),
      ),
    );
    await tester.pump();
    return controller;
  }

  Future<void> press(WidgetTester tester, LogicalKeyboardKey key) async {
    await tester.sendKeyEvent(key);
    await tester.pump();
  }

  testWidgets('every page has four rows of 11 keys; letters are QWERTY', (tester) async {
    for (final rows in TvKeyboard.pages.values) {
      expect(rows, hasLength(4));
      for (final row in rows) {
        expect(row.characters, hasLength(11), reason: row);
      }
    }
    final letters = TvKeyboard.pages[TvKeyboardPage.letters]!;
    expect(letters[1], startsWith('qwertyuiop'));
    expect(letters[2], startsWith('asdfghjkl'));
    expect(letters[3], startsWith('zxcvbnm'));
  });

  testWidgets('the remote starts on "q" and reaches the action row', (tester) async {
    final changes = <String>[];
    final controller = await pumpKeyboard(tester, changes: changes);
    await press(tester, LogicalKeyboardKey.select);
    expect(controller.text, 'q');
    // Down three times: a, z, then the action row (Shift under the first column).
    for (var i = 0; i < 3; i++) {
      await press(tester, LogicalKeyboardKey.arrowDown);
    }
    await press(tester, LogicalKeyboardKey.select); // Shift on
    await press(tester, LogicalKeyboardKey.arrowUp); // Z
    await press(tester, LogicalKeyboardKey.arrowUp); // A
    await press(tester, LogicalKeyboardKey.select);
    expect(controller.text, 'qA');
    expect(changes, ['q', 'qA']);
    expect(controller.selection, const TextSelection.collapsed(offset: 2));
  });

  testWidgets('Shift turns the letters upper case and back', (tester) async {
    final controller = await pumpKeyboard(tester);
    await tester.tap(find.bySemanticsLabel('Shift'));
    await tester.pump();
    expect(find.text('A'), findsOneWidget);
    await tester.tap(find.text('A'));
    await tester.tap(find.bySemanticsLabel('Shift'));
    await tester.pump();
    await tester.tap(find.text('b'));
    expect(controller.text, 'Ab');
  });

  testWidgets('the symbols and accents pages type their characters; abc goes back', (tester) async {
    final controller = await pumpKeyboard(tester, text: 'x');
    await tester.tap(find.text('#+='));
    await tester.pump();
    await tester.tap(find.text('/'));
    await tester.tap(find.text(':'));
    await tester.tap(find.text('abc'));
    await tester.pump();
    await tester.tap(find.text('àé'));
    await tester.pump();
    await tester.tap(find.text('é'));
    await tester.tap(find.text('abc'));
    await tester.pump();
    expect(find.text('z'), findsOneWidget);
    expect(controller.text, 'x/:é');
  });

  testWidgets('Delete removes one character, holding OK on it or Clear removes all', (tester) async {
    final controller = await pumpKeyboard(tester, text: 'héllo');
    await tester.tap(find.bySemanticsLabel('Delete'));
    expect(controller.text, 'héll');
    await tester.longPress(find.bySemanticsLabel('Delete'));
    expect(controller.text, '');

    controller.text = 'abc';
    await tester.tap(find.bySemanticsLabel('Clear'));
    expect(controller.text, '');
  });

  testWidgets('Space, Done and the TV keyboard key', (tester) async {
    var done = 0;
    var system = 0;
    final controller = await pumpKeyboard(
      tester,
      text: 'big',
      onDone: () => done++,
      onSystemKeyboard: () => system++,
    );
    await tester.tap(find.bySemanticsLabel('Space'));
    expect(controller.text, 'big ');
    await tester.tap(find.text('Done'));
    expect(done, 1);
    await tester.tap(find.bySemanticsLabel('TV keyboard'));
    expect(system, 1);
  });

  testWidgets('a hardware keyboard or the remote\'s number keys type too', (tester) async {
    final controller = await pumpKeyboard(tester);
    await tester.sendKeyEvent(LogicalKeyboardKey.digit7, character: '7');
    await tester.sendKeyEvent(LogicalKeyboardKey.keyQ, character: 'q');
    await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
    await tester.pump();
    expect(controller.text, '7');
    // The preview shows the text.
    expect(find.text('7'), findsWidgets);
    expect(find.text('Name'), findsOneWidget);
  });
}
