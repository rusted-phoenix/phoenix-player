import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart' show UiMode, uiModeProvider;
import 'package:phoenix/features/search/application/search_session.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_keyboard.dart';

import 'support/search_backend.dart';
import 'support/tv_app.dart';

void main() {
  testWidgets('a TV keyboard is told not to correct what is searched for', (tester) async {
    await pumpTvApp(
      tester,
      path: '/search',
      extra: [
        uiModeProvider.overrideWithValue(UiMode.tv),
        searchBackendProvider.overrideWithValue(FakeSearchBackend()),
      ],
    );
    await pressTv(tester, remoteOk);
    await settleTv(tester);
    await tester.tap(find.descendant(of: find.byType(TvKeyboard), matching: find.byIcon(Icons.keyboard_alt_outlined)));
    await settleTv(tester);
    expect(tester.testTextInput.isVisible, isTrue);
    expect(tester.testTextInput.setClientArgs!['autocorrect'], isFalse, reason: '"severa" must not become "several"');
    await finishTv(tester);
  });

  testWidgets('addresses, keys and names in Settings are typed as they are', (tester) async {
    final controller = TextEditingController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(
      MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: Material(child: PhoenixTextField(controller: controller, hintText: 'https://addon.example.test')),
      ),
    );
    await tester.showKeyboard(find.byType(TextField));
    final keyboard = tester.testTextInput.setClientArgs!;
    expect(keyboard['autocorrect'], isFalse);
    // iOS: two hyphens and straight quotes stay what they are.
    expect(keyboard['smartDashesType'], '0');
    expect(keyboard['smartQuotesType'], '0');
  });
}
