import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/update.dart' as update_api;
import '../../../ui/theme/phoenix_theme.dart';
import '../application/update_installer.dart';
import '../application/update_providers.dart';
import 'update_window.dart';

/// The translated reason an in-app update stopped.
String updateInstallErrorText(AppLocalizations l, UpdateInstallError error) => switch (error) {
      UpdateInstallError.network => l.updateFailedNetwork,
      UpdateInstallError.verification => l.updateFailedVerification,
      UpdateInstallError.storage => l.updateFailedStorage,
      UpdateInstallError.notAvailable => l.updateFailedNotAvailable,
      UpdateInstallError.installFailed => l.updateInstallFailed,
      UpdateInstallError.wrongFolder => l.updateFailedMoveApp,
    };

/// Label of the button that installs a downloaded update.
String installUpdateLabel(AppLocalizations l, update_api.UpdateInstallMethod method) =>
    updateRestartsApp(method) ? l.restartToUpdate : l.installUpdate;

/// Whether installing quits the app and starts it again (Android asks first instead).
bool updateRestartsApp(update_api.UpdateInstallMethod method) =>
    method == update_api.UpdateInstallMethod.windowsInstaller ||
    method == update_api.UpdateInstallMethod.sparkle;

/// What Settings → Updates shows and offers right now, on every platform.
class UpdateStatusView {
  const UpdateStatusView({
    required this.version,
    required this.status,
    required this.action,
    required this.icon,
    required this.onAction,
    this.hint,
    this.available = false,
    this.failed = false,
    this.ready = false,
    this.busy = false,
    this.progress,
  });

  /// Reads the update check and the running install.
  factory UpdateStatusView.watch(WidgetRef ref, AppLocalizations l) {
    final version = ref.watch(appVersionProvider).value;
    final check = ref.watch(updateCheckProvider);
    final install = ref.watch(updateInstallProvider);
    final result = check.value;
    final available = !check.isLoading && result != null && result.updateAvailable;
    final method = result?.installMethod ?? update_api.UpdateInstallMethod.releasePage;
    final inApp = available && method != update_api.UpdateInstallMethod.releasePage;
    final installer = ref.read(updateInstallProvider.notifier);

    final String status;
    String? hint;
    var failed = false;
    if (inApp && install.installing) {
      status = l.updateInstalling;
    } else if (inApp && install.busy) {
      status = install.phase == update_api.UpdateDownloadPhase.verifying
          ? l.updateVerifying
          : l.updateDownloading(install.version ?? result.latestVersion ?? '', install.percent);
    } else if (inApp && install.error != null) {
      status = updateInstallErrorText(l, install.error!);
      failed = true;
    } else if (inApp && install.ready) {
      status = l.updateReady(install.version ?? '');
      if (updateRestartsApp(method)) {
        hint = l.updateReadyRestartHint;
      }
    } else if (check.isLoading) {
      status = l.checkingForUpdates;
    } else if (check.hasError) {
      status = l.updateCheckFailed;
    } else if (result == null) {
      status = l.updateNotChecked;
    } else if (result.updateAvailable) {
      status = l.updateAvailable(result.latestVersion ?? '');
    } else {
      status = l.upToDate;
    }

    final String action;
    final IconData icon;
    final VoidCallback? onAction;
    if (inApp && install.ready) {
      action = installUpdateLabel(l, method);
      icon = Icons.system_update_alt_rounded;
      onAction = () => unawaited(installer.install());
    } else if (inApp) {
      action = l.updateNow;
      icon = Icons.download_rounded;
      onAction = install.busy ? null : () => unawaited(installer.start());
    } else if (available && result.releaseUrl != null) {
      action = l.downloadUpdate;
      icon = Icons.download_rounded;
      onAction = () => unawaited(installer.start());
    } else {
      action = l.checkNow;
      icon = Icons.refresh_rounded;
      onAction = check.isLoading ? null : () => unawaited(ref.read(updateCheckProvider.notifier).check());
    }

    return UpdateStatusView(
      version: version == null || version.isEmpty ? '—' : l.appVersion(version),
      status: status,
      hint: hint,
      available: available,
      failed: failed,
      ready: inApp && install.ready,
      busy: inApp && install.busy,
      progress: install.phase == update_api.UpdateDownloadPhase.downloading && install.total > 0
          ? install.downloaded / install.total
          : null,
      action: action,
      icon: icon,
      onAction: onAction,
    );
  }

  /// "Version 2.0.0", or a dash when unknown.
  final String version;
  final String status;
  final String? hint;

  /// A newer version exists.
  final bool available;

  /// Loading or installing it stopped.
  final bool failed;

  /// It is loaded and can be installed.
  final bool ready;

  /// It is loading; [progress] is its share, null while unknown.
  final bool busy;
  final double? progress;

  final String action;
  final IconData icon;

  /// Null while the check or the download runs.
  final VoidCallback? onAction;
}

/// Settings row: installed version, the last check's result, and Check now / Update now
/// (in-app update with progress) / Download (release page where the app can't install).
/// Update now and What's new open the update window.
class UpdateStatusRow extends ConsumerWidget {
  const UpdateStatusRow({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final view = UpdateStatusView.watch(ref, l);
    final result = ref.watch(updateCheckProvider).value;
    final inApp = result != null && result.installMethod != update_api.UpdateInstallMethod.releasePage;
    // Up to date, the notes are this version's, unless this build is newer than any release.
    final hasNotes = result?.releaseNotes != null &&
        (view.available || result?.latestVersion == ref.watch(appVersionProvider).value);
    final icon = Icon(view.icon, size: 15);
    final label = Text(view.action);
    final Widget action;
    if (view.ready) {
      action = FilledButton.icon(
        onPressed: view.onAction,
        icon: icon,
        label: label,
        style: phoenixAccentButtonStyle(),
      );
    } else if (view.available) {
      action = OutlinedButton.icon(
        onPressed: view.onAction == null || !inApp
            ? view.onAction
            : () => unawaited(showUpdateWindow(context, start: true)),
        icon: icon,
        label: label,
        style: phoenixOutlinedButtonStyle(foregroundColor: PhoenixColors.accent),
      );
    } else {
      action = OutlinedButton(onPressed: view.onAction, style: phoenixOutlinedButtonStyle(), child: label);
    }

    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 13),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  view.version,
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.body,
                    fontWeight: FontWeight.w500,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  view.status,
                  style: TextStyle(
                    color: view.available && !view.failed ? PhoenixColors.accent : PhoenixColors.textMuted,
                    fontSize: PhoenixType.small,
                  ),
                ),
                if (view.hint != null) ...[
                  const SizedBox(height: 2),
                  Text(
                    view.hint!,
                    style: const TextStyle(
                      color: PhoenixColors.textMuted,
                      fontSize: PhoenixType.small,
                    ),
                  ),
                ],
                if (view.busy) ...[
                  const SizedBox(height: 8),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(PhoenixRadius.xs),
                    child: LinearProgressIndicator(
                      value: view.progress,
                      minHeight: 3,
                      color: PhoenixColors.accent,
                      backgroundColor: PhoenixColors.textMuted.withValues(alpha: 0.2),
                    ),
                  ),
                ],
                if (hasNotes)
                  TextButton(
                    onPressed: () => unawaited(showUpdateWindow(context)),
                    style: phoenixTextButtonStyle(
                      height: 32,
                      foregroundColor: PhoenixColors.textPrimary,
                      padding: EdgeInsets.zero,
                    ),
                    child: Text(l.whatsNew),
                  ),
              ],
            ),
          ),
          const SizedBox(width: 16),
          action,
        ],
      ),
    );
  }
}
