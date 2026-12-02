import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/top_route.dart';
import 'package:phoenix/ui/desktop/desktop_drop_host.dart';

/// What the macOS window sends when a menu bar item is clicked.
Future<void> _menu(WidgetTester tester, String method) async {
  await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
    kMacMenuChannel.name,
    kMacMenuChannel.codec.encodeMethodCall(MethodCall(method)),
    (_) {},
  );
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('menu bar Settings… opens Settings, Find… goes to the searchable catalog', (tester) async {
    Widget page(String name) => Scaffold(body: Text(name));
    final router = GoRouter(
      initialLocation: '/home',
      routes: [
        GoRoute(path: '/home', builder: (_, _) => page('home')),
        GoRoute(path: '/movies', builder: (_, _) => page('movies')),
        GoRoute(path: '/settings', builder: (_, _) => page('settings')),
        GoRoute(path: '/player', builder: (_, _) => page('player')),
      ],
    );
    addTearDown(router.dispose);
    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp.router(
          routerConfig: router,
          builder: (context, child) => DesktopDropHost(router: router, enabled: true, child: child!),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('home'), findsOneWidget);

    await _menu(tester, 'openSettings');
    expect(find.text('settings'), findsOneWidget);
    expect(topRoutePath(router), '/settings');

    // Again while Settings is open: no second copy on the stack.
    await _menu(tester, 'openSettings');
    router.pop();
    await tester.pumpAndSettle();
    expect(find.text('home'), findsOneWidget);
    expect(router.canPop(), isFalse);

    // The player (pushed) ignores menu commands, like the shortcuts.
    unawaited(router.push('/player'));
    await tester.pumpAndSettle();
    expect(topRoutePath(router), '/player');
    await _menu(tester, 'openSettings');
    expect(find.text('settings'), findsNothing);
    router.pop();
    await tester.pumpAndSettle();

    router.go('/home');
    await tester.pumpAndSettle();
    await _menu(tester, 'focusSearch');
    expect(router.routerDelegate.currentConfiguration.uri.path, '/movies');
  });
}
