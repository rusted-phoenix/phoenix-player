import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

/// Answers only the import call; every other Rust call fails (the settings
/// store already treats those failures as "use defaults").
class _ImportOnlyApi implements RustLibApi {
  _ImportOnlyApi(this.summary);

  final SourcesImportSummary summary;

  @override
  Future<SourcesImportSummary> crateApiSourcesImportSourcesJson({required String input}) async =>
      summary;

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

void main() {
  setUpAll(() {
    RustLib.initMock(
      api: _ImportOnlyApi(
        const SourcesImportSummary(
          streamAddonsAdded: 2,
          subtitleAddonsAdded: 0,
          catalogUpdated: true,
          message: '',
        ),
      ),
    );
  });

  testWidgets('importing a JSON config closes the dialog and shows the summary', (tester) async {
    tester.view.physicalSize = const Size(1280, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);

    final container = ProviderContainer();
    addTearDown(container.dispose);

    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: const Scaffold(
            body: SingleChildScrollView(
              padding: EdgeInsets.all(24),
              child: SourcesSettingsSection(),
            ),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();

    await tester.tap(find.text('Import JSON / URL'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField).last, '{"stream_addons": []}');
    final keyboard = tester.testTextInput.setClientArgs!;
    expect(keyboard['autocorrect'], isFalse);
    expect(keyboard['smartQuotesType'], '0', reason: 'curly quotes are no JSON');
    await tester.tap(find.text('Import'));
    await tester.pumpAndSettle();

    expect(tester.takeException(), isNull);
    expect(find.text('Import sources from JSON or URL'), findsNothing);
    expect(find.text('Imported 2 sources and updated the catalog.'), findsOneWidget);
  });
}
