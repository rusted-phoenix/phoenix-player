import 'dart:io' show Platform;
import 'dart:ui' show AppExitResponse, AppExitType;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/desktop/window_chrome.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

/// Records the wish to leave; the usual test binding drops it.
class _ExitBinding extends AutomatedTestWidgetsFlutterBinding {
  final exits = <AppExitType>[];

  @override
  Future<AppExitResponse> exitApplication(AppExitType exitType, [int exitCode = 0]) async {
    exits.add(exitType);
    return AppExitResponse.cancel;
  }
}

void main() {
  final binding = _ExitBinding();

  // The window package's own close() destroys the window, and the engine with
  // it, while the call is still running: Flutter then aborts the process.
  testWidgets('the Close button leaves the app through Flutter', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: const Material(child: Center(child: DesktopWindowButtons())),
      ),
    );
    await tester.tap(find.byTooltip('Close'));
    await tester.pump();
    expect(binding.exits, [AppExitType.cancelable]);
  }, skip: !Platform.isWindows && !Platform.isLinux); // macOS has its own buttons.
}
