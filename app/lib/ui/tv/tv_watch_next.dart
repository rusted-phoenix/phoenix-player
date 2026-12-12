import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../app/top_route.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/tv_watch_next.dart';
import '../../features/player/presentation/player_screen.dart' show currentPlayerScopeKey;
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
    this.playingScopeKey = currentPlayerScopeKey,
  });

  final GoRouter router;
  final Widget child;
  final MethodChannel channel;

  /// Waits this long after a change before writing the row.
  final Duration syncDelay;

  /// The movie or episode the open player shows (card key), if any.
  final String? Function() playingScopeKey;

  @override
  ConsumerState<TvWatchNextHost> createState() => _TvWatchNextHostState();
}

class _TvWatchNextHostState extends ConsumerState<TvWatchNextHost> {
  Timer? _syncTimer;
  List<Map<String, Object?>>? _sent;

  /// A change came in while the player was open: write it once it closes.
  bool _deferred = false;
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    widget.channel.setMethodCallHandler((call) async {
      if (call.method == 'open' && call.arguments is String) _open(call.arguments as String);
    });
    widget.router.routerDelegate.addListener(_routeChanged);
    // Home pressed (maybe mid-film): the row shows where the viewer got to.
    _lifecycle = AppLifecycleListener(
      onHide: () {
        _syncTimer?.cancel();
        unawaited(_sync(force: true));
      },
    );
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
    _lifecycle.dispose();
    widget.router.routerDelegate.removeListener(_routeChanged);
    widget.channel.setMethodCallHandler(null);
    super.dispose();
  }

  bool get _playerOpen => topRoutePath(widget.router) == '/player';

  void _routeChanged() {
    if (_deferred && !_playerOpen) _scheduleSync(widget.syncDelay);
  }

  void _scheduleSync(Duration delay) {
    _syncTimer?.cancel();
    _syncTimer = Timer(delay, _sync);
  }

  Future<void> _sync({bool force = false}) async {
    if (!mounted) return;
    // A playing video saves its progress every few seconds: rewriting the row
    // that often is needless work for a TV box. Write it when the player
    // closes or the app goes to the background instead.
    if (!force && _playerOpen) {
      _deferred = true;
      return;
    }
    _deferred = false;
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

  void _open(String key, [int tries = 0]) {
    if (!mounted) return;
    final card = watchNextCard(ref.read(continueWatchingProvider), key);
    if (card == null) return;
    if (_playerOpen) {
      // That title is on screen already: the app coming back shows it.
      if (widget.playingScopeKey() == key) return;
      // Another title: close this player first instead of stacking a second
      // one on top (two streams and two decoders on a TV box).
      if (tries >= 3) return;
      widget.router.pop();
      WidgetsBinding.instance.addPostFrameCallback((_) => _open(key, tries + 1));
      return;
    }
    final context = widget.router.routerDelegate.navigatorKey.currentContext;
    if (context == null) return;
    resumeWatchProgress(context, ref, card);
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(continueWatchingProvider, (_, _) => _scheduleSync(widget.syncDelay));
    return widget.child;
  }
}
