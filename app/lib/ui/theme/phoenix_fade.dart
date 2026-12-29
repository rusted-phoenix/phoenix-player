import 'package:flutter/widgets.dart';

/// Layers of an [AnimatedSwitcher] whose content can come back while it still
/// fades out (one title to the next, back, and on again): the switcher names
/// each layer after its content, and only the newest of the same name stays.
/// Two of them in one stack is an error, and one would never be cleaned up.
Widget fadingLayers(Widget? current, List<Widget> previous, {AlignmentGeometry alignment = Alignment.center}) {
  final seen = {current?.key};
  final layers = [
    for (final layer in previous.reversed)
      if (seen.add(layer.key)) layer,
  ];
  return Stack(alignment: alignment, children: [...layers.reversed, ?current]);
}
