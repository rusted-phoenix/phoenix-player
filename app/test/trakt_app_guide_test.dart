import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/accounts/application/accounts_providers.dart';
import 'package:phoenix/features/accounts/presentation/accounts_section.dart';
import 'package:phoenix/features/accounts/presentation/trakt_app_guide.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/accounts.dart' as accounts_api;
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

class _FakeApi implements RustLibApi {
  @override
  Future<accounts_api.TraktAuthStartItem> crateApiAccountsTraktStartMobileAuth() async =>
      const accounts_api.TraktAuthStartItem(
        authorizeUrl: 'https://trakt.example.test/authorize',
        redirectUri: 'phoenix://trakt/callback',
      );

  @override
  void crateApiAccountsTraktCancelAuth() {}

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked');
}

Widget _app(Widget body, {Locale locale = const Locale('en')}) => MaterialApp(
  locale: locale,
  localizationsDelegates: phoenixLocalizationsDelegates,
  supportedLocales: AppLocalizations.supportedLocales,
  theme: phoenixTheme(),
  home: Scaffold(body: SingleChildScrollView(child: body)),
);

/// Settings → Accounts with Trakt in the given state.
Widget _accounts({bool configured = false, bool connected = false}) => ProviderScope(
  overrides: [
    traktStatusProvider.overrideWith(
      (ref) async => accounts_api.TraktStatusItem(
        configured: configured,
        customKeys: configured,
        hasBuildKeys: false,
        connected: connected,
      ),
    ),
    openSubtitlesStatusProvider.overrideWith(
      (ref) async => const accounts_api.OpenSubtitlesStatusItem(
        configured: false,
        customApiKey: false,
        hasBuildKey: false,
        signedIn: false,
        vip: false,
        allowedDownloads: 0,
      ),
    ),
  ],
  child: _app(const AccountsSettingsSection()),
);

void main() {
  setUpAll(() => RustLib.initMock(api: _FakeApi()));

  testWidgets('copies both redirect URIs at once', (tester) async {
    String? copied;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') copied = (call.arguments as Map)['text'] as String;
      return null;
    });
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null));
    await tester.pumpWidget(_app(const TraktAppGuide(clientIdField: SizedBox())));

    expect(find.text('http://127.0.0.1:43821/trakt/callback'), findsOneWidget);
    expect(find.text('phoenix://trakt/callback'), findsOneWidget);
    await tester.tap(find.text('Copy both lines'));
    await tester.pump();
    expect(copied, 'http://127.0.0.1:43821/trakt/callback\nphoenix://trakt/callback');
    expect(find.text('Copied'), findsOneWidget);
    await tester.pump(const Duration(seconds: 2));
    expect(find.text('Copy both lines'), findsOneWidget);
  });

  testWidgets('opens the page with your apps', (tester) async {
    final opened = <String>[];
    await tester.pumpWidget(
      _app(TraktAppGuide(clientIdField: const SizedBox(), openUrl: (url) async => opened.add(url))),
    );
    await tester.tap(find.text('Open Trakt'));
    expect(opened, ['https://developer.trakt.tv/apps']);
  });

  testWidgets('fits a narrow phone in every language', (tester) async {
    tester.view
      ..physicalSize = const Size(320, 700)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    for (final locale in AppLocalizations.supportedLocales) {
      await tester.pumpWidget(
        _app(
          Padding(
            padding: const EdgeInsets.all(48),
            child: TraktAppGuide(key: ValueKey(locale), clientIdField: const SizedBox()),
          ),
          locale: locale,
        ),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull, reason: '$locale');
      // "Both lines" must look like two lines.
      for (final uri in traktRedirectUris) {
        expect(tester.getSize(find.text(uri)).height, lessThan(24), reason: '$locale: $uri');
      }
      // Trakt's site is in English: its button names stay as they are there.
      for (final name in ['Connect GitHub', 'Create app', 'Redirect URIs', 'Client ID']) {
        expect(find.textContaining(name), findsWidgets, reason: '$locale: $name');
      }
    }
  });

  testWidgets('the steps show until a Client ID is saved, and again when editing it', (tester) async {
    await tester.pumpWidget(_accounts());
    await tester.pumpAndSettle();
    expect(find.byType(TraktAppGuide), findsOneWidget);
    expect(
      find.descendant(of: find.byType(TraktAppGuide), matching: find.byType(PhoenixTextField)),
      findsOneWidget,
      reason: 'the Client ID goes in where the last step says so',
    );

    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(_accounts(configured: true));
    await tester.pumpAndSettle();
    expect(find.byType(TraktAppGuide), findsNothing);
    await tester.tap(find.text('Edit Client ID'));
    await tester.pumpAndSettle();
    expect(find.byType(TraktAppGuide), findsOneWidget);

    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(_accounts(configured: true, connected: true));
    await tester.pumpAndSettle();
    expect(find.byType(TraktAppGuide), findsNothing);
  });

  testWidgets('iPhone: closing the sign-in sheet leaves the help on screen', (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
    const channel = MethodChannel('app.phoenix.player/auth');
    // Trakt's error page covers the app: its Cancel is the only way out.
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'webAuth') throw PlatformException(code: 'CANCELLED');
      return null;
    });
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, null));
    await tester.pumpWidget(_accounts(configured: true));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Connect Trakt'));
    await tester.pumpAndSettle();
    expect(find.textContaining('Does Trakt show an error?'), findsOneWidget);
    expect(find.byType(CircularProgressIndicator), findsNothing);

    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(find.textContaining('Does Trakt show an error?'), findsNothing);
    expect(find.text('Edit Client ID'), findsOneWidget, reason: 'Settings is still open');
    debugDefaultTargetPlatformOverride = null;
  });
}
