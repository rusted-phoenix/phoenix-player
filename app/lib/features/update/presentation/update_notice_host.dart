import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../app/top_route.dart';
import '../../../l10n/l10n.dart';
import '../../../ui/mobile/mobile_platform.dart' show isMobileHost;
import '../../../ui/theme/phoenix_focus.dart' show isTvUi;
import '../../../ui/theme/phoenix_theme.dart';
import '../../../src/rust/api/update.dart' as update_api;
import '../../browse/application/library_providers.dart';
import '../application/update_installer.dart';
import '../application/update_providers.dart';
import 'update_status_row.dart' show installUpdateLabel, updateInstallErrorText;
import 'update_window.dart';
import '../../diagnostics/application/error_report.dart';

/// Wait after launch before checking, so the check never competes with startup.
const Duration kStartupUpdateCheckDelay = Duration(seconds: 5);

/// Runs one update check shortly after launch (when Settings → Check for updates is
/// on) and shows a bar if a newer release exists: What's new, and Update now where the app
/// can install it (ADR 0032) or Download (release page) elsewhere. Both of the first two
/// open the update window (ADR 0072). With that closed, it also tells when the update is
/// ready to install, or why it stopped. Never over the player: it waits until that is
/// closed. Settings shows the same state.
///
/// No bars on a TV: the remote can't reach them on Home, which has a button of its own
/// instead (`TvUpdateButton`).
class UpdateNoticeHost extends ConsumerStatefulWidget {
  const UpdateNoticeHost({
    super.key,
    required this.messengerKey,
    required this.router,
    required this.child,
    this.overTabs,
  });

  /// The app's [ScaffoldMessenger], so the notice shows on whatever screen is open.
  final GlobalKey<ScaffoldMessengerState> messengerKey;

  /// Used to skip the notice while the player is open.
  final GoRouter router;

  final Widget child;

  /// Whether the bar floats above a tab bar; by default on phones and tablets.
  @visibleForTesting
  final bool? overTabs;

  @override
  ConsumerState<UpdateNoticeHost> createState() => _UpdateNoticeHostState();
}

class _UpdateNoticeHostState extends ConsumerState<UpdateNoticeHost> {
  Timer? _timer;

  /// What to say once the player is closed.
  VoidCallback? _waiting;

  /// The bar on screen, and how to show it again.
  ({ScaffoldFeatureController<SnackBar, SnackBarClosedReason> bar, VoidCallback again})? _shown;

  @override
  void initState() {
    super.initState();
    widget.router.routerDelegate.addListener(_onRoute);
    // Installer / APK of an earlier update: installed by now (or abandoned).
    unawaited(ref.read(updatePlatformProvider).cleanUp());
    if (ref.read(settingsProvider).checkForUpdates) {
      _timer = Timer(kStartupUpdateCheckDelay, () => unawaited(_check()));
    }
  }

  @override
  void didUpdateWidget(UpdateNoticeHost oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.router == widget.router) return;
    oldWidget.router.routerDelegate.removeListener(_onRoute);
    widget.router.routerDelegate.addListener(_onRoute);
  }

  @override
  void dispose() {
    widget.router.routerDelegate.removeListener(_onRoute);
    _timer?.cancel();
    super.dispose();
  }

  Future<void> _check() async {
    final result = await ref.read(updateCheckProvider.notifier).check();
    if (mounted && result != null && result.updateAvailable) _tell(_showAvailable);
  }

  /// Says it now, or once the player is closed.
  void _tell(VoidCallback say) {
    final now = !playerOnTop(widget.router);
    _waiting = now ? null : say;
    if (now) say();
  }

  /// The player opened or closed.
  void _onRoute() => WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted) return;
        if (playerOnTop(widget.router)) {
          _waiting = _shown?.again ?? _waiting;
          _hide();
        } else {
          final say = _waiting;
          _waiting = null;
          say?.call();
        }
      });

  /// Download finished or stopped.
  void _onInstallChanged(UpdateInstallState? before, UpdateInstallState now) {
    if (before == null) return;
    if (now.busy && !before.busy) {
      _waiting = null;
      _hide();
    }
    if (ref.read(updateWindowOpenProvider)) return;
    if (now.ready && !before.ready && !before.installing && now.error == null) {
      _tell(_showReady);
    } else if (now.error != null && now.error != before.error) {
      _tell(() => showErrorNotice(updateInstallErrorText(currentL10n, now.error!)));
    }
  }

  void _showAvailable() {
    final check = ref.read(updateCheckProvider).value;
    if (check == null || !check.updateAvailable) return;
    final l = currentL10n;
    final inApp = check.installMethod != update_api.UpdateInstallMethod.releasePage;
    _show(l.updateAvailableSnack(check.latestVersion ?? ''), [
      if (check.releaseNotes != null) (label: l.whatsNew, onPressed: _openWindow),
      if (inApp)
        (label: l.updateNow, onPressed: () => _openWindow(start: true))
      else if (check.releaseUrl != null)
        (
          label: l.downloadUpdate,
          onPressed: () => unawaited(ref.read(updateInstallProvider.notifier).start()),
        ),
    ]);
  }

  void _showReady() {
    final install = ref.read(updateInstallProvider);
    final method = ref.read(updateCheckProvider).value?.installMethod;
    if (!install.ready || method == null) return;
    final l = currentL10n;
    _show(l.updateReady(install.version ?? ''), [
      (
        label: installUpdateLabel(l, method),
        onPressed: () => unawaited(ref.read(updateInstallProvider.notifier).install()),
      ),
    ]);
  }

  void _openWindow({bool start = false}) {
    final context = widget.router.routerDelegate.navigatorKey.currentContext;
    if (context != null) unawaited(showUpdateWindow(context, start: start));
  }

  void _show(String text, List<_NoticeAction> actions) {
    final messenger = widget.messengerKey.currentState;
    if (isTvUi || messenger == null) return;
    messenger.hideCurrentSnackBar();
    final bar = messenger.showSnackBar(
      SnackBar(
        backgroundColor: PhoenixColors.glassPopover,
        behavior: SnackBarBehavior.floating,
        margin: widget.overTabs ?? isMobileHost
            ? const EdgeInsets.fromLTRB(16, 5, 16, PhoenixMetrics.mobileNoticeInset)
            : null,
        padding: const EdgeInsets.fromLTRB(16, 4, 4, 4),
        content: _Notice(text, [
          for (final action in actions)
            (
              label: action.label,
              onPressed: () {
                _hide();
                action.onPressed();
              },
            ),
        ]),
        persist: true,
        showCloseIcon: true,
        closeIconColor: PhoenixColors.textSecondary,
      ),
    );
    _shown = (bar: bar, again: () => _show(text, actions));
    unawaited(
      bar.closed.then((_) {
        if (_shown?.bar == bar) _shown = null;
      }),
    );
  }

  void _hide() {
    final bar = _shown?.bar;
    _shown = null;
    bar?.close();
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(updateInstallProvider, _onInstallChanged);
    return widget.child;
  }
}

typedef _NoticeAction = ({String label, VoidCallback onPressed});

/// The bar's text and its buttons: beside it, or below it where that is too narrow. The last
/// button is the main one.
class _Notice extends StatelessWidget {
  const _Notice(this.text, this.actions);

  final String text;
  final List<_NoticeAction> actions;

  @override
  Widget build(BuildContext context) {
    return OverflowBar(
      alignment: MainAxisAlignment.spaceBetween,
      spacing: 12,
      children: [
        Padding(
          padding: const EdgeInsets.symmetric(vertical: 8),
          child: Text(
            text,
            style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
          ),
        ),
        Wrap(
          children: [
            for (final (i, action) in actions.indexed)
              TextButton(
                onPressed: action.onPressed,
                style: phoenixTextButtonStyle(
                  foregroundColor:
                      i == actions.length - 1 ? PhoenixColors.accent : PhoenixColors.textPrimary,
                ),
                child: Text(action.label),
              ),
          ],
        ),
      ],
    );
  }
}
