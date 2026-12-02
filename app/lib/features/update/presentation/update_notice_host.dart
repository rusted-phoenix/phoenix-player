import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../app/top_route.dart';
import '../../../l10n/l10n.dart';
import '../../../ui/mobile/mobile_platform.dart' show openExternalLink;
import '../../../ui/theme/phoenix_theme.dart';
import '../../browse/application/library_providers.dart';
import '../application/update_providers.dart';

/// Wait after launch before checking, so the check never competes with startup.
const Duration kStartupUpdateCheckDelay = Duration(seconds: 5);

/// Runs one update check shortly after launch (when Settings → Check for updates is
/// on) and shows a snack bar with a Download action if a newer release exists. Never
/// interrupts the player; Settings shows the same result.
class UpdateNoticeHost extends ConsumerStatefulWidget {
  const UpdateNoticeHost({
    super.key,
    required this.messengerKey,
    required this.router,
    required this.child,
  });

  /// The app's [ScaffoldMessenger], so the notice shows on whatever screen is open.
  final GlobalKey<ScaffoldMessengerState> messengerKey;

  /// Used to skip the notice while the player is open.
  final GoRouter router;

  final Widget child;

  @override
  ConsumerState<UpdateNoticeHost> createState() => _UpdateNoticeHostState();
}

class _UpdateNoticeHostState extends ConsumerState<UpdateNoticeHost> {
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    if (ref.read(settingsProvider).checkForUpdates) {
      _timer = Timer(kStartupUpdateCheckDelay, () => unawaited(_check()));
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  bool get _onPlayer {
    try {
      return topRoutePath(widget.router).startsWith('/player');
    } catch (_) {
      return false;
    }
  }

  Future<void> _check() async {
    final result = await ref.read(updateCheckProvider.notifier).check();
    if (!mounted || result == null || !result.updateAvailable || _onPlayer) return;
    final version = result.latestVersion ?? '';
    final url = result.releaseUrl;
    final l = currentL10n;
    widget.messengerKey.currentState?.showSnackBar(
      SnackBar(
        backgroundColor: PhoenixColors.glassPopover,
        behavior: SnackBarBehavior.floating,
        content: Text(
          l.updateAvailableSnack(version),
          style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
        ),
        duration: const Duration(seconds: 15),
        action: url == null
            ? null
            : SnackBarAction(
                label: l.downloadUpdate,
                textColor: PhoenixColors.accent,
                onPressed: () => unawaited(openExternalLink(url)),
              ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
