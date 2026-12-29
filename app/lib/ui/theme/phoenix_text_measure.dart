import 'package:material_ui/material_ui.dart';

/// [text] as a [Text] with [style] draws it here: this text size, this font. The caller disposes it.
TextPainter _painted(BuildContext context, String text, TextStyle style, double width) {
  var merged = DefaultTextStyle.of(context).style.merge(style);
  if (MediaQuery.boldTextOf(context)) merged = merged.merge(const TextStyle(fontWeight: FontWeight.bold));
  return TextPainter(
    text: TextSpan(text: text, style: merged),
    textDirection: Directionality.of(context),
    textScaler: MediaQuery.textScalerOf(context),
  )..layout(maxWidth: width);
}

/// How wide [text] is on one line.
double phoenixTextWidth(BuildContext context, String text, TextStyle style) {
  final painter = _painted(context, text, style, double.infinity);
  final width = painter.width;
  painter.dispose();
  return width;
}

/// How high [text] is when its lines are at most [width] wide.
double phoenixTextHeight(BuildContext context, String text, TextStyle style, double width) {
  final painter = _painted(context, text, style, width);
  final height = painter.height;
  painter.dispose();
  return height;
}
