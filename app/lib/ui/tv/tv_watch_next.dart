import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/tv_watch_next.dart';
import '../desktop/desktop_home_screen.dart' show resumeWatchProgress;

/// Android side of the TV home screen's Watch Next row (`WatchNext.kt`).
const tvWatchNextChannel = MethodChannel('app.phoenix.player/watchnext');

/// Keeps the TV home screen's Watch Next row ("Play next" / "Continue watching")
/// equal to the app's Continue Watching, and resumes a title picked there.
/// Only on Android TV: put it around the app there and nowhere else.
class TvWatchNextHost extends ConsumerStatefulWidget {
  const TvWatchNextHost({
    super.key,
    required this.router,
    required this.child,
    this.channel = tvWatchNextChannel,
    this.syncDelay = const Duration(seconds: 2),
  });

  final GoRouter router;
  final Widget child;
  final MethodChannel channel;

  /// Waits this long after a change before writing the row (progress is saved
  /// every few seconds while playing).
  final Duration syncDelay;

  @override
  ConsumerState<TvWatchNextHost> createState() => _TvWatchNextHostState();
}

class _TvWatchNextHostState extends ConsumerState<TvWatchNextHost> {
  Timer? _syncTimer;
  List<Map<String, Object?>>? _sent;

  @override
  void initState() {
    super.initState();
    widget.channel.setMethodCallHandler((call) async {
      if (call.method == 'open' && call.arguments is String) _open(call.arguments as String);
    });
    WidgetsBinding.instance.addPostFrameCallback((_) async {
      _scheduleSync(Duration.zero);
      try {
        final key = await widget.channel.invokeMethod<String>('consumePendingOpen');
        if (key != null && mounted) _open(key);
      } on PlatformException catch (e) {
        debugPrint('watch next: $e');
      } on MissingPluginException catch (_) {}
    });
  }

  @override
  void dispose() {
    _syncTimer?.cancel();
    widget.channel.setMethodCallHandler(null);
    super.dispose();
  }

  void _scheduleSync(Duration delay) {
    _syncTimer?.cancel();
    _syncTimer = Timer(delay, _sync);
  }

  Future<void> _sync() async {
    if (!mounted) return;
    final entries = watchNextEntries(ref.read(continueWatchingProvider));
    if (_sent != null && listEquals(_sent!.map(_identity).toList(), entries.map(_identity).toList())) return;
    _sent = entries;
    try {
      await widget.channel.invokeMethod<void>('sync', entries);
    } on PlatformException catch (e) {
      debugPrint('watch next sync: $e');
    } on MissingPluginException catch (_) {}
  }

  /// What a tile shows; a resend is skipped when none of it changed.
  static String _identity(Map<String, Object?> e) =>
      [e['key'], e['title'], e['image'], e['positionMs'], e['durationMs'], e['updatedAtMs']].join('|');

  void _open(String key) {
    final card = watchNextCard(ref.read(continueWatchingProvider), key);
    final context = widget.router.routerDelegate.navigatorKey.currentContext;
    if (card == null || context == null) return;
    resumeWatchProgress(context, ref, card);
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(continueWatchingProvider, (_, _) => _scheduleSync(widget.syncDelay));
    return widget.child;
  }
}
