import 'package:material_ui/material_ui.dart';

import '../../../app/close_own_route.dart';
import '../application/cast_error.dart';
import '../data/system_chromecast_discovery.dart';
import '../../../src/rust/api/types.dart';
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_controls.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../../l10n/l10n.dart';
import '../../diagnostics/presentation/phoenix_error_text.dart';

/// Shows a Cinema Noir network Cast dialog strictly for Chromecast and DLNA Smart TVs
/// (external players like VLC/mpv live separately on the Watch Now split button).
/// [discover] finds the devices (the network by default; tests pass their own).
Future<CastDeviceItem?> showCastPickerDialog(
  BuildContext context, {
  Future<List<CastDeviceItem>> Function() discover =
      discoverCastDevicesOnNetwork,
}) {
  return showDialog<CastDeviceItem>(
    context: context,
    builder: (_) => _CastPickerDialog(discover: discover),
  );
}

class _CastPickerDialog extends StatefulWidget {
  const _CastPickerDialog({required this.discover});

  final Future<List<CastDeviceItem>> Function() discover;

  @override
  State<_CastPickerDialog> createState() => _CastPickerDialogState();
}

class _CastPickerDialogState extends State<_CastPickerDialog> {
  bool _scanning = true;
  String? _error;
  List<CastDeviceItem> _devices = const [];

  @override
  void initState() {
    super.initState();
    _scan();
  }

  Future<void> _scan() async {
    setState(() {
      _scanning = true;
      _error = null;
    });
    try {
      final found = await widget.discover();
      if (mounted) {
        setState(() {
          _devices = found;
          _scanning = false;
        });
      }
    } catch (e) {
      if (mounted) {
        setState(() {
          _error = friendlyCastError(e, operation: 'cast.discovery');
          _scanning = false;
        });
      }
    }
  }

  IconData _iconFor(String kind) => switch (kind) {
    'chromecast' => Icons.cast_rounded,
    _ => Icons.tv_rounded,
  };

  String _kindLabel(String kind) => switch (kind) {
    'chromecast' => 'Chromecast',
    _ => context.l10n.castKindDlna,
  };

  @override
  Widget build(BuildContext context) {
    return PhoenixGlassDialog(
      icon: Icons.cast_rounded,
      title: context.l10n.castToTv,
      closeTooltip: context.l10n.close,
      maxWidth: 440,
      maxHeight: 500,
      actions: [
        PhoenixIconButton(
          size: 34,
          icon: Icons.refresh_rounded,
          tooltip: context.l10n.rescanNetwork,
          onTap: _scanning ? null : _scan,
          child: _scanning
              ? const SizedBox(
                  width: 15,
                  height: 15,
                  child: CircularProgressIndicator(
                    strokeWidth: 2,
                    color: PhoenixColors.accent,
                  ),
                )
              : null,
        ),
        const SizedBox(width: 2),
      ],
      child: _scanning && _devices.isEmpty
          ? SingleChildScrollView(
              padding: EdgeInsets.symmetric(vertical: 44, horizontal: 24),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  SizedBox(
                    width: 24,
                    height: 24,
                    child: CircularProgressIndicator(
                      strokeWidth: 2.2,
                      color: PhoenixColors.accent,
                    ),
                  ),
                  SizedBox(height: 14),
                  Text(
                    context.l10n.castScanning,
                    textAlign: TextAlign.center,
                    style: TextStyle(
                      color: PhoenixColors.textSecondary,
                      fontSize: PhoenixType.body,
                    ),
                  ),
                ],
              ),
            )
          : _error != null
          ? SingleChildScrollView(
              padding: const EdgeInsets.all(24),
              child: PhoenixErrorText(_error!),
            )
          : _devices.isEmpty
          ? SingleChildScrollView(
              padding: EdgeInsets.symmetric(vertical: 38, horizontal: 24),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(
                    Icons.cast_rounded,
                    size: 32,
                    color: PhoenixColors.textDim,
                  ),
                  SizedBox(height: 12),
                  Text(
                    context.l10n.castNoneFound,
                    textAlign: TextAlign.center,
                    style: TextStyle(
                      color: PhoenixColors.textPrimary,
                      fontSize: PhoenixType.bodyLarge,
                      fontWeight: FontWeight.w500,
                    ),
                  ),
                  SizedBox(height: 6),
                  Text(
                    context.l10n.castNoneFoundHint,
                    textAlign: TextAlign.center,
                    style: TextStyle(
                      color: PhoenixColors.textMuted,
                      fontSize: PhoenixType.small,
                      height: 1.45,
                    ),
                  ),
                ],
              ),
            )
          : ListView.separated(
              shrinkWrap: true,
              padding: const EdgeInsets.fromLTRB(10, 4, 10, 12),
              itemCount: _devices.length,
              separatorBuilder: (_, _) => const SizedBox(height: 2),
              itemBuilder: (_, i) {
                final d = _devices[i];
                final isCast = d.kind == 'chromecast';
                // Its own (clear) Material: the dialog's tinted glass box would
                // otherwise hide the row's hover and splash.
                return Material(
                  type: MaterialType.transparency,
                  child: ListTile(
                    shape: RoundedRectangleBorder(
                      borderRadius: BorderRadius.circular(PhoenixRadius.md),
                    ),
                    hoverColor: const Color(0x0DFFFFFF),
                    contentPadding: const EdgeInsets.symmetric(
                      horizontal: 12,
                      vertical: 2,
                    ),
                    leading: Container(
                      width: 36,
                      height: 36,
                      decoration: BoxDecoration(
                        color: isCast
                            ? PhoenixColors.accentTint
                            : const Color(0x14FFFFFF),
                        borderRadius: BorderRadius.circular(PhoenixRadius.md),
                      ),
                      child: Icon(
                        _iconFor(d.kind),
                        size: 18,
                        color: isCast
                            ? PhoenixColors.accent
                            : PhoenixColors.textPrimary,
                      ),
                    ),
                    title: Text(
                      d.name,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Colors.white,
                        fontSize: PhoenixType.body,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                    subtitle: Text(
                      [
                        _kindLabel(d.kind),
                        if (d.model != null &&
                            d.model!.isNotEmpty &&
                            d.model != 'External Player')
                          d.model!,
                      ].join(' · '),
                      style: const TextStyle(
                        color: PhoenixColors.textMuted,
                        fontSize: PhoenixType.small,
                      ),
                    ),
                    trailing: const Icon(
                      Icons.chevron_right_rounded,
                      size: 18,
                      color: PhoenixColors.textDim,
                    ),
                    onTap: () => closeOwnRoute(context, d),
                  ),
                );
              },
            ),
    );
  }
}
