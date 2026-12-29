import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/ui/theme/phoenix_frost_backdrop.dart';
import 'package:phoenix/ui/theme/phoenix_redrawn_blur.dart';

/// Copies of the screen that the frame on screen blurs: one for each live blur,
/// or one for all that share a key. They are made again in every frame.
int liveBlurs(WidgetTester tester) => {
      for (final layer in _layers(tester))
        if (layer case BackdropFilterLayer(:final backdropKey) || RedrawnBlurLayer(:final backdropKey, copiesScreen: true))
          backdropKey ?? layer,
    }.length;

/// Glass on screen that blurs a second drawing of what is behind it, without
/// any copy of the screen.
int redrawnBlurs(WidgetTester tester) => _layers(tester).whereType<RedrawnBlurLayer>().where((l) => !l.copiesScreen).length;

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

/// Blurs that the glass on screen draws, with the blurs of other glass that
/// shows in it.
int blursDrawn(WidgetTester tester) => _layers(tester)
    .whereType<RedrawnBlurLayer>()
    .fold(0, (sum, glass) => sum + buildAgain(glass).calls.where((c) => c == 'pushImageFilter').length);

/// What [glass] asks the engine for when it has to draw.
CountingSceneBuilder buildAgain(RedrawnBlurLayer glass) {
  final builder = CountingSceneBuilder();
  // Without a layer of its own from the last frame it has to; the next frame
  // must not get the counted one.
  // ignore_for_file: invalid_use_of_protected_member
  glass.engineLayer = null;
  glass.addToScene(builder);
  final kept = glass.engineLayer as CountedLayer?;
  glass.engineLayer = null;
  kept?.disposed = false;
  return builder;
}

/// Hands out a layer for each push and remembers which were let go.
class CountingSceneBuilder implements ui.SceneBuilder {
  final calls = <String>[];
  final made = <CountedLayer>[];
  final transforms = <Float64List>[];

  @override
  dynamic noSuchMethod(Invocation call) {
    calls.add(call.memberName.toString().split('"')[1]);
    if (calls.last == 'pushTransform') transforms.add(call.positionalArguments.first as Float64List);
    if (!calls.last.startsWith('push')) return null;
    made.add(CountedLayer());
    return made.last;
  }
}

class CountedLayer
    implements
        ui.TransformEngineLayer,
        ui.OffsetEngineLayer,
        ui.ClipRectEngineLayer,
        ui.ClipRRectEngineLayer,
        ui.ClipRSuperellipseEngineLayer,
        ui.ClipPathEngineLayer,
        ui.OpacityEngineLayer,
        ui.ColorFilterEngineLayer,
        ui.ImageFilterEngineLayer,
        ui.BackdropFilterEngineLayer,
        ui.ShaderMaskEngineLayer {
  bool disposed = false;

  @override
  void dispose() => disposed = true;

  @override
  dynamic noSuchMethod(Invocation call) => null;
}
