import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../app/top_route.dart';
import '../../../l10n/l10n.dart';
import '../../../ui/mobile/mobile_platform.dart' show openExternalLink;
import '../../../ui/theme/phoenix_focus.dart' show isTvUi;
import '../../../ui/theme/phoenix_theme.dart';
import '../../../src/rust/api/update.dart' as update_api;
import '../../browse/application/library_providers.dart';
import '../application/update_installer.dart';
import '../application/update_providers.dart';
import 'update_status_row.dart' show installUpdateLabel, updateInstallErrorText;
import '../../diagnostics/application/error_report.dart';

/// Wait after launch before checking, so the check never competes with startup.
const Duration kStartupUpdateCheckDelay = Duration(seconds: 5);

/// Runs one update check shortly after launch (when Settings → Check for updates is
/// on) and shows a snack bar if a newer release exists: Update now where the app can
/// install it (ADR 0032), Download (release page) elsewhere. Then tells when the update
/// is ready to install, or why it stopped. Never interrupts the player; Settings shows
/// the same state.
///
/// No snack bars on a TV: the remote can't reach them on Home, which has a button of its
/// own instead (`TvUpdateButton`).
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
    // Installer / APK of an earlier update: installed by now (or abandoned).
    unawaited(ref.read(updatePlatformProvider).cleanUp());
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
    final inApp = result.installMethod != update_api.UpdateInstallMethod.releasePage;
    _snack(
      l.updateAvailableSnack(version),
      inApp
          ? SnackBarAction(
              label: l.updateNow,
              textColor: PhoenixColors.accent,
              onPressed: () => unawaited(ref.read(updateInstallProvider.notifier).start()),
            )
          : url == null
              ? null
              : SnackBarAction(
                  label: l.downloadUpdate,
                  textColor: PhoenixColors.accent,
                  onPressed: () => unawaited(openExternalLink(url)),
                ),
    );
  }

  /// Download finished or stopped: say so wherever the user is (not over the player).
  void _onInstallChanged(UpdateInstallState? before, UpdateInstallState now) {
    if (_onPlayer || before == null) return;
    final l = currentL10n;
    if (now.ready && !before.ready && !before.installing && now.error == null) {
      final method = ref.read(updateCheckProvider).value?.installMethod;
      if (method == null) return;
      _snack(
        l.updateReady(now.version ?? ''),
        SnackBarAction(
          label: installUpdateLabel(l, method),
          textColor: PhoenixColors.accent,
          onPressed: () => unawaited(ref.read(updateInstallProvider.notifier).install()),
        ),
      );
    } else if (now.error != null && now.error != before.error) {
      showErrorNotice(updateInstallErrorText(l, now.error!));
    }
  }

  void _snack(String text, SnackBarAction? action) {
    if (isTvUi) return;
    widget.messengerKey.currentState?.showSnackBar(
      SnackBar(
        backgroundColor: PhoenixColors.glassPopover,
        behavior: SnackBarBehavior.floating,
        content: Text(
          text,
          style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
        ),
        duration: const Duration(seconds: 15),
        action: action,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(updateInstallProvider, _onInstallChanged);
    return widget.child;
  }
}
