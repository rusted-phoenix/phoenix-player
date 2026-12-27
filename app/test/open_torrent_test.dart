import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/top_route.dart';
import 'package:phoenix/features/downloads/application/drop_providers.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/desktop/desktop_drop_host.dart';
import 'package:phoenix/ui/desktop/window_chrome.dart';

void main() {
  // Alt+F4 or the taskbar: a player has to hear of it and save the position.
  testWidgets('a window closed from outside closes the app like its own button', (tester) async {
    var closed = 0;
    final router = GoRouter(routes: [GoRoute(path: '/', builder: (_, _) => const SizedBox())]);
    addTearDown(router.dispose);
    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, child) =>
              DesktopDropHost(router: router, enabled: true, close: () => closed++, child: child!),
        ),
      ),
    );
    await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      kOpenChannel.name,
      kOpenChannel.codec.encodeMethodCall(const MethodCall('close')),
      (_) {},
    );
    expect(closed, 1);
  });

  // A start of the app meanwhile must not take the closing window for an open one.
  testWidgets('the window hears that the app closes', (tester) async {
    final calls = <String>[];
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(kOpenChannel, (call) async {
      calls.add(call.method);
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(kOpenChannel, null));
    closeDesktopApp();
    await tester.pump();
    expect(calls, ['closing']);
  });

  // What the Windows window sends when a second start was given a file.
  testWidgets('a torrent file opened while the app runs opens in Downloads', (tester) async {
    Widget page(String name) => Scaffold(body: Text(name));
    final router = GoRouter(
      initialLocation: '/home',
      routes: [
        for (final name in ['home', 'player', 'downloads'])
          GoRoute(path: '/$name', builder: (_, _) => page(name)),
      ],
    );
    addTearDown(router.dispose);
    final container = ProviderContainer();
    addTearDown(container.dispose);

    Future<void> open(List<Object?>? arguments, {String method = 'open'}) async {
      await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
        kOpenChannel.name,
        kOpenChannel.codec.encodeMethodCall(MethodCall(method, arguments)),
        (_) {},
      );
      await tester.pumpAndSettle();
    }

    final others = <List<String>>[];
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, child) =>
              DesktopDropHost(router: router, enabled: true, open: others.add, child: child!),
        ),
      ),
    );
    await tester.pumpAndSettle();

    await open(null);
    await open([r'C:\films\sintel.torrent'], method: 'other');
    expect(topRoutePath(router), '/home');
    expect(others, isEmpty);

    // Whatever else a start can be asked for.
    await open(['--open-movie', 'tt0000101']);
    expect(others.single, ['--open-movie', 'tt0000101']);
    expect(topRoutePath(router), '/home');

    // A film that plays stays open below.
    router.push<void>('/player').ignore();
    await tester.pumpAndSettle();
    await open([r'C:\films\sintel.torrent', r'C:\films\other.torrent']);
    expect(topRoutePath(router), '/downloads');
    expect(container.read(droppedTorrentProvider)!.path, r'C:\films\sintel.torrent');

    // One page, however many files.
    await open([r'C:\films\Tränen aus Stahl.torrent']);
    expect(container.read(droppedTorrentProvider)!.path, r'C:\films\Tränen aus Stahl.torrent');
    router.pop();
    await tester.pumpAndSettle();
    expect(topRoutePath(router), '/player');
  });
}
