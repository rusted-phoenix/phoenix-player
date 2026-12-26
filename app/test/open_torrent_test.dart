import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/top_route.dart';
import 'package:phoenix/features/downloads/application/drop_providers.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/desktop/desktop_drop_host.dart';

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

    Future<void> open(Object? file, {String method = 'openTorrent'}) async {
      await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
        kOpenChannel.name,
        kOpenChannel.codec.encodeMethodCall(MethodCall(method, file)),
        (_) {},
      );
      await tester.pumpAndSettle();
    }

    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp.router(
          routerConfig: router,
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          builder: (context, child) => DesktopDropHost(router: router, enabled: true, child: child!),
        ),
      ),
    );
    await tester.pumpAndSettle();

    await open(null);
    await open(r'C:\films\sintel.torrent', method: 'other');
    expect(topRoutePath(router), '/home');

    // A film that plays stays open below.
    router.push<void>('/player').ignore();
    await tester.pumpAndSettle();
    await open(r'C:\films\sintel.torrent');
    expect(topRoutePath(router), '/downloads');
    expect(container.read(droppedTorrentProvider)!.path, r'C:\films\sintel.torrent');

    // One page, however many files.
    await open(r'C:\films\Tränen aus Stahl.torrent');
    expect(container.read(droppedTorrentProvider)!.path, r'C:\films\Tränen aus Stahl.torrent');
    router.pop();
    await tester.pumpAndSettle();
    expect(topRoutePath(router), '/player');
  });
}
