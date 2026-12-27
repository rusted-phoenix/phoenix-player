import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';

/// Hero art that covers its box and melts into the wallpaper at the bottom,
/// together with the shade that keeps a title over it readable.
///
/// The obvious way, a [ShaderMask] over both, makes the GPU draw them into a
/// picture of their own and that into another one, in every frame in which the
/// page scrolls. This gives the same colours with two plain draws: [image] with
/// an opacity that runs from row to row, and over it the shade.
class PhoenixMeltingArt extends LeafRenderObjectWidget {
  const PhoenixMeltingArt({super.key, required this.image, required this.shown});

  /// The art, without transparent parts; null while there is none.
  final ui.Image? image;

  /// How far the art has faded in.
  final double shown;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderMeltingArt(image?.clone(), shown);

  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) {
    (renderObject as _RenderMeltingArt)
      ..image = image?.clone()
      ..shown = shown;
  }
}

class _RenderMeltingArt extends RenderBox {
  _RenderMeltingArt(this._image, this._shown);

  ui.Image? _image;

  /// Takes over the handle.
  set image(ui.Image? value) {
    final old = _image;
    if (value != null && old != null && value.isCloneOf(old)) {
      value.dispose();
      return;
    }
    if (value == old) return;
    old?.dispose();
    _image = value;
    markNeedsPaint();
  }

  double _shown;
  set shown(double value) {
    if (value == _shown) return;
    _shown = value;
    markNeedsPaint();
  }

  @override
  bool get sizedByParent => true;

  @override
  Size computeDryLayout(BoxConstraints constraints) => constraints.biggest;

  @override
  void dispose() {
    _image?.dispose();
    _image = null;
    super.dispose();
  }

  /// How much of art and shade is there, by height.
  static double _there(double y) => _along(y, const [0.0, 0.6, 0.86, 1.0], const [1.0, 1.0, 0x8C / 255, 0.0]);

  /// How dark the shade is, by height.
  static double _dark(double y) =>
      _along(y, const [0.0, 0.35, 0.75, 1.0], const [0x80 / 255, 0.0, 0x99 / 255, 0xCC / 255]);

  static double _along(double y, List<double> stops, List<double> values) {
    for (var i = 1; i < stops.length; i++) {
      if (y <= stops[i]) return ui.lerpDouble(values[i - 1], values[i], (y - stops[i - 1]) / (stops[i] - stops[i - 1]))!;
    }
    return values.last;
  }

  /// All the bends of the two lines above, and enough between them where both
  /// slope: what is drawn is their product.
  static const _shadeStops = [0.0, 0.35, 0.6, 0.65, 0.7, 0.75, 0.8, 0.86, 0.9, 0.95, 1.0];
  static final _shadeColors = [
    for (final y in _shadeStops) const Color(0xFF070709).withValues(alpha: _there(y) * _dark(y)),
  ];

  /// Where the art begins to melt, and the rows from there to the bottom:
  /// close enough that a straight line from one to the next is right.
  static const _solid = 0.6;
  static const _rows = 40;

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) return;
    final box = offset & size;
    final image = _image;
    if (image != null && _shown > 0) _paintArt(context.canvas, box, image);
    context.canvas.drawRect(
      box,
      Paint()..shader = ui.Gradient.linear(box.topCenter, box.bottomCenter, _shadeColors, _shadeStops),
    );
  }

  void _paintArt(Canvas canvas, Rect box, ui.Image image) {
    final whole = Size(image.width.toDouble(), image.height.toDouble());
    final source = Alignment.center.inscribe(applyBoxFit(BoxFit.cover, whole, box.size).source, Offset.zero & whole);
    final positions = <Offset>[];
    final texture = <Offset>[];
    final colors = <Color>[];
    for (final y in [0.0, for (var row = 0; row <= _rows; row++) _solid + (1 - _solid) * row / _rows]) {
      positions
        ..add(Offset(box.left, box.top + box.height * y))
        ..add(Offset(box.right, box.top + box.height * y));
      texture
        ..add(Offset(source.left, source.top + source.height * y))
        ..add(Offset(source.right, source.top + source.height * y));
      // Under a mask the art would lie below the shade in a picture that is
      // laid over the wallpaper. With the shade drawn over art and wallpaper,
      // this opacity leaves each of the three its share.
      final shade = _there(y) * _dark(y);
      final art = _there(y) * (1 - _dark(y)) * _shown / (1 - shade);
      final color = const Color(0xFFFFFFFF).withValues(alpha: art);
      colors
        ..add(color)
        ..add(color);
    }
    final mesh = ui.Vertices(VertexMode.triangleStrip, positions, textureCoordinates: texture, colors: colors);
    final shader = ui.ImageShader(
      image,
      TileMode.clamp,
      TileMode.clamp,
      Matrix4.identity().storage,
      filterQuality: FilterQuality.low,
    );
    canvas.drawVertices(mesh, BlendMode.modulate, Paint()..shader = shader);
    mesh.dispose();
    shader.dispose();
  }
}
