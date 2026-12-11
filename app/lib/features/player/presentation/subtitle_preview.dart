import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../ui/desktop/window_chrome.dart' show isDesktopHost;
import '../../../ui/theme/phoenix_theme.dart';
import '../application/subtitle_layout.dart';

/// A small "screen" in Settings → Subtitles that shows a sample line with the
/// user's subtitle size, color and style, the way the player will draw it.
///
/// Desktops (mpv draws the subtitles): a scaled-down player, so the text keeps
/// mpv's size relative to the picture. Phones and TVs (Flutter draws them, as
/// media_kit's subtitle view): the text at its real on-screen size over a strip
/// of the picture, since a scaled-down phone player would be too small to read.
class SubtitlePreview extends StatelessWidget {
  const SubtitlePreview({
    super.key,
    required this.hexColor,
    required this.scalePct,
    required this.background,
    this.drawnByMpv,
  });

  /// `#RRGGBB` subtitle color from Settings.
  final String hexColor;

  /// Subtitle size from Settings, in percent (100 = default).
  final int scalePct;

  /// Subtitle style from Settings: `outline`, `box` or `none`.
  final String background;

  /// Whether mpv draws subtitles on this device; null = desktop hosts.
  final bool? drawnByMpv;

  /// A player canvas on which [subtitleTextStyle]'s 32 px base matches mpv's
  /// default font size (55 of 720 scaled pixels), 16:9.
  static const Size mpvCanvas = Size(32 * 720 / 55 * 16 / 9, 32 * 720 / 55);

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final style = subtitleTextStyle(
      hexColor: hexColor,
      scale: scalePct / 100,
      background: background,
    );
    // An explicit scaler, like the player: the system text size doesn't apply.
    Text sample(double factor) => Text(
      l.subtitlePreviewSample,
      key: const ValueKey('subtitle-preview-text'),
      textAlign: TextAlign.center,
      style: style,
      textScaler: TextScaler.linear(factor),
    );
    final mpv = drawnByMpv ?? isDesktopHost;

    final Widget content;
    if (mpv) {
      content = LayoutBuilder(
        builder: (context, box) {
          final width = box.maxWidth.isFinite ? box.maxWidth : mpvCanvas.width;
          final height = (width / 2.6).clamp(150.0, 260.0);
          // The bottom of a player as wide as the preview; mpv keeps the
          // subtitles about 5% of the picture's height above its bottom.
          return SizedBox(
            width: width,
            height: height,
            child: FittedBox(
              fit: BoxFit.fitWidth,
              alignment: Alignment.bottomCenter,
              clipBehavior: Clip.hardEdge,
              child: SizedBox.fromSize(
                size: mpvCanvas,
                child: Padding(
                  padding: EdgeInsets.fromLTRB(24, 0, 24, mpvCanvas.height * 0.05),
                  child: Align(alignment: Alignment.bottomCenter, child: sample(1)),
                ),
              ),
            ),
          );
        },
      );
    } else {
      // media_kit scales its subtitles by the player's area against 1080p; the
      // player fills the screen.
      final screen = MediaQuery.sizeOf(context);
      final factor = math.sqrt(
        (screen.width * screen.height / (1920 * 1080)).clamp(0.0, 1.0),
      );
      final lift = (screen.shortestSide * 0.05).clamp(24.0, 64.0);
      content = ConstrainedBox(
        constraints: const BoxConstraints(minHeight: 120),
        child: Padding(
          padding: EdgeInsets.fromLTRB(16, 40, 16, lift),
          child: Align(
            alignment: Alignment.bottomCenter,
            child: sample(factor),
          ),
        ),
      );
    }

    return Semantics(
      label: l.subtitlePreviewLabel,
      child: ClipRRect(
        borderRadius: BorderRadius.circular(PhoenixRadius.lg),
        child: Stack(
          children: [
            const Positioned.fill(child: _NightScene()),
            content,
            Positioned(
              left: 12,
              top: 12,
              child: PhoenixTag(label: l.subtitlePreviewLabel),
            ),
          ],
        ),
      ),
    );
  }
}

/// A dusky street scene behind the sample: dark sky, a warm glow low in the
/// middle (where subtitles sit, so the outline/box/shadow choice shows), dark
/// ground and a soft vignette.
class _NightScene extends StatelessWidget {
  const _NightScene();

  @override
  Widget build(BuildContext context) {
    return const DecoratedBox(
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          colors: [Color(0xFF0B1120), Color(0xFF1D2840), Color(0xFF6B5A4E), Color(0xFF2A2420)],
          stops: [0, 0.45, 0.72, 1],
        ),
      ),
      child: DecoratedBox(
        decoration: BoxDecoration(
          gradient: RadialGradient(
            center: Alignment(0, 0.55),
            radius: 0.9,
            colors: [Color(0x99FFD7A0), Color(0x00FFD7A0)],
          ),
        ),
        child: DecoratedBox(
          decoration: BoxDecoration(
            gradient: RadialGradient(
              radius: 1.2,
              colors: [Color(0x00000000), Color(0x8C000000)],
              stops: [0.55, 1],
            ),
          ),
        ),
      ),
    );
  }
}
