import 'package:flutter/foundation.dart' show TargetPlatform, debugDefaultTargetPlatformOverride;
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/shortcut_keys.dart';
import 'package:phoenix/l10n/app_localizations_en.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/desktop/desktop_shortcuts_dialog.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

void main() {
  final l = AppLocalizationsEn();

  tearDown(() => debugDefaultTargetPlatformOverride = null);

  test('macOS writes shortcuts with ⌘ and ⇧, Windows with Ctrl+ and Shift', () {
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    expect(usesCommandKey, isTrue);
    expect(shortcutLabel(l, 'F'), '⌘F');
    expect(shortcutCaps(shortcutModifierLabel(l), [',']), ['⌘', ',']);
    expect(shiftKeyLabel(l), '⇧');
    expect(l.shellSettingsTooltip(shortcutLabel(l, ',')), 'Settings (⌘,)');

    debugDefaultTargetPlatformOverride = TargetPlatform.windows;
    expect(usesCommandKey, isFalse);
    expect(shortcutLabel(l, 'F'), 'Ctrl+F');
    expect(shortcutCaps(shortcutModifierLabel(l), [',']), ['Ctrl', '+', ',']);
    expect(shiftKeyLabel(l), 'Shift');
    expect(l.shellSettingsTooltip(shortcutLabel(l, ',')), 'Settings (Ctrl+,)');
  });

  testWidgets('only ⌘ counts as the shortcut modifier on macOS, only Ctrl on Windows', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    expect(isShortcutModifierPressed(), isFalse, reason: 'Ctrl+F moves the cursor on macOS');
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.metaLeft);
    expect(isShortcutModifierPressed(), isTrue);

    debugDefaultTargetPlatformOverride = TargetPlatform.windows;
    expect(isShortcutModifierPressed(), isFalse, reason: 'the Windows key belongs to the system');
    await tester.sendKeyUpEvent(LogicalKeyboardKey.metaLeft);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    expect(isShortcutModifierPressed(), isTrue);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    debugDefaultTargetPlatformOverride = null;
  });

  testWidgets('AltGr, which Windows reports as Ctrl with Alt, types letters and is no shortcut', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.windows;
    await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.altRight);
    expect(isShortcutModifierPressed(), isFalse, reason: 'AltGr+S is ś on a Polish keyboard');
    await tester.sendKeyUpEvent(LogicalKeyboardKey.altRight);
    expect(isShortcutModifierPressed(), isTrue);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
    debugDefaultTargetPlatformOverride = null;
  });

  testWidgets('the shortcuts dialog shows ⌘ keys on macOS', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    tester.view.physicalSize = const Size(1280, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: Builder(
          builder: (ctx) => Scaffold(
            body: ElevatedButton(
              onPressed: () => showKeyboardShortcutsDialog(ctx),
              child: const Text('Open Shortcuts'),
            ),
          ),
        ),
      ),
    );
    await tester.tap(find.text('Open Shortcuts'));
    await tester.pumpAndSettle();

    // Search, Settings and the 10-minute seek.
    expect(find.text('⌘'), findsNWidgets(3));
    expect(find.text('⇧'), findsOneWidget);
    expect(find.text('Ctrl'), findsNothing);
    expect(find.text('+'), findsNothing);
    debugDefaultTargetPlatformOverride = null;
  });
}
