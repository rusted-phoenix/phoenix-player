import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../../ui/mobile/mobile_platform.dart';
import '../../../ui/theme/phoenix_focus.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../application/error_report.dart';

/// How long an error notice stays up.
const errorNoticeDuration = Duration(seconds: 7);

/// Shows the app-wide error notice ([showErrorNotice]) over [child]: a small
/// panel at the bottom with an error icon, gone after [errorNoticeDuration] or a
/// tap (on TV it can't take focus, so it only times out). A new error replaces
/// the one on screen.
class ErrorNoticeHost extends StatefulWidget {
  /// Wraps the whole app (`MaterialApp.builder`).
  const ErrorNoticeHost({super.key, required this.child});

  /// The app.
  final Widget child;

  @override
  State<ErrorNoticeHost> createState() => _ErrorNoticeHostState();
}

class _ErrorNoticeHostState extends State<ErrorNoticeHost> {
  ErrorNotice? _notice;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    errorNotices.addListener(_onNotice);
    _onNotice();
  }

  @override
  void dispose() {
    errorNotices.removeListener(_onNotice);
    _timer?.cancel();
    super.dispose();
  }

  void _onNotice() {
    final next = errorNotices.value;
    if (next == null || identical(next, _notice)) return;
    _timer?.cancel();
    setState(() => _notice = next);
    _timer = Timer(errorNoticeDuration, _dismiss);
  }

  void _dismiss() {
    _timer?.cancel();
    if (!mounted) return;
    setState(() => _notice = null);
    errorNotices.value = null;
  }

  @override
  Widget build(BuildContext context) {
    final notice = _notice;
    final bottom = MediaQuery.viewPaddingOf(context).bottom + (isMobileHost && !isTvUi ? PhoenixMetrics.mobileNoticeInset : 28);
    final panel = notice == null
        ? const SizedBox.shrink(key: ValueKey('no-error-notice'))
        : _NoticePanel(key: ValueKey(notice.id), message: notice.message, onTap: isTvUi ? null : _dismiss);
    return Stack(
      fit: StackFit.expand,
      children: [
        widget.child,
        Positioned(
          left: 16,
          right: 16,
          bottom: bottom,
          child: Center(
            child: AnimatedSwitcher(
              duration: const Duration(milliseconds: 180),
              child: panel,
            ),
          ),
        ),
      ],
    );
  }
}

class _NoticePanel extends StatelessWidget {
  const _NoticePanel({super.key, required this.message, this.onTap});

  final String message;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final body = Container(
      constraints: const BoxConstraints(maxWidth: 560),
      padding: const EdgeInsets.fromLTRB(14, 11, 16, 11),
      decoration: BoxDecoration(
        color: PhoenixColors.glassPopover,
        borderRadius: BorderRadius.circular(PhoenixRadius.lg),
        border: Border.all(color: PhoenixColors.glassRimStrong),
        boxShadow: const [BoxShadow(color: Color(0x66000000), blurRadius: 20, offset: Offset(0, 8))],
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          const Icon(Icons.error_outline_rounded, size: 18, color: PhoenixColors.badRed),
          const SizedBox(width: 10),
          Flexible(
            child: Text(
              message,
              maxLines: 4,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.small,
                fontWeight: FontWeight.w500,
                height: 1.4,
                decoration: TextDecoration.none,
              ),
            ),
          ),
        ],
      ),
    );
    return Semantics(
      liveRegion: true,
      child: onTap == null
          ? IgnorePointer(child: body)
          : MouseRegion(
              cursor: SystemMouseCursors.click,
              child: GestureDetector(onTap: onTap, child: body),
            ),
    );
  }
}
