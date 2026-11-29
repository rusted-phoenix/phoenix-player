import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/cast.dart' as cast_api;
import '../../../src/rust/api/types.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../../l10n/l10n.dart';

/// Shows a Cinema Noir network Cast dialog strictly for Chromecast and DLNA Smart TVs
/// (external players like VLC/mpv live separately on the Watch Now split button).
Future<CastDeviceItem?> showCastPickerDialog(BuildContext context) {
  return showDialog<CastDeviceItem>(
    context: context,
    builder: (_) => const _CastPickerDialog(),
  );
}

class _CastPickerDialog extends StatefulWidget {
  const _CastPickerDialog();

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
      final found = await cast_api.discoverCastDevices();
      if (mounted) {
        setState(() {
          _devices = found;
          _scanning = false;
        });
      }
    } catch (e) {
      if (mounted) {
        setState(() {
          _error = '$e';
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
    return Dialog(
      backgroundColor: PhoenixColors.bgElevated,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(PhoenixRadius.xl),
        side: const BorderSide(color: PhoenixColors.borderMedium),
      ),
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 440, maxHeight: 500),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(20, 16, 12, 12),
              child: Row(
                children: [
                  const Icon(Icons.cast_rounded, size: 19, color: PhoenixColors.accent),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Text(
                      context.l10n.castToTv,
                      style: TextStyle(
                        color: Colors.white,
                        fontSize: PhoenixType.lead,
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ),
                  IconButton(
                    tooltip: context.l10n.rescanNetwork,
                    onPressed: _scanning ? null : _scan,
                    icon: _scanning
                        ? const SizedBox(
                            width: 15,
                            height: 15,
                            child: CircularProgressIndicator(
                              strokeWidth: 2,
                              color: PhoenixColors.accent,
                            ),
                          )
                        : const Icon(
                            Icons.refresh_rounded,
                            size: 18,
                            color: PhoenixColors.textSecondary,
                          ),
                  ),
                  IconButton(
                    tooltip: context.l10n.close,
                    onPressed: () => Navigator.of(context).pop(),
                    icon: const Icon(Icons.close_rounded, size: 18, color: PhoenixColors.textMuted),
                  ),
                ],
              ),
            ),
            const Divider(height: 1, color: PhoenixColors.borderSubtle),
            Flexible(
              child: _scanning && _devices.isEmpty
                  ? Padding(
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
                            style: TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
                          ),
                        ],
                      ),
                    )
                  : _error != null
                      ? Padding(
                          padding: const EdgeInsets.all(24),
                          child: Text(
                            _error!,
                            style: const TextStyle(color: Colors.redAccent, fontSize: PhoenixType.body),
                          ),
                        )
                      : _devices.isEmpty
                          ? Padding(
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
                              padding: const EdgeInsets.symmetric(vertical: 8),
                              itemCount: _devices.length,
                              separatorBuilder: (_, _) =>
                                  const Divider(height: 1, color: PhoenixColors.borderSubtle),
                              itemBuilder: (_, i) {
                                final d = _devices[i];
                                final isCast = d.kind == 'chromecast';
                                return ListTile(
                                  contentPadding:
                                      const EdgeInsets.symmetric(horizontal: 20, vertical: 4),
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
                                  onTap: () => Navigator.of(context).pop(d),
                                );
                              },
                            ),
            ),
          ],
        ),
      ),
    );
  }
}
