import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/ui/theme/phoenix_baked_blur.dart';

/// A `w` x `h` opaque image filled by [rgb].
Uint8List _image(int w, int h, List<int> Function(int x, int y) rgb) {
  final out = Uint8List(w * h * 4);
  for (var y = 0; y < h; y++) {
    for (var x = 0; x < w; x++) {
      final c = rgb(x, y);
      final i = (y * w + x) * 4;
      out
        ..[i] = c[0]
        ..[i + 1] = c[1]
        ..[i + 2] = c[2]
        ..[i + 3] = 255;
    }
  }
  return out;
}

int _red(Uint8List px, int w, int x, int y) => px[(y * w + x) * 4];

void main() {
  test('a flat colour stays flat, edges included (clamped, not faded)', () {
    final src = _image(12, 8, (_, _) => [40, 120, 200]);
    final out = blurRgba(src, 12, 8, 3);
    expect(out, src);
  });

  test('a hard edge becomes a smooth, monotonic ramp: no blocks', () {
    // Left half black, right half white, the shape the wallpaper's big
    // upscaled pixels have; the blur must turn the step into a gradient whose
    // neighbouring pixels never jump by more than a few levels.
    const w = 64;
    final src = _image(w, 4, (x, _) => x < w / 2 ? [0, 0, 0] : [255, 255, 255]);
    final out = blurRgba(src, w, 4, 8);
    var maxStep = 0;
    for (var x = 1; x < w; x++) {
      final step = _red(out, w, x, 2) - _red(out, w, x - 1, 2);
      expect(step, greaterThanOrEqualTo(0), reason: 'ramp must not go back down at x=$x');
      if (step > maxStep) maxStep = step;
    }
    expect(maxStep, lessThan(16));
    expect(_red(out, w, 0, 2), lessThan(4));
    expect(_red(out, w, w - 1, 2), greaterThan(251));
  });

  test('upsampling keeps corners and interpolates between pixels', () {
    final src = _image(2, 1, (x, _) => x == 0 ? [0, 0, 0] : [200, 200, 200]);
    final out = upsampleRgba(src, 2, 1, 4);
    const w = 8;
    expect(_red(out, w, 0, 0), 0);
    expect(_red(out, w, w - 1, 0), 200);
    for (var x = 1; x < w; x++) {
      expect(_red(out, w, x, 0), greaterThanOrEqualTo(_red(out, w, x - 1, 0)));
    }
  });

  test('the colour matrix runs after the blur and keeps alpha premultiplied', () {
    final src = _image(3, 3, (_, _) => [100, 100, 100]);
    // Identity colour, alpha scaled to 0.5.
    const half = <double>[
      1, 0, 0, 0, 0, //
      0, 1, 0, 0, 0, //
      0, 0, 1, 0, 0, //
      0, 0, 0, 0.5, 0,
    ];
    final out = blurRgba(src, 3, 3, 1, colorMatrix: half);
    expect(out[3], 128); // 255 * 0.5, rounded
    expect(out[0], 50); // 100 premultiplied by 0.5
  });
}
