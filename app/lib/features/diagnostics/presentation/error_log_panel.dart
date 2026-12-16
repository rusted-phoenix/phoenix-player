import 'dart:io' show Platform;

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/diagnostics.dart' as diagnostics;
import '../../../src/rust/api/types.dart' show ErrorLogStatusItem;
import '../../../ui/desktop/window_chrome.dart' show isDesktopHost;
import '../../../ui/theme/phoenix_focus.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../update/application/update_providers.dart';
import '../application/error_report.dart';
import 'phoenix_error_text.dart';

/// Settings → About → Error log: how many errors the on-device log holds, and
/// Copy (for a bug report), Open folder (desktop) and Clear. The log never
/// leaves the device on its own.
class ErrorLogPanel extends ConsumerStatefulWidget {
  /// Creates the panel.
  const ErrorLogPanel({super.key});

  @override
  ConsumerState<ErrorLogPanel> createState() => _ErrorLogPanelState();
}

class _ErrorLogPanelState extends ConsumerState<ErrorLogPanel> {
  ErrorLogStatusItem? _status;
  String? _notice;
  bool _noticeIsError = false;

  @override
  void initState() {
    super.initState();
    errorLogRevision.addListener(_recount);
    _recount();
  }

  @override
  void dispose() {
    errorLogRevision.removeListener(_recount);
    super.dispose();
  }

  void _recount() {
    ErrorLogStatusItem? status;
    try {
      status = diagnostics.errorLogStatus();
    } catch (_) {
      status = null; // Not started: show no count.
    }
    if (mounted) setState(() => _status = status);
  }

  void _say(String text, {bool error = false}) {
    if (!mounted) return;
    setState(() {
      _notice = text;
      _noticeIsError = error;
    });
  }

  Future<void> _copy() async {
    final l = context.l10n;
    try {
      final version = ref.read(appVersionProvider).value ?? '?';
      final header = 'Phoenix Player $version, ${Platform.operatingSystem} ${Platform.operatingSystemVersion}';
      await Clipboard.setData(ClipboardData(text: '$header\n\n${diagnostics.errorLogText()}'));
      _say(l.errorLogCopied);
    } catch (e) {
      _say(reportError('settings', e, notify: false), error: true);
    }
  }

  void _openFolder() {
    try {
      diagnostics.openErrorLogFolder();
    } catch (e) {
      _say(reportError('settings', e, describe: context.l10n.couldNotOpenFolder, notify: false), error: true);
    }
  }

  void _clear() {
    final l = context.l10n;
    try {
      diagnostics.clearErrorLog();
      _recount();
      _say(l.errorLogCleared);
    } catch (e) {
      _say(reportError('settings', e, notify: false), error: true);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final status = _status;
    // Copy and Clear also cover the app's own warnings, which aren't counted.
    final empty = status == null || status.entries == 0;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            status == null ? l.errorLogTitle : l.errorLogCount(status.errors),
            style: const TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: PhoenixType.body,
              fontWeight: FontWeight.w600,
            ),
          ),
          const SizedBox(height: 4),
          Text(
            isTvUi ? l.errorLogSubtitleTv : l.errorLogSubtitle,
            style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small, height: 1.45),
          ),
          const SizedBox(height: 12),
          Wrap(
            spacing: 10,
            runSpacing: 10,
            children: [
              // A TV has no clipboard to paste from or folder to open.
              if (!isTvUi)
                OutlinedButton.icon(
                  onPressed: empty ? null : _copy,
                  icon: const Icon(Icons.copy_rounded, size: 15),
                  label: Text(l.errorLogCopy),
                  style: phoenixOutlinedButtonStyle(),
                ),
              if (isDesktopHost && !isTvUi)
                OutlinedButton.icon(
                  onPressed: _openFolder,
                  icon: const Icon(Icons.folder_open_rounded, size: 15),
                  label: Text(l.openFolder),
                  style: phoenixOutlinedButtonStyle(),
                ),
              OutlinedButton.icon(
                onPressed: empty ? null : _clear,
                icon: const Icon(Icons.delete_outline_rounded, size: 15),
                label: Text(l.errorLogClear),
                style: phoenixOutlinedButtonStyle(),
              ),
            ],
          ),
          if (_notice != null) ...[
            const SizedBox(height: 10),
            if (_noticeIsError)
              PhoenixErrorText(_notice!)
            else
              Text(
                _notice!,
                style: const TextStyle(color: PhoenixColors.healthyGreen, fontSize: PhoenixType.small),
              ),
          ],
        ],
      ),
    );
  }
}
