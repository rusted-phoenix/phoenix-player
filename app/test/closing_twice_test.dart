// A window that closes itself when its work is done closes only itself: not the page behind it
// when the user was faster, and not what was opened over it meanwhile.

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/close_own_route.dart';
import 'package:phoenix/features/accounts/application/accounts_providers.dart';
import 'package:phoenix/features/accounts/presentation/accounts_section.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/accounts.dart' as accounts_api;
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/frb_generated.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

class _Api implements RustLibApi {
  Completer<String>? signIn;
  Completer<SourcesImportSummary>? import;

  @override
  Future<accounts_api.TraktAuthStartItem> crateApiAccountsTraktStartDesktopAuth() async =>
      const accounts_api.TraktAuthStartItem(authorizeUrl: 'https://trakt.example.test/oauth', redirectUri: 'http://127.0.0.1');

  @override
  Future<String> crateApiAccountsTraktWaitDesktopAuth() => (signIn = Completer()).future;

  /// As the real one: the waiting sign-in ends with an error right away.
  @override
  void crateApiAccountsTraktCancelAuth() {
    signIn?.completeError(Exception('Trakt sign-in was cancelled'));
    signIn = null;
  }

  @override
  Future<SourcesImportSummary> crateApiSourcesImportSourcesJson({required String input}) =>
      (import = Completer()).future;

  @override
  dynamic noSuchMethod(Invocation invocation) => throw UnsupportedError('not mocked ${invocation.memberName}');
}

class _Settings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings();

  @override
  void reload({bool includeCatalog = false}) {}
}

Future<GlobalKey<NavigatorState>> _open(WidgetTester tester, Widget section) async {
  final navigator = GlobalKey<NavigatorState>();
  tester.view
    ..physicalSize = const Size(1000, 1400)
    ..devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      retry: (_, _) => null,
      overrides: [
        settingsProvider.overrideWith(_Settings.new),
        traktStatusProvider.overrideWith(
          (ref) async => const accounts_api.TraktStatusItem(
            configured: true,
            customKeys: true,
            hasBuildKeys: false,
            connected: false,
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
      child: MaterialApp(
        navigatorKey: navigator,
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: const Scaffold(body: Text('Home')),
      ),
    ),
  );
  unawaited(
    navigator.currentState!.push<void>(
      MaterialPageRoute(builder: (_) => Scaffold(body: SingleChildScrollView(child: Column(children: [const Text('The page'), section])))),
    ),
  );
  await tester.pumpAndSettle();
  return navigator;
}

void main() {
  final api = _Api();
  setUpAll(() => RustLib.initMock(api: api));
  setUp(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel('plugins.flutter.io/url_launcher'),
      (_) async => true,
    );
  });

  testWidgets('Cancel in the Trakt sign-in closes the sign-in, not Settings too', (tester) async {
    await _open(tester, const AccountsSettingsSection());
    final l = lookupAppLocalizations(const Locale('en'));
    await tester.tap(find.text(l.connectTrakt));
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.text(l.traktWaitingForBrowser), findsOneWidget);
    await tester.tap(find.text(l.cancel));
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(find.text(l.traktWaitingForBrowser), findsNothing);
    expect(find.text('The page'), findsOneWidget);
  });

  testWidgets('An import that ends while its window closes leaves Settings open', (tester) async {
    final navigator = await _open(tester, const SourcesSettingsSection());
    final l = lookupAppLocalizations(const Locale('en'));
    await tester.tap(find.text(l.importJsonUrl));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(EditableText).last, '{}');
    await tester.tap(find.text(l.import));
    await tester.pump(const Duration(milliseconds: 50));
    // Escape, and the answer comes while the window fades out.
    await navigator.currentState!.maybePop();
    await tester.pump(const Duration(milliseconds: 40));
    api.import!.complete(
      SourcesImportSummary(streamAddonsAdded: 1, subtitleAddonsAdded: 0, catalogUpdated: false, message: ''),
    );
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('The page'), findsOneWidget);
  });

  testWidgets('A page that closes itself takes nothing opened over it', (tester) async {
    late BuildContext player;
    final router = GoRouter(
      routes: [
        GoRoute(path: '/', builder: (_, _) => const Scaffold(body: Text('Home'))),
        GoRoute(
          path: '/player',
          builder: (context, _) => Builder(
            builder: (context) {
              player = context;
              return const Scaffold(body: Text('Player'));
            },
          ),
        ),
        GoRoute(path: '/downloads', builder: (_, _) => const Scaffold(body: Text('Downloads'))),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(MaterialApp.router(routerConfig: router));
    var closed = false;
    unawaited(router.push('/player').then((_) => closed = true));
    await tester.pumpAndSettle();
    unawaited(router.push('/downloads'));
    await tester.pumpAndSettle();
    closeOwnRoute(player);
    await tester.pumpAndSettle();
    expect(find.text('Downloads'), findsOneWidget);
    expect(closed, isTrue);
    router.pop();
    await tester.pumpAndSettle();
    expect(find.text('Home'), findsOneWidget);
    expect(find.text('Player'), findsNothing);

    // What the page itself had open goes with it.
    unawaited(router.push('/player'));
    await tester.pumpAndSettle();
    final picked = showDialog<int>(context: player, builder: (_) => const Dialog(child: Text('Cast to')));
    await tester.pumpAndSettle();
    closeOwnRoute(player);
    await tester.pumpAndSettle();
    expect(await picked, isNull);
    expect(find.text('Cast to'), findsNothing);
    expect(find.text('Player'), findsNothing);
    expect(find.text('Home'), findsOneWidget);
  });
}
