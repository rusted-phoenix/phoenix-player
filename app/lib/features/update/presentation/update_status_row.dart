import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../ui/mobile/mobile_platform.dart' show openExternalLink;
import '../../../ui/theme/phoenix_theme.dart';
import '../application/update_providers.dart';

/// Settings row: installed version, the last check's result, and Check now / Download.
class UpdateStatusRow extends ConsumerWidget {
  const UpdateStatusRow({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final version = ref.watch(appVersionProvider).value;
    final check = ref.watch(updateCheckProvider);
    final result = check.value;
    final available = !check.isLoading && result != null && result.updateAvailable;

    final String status;
    if (check.isLoading) {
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
                    color: available ? PhoenixColors.accent : PhoenixColors.textMuted,
                    fontSize: PhoenixType.small,
                  ),
                ),
              ],
            ),
          ),
          const SizedBox(width: 16),
          if (available && result.releaseUrl != null)
            OutlinedButton.icon(
              onPressed: () => unawaited(openExternalLink(result.releaseUrl!)),
              icon: const Icon(Icons.download_rounded, size: 15),
              label: Text(l.downloadUpdate),
              style: phoenixOutlinedButtonStyle(foregroundColor: PhoenixColors.accent),
            )
          else
            OutlinedButton(
              onPressed: check.isLoading
                  ? null
                  : () => unawaited(ref.read(updateCheckProvider.notifier).check()),
              style: phoenixOutlinedButtonStyle(),
              child: Text(l.checkNow),
            ),
        ],
      ),
    );
  }
}
