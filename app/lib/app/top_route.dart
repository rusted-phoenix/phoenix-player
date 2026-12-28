import 'dart:async';

import 'package:go_router/go_router.dart';

/// Path of the page on top, including pages opened with `push` (Settings,
/// Downloads, the player, details).
///
/// `routerDelegate.currentConfiguration.uri` is not enough: go_router leaves
/// it at the page underneath after a `push`, so checks like "is the player
/// open?" or "is Settings already open?" never matched.
String topRoutePath(GoRouter router) {
  final config = router.routerDelegate.currentConfiguration;
  if (config.matches.isEmpty) return config.uri.path;
  try {
    return router.state.matchedLocation;
  } catch (_) {
    return config.uri.path;
  }
}

/// Whether the player is the page on top.
bool playerOnTop(GoRouter router) {
  try {
    return topRoutePath(router).startsWith('/player');
  } catch (_) {
    return false;
  }
}

/// Pushes `/player` with [request] unless the player is already on top,
/// preventing duplicate player launches from rapid or concurrent triggers.
void openPlayer(GoRouter router, Object request) {
  if (playerOnTop(router)) return;
  unawaited(router.push<void>('/player', extra: request));
}
