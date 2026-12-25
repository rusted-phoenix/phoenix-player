import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_home_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

/// Settings in memory that record the metadata source the user picks.
class _Settings extends SettingsNotifier {
  _Settings(this.source);

  final MetadataSourceChoice source;
  final picked = <MetadataSourceChoice>[];

  @override
  AppSettings build() => AppSettings(metadataSource: source);

  @override
  void setMetadataSource(MetadataSourceChoice source) => picked.add(source);
}

Future<void> _pump(WidgetTester tester, _Settings settings, {required bool builtIn}) async {
  tester.view.physicalSize = const Size(1440, 900);
  tester.view.devicePixelRatio = 1.0;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      retry: (_, _) => null,
      overrides: [
        homeFeedProvider.overrideWith((ref) async => throw Exception('catalog down')),
        settingsProvider.overrideWith(() => settings),
        tmdbBuiltInProvider.overrideWithValue(builtIn),
      ],
      child: MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: const Scaffold(body: DesktopHomeScreen()),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('a failed Home feed is retried once, then the screen shows', (tester) async {
    tester.view.physicalSize = const Size(1440, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    var loads = 0;
    // No test-wide retry override: the provider's own retry policy applies.
    await tester.pumpWidget(
      ProviderScope(
        overrides: [
          homeFeedProvider.overrideWith((ref) async {
            loads++;
            throw Exception('catalog down');
          }),
          settingsProvider.overrideWith(() => _Settings(MetadataSourceChoice.cinemeta)),
          tmdbBuiltInProvider.overrideWithValue(true),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: const Scaffold(body: DesktopHomeScreen()),
        ),
      ),
    );
    for (var i = 0; i < 60; i++) {
      await tester.pump(const Duration(seconds: 1));
    }
    expect(loads, 2, reason: 'one retry, not ten over a minute');
    expect(find.text('Metadata source is not responding'), findsOneWidget);
  });


  testWidgets('Legacy mode: Cinemeta down offers Retry, TMDB and Settings', (tester) async {
    final settings = _Settings(MetadataSourceChoice.cinemeta);
    await _pump(tester, settings, builtIn: true);

    expect(find.text('Metadata source is not responding'), findsOneWidget);
    expect(find.textContaining("Cinemeta isn't answering"), findsOneWidget);
    expect(find.text('Retry'), findsOneWidget);
    expect(find.text('Metadata source settings'), findsOneWidget);
    expect(find.textContaining('catalog down'), findsNothing, reason: 'no raw error text');

    await tester.tap(find.text('Use TMDB'));
    await tester.pump();
    expect(settings.picked, [MetadataSourceChoice.tmdb]);
  });

  testWidgets('Legacy mode without a built-in token offers no TMDB switch', (tester) async {
    await _pump(tester, _Settings(MetadataSourceChoice.cinemeta), builtIn: false);
    expect(find.textContaining("Cinemeta isn't answering"), findsOneWidget);
    expect(find.text('Use TMDB'), findsNothing);
  });

  testWidgets('TMDB mode: both sources down, no switch offered', (tester) async {
    await _pump(tester, _Settings(MetadataSourceChoice.tmdb), builtIn: true);
    expect(find.textContaining('Neither TMDB nor Cinemeta'), findsOneWidget);
    expect(find.text('Use TMDB'), findsNothing);
    expect(find.text('Retry'), findsOneWidget);
  });
}
