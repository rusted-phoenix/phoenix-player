import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../app/top_route.dart';
import '../../../l10n/l10n.dart';
import '../../../src/rust/api/update.dart' as update_api;
import '../../../ui/mobile/mobile_widgets.dart' show MobileListSheet;
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../application/update_installer.dart';
import '../application/update_providers.dart';
import 'release_notes_view.dart';
import 'update_status_row.dart';

/// Below this width the window is a bottom sheet.
const double _sheetBelow = 680;

/// Opens the update window (ADR 0072) for the last check's version: what is new, and one
/// button for the whole update. [start] presses it at once. Never on a TV.
Future<void> showUpdateWindow(BuildContext context, {bool start = false}) async {
  final container = ProviderScope.containerOf(context, listen: false);
  final check = container.read(updateCheckProvider).value;
  if (check == null) return;
  if (start) unawaited(container.read(updateInstallProvider.notifier).start());
  if (container.read(updateWindowOpenProvider)) return;
  // The page that asked may be gone before the window is.
  final navigator = Navigator.of(context, rootNavigator: true);
  container.read(updateWindowOpenProvider.notifier).set(open: true);
  try {
    if (MediaQuery.sizeOf(context).width < _sheetBelow) {
      await showModalBottomSheet<void>(
        context: navigator.context,
        isScrollControlled: true,
        useSafeArea: true,
        backgroundColor: Colors.transparent,
        elevation: 0,
        builder: (_) => MobileListSheet(
          contentHeight: check.releaseNotes == null ? 230 : double.infinity,
          builder: (_, controller) => UpdateWindow(sheetController: controller),
        ),
      );
    } else {
      await showDialog<void>(
        context: navigator.context,
        builder: (context) => PhoenixGlassDialog(
          icon: Icons.system_update_alt_rounded,
          title: context.l10n.updateWindowTitle(check.latestVersion ?? ''),
          closeTooltip: context.l10n.closeEsc,
          maxWidth: 580,
          child: const UpdateWindow(),
        ),
      );
    }
  } finally {
    if (navigator.mounted) container.read(updateWindowOpenProvider.notifier).set(open: false);
  }
}

/// What the update window holds: the release notes, and below them the progress and the
/// button.
///
/// Once the update is ready it is installed without another press, as long as this is
/// open: Windows and macOS start the app again (not while something plays), Android asks.
class UpdateWindow extends ConsumerStatefulWidget {
  const UpdateWindow({super.key, this.sheetController});

  /// The bottom sheet's scroll controller. Null in the desktop dialog.
  final ScrollController? sheetController;

  @override
  ConsumerState<UpdateWindow> createState() => _UpdateWindowState();
}

class _UpdateWindowState extends ConsumerState<UpdateWindow> {
  bool get _sheet => widget.sheetController != null;

  bool get _playing {
    final router = GoRouter.maybeOf(context);
    return (router != null && playerOnTop(router)) || ref.read(playingElsewhereProvider)();
  }

  bool _mayInstall(update_api.UpdateInstallMethod method) {
    if (_playing) return false;
    if (updateRestartsApp(method)) return true;
    // Android drops an install prompt that comes from the background.
    final state = WidgetsBinding.instance.lifecycleState;
    return state == null || state == AppLifecycleState.resumed;
  }

  void _onInstallChanged(UpdateInstallState? before, UpdateInstallState now) {
    // Only a download that just ended: a refused prompt comes back as ready too.
    if (before == null || !before.busy || before.installing || !now.ready) return;
    final method = ref.read(updateCheckProvider).value?.installMethod;
    if (method != null && _mayInstall(method)) {
      unawaited(ref.read(updateInstallProvider.notifier).install());
    }
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(updateInstallProvider, _onInstallChanged);
    final l = context.l10n;
    final check = ref.watch(updateCheckProvider).value;
    final view = UpdateStatusView.watch(ref, l);
    final installed = ref.watch(appVersionProvider).value;
    final notes = check?.releaseNotes;
    final gutter = _sheet ? 20.0 : 22.0;

    final content = Column(
      mainAxisSize: _sheet && notes != null ? MainAxisSize.max : MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_sheet)
          Padding(
            padding: EdgeInsets.fromLTRB(gutter, 14, gutter, 2),
            child: Text(
              l.updateWindowTitle(check?.latestVersion ?? ''),
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.title,
                fontWeight: FontWeight.w700,
              ),
            ),
          ),
        if (view.available && installed != null)
          Padding(
            padding: EdgeInsets.fromLTRB(gutter, 0, gutter, 12),
            child: Text(
              l.updateYouHave(installed),
              style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
            ),
          ),
        if (notes != null)
          Flexible(
            fit: _sheet ? FlexFit.tight : FlexFit.loose,
            child: SingleChildScrollView(
              controller: widget.sheetController,
              padding: EdgeInsets.fromLTRB(gutter, 6, gutter, 20),
              child: ReleaseNotesView(notes),
            ),
          ),
        if (view.available) ...[
          if (notes != null) const Divider(height: 1, color: PhoenixColors.borderSubtle),
          Padding(
            padding: EdgeInsets.fromLTRB(gutter, 14, gutter, 18),
            child: _footer(l, view, check!.installMethod),
          ),
        ],
        if (_sheet) SizedBox(height: MediaQuery.paddingOf(context).bottom),
      ],
    );
    // The sheet can only be swiped away by what holds its controller.
    return _sheet && notes == null
        ? SingleChildScrollView(controller: widget.sheetController, child: content)
        : content;
  }

  Widget _footer(AppLocalizations l, UpdateStatusView view, update_api.UpdateInstallMethod method) {
    final installing = ref.watch(updateInstallProvider.select((s) => s.installing));
    final waiting = !view.busy && !view.ready && !view.failed;
    final restartsByItself =
        updateRestartsApp(method) && (waiting || view.busy) && !installing && !_playing;
    final hint = restartsByItself ? l.updateRestartsWhenDone : view.hint;

    final status = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (!waiting)
          Text(
            view.status,
            style: TextStyle(
              color: view.failed ? PhoenixColors.badRed : PhoenixColors.textPrimary,
              fontSize: PhoenixType.body,
              height: 1.4,
            ),
          ),
        if (view.busy)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 8),
            child: ClipRRect(
              borderRadius: BorderRadius.circular(PhoenixRadius.xs),
              child: LinearProgressIndicator(
                value: view.progress,
                minHeight: 4,
                color: PhoenixColors.accent,
                backgroundColor: PhoenixColors.textMuted.withValues(alpha: 0.2),
              ),
            ),
          ),
        if (hint != null)
          Text(
            hint,
            style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small, height: 1.4),
          ),
      ],
    );
    if (view.busy) return status;

    final button = FilledButton.icon(
      onPressed: view.onAction,
      icon: Icon(view.icon, size: 16),
      label: Text(view.failed && !view.ready ? l.retry : view.action),
      style: phoenixAccentButtonStyle(),
    );
    if (_sheet) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          status,
          if (!waiting || hint != null) const SizedBox(height: 12),
          button,
        ],
      );
    }
    return Row(children: [Expanded(child: status), const SizedBox(width: 16), button]);
  }
}
