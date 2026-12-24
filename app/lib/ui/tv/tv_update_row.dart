import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/update/presentation/update_status_row.dart';
import '../../l10n/l10n.dart';
import '../theme/phoenix_theme.dart';
import 'tv_settings_rows.dart';
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// Settings → Updates on a TV: one row that says how the app stands and does
/// the next step with OK (check, download, install).
class TvUpdateRow extends ConsumerWidget {
  const TvUpdateRow({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final view = UpdateStatusView.watch(ref, context.l10n);
    return TvPanelRow(
      height: tvSettingsRowHeight,
      title: view.busy ? view.status : view.action,
      icon: view.icon,
      iconColor: view.available && !view.failed ? PhoenixColors.accent : TvColors.railLabel,
      subtitle: view.busy
          ? Padding(
              padding: const EdgeInsets.only(top: 4),
              child: ClipRRect(
                borderRadius: BorderRadius.circular(PhoenixRadius.xs),
                child: LinearProgressIndicator(
                  value: view.progress,
                  minHeight: 4,
                  color: PhoenixColors.accent,
                  backgroundColor: PhoenixColors.textMuted.withValues(alpha: 0.3),
                ),
              ),
            )
          : Text('${view.version}  ·  ${view.status}', maxLines: 2, overflow: TextOverflow.ellipsis),
      // Stays a target while it works: a row that turns off drops the focus.
      onPressed: view.onAction ?? () {},
    );
  }
}
