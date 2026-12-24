import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/update/application/update_installer.dart';
import '../../features/update/application/update_providers.dart';
import '../../features/update/presentation/update_status_row.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/update.dart' show UpdateDownloadPhase;
import '../theme/phoenix_theme.dart';
import 'tv_shell.dart' show TvShellScope;
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// TV Home's update button: nothing until a newer version is known, then one
/// button that downloads it, shows the progress and installs it.
///
/// It never takes the focus itself. When the download ends while it has the
/// focus, Android's install prompt opens at once; otherwise it waits as
/// "Install".
class TvUpdateButton extends ConsumerStatefulWidget {
  const TvUpdateButton({super.key, required this.focusNode, this.onLeave});

  /// Has a mounted context only while the button is on screen.
  final FocusNode focusNode;

  /// Puts the focus back on the page (Down and Back). Null leaves both keys
  /// to the page.
  final VoidCallback? onLeave;

  @override
  ConsumerState<TvUpdateButton> createState() => _TvUpdateButtonState();
}

class _TvUpdateButtonState extends ConsumerState<TvUpdateButton> {
  /// Android drops an install prompt opened by an app that is not in front.
  static bool get _appInFront {
    final state = WidgetsBinding.instance.lifecycleState;
    return state == null || state == AppLifecycleState.resumed;
  }

  void _onInstallChanged(UpdateInstallState? before, UpdateInstallState now) {
    // `installing` before: the prompt was just declined, so don't ask again.
    final downloaded = now.ready && now.error == null && before != null && before.busy && !before.installing;
    if (!downloaded || !widget.focusNode.hasPrimaryFocus || !_appInFront) return;
    unawaited(ref.read(updateInstallProvider.notifier).install());
  }

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent || !widget.focusNode.hasPrimaryFocus) return KeyEventResult.ignored;
    switch (event.logicalKey) {
      case LogicalKeyboardKey.arrowDown:
        final leave = widget.onLeave;
        if (leave == null) return KeyEventResult.ignored;
        leave();
      case LogicalKeyboardKey.arrowLeft:
        final shell = TvShellScope.maybeOf(context);
        if (shell == null) return KeyEventResult.ignored;
        shell.openRail();
      case LogicalKeyboardKey.arrowUp || LogicalKeyboardKey.arrowRight:
        break; // Nothing above or beside it.
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  String _label(AppLocalizations l, UpdateStatusView view, UpdateInstallState install) {
    if (view.busy) {
      if (install.installing) return l.updateInstalling;
      return install.phase == UpdateDownloadPhase.downloading
          ? l.tvUpdateDownloading(install.percent)
          : l.updateVerifying;
    }
    if (view.failed) return l.retry;
    if (view.ready) return l.installUpdate;
    return l.tvUpdateTo(ref.watch(updateCheckProvider).value?.latestVersion ?? '');
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(updateInstallProvider, _onInstallChanged);
    final l = context.l10n;
    final view = UpdateStatusView.watch(ref, l);
    if (!view.available) return const SizedBox.shrink();
    final label = _label(l, view, ref.watch(updateInstallProvider));

    return ListenableBuilder(
      listenable: widget.focusNode,
      builder: (context, _) {
        final focused = widget.focusNode.hasPrimaryFocus;
        return PopScope(
          canPop: !focused || widget.onLeave == null,
          onPopInvokedWithResult: (didPop, _) {
            if (!didPop) widget.onLeave?.call();
          },
          child: Focus(
            canRequestFocus: false,
            skipTraversal: true,
            onKeyEvent: _onKey,
            // It sits on bright artwork: a dark base keeps the label readable.
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: TvColors.badgeBackground,
                borderRadius: BorderRadius.circular(PhoenixRadius.md),
              ),
              child: TvButton(
                focusNode: widget.focusNode,
                // At rest the arrow says how to get here.
                icon: focused || view.busy ? view.icon : Icons.keyboard_arrow_up_rounded,
                label: label,
                // Stays a target while it works: a button that turns off drops the focus.
                onPressed: view.onAction ?? () {},
              ),
            ),
          ),
        );
      },
    );
  }
}
