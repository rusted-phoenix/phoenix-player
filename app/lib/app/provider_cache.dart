import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

/// How long per-title results (sources, More Like This, show details) stay in
/// memory after their page closes: going back is instant, but a long session
/// doesn't keep every title it ever opened.
const perTitleCacheDuration = Duration(minutes: 3);

/// Keeps an auto-dispose provider alive for [duration] after its last listener
/// leaves; a new listener within that time cancels the countdown.
extension CacheForRef on Ref {
  void cacheFor(Duration duration) {
    final link = keepAlive();
    Timer? timer;
    onCancel(() {
      timer?.cancel();
      timer = Timer(duration, link.close);
    });
    onResume(() => timer?.cancel());
    onDispose(() => timer?.cancel());
  }
}
