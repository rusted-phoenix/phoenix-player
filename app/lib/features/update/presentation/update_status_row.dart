import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/update.dart' as update_api;
import '../../../ui/mobile/mobile_platform.dart' show openExternalLink;
import '../../../ui/theme/phoenix_theme.dart';
import '../application/update_installer.dart';
import '../application/update_providers.dart';

/// The translated reason an in-app update stopped.
String updateInstallErrorText(AppLocalizations l, UpdateInstallError error) => switch (error) {
      UpdateInstallError.network => l.updateFailedNetwork,
      UpdateInstallError.verification => l.updateFailedVerification,
      UpdateInstallError.storage => l.updateFailedStorage,
      UpdateInstallError.notAvailable => l.updateFailedNotAvailable,
      UpdateInstallError.installFailed => l.updateInstallFailed,
    };

/// Label of the button that installs a downloaded update.
String installUpdateLabel(AppLocalizations l, update_api.UpdateInstallMethod method) =>
    method == update_api.UpdateInstallMethod.windowsInstaller ? l.restartToUpdate : l.installUpdate;

/// Settings row: installed version, the last check's result, and Check now / Update now
/// (in-app update with progress) / Download (release page where the app can't install).
class UpdateStatusRow extends ConsumerWidget {
  const UpdateStatusRow({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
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
    var isError = false;
    if (inApp && install.installing) {
      status = l.updateInstalling;
    } else if (inApp && install.busy) {
      status = install.phase == update_api.UpdateDownloadPhase.verifying
          ? l.updateVerifying
          : l.updateDownloading(install.version ?? result.latestVersion ?? '', install.percent);
    } else if (inApp && install.error != null) {
      status = updateInstallErrorText(l, install.error!);
      isError = true;
    } else if (inApp && install.ready) {
      status = l.updateReady(install.version ?? '');
      if (method == update_api.UpdateInstallMethod.windowsInstaller) {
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

    final Widget action;
    if (inApp && install.ready) {
      action = FilledButton.icon(
        onPressed: () => unawaited(installer.install()),
        icon: const Icon(Icons.system_update_alt_rounded, size: 15),
        label: Text(installUpdateLabel(l, method)),
        style: phoenixAccentButtonStyle(),
      );
    } else if (inApp) {
      action = OutlinedButton.icon(
        onPressed: install.busy ? null : () => unawaited(installer.start()),
        icon: const Icon(Icons.download_rounded, size: 15),
        label: Text(l.updateNow),
        style: phoenixOutlinedButtonStyle(foregroundColor: PhoenixColors.accent),
      );
    } else if (available && result.releaseUrl != null) {
      action = OutlinedButton.icon(
        onPressed: () => unawaited(openExternalLink(result.releaseUrl!)),
        icon: const Icon(Icons.download_rounded, size: 15),
        label: Text(l.downloadUpdate),
        style: phoenixOutlinedButtonStyle(foregroundColor: PhoenixColors.accent),
      );
    } else {
      action = OutlinedButton(
        onPressed: check.isLoading
            ? null
            : () => unawaited(ref.read(updateCheckProvider.notifier).check()),
        style: phoenixOutlinedButtonStyle(),
        child: Text(l.checkNow),
      );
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
                  version == null || version.isEmpty ? '—' : l.appVersion(version),
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.body,
                    fontWeight: FontWeight.w500,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  status,
                  style: TextStyle(
                    color: available && !isError ? PhoenixColors.accent : PhoenixColors.textMuted,
                    fontSize: PhoenixType.small,
                  ),
                ),
                if (hint != null) ...[
                  const SizedBox(height: 2),
                  Text(
                    hint,
                    style: const TextStyle(
                      color: PhoenixColors.textMuted,
                      fontSize: PhoenixType.small,
                    ),
                  ),
                ],
                if (inApp && install.busy) ...[
                  const SizedBox(height: 8),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(PhoenixRadius.xs),
                    child: LinearProgressIndicator(
                      value: install.phase == update_api.UpdateDownloadPhase.downloading &&
                              install.total > 0
                          ? install.downloaded / install.total
                          : null,
                      minHeight: 3,
                      color: PhoenixColors.accent,
                      backgroundColor: PhoenixColors.textMuted.withValues(alpha: 0.2),
                    ),
                  ),
                ],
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
