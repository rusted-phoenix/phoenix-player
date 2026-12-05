import 'dart:math' as math;

import 'package:flutter/painting.dart';

/// Where subtitles sit and how they look in the built-in player.
///
/// Desktops let mpv draw them (libass: styled ASS, picture subtitles such as
/// PGS, the user's color / size / background settings); phones and TVs draw
/// text subtitles in Flutter with the same settings.

/// mpv's own default `sub-margin-y`, in its scaled pixels (see [mpvSubMarginY]).
const int mpvDefaultSubMarginY = 22;

/// Logical pixels between the bottom of the player and the subtitles' last line.
///
/// While the controls show, subtitles clear them (seek bar included); otherwise
/// they sit a little above the bottom edge, about 5% of the player's height.
double subtitleLift({
  required bool controlsVisible,
  required double chromeHeight,
  required double playerHeight,
  double bottomInset = 0,
}) {
  final rest = (playerHeight * 0.05).clamp(24.0, 64.0);
  return (controlsVisible ? chromeHeight + 12 : rest) + bottomInset;
}

/// mpv's `sub-margin-y` that keeps subtitles [lift] logical pixels above the
/// bottom of the player (see [subtitleLift]).
///
/// media_kit has mpv draw into a texture the size of the video, which Flutter
/// then fits into the [player] (letterboxed, or cropped when [cover]). So mpv's
/// margin counts from the bottom of the picture, in "scaled pixels": as if the
/// picture were 720 pixels tall. Letterbox bars already lift the picture's bottom;
/// subtitles always stay a little inside the picture.
int mpvSubMarginY({
  required double lift,
  required Size player,
  required Size video,
  bool cover = false,
}) {
  if (player.isEmpty || !lift.isFinite) return mpvDefaultSubMarginY;
  var pictureHeight = player.height;
  if (!video.isEmpty) {
    final sx = player.width / video.width;
    final sy = player.height / video.height;
    pictureHeight = video.height * (cover ? math.max(sx, sy) : math.min(sx, sy));
  }
  final gap = (player.height - pictureHeight) / 2; // negative when cropped
  final inside = (pictureHeight * 0.05).clamp(16.0, 64.0);
  final above = math.max(inside, lift - gap);
  return (above * 720 / pictureHeight).round().clamp(0, 600);
}

/// Text style for subtitles drawn in Flutter (phones, TVs), from the user's
/// settings: [hexColor] like `#FFFFFF`, [scale] 0.5–2.0 and [background]
/// `outline` (default), `box` or `none`.
TextStyle subtitleTextStyle({
  required String hexColor,
  required double scale,
  required String background,
}) {
  const base = 32.0; // media_kit's own size; scaled by the player's size too
  final color = parseHexColor(hexColor) ?? const Color(0xFFFFFFFF);
  final outline = [
    for (final (dx, dy) in const [
      (-1.5, -1.5),
      (1.5, -1.5),
      (-1.5, 1.5),
      (1.5, 1.5),
    ])
      Shadow(offset: Offset(dx, dy), blurRadius: 1.5),
  ];
  return TextStyle(
    height: 1.4,
    fontSize: base * scale.clamp(0.5, 2.0),
    color: color,
    backgroundColor: background == 'box' ? const Color(0xA6000000) : null,
    shadows: switch (background) {
      'box' => null,
      'none' => const [
        Shadow(color: Color(0xCC000000), offset: Offset(1, 1.5), blurRadius: 2),
      ],
      _ => outline,
    },
  );
}

/// `#RRGGBB` or `#AARRGGBB` as a [Color]; null if it isn't one.
Color? parseHexColor(String hex) {
  var h = hex.trim();
  if (h.startsWith('#')) h = h.substring(1);
  if (h.length == 6) h = 'FF$h';
  if (h.length != 8) return null;
  final v = int.tryParse(h, radix: 16);
  return v == null ? null : Color(v);
}
