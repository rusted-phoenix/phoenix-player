import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/ui/theme/phoenix_melting_art.dart';

/// The art drawn without a layer of its own must look like the art and its
/// shade under a ShaderMask, over any wallpaper and at any point of its fade.
void main() {
  Future<ui.Image> art(WidgetTester tester, int width, int height) async => (await tester.runAsync(() async {
        final pixels = Uint8List(width * height * 4);
        for (var y = 0; y < height; y++) {
          for (var x = 0; x < width; x++) {
            final i = (y * width + x) * 4;
            // Bright and dark, colourful, with hard edges.
            pixels[i] = (x ~/ 9).isEven ? 255 : 10;
            pixels[i + 1] = (y ~/ 7) * 16 % 256;
            pixels[i + 2] = (x + y) % 256;
            pixels[i + 3] = 255;
          }
        }
        final buffer = await ui.ImmutableBuffer.fromUint8List(pixels);
        final codec = await ui.ImageDescriptor.raw(buffer, width: width, height: height, pixelFormat: ui.PixelFormat.rgba8888)
            .instantiateCodec();
        return (await codec.getNextFrame()).image;
      }))!;

  Widget masked(ui.Image? image, double shown) => ShaderMask(
        blendMode: BlendMode.dstIn,
        shaderCallback: (rect) => const LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          stops: [0.0, 0.6, 0.86, 1.0],
          colors: [Color(0xFF000000), Color(0xFF000000), Color(0x8C000000), Color(0x00000000)],
        ).createShader(rect),
        child: Stack(
          fit: StackFit.expand,
          children: [
            Opacity(opacity: shown, child: RawImage(image: image, fit: BoxFit.cover)),
            const DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  stops: [0.0, 0.35, 0.75, 1.0],
                  colors: [Color(0x80070709), Color(0x00070709), Color(0x99070709), Color(0xCC070709)],
                ),
              ),
            ),
          ],
        ),
      );

  Future<Uint8List> picture(WidgetTester tester, Widget child, Size size, Color wallpaper) async {
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: RepaintBoundary(
            key: const ValueKey('picture'),
            child: SizedBox.fromSize(size: size, child: ColoredBox(color: wallpaper, child: child)),
          ),
        ),
      ),
    );
    final boundary = tester.renderObject<RenderRepaintBoundary>(find.byKey(const ValueKey('picture')));
    return (await tester.runAsync(() async {
      final image = await boundary.toImage();
      final data = await image.toByteData();
      image.dispose();
      return data!.buffer.asUint8List();
    }))!;
  }

  for (final (name, width, height) in [('a poster', 120, 180), ('a wide picture', 300, 150)]) {
    for (final shown in [0.0, 0.3, 0.8, 1.0]) {
      testWidgets('$name, $shown of its fade', (tester) async {
        final image = await art(tester, width, height);
        addTearDown(image.dispose);
        const size = Size(390, 540);
        for (final wallpaper in const [Color(0xFF000000), Color(0xFFFFFFFF), Color(0xFF2060C0)]) {
          final old = await picture(tester, masked(image, shown), size, wallpaper);
          final now = await picture(tester, PhoenixMeltingArt(image: image, shown: shown), size, wallpaper);
          var most = 0;
          for (var i = 0; i < old.length; i++) {
            final d = (old[i] - now[i]).abs();
            if (d > most) most = d;
          }
          // Impeller dithers a gradient by a step or two.
          expect(most, lessThanOrEqualTo(ui.ImageFilter.isShaderFilterSupported ? 4 : 3), reason: '$wallpaper');
        }
      });
    }
  }

  testWidgets('before there is a picture only its shade shows', (tester) async {
    const size = Size(390, 540);
    final old = await picture(tester, masked(null, 1), size, const Color(0xFF2060C0));
    final now = await picture(tester, const PhoenixMeltingArt(image: null, shown: 0), size, const Color(0xFF2060C0));
    for (var i = 0; i < old.length; i++) {
      expect((old[i] - now[i]).abs(), lessThanOrEqualTo(2));
    }
  });

  testWidgets('needs no layer of its own', (tester) async {
    final image = await art(tester, 60, 90);
    addTearDown(image.dispose);
    await tester.pumpWidget(PhoenixMeltingArt(image: image, shown: 1));
    expect(tester.layers.whereType<ShaderMaskLayer>(), isEmpty);
    expect(tester.layers.whereType<OpacityLayer>(), isEmpty);
  });
}
