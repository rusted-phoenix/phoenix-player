import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../ui/mobile/mobile_platform.dart' show openExternalLink;
import '../../../ui/theme/phoenix_theme.dart';

/// Trakt's page with the apps of whoever is signed in there ("My Apps").
const traktAppsUrl = 'https://developer.trakt.tv/apps';

/// The addresses Trakt may send a sign-in back to: Windows and macOS, then
/// Android and iOS. One Trakt app holds both, so its Client ID works on every
/// device. The sign-in itself uses the same ones in `phoenix-trakt` (a test in
/// `phoenix_bridge` compares them).
const traktRedirectUris = [
  'http://127.0.0.1:43821/trakt/callback',
  'phoenix://trakt/callback',
];

const _stepStyle = TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small, height: 1.45);
const _noteStyle = TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small, height: 1.45);

/// How to make one's own Trakt app, step by step; the last step holds
/// [clientIdField]. The phone page of a TV shows the same steps.
class TraktAppGuide extends StatefulWidget {
  const TraktAppGuide({super.key, required this.clientIdField, this.openUrl = openExternalLink});

  /// Where the app's Client ID goes.
  final Widget clientIdField;

  /// Opens a page in the browser.
  final Future<void> Function(String url) openUrl;

  @override
  State<TraktAppGuide> createState() => _TraktAppGuideState();
}

class _TraktAppGuideState extends State<TraktAppGuide> {
  /// Runs while the button says "Copied".
  Timer? _copied;

  @override
  void dispose() {
    _copied?.cancel();
    super.dispose();
  }

  void _copy() {
    unawaited(Clipboard.setData(ClipboardData(text: traktRedirectUris.join('\n'))));
    _copied?.cancel();
    setState(() {
      _copied = Timer(const Duration(seconds: 2), () => setState(() => _copied = null));
    });
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 14,
      children: [
        Text(l.traktGuideIntro, style: _stepStyle),
        _Step(
          number: 1,
          text: l.traktGuideAccount,
          child: _Button(label: l.traktGuideOpen, onPressed: () => unawaited(widget.openUrl(traktAppsUrl))),
        ),
        _Step(number: 2, text: l.traktGuideCreate),
        _Step(
          number: 3,
          text: l.traktGuideRedirects,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            spacing: 4,
            children: [
              for (final uri in traktRedirectUris)
                // Smaller rather than broken: "both lines" has to look like two.
                FittedBox(
                  fit: BoxFit.scaleDown,
                  child: Text(
                    uri,
                    maxLines: 1,
                    style: const TextStyle(
                      color: PhoenixColors.textPrimary,
                      fontSize: PhoenixType.small,
                      fontFamily: 'monospace',
                    ),
                  ),
                ),
              const SizedBox(height: 4),
              _Button(label: _copied == null ? l.traktGuideCopy : l.traktGuideCopied, onPressed: _copy),
            ],
          ),
        ),
        _Step(number: 4, text: l.traktGuideClientId, child: widget.clientIdField),
        Text('${l.traktGuideReuse}\n${l.traktGuideUnused}', style: _noteStyle),
      ],
    );
  }
}

/// One numbered step, with what it needs below its text.
class _Step extends StatelessWidget {
  const _Step({required this.number, required this.text, this.child});

  final int number;
  final String text;
  final Widget? child;

  @override
  Widget build(BuildContext context) => Row(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      SizedBox(
        width: 20,
        child: Text('$number', style: _stepStyle.copyWith(fontWeight: FontWeight.w700)),
      ),
      Expanded(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: 8,
          children: [
            Text(text, style: _stepStyle),
            ?child,
          ],
        ),
      ),
    ],
  );
}

class _Button extends StatelessWidget {
  const _Button({required this.label, required this.onPressed});

  final String label;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) => Align(
    alignment: AlignmentDirectional.centerStart,
    child: OutlinedButton(onPressed: onPressed, style: phoenixOutlinedButtonStyle(), child: Text(label)),
  );
}
