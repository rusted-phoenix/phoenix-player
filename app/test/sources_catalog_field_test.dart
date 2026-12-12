import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

/// Every Rust call fails (the app treats those as "use defaults").
class _NoApi implements RustLibApi {
  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

class _Settings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings(customCatalogAddon: 'https://cat-a.example.test');

  /// What the phone setup page's reload does after it changed the catalog.
  void changedElsewhere(String? catalog) => state = AppSettings(customCatalogAddon: catalog);
}

void main() {
  setUpAll(() => RustLib.initMock(api: _NoApi()));

  testWidgets('the catalog field follows a catalog changed elsewhere', (tester) async {
    tester.view.physicalSize = const Size(1280, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final settings = _Settings();

    await tester.pumpWidget(
      ProviderScope(
        overrides: [settingsProvider.overrideWith(() => settings)],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: const Scaffold(
            body: SingleChildScrollView(padding: EdgeInsets.all(24), child: SourcesSettingsSection()),
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('https://cat-a.example.test'), findsWidgets);

    settings.changedElsewhere('https://cat-b.example.test');
    await tester.pumpAndSettle();
    expect(find.text('https://cat-a.example.test'), findsNothing);

    // Back to the built-in catalog: the field empties.
    settings.changedElsewhere(null);
    await tester.pumpAndSettle();
    expect(find.text('https://cat-b.example.test'), findsNothing);
  });
}
