import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

/// Closes the page or window [context] is in, with [result], after some work it waited for.
///
/// `Navigator.pop` closes whatever is in front. By then the user may have closed this one
/// themselves, and the page behind it would go too; or something else is open over it, and that
/// would go instead and leave this one behind.
void closeOwnRoute<T extends Object?>(BuildContext context, [T? result]) {
  final route = ModalRoute.of(context);
  if (route == null || !route.isActive) return;
  if (route.isCurrent) {
    Navigator.of(context).pop(result);
    return;
  }
  final page = route.settings;
  if (page is! Page<Object?>) {
    Navigator.of(context).removeRoute(route, result);
    return;
  }
  // The router keeps the list of pages: one taken out behind its back would come back.
  final router = GoRouter.maybeOf(context);
  if (router == null) return;
  final open = router.routerDelegate.currentConfiguration;
  final match = open.matches.whereType<ImperativeRouteMatch>().where((m) => m.pageKey == page.key).firstOrNull;
  if (match == null) return;
  router.restore(
    RouteMatchList(
      matches: [...open.matches.where((m) => m != match)],
      uri: open.uri,
      extra: open.extra,
      error: open.error,
      pathParameters: open.pathParameters,
    ),
  );
  match.complete(result);
}
