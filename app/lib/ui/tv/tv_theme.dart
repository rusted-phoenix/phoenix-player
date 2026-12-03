import 'package:material_ui/material_ui.dart';

/// Sizes of the Android TV screens, in logical pixels on the TV's 960×540
/// canvas (a 1080p TV draws two physical pixels per logical one).
///
/// The safe area follows the TV guidelines: 5% of the width on the sides and
/// of the height top and bottom, so nothing is lost to overscan.
abstract final class TvMetrics {
  /// Width of the closed side rail; every page starts right of it.
  static const double railWidth = 76;

  /// Width of the open side rail (with labels).
  static const double railOpenWidth = 280;

  /// Left inset of the open rail's items (the 5% safe margin).
  static const double railOpenInset = 48;

  /// Rail buttons are this tall (and this wide when the rail is closed).
  static const double railItemSize = 38;

  /// Safe margins at the top and bottom of the screen.
  static const double safeTop = 27;
  static const double safeBottom = 27;

  /// Left edge of a page's own content, from the right edge of the closed rail.
  static const double pageInset = 28;

  /// Right safe margin.
  static const double safeRight = 48;

  /// Landscape cards (Continue watching, Spotlight).
  static const Size landscapeCard = Size(192, 108);

  /// Poster cards.
  static const Size posterCard = Size(110, 165);

  /// Gap between two cards in a row.
  static const double cardGap = 18;

  /// A focused card grows by this factor.
  static const double focusScale = 1.08;
}

/// Colours used only by the TV screens.
abstract final class TvColors {
  /// Icons of the closed rail (dimmer than on desktop: they sit on artwork).
  static const railIcon = Color(0xFF8A8F9B);

  /// Labels of the open rail.
  static const railLabel = Color(0xFFC9CDD6);

  /// Background of the rail button of the page you are on.
  static const railActive = Color(0x14FFFFFF);

  /// Secondary text on artwork (meta lines, kickers).
  static const textSoft = Color(0xFFC9CDD6);

  /// The synopsis under a hero title.
  static const synopsis = Color(0xFFD8DBE2);
}
