import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/ui/theme/phoenix_frost_backdrop.dart';
import 'package:phoenix/ui/theme/phoenix_redrawn_blur.dart';

/// Copies of the screen that the frame on screen blurs: one for each live blur,
/// or one for all that share a key. They are made again in every frame.
int liveBlurs(WidgetTester tester) => {for (final l in _layers(tester).whereType<BackdropFilterLayer>()) l.backdropKey ?? l}.length;

/// Glass on screen that blurs a second drawing of what is behind it, without
/// any copy of the screen.
int redrawnBlurs(WidgetTester tester) => _layers(tester).whereType<RedrawnBlurLayer>().length;

Iterable<Layer> _layers(WidgetTester tester) sync* {
  Iterable<Layer> below(Layer? layer) sync* {
    for (var l = layer; l != null; l = l.nextSibling) {
      yield l;
      if (l is ContainerLayer) yield* below(l.firstChild);
    }
  }

  yield* below(tester.binding.renderViews.first.debugLayer);
}

/// Live glass is drawn as with Impeller (iPhones, Macs, most Android phones)
/// until the test ends. Tests render with Skia, which has no use for it.
void redrawBlurs() {
  debugPhoenixRedrawsBlur = true;
  addTearDown(() => debugPhoenixRedrawsBlur = null);
}
