import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import 'phoenix_image.dart';

/// Remote artwork, blurred once on the CPU and drawn as a plain image that
/// covers its box. Cheap to scroll, move, scale or tilt: nothing is re-blurred
/// per frame.
///
/// The blur is computed in Dart ([blurRgba]) instead of with a GPU
/// `ImageFilter.blur`: Impeller (macOS, iOS, Android) draws large blur radii
/// from a heavily downsampled copy, which left visible blocks in the screen
/// wallpaper, while Skia on Windows looked smooth. Pixels computed here look
/// the same under every renderer.
class PhoenixBakedBlur extends StatefulWidget {
  const PhoenixBakedBlur({
    super.key,
    required this.url,
    required this.decodeWidth,
    required this.sigma,
    this.colorMatrix,
    this.fallback,
  });

  /// Image URL.
  final String url;

  /// Decode width of the source in pixels; small, it is blurred anyway.
  final int decodeWidth;

  /// Blur radius (Gaussian sigma) in logical pixels at the size it is shown.
  final double sigma;

  /// Optional 4x5 colour matrix (as for `ColorFilter.matrix`) applied after
  /// the blur.
  final List<double>? colorMatrix;

  /// Shown when the image can't be loaded or read.
  final Widget? fallback;

  @override
  State<PhoenixBakedBlur> createState() => _PhoenixBakedBlurState();
}

class _PhoenixBakedBlurState extends State<PhoenixBakedBlur> {
  ImageStream? _stream;
  ImageStreamListener? _listener;

  /// Source pixels (premultiplied RGBA) and size.
  Uint8List? _pixels;
  int _w = 0;
  int _h = 0;

  ui.Image? _baked;
  ({double sigma, int scale})? _bakedFor;
  Size _size = Size.zero;
  int _generation = 0;

  /// Counts the pictures: only the newest is read to the end.
  int _picture = 0;
  bool _failed = false;

  /// A bake is running; [_again] asks for one more when it ends (window
  /// resizes change the size every frame, one blur at a time is enough).
  bool _busy = false;
  bool _again = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _resolve();
  }

  @override
  void didUpdateWidget(PhoenixBakedBlur old) {
    super.didUpdateWidget(old);
    if (old.url != widget.url || old.decodeWidth != widget.decodeWidth) {
      _resolve();
    } else if (old.sigma != widget.sigma || !listEquals(old.colorMatrix, widget.colorMatrix)) {
      _bakedFor = null;
      _scheduleBake();
    }
  }

  void _resolve() {
    final stream = PhoenixNetworkImage.provider(
      widget.url,
      widget.decodeWidth,
    ).resolve(createLocalImageConfiguration(context));
    if (stream.key == _stream?.key) return;
    _stopListening();
    _stream = stream;
    _listener = ImageStreamListener(
      (info, _) => _onImage(info),
      onError: (_, _) {
        if (mounted) setState(() => _failed = true);
      },
    );
    stream.addListener(_listener!);
  }

  Future<void> _onImage(ImageInfo info) async {
    final image = info.image;
    // Not [_generation]: a change of size blurs the picture before once more,
    // which must not throw the new one away.
    final gen = ++_picture;
    final w = image.width;
    final h = image.height;
    final data = await _read(image, () => mounted && gen == _picture);
    info.dispose();
    if (!mounted || gen != _picture) return;
    if (data == null) {
      setState(() => _failed = true);
      return;
    }
    _generation++; // A blur of the picture before that still runs is stale.
    _pixels = data.buffer.asUint8List(data.offsetInBytes, data.lengthInBytes);
    _w = w;
    _h = h;
    _failed = false;
    _bakedFor = null;
    unawaited(_bake());
  }

  /// The pixels of [image], as long as they are [wanted]. A graphics card that
  /// is very busy now and then fails to hand them back.
  static Future<ByteData?> _read(ui.Image image, bool Function() wanted) async {
    for (var left = 2; wanted(); left--) {
      try {
        return await image.toByteData();
      } catch (_) {
        if (left == 0) return null;
      }
      await Future<void>.delayed(const Duration(milliseconds: 400));
    }
    return null;
  }

  void _stopListening() {
    final l = _listener;
    if (l != null) _stream?.removeListener(l);
    _listener = null;
  }

  void _scheduleBake() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _bake();
    });
  }

  Future<void> _bake() async {
    if (_busy) {
      _again = true;
      return;
    }
    _busy = true;
    try {
      await _bakeOnce();
    } finally {
      _busy = false;
    }
    if (_again && mounted) {
      _again = false;
      await _bake();
    }
  }

  Future<void> _bakeOnce() async {
    final pixels = _pixels;
    if (pixels == null || _size.isEmpty || _w == 0 || _h == 0) return;
    // BoxFit.cover: logical pixels per source pixel.
    final cover = math.max(_size.width / _w, _size.height / _h);
    final sigmaSrc = widget.sigma / cover;
    // Upsample first when one source pixel spans much of the blur radius on
    // screen (> sigma / 6), so the GPU's bilinear stretch of the result shows
    // no grid. Independent of the pixel ratio: both sides scale with it.
    final scale = bakeUpscale(cover, widget.sigma);
    final last = _bakedFor;
    if (last != null && last.scale == scale && (last.sigma - sigmaSrc).abs() <= last.sigma * 0.08) return;
    final gen = ++_generation;
    final image = await bakeBlur(pixels, _w, _h, sigma: sigmaSrc, scale: scale, colorMatrix: widget.colorMatrix);
    if (!mounted || gen != _generation) {
      image.dispose();
      return;
    }
    setState(() {
      _baked?.dispose();
      _baked = image;
      _bakedFor = (sigma: sigmaSrc, scale: scale);
    });
  }

  @override
  void dispose() {
    _generation++;
    _stopListening();
    _baked?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    if (_failed && _baked == null) return widget.fallback ?? const SizedBox.shrink();
    return LayoutBuilder(
      builder: (context, c) {
        final size = c.biggest;
        if (size != _size) {
          _size = size;
          _scheduleBake();
        }
        final img = _baked;
        return AnimatedOpacity(
          opacity: img == null ? 0 : 1,
          duration: phoenixImageFadeIn,
          child: img == null
              ? const SizedBox.expand()
              : RawImage(image: img, fit: BoxFit.cover),
        );
      },
    );
  }
}

/// How many times to enlarge a blur source before blurring it: enough that
/// one source pixel spans at most sigma / 6 on screen, so the GPU's bilinear
/// stretch of the result shows no grid. [span] is the logical pixels one
/// source pixel covers on screen, [sigma] the blur in logical pixels.
int bakeUpscale(double span, double sigma) => (6 * span / sigma).ceil().clamp(1, 4);

/// [pixels] (premultiplied RGBA, [width] x [height]) enlarged [scale] times,
/// blurred with [sigma] source pixels and passed through [colorMatrix], on a
/// background isolate; returned as an image ([width] * [scale] wide).
Future<ui.Image> bakeBlur(
  Uint8List pixels,
  int width,
  int height, {
  required double sigma,
  int scale = 1,
  List<double>? colorMatrix,
}) async {
  final out = await compute(
    _bakeIsolate,
    (pixels: pixels, w: width, h: height, scale: scale, sigma: sigma * scale, matrix: colorMatrix),
  );
  return _decode(out, width * scale, height * scale);
}

Future<ui.Image> _decode(Uint8List rgba, int w, int h) {
  return ui.ImmutableBuffer.fromUint8List(rgba).then((buffer) async {
    final descriptor = ui.ImageDescriptor.raw(buffer, width: w, height: h, pixelFormat: ui.PixelFormat.rgba8888);
    final codec = await descriptor.instantiateCodec();
    final frame = await codec.getNextFrame();
    codec.dispose();
    descriptor.dispose();
    buffer.dispose();
    return frame.image;
  });
}

Uint8List _bakeIsolate(({Uint8List pixels, int w, int h, int scale, double sigma, List<double>? matrix}) job) {
  final src = job.scale == 1 ? job.pixels : upsampleRgba(job.pixels, job.w, job.h, job.scale);
  return blurRgba(src, job.w * job.scale, job.h * job.scale, job.sigma, colorMatrix: job.matrix);
}

/// [rgba] (premultiplied, `width` x `height`) enlarged [scale] times with
/// bilinear filtering.
Uint8List upsampleRgba(Uint8List rgba, int width, int height, int scale) {
  final ow = width * scale;
  final oh = height * scale;
  final out = Uint8List(ow * oh * 4);
  for (var y = 0; y < oh; y++) {
    final fy = ((y + 0.5) / scale - 0.5).clamp(0.0, height - 1.0);
    final y0 = fy.floor();
    final y1 = math.min(y0 + 1, height - 1);
    final ty = fy - y0;
    for (var x = 0; x < ow; x++) {
      final fx = ((x + 0.5) / scale - 0.5).clamp(0.0, width - 1.0);
      final x0 = fx.floor();
      final x1 = math.min(x0 + 1, width - 1);
      final tx = fx - x0;
      final i00 = (y0 * width + x0) * 4;
      final i01 = (y0 * width + x1) * 4;
      final i10 = (y1 * width + x0) * 4;
      final i11 = (y1 * width + x1) * 4;
      final o = (y * ow + x) * 4;
      for (var c = 0; c < 4; c++) {
        final top = rgba[i00 + c] + (rgba[i01 + c] - rgba[i00 + c]) * tx;
        final bottom = rgba[i10 + c] + (rgba[i11 + c] - rgba[i10 + c]) * tx;
        out[o + c] = (top + (bottom - top) * ty).round();
      }
    }
  }
  return out;
}

/// Gaussian blur of [rgba] (premultiplied RGBA, row by row, `width` x `height`)
/// with standard deviation [sigma] in pixels; edges are clamped (as
/// `TileMode.clamp`). An optional [colorMatrix] (4x5, as for
/// `ColorFilter.matrix`, on unpremultiplied 0-255 values) is applied after.
Uint8List blurRgba(Uint8List rgba, int width, int height, double sigma, {List<double>? colorMatrix}) {
  final n = width * height * 4;
  final a = Float32List(n);
  for (var i = 0; i < n; i++) {
    a[i] = rgba[i].toDouble();
  }
  if (sigma >= 0.3) {
    final radius = (sigma * 3).ceil();
    final kernel = Float32List(radius * 2 + 1);
    var sum = 0.0;
    for (var k = -radius; k <= radius; k++) {
      final v = math.exp(-(k * k) / (2 * sigma * sigma));
      kernel[k + radius] = v;
      sum += v;
    }
    for (var k = 0; k < kernel.length; k++) {
      kernel[k] /= sum;
    }
    final b = Float32List(n);
    // Horizontal pass: a -> b.
    for (var y = 0; y < height; y++) {
      final row = y * width;
      for (var x = 0; x < width; x++) {
        var r = 0.0, g = 0.0, bl = 0.0, al = 0.0;
        for (var k = -radius; k <= radius; k++) {
          final sx = (x + k).clamp(0, width - 1);
          final i = (row + sx) * 4;
          final w = kernel[k + radius];
          r += a[i] * w;
          g += a[i + 1] * w;
          bl += a[i + 2] * w;
          al += a[i + 3] * w;
        }
        final o = (row + x) * 4;
        b[o] = r;
        b[o + 1] = g;
        b[o + 2] = bl;
        b[o + 3] = al;
      }
    }
    // Vertical pass: b -> a.
    for (var x = 0; x < width; x++) {
      for (var y = 0; y < height; y++) {
        var r = 0.0, g = 0.0, bl = 0.0, al = 0.0;
        for (var k = -radius; k <= radius; k++) {
          final sy = (y + k).clamp(0, height - 1);
          final i = (sy * width + x) * 4;
          final w = kernel[k + radius];
          r += b[i] * w;
          g += b[i + 1] * w;
          bl += b[i + 2] * w;
          al += b[i + 3] * w;
        }
        final o = (y * width + x) * 4;
        a[o] = r;
        a[o + 1] = g;
        a[o + 2] = bl;
        a[o + 3] = al;
      }
    }
  }
  final out = Uint8List(n);
  final m = colorMatrix;
  for (var i = 0; i < n; i += 4) {
    if (m == null) {
      for (var c = 0; c < 4; c++) {
        out[i + c] = a[i + c].round().clamp(0, 255);
      }
      continue;
    }
    // Unpremultiply, apply the matrix, premultiply again.
    final alpha = a[i + 3];
    final inv = alpha > 0 ? 255 / alpha : 0.0;
    final r = a[i] * inv, g = a[i + 1] * inv, bl = a[i + 2] * inv;
    double row(int k) => m[k] * r + m[k + 1] * g + m[k + 2] * bl + m[k + 3] * alpha + m[k + 4];
    final na = row(15).clamp(0.0, 255.0);
    final f = na / 255;
    out[i] = (row(0).clamp(0.0, 255.0) * f).round();
    out[i + 1] = (row(5).clamp(0.0, 255.0) * f).round();
    out[i + 2] = (row(10).clamp(0.0, 255.0) * f).round();
    out[i + 3] = na.round();
  }
  return out;
}
