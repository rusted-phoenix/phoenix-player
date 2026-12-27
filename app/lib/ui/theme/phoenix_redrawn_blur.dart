import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

/// A live blur of what is behind this box, like a [BackdropFilter] that fills
/// it, but much cheaper under Impeller.
///
/// For each [BackdropFilter] Impeller stops drawing, copies the whole screen,
/// blurs all of the copy and goes on from there, in every frame and however
/// small the glass is. This box draws what is behind it a second time instead,
/// only there, at half the size and into a picture not much larger than the
/// glass, and blurs that. The screen itself is drawn in one go.
///
/// It shows what a [BackdropFilter] would. Clip it to the shape of the glass, as
/// one would there.
class PhoenixRedrawnBlur extends LeafRenderObjectWidget {
  const PhoenixRedrawnBlur({
    super.key,
    required this.filter,
    required this.smaller,
    required this.reach,
    this.enabled = true,
    this.backdropKey,
  });

  /// The size of the second drawing. What is lost at half of it a blur hides
  /// (at a quarter, small bright shapes would flicker as they move).
  static const scale = 0.5;

  /// The sigma that makes a drawing at [scale] look like [sigma] does at full
  /// size, both in physical pixels, when Impeller blurs it.
  ///
  /// Not just half of it: Impeller blurs a little less than it is told, the more
  /// so the larger the sigma (`ScaleSigma` in its Gaussian blur).
  static double smallerSigma(double sigma) {
    final goal = _used(sigma) * scale;
    var smaller = sigma * scale;
    for (var i = 0; i < 12; i++) {
      smaller += goal - _used(smaller);
    }
    return smaller;
  }

  static double _used(double sigma) => sigma * (1 - 3.4e-3 * sigma + 3.4e-6 * sigma * sigma);

  /// The [reach] of a blur with [sigma], both in physical pixels at full size,
  /// when Impeller draws it (`kKernelRadiusPerSigma`).
  static double reachOf(double sigma) => (_used(sigma) * math.sqrt(3)).ceilToDouble();

  /// The blur, and what else happens to the colours.
  final ui.ImageFilter filter;

  /// The same for the second drawing (see [smallerSigma]).
  final ui.ImageFilter smaller;

  /// What is further away from this box than this does not show in its blur (see
  /// [reachOf]).
  final double reach;

  /// Whether it draws at all.
  final bool enabled;

  /// Glass that shares a key does not show in each other's blur, as with
  /// [BackdropFilter.backdropGroupKey].
  final BackdropKey? backdropKey;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderRedrawnBlur(filter, smaller, reach, enabled, backdropKey);

  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) {
    (renderObject as _RenderRedrawnBlur)
      ..filter = filter
      ..smaller = smaller
      ..reach = reach
      ..enabled = enabled
      ..backdropKey = backdropKey;
  }
}

class _RenderRedrawnBlur extends RenderBox {
  _RenderRedrawnBlur(this._filter, this._smaller, this._reach, this._enabled, this._backdropKey);

  ui.ImageFilter _filter;
  set filter(ui.ImageFilter value) {
    if (value == _filter) return;
    _filter = value;
    markNeedsPaint();
  }

  ui.ImageFilter _smaller;
  set smaller(ui.ImageFilter value) {
    if (value == _smaller) return;
    _smaller = value;
    markNeedsPaint();
  }

  double _reach;
  set reach(double value) {
    if (value == _reach) return;
    _reach = value;
    markNeedsPaint();
  }

  bool _enabled;
  set enabled(bool value) {
    if (value == _enabled) return;
    _enabled = value;
    markNeedsCompositingBitsUpdate();
    markNeedsPaint();
  }

  BackdropKey? _backdropKey;
  set backdropKey(BackdropKey? value) {
    if (value == _backdropKey) return;
    _backdropKey = value;
    markNeedsPaint();
  }

  final _blur = LayerHandle<RedrawnBlurLayer>();

  @override
  bool get alwaysNeedsCompositing => _enabled;

  @override
  bool get sizedByParent => true;

  @override
  Size computeDryLayout(BoxConstraints constraints) => constraints.biggest;

  @override
  void paint(PaintingContext context, Offset offset) {
    if (!_enabled || size.isEmpty) {
      _blur.layer = null;
      return;
    }
    final layer = _blur.layer ??= RedrawnBlurLayer();
    layer
      ..filter = _filter
      ..smaller = _smaller
      ..reach = _reach
      ..backdropKey = _backdropKey
      ..area = offset & size;
    context.addLayer(layer);
  }

  @override
  void dispose() {
    _blur.layer = null;
    super.dispose();
  }
}

/// Says that nothing behind [child] shows through it, as with a page that has a
/// background. While such a page opens over another one, glass on it then draws
/// only its own page a second time, not also the hidden one with all its glass.
class PhoenixOpaquePage extends SingleChildRenderObjectWidget {
  const PhoenixOpaquePage({super.key, required super.child});

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderOpaquePage();
}

class _RenderOpaquePage extends RenderProxyBox {
  @override
  bool get alwaysNeedsCompositing => true;

  @override
  void paint(PaintingContext context, Offset offset) =>
      context.pushLayer(_OpaquePageLayer(offset & size), super.paint, offset);
}

class _OpaquePageLayer extends ContainerLayer {
  _OpaquePageLayer(this.area);

  final Rect area;
}

/// Draws what lies below it in the layer tree again, as far as it shows in
/// [area], under [filter].
class RedrawnBlurLayer extends Layer {
  /// See [PhoenixRedrawnBlur.filter].
  late ui.ImageFilter filter;

  /// See [PhoenixRedrawnBlur.smaller].
  late ui.ImageFilter _smaller;
  set smaller(ui.ImageFilter value) {
    _smaller = value;
    _blurred = null;
  }

  /// [smaller] and then the way back to full size from a drawing that is smaller
  /// towards [corner]. The same object as long as neither changes.
  ui.ImageFilter _blurAndEnlarge(Offset corner) {
    if (_blurred case (final at, final filter) when at == corner) return filter;
    final filter = ui.ImageFilter.compose(
      outer: ui.ImageFilter.matrix(_sized(1 / PhoenixRedrawnBlur.scale, corner).storage, filterQuality: FilterQuality.low),
      inner: _smaller,
    );
    _blurred = (corner, filter);
    return filter;
  }

  (Offset, ui.ImageFilter)? _blurred;

  /// Makes everything [scale] times as large; what is at [corner] stays there.
  static Matrix4 _sized(double scale, Offset corner) => Matrix4.diagonal3Values(scale, scale, 1)
    ..setTranslationRaw(corner.dx * (1 - scale), corner.dy * (1 - scale), 0);

  BackdropKey? backdropKey;

  /// The glass, in the coordinates of the layer it is in.
  Rect area = Rect.zero;

  /// A picture that is as large as [rect] and has nothing in it.
  ui.Picture _cleared(Rect rect) {
    if (_nothing case (final last, final nothing) when last == rect) return nothing;
    _nothing?.$2.dispose();
    final recorder = ui.PictureRecorder();
    Canvas(recorder).drawRect(rect, Paint()..blendMode = BlendMode.clear);
    final nothing = recorder.endRecording();
    _nothing = (rect, nothing);
    return nothing;
  }

  (Rect, ui.Picture)? _nothing;

  /// See [PhoenixRedrawnBlur.reach].
  double reach = 0;

  /// What the picture in [engineLayer] was made of.
  List<_Step> _drawn = const [];

  /// The real thing, for what can't be drawn a second time.
  final _real = LayerHandle<BackdropFilterLayer>();

  /// Whether it had to be a real backdrop filter in the last frame, with a copy
  /// of the screen.
  bool get copiesScreen => _real.layer != null;

  /// Pictures that begin further away than this never show in the glass: far
  /// more than the largest live blur and the largest shadow reach. (A picture
  /// does not say how far its shadows go.)
  static const _farthest = 180.0;

  // What is behind may have changed when this layer has not.
  @override
  bool get alwaysNeedsAddToScene => true;

  @override
  void addToScene(ui.SceneBuilder builder) {
    final _Steps(list: steps, :forReal) = _Steps(this);
    if (forReal) {
      _drawn = const [];
      engineLayer = null;
      (_real.layer ??= BackdropFilterLayer())
        ..filter = filter
        ..backdropKey = backdropKey
        ..addToScene(builder);
      return;
    }
    _real.layer = null;
    // The same picture as in the last frame stays the same layer: iPhones and
    // Macs draw only the part of the screen again that has new layers.
    if (engineLayer != null && listEquals(steps, _drawn)) {
      builder.addRetained(engineLayer!);
      return;
    }
    _drawn = steps;
    engineLayer = steps.isEmpty ? null : _draw(steps, builder);
  }

  @override
  void dispose() {
    _real.layer = null;
    _nothing?.$2.dispose();
    super.dispose();
  }

  static ui.EngineLayer _draw(List<_Step> steps, ui.SceneBuilder builder) {
    // The first one holds all the others.
    final layers = <ui.EngineLayer>[];
    for (final step in steps) {
      switch (step) {
        case (_Do.pop, _, _, _):
          builder.pop();
        case (_Do.picture, final ui.Picture picture, final bool complex, final bool changes):
          builder.addPicture(Offset.zero, picture, isComplexHint: complex, willChangeHint: changes);
        case (_Do.texture, final int id, final Rect at, (final bool freeze, final FilterQuality quality)):
          builder.addTexture(id, offset: at.topLeft, width: at.width, height: at.height, freeze: freeze, filterQuality: quality);
        default:
          layers.add(_push(step, builder));
      }
    }
    // The scene has them now. A handle left to the garbage collector would keep
    // the pictures of its frame in memory until then.
    for (final inside in layers.skip(1)) {
      inside.dispose();
    }
    return layers.first;
  }

  static ui.EngineLayer _push(_Step step, ui.SceneBuilder builder) => switch (step) {
        (_Do.transform, final Matrix4 transform, _, _) => builder.pushTransform(transform.storage),
        (_Do.clipRect, final Rect clip, final Clip how, _) => builder.pushClipRect(clip, clipBehavior: how),
        (_Do.clipRRect, final RRect clip, final Clip how, _) => builder.pushClipRRect(clip, clipBehavior: how),
        (_Do.clipSuperellipse, final RSuperellipse clip, final Clip how, _) =>
          builder.pushClipRSuperellipse(clip, clipBehavior: how),
        (_Do.clipPath, final Path clip, final Clip how, _) => builder.pushClipPath(clip, clipBehavior: how),
        (_Do.opacity, final int alpha, final Offset by, _) => builder.pushOpacity(alpha, offset: by),
        (_Do.colorFilter, final ColorFilter filter, _, _) => builder.pushColorFilter(filter),
        (_Do.imageFilter, final ui.ImageFilter filter, final Offset by, _) => builder.pushImageFilter(filter, offset: by),
        (_Do.shaderMask, final Shader shader, final Rect mask, final BlendMode blend) =>
          builder.pushShaderMask(shader, mask, blend),
        _ => throw StateError('$step'),
      };
}

enum _Do {
  pop,
  picture,
  texture,
  transform,
  clipRect,
  clipRRect,
  clipSuperellipse,
  clipPath,
  opacity,
  colorFilter,
  imageFilter,
  shaderMask,
}

/// One call to the scene builder and what it is given.
typedef _Step = (_Do, Object?, Object?, Object?);

/// The part of what is behind that matters for a glass: what is drawn in [near]
/// shows in its blur, and a picture that begins in [far] may.
class _Needed {
  const _Needed(this.near, this.far);

  final Rect near;
  final Rect far;

  _Needed shift(Offset by) => _Needed(near.shift(by), far.shift(by));

  _Needed through(Matrix4 transform) =>
      _Needed(MatrixUtils.transformRect(transform, near), MatrixUtils.transformRect(transform, far));
}

/// The steps that draw everything below [glass] a second time, under its
/// filter. The layers and their pictures stay as they are in the frame's own
/// scene.
class _Steps {
  _Steps(this.glass, [this._above = 0]) {
    _blur();
    if (!_draws || forReal) list.clear();
  }

  final RedrawnBlurLayer glass;
  final list = <_Step>[];

  /// How many glasses this one shows in, one on the other.
  final int _above;

  /// As many are drawn again on top of each other. Each one more would double
  /// what is drawn: all that is below it, and that once more in the glass there.
  static const _most = 3;

  /// Whether there is anything to blur.
  bool _draws = false;

  /// Whether what is behind [glass] isn't to be drawn a second time: there is
  /// too much glass in it, or something that would look different. An image
  /// filter may depend on all it is given, and Impeller would give it only what
  /// is near the glass: Android stretches a list that is pulled past its end
  /// with a shader. A real backdrop filter would get the wrong corners.
  bool forReal = false;

  /// The layers [glass] is in, up to the one that holds all it sees.
  final _around = <ContainerLayer>[];

  void _blur() {
    // A blur sees what its own group has drawn so far: glass that fades in, or
    // the page it is on, is a picture of its own until the fade is over.
    var all = glass.parent;
    while (all != null && !_isGroup(all) && !_covers(all)) {
      _around.add(all);
      all = all.parent;
    }
    final out = _outward(_around);
    final back = Matrix4.tryInvert(out);
    final fromScreen = Matrix4.tryInvert(_outward([..._around, for (var l = all; l != null; l = l.parent) l]));
    if (back == null || fromScreen == null) return;
    // Smaller towards the corner of the screen, wherever the glass is: Impeller
    // drops what is outside of the screen, also from a drawing that it only
    // blurs. Towards anything else, a page that slides away would lose the
    // pictures behind its glass.
    final corner = MatrixUtils.transformPoint(fromScreen, Offset.zero);
    list
      ..add((_Do.imageFilter, glass._blurAndEnlarge(corner), Offset.zero, null))
      ..add((_Do.transform, RedrawnBlurLayer._sized(PhoenixRedrawnBlur.scale, corner)..multiply(back), null, null));
    final needed = _Needed(glass.area.inflate(glass.reach), glass.area.inflate(RedrawnBlurLayer._farthest)).through(out);
    if (all == null) {
      _add(_around.last, needed);
    } else {
      _empty(all, out, fromScreen);
      _addChildren(all, needed);
    }
    list
      ..add(_pop)
      ..add(_pop);
  }

  /// Makes the second drawing as large as the picture Impeller makes of [group],
  /// which is empty up to the edges of the screen. (That of a list being
  /// stretched ends where the list does.) Otherwise it would end where what is
  /// in it does, and the blur would carry on the last colours.
  void _empty(ContainerLayer group, Matrix4 out, Matrix4 fromScreen) {
    if (group is _OpaquePageLayer || group is ImageFilterLayer) return;
    if (glass.owner case RenderView(paintBounds: final screen)) {
      final sees = glass.area.inflate(glass.reach).intersect(MatrixUtils.transformRect(fromScreen, screen));
      list
        ..add((_Do.transform, out, null, null))
        ..add((_Do.picture, glass._cleared(sees), false, false))
        ..add(_pop);
    }
  }

  /// From the coordinates of [glass] to those that the last one of [layers] is
  /// in. They are around it, the nearest first.
  Matrix4 _outward(List<ContainerLayer> layers) {
    final transform = Matrix4.identity();
    for (var i = layers.length - 1; i >= 0; i--) {
      layers[i].applyTransform(i > 0 ? layers[i - 1] : glass, transform);
    }
    return transform;
  }

  /// Whether [layer] is a page behind which nothing shows in [glass].
  bool _covers(ContainerLayer layer) {
    if (layer is! _OpaquePageLayer) return false;
    final near = MatrixUtils.transformRect(_outward(_around), glass.area.inflate(glass.reach));
    // Not strict: numbers are never exact, and what is right at the edge of a
    // blur hardly counts.
    final page = layer.area.inflate(0.5);
    return page.contains(near.topLeft) && page.contains(near.bottomRight);
  }

  static const _Step _pop = (_Do.pop, null, null, null);

  /// Whether the engine draws the children of [layer] into a picture of their
  /// own first, which is all that a backdrop blur among them sees.
  static bool _isGroup(ContainerLayer layer) => switch (layer) {
        OpacityLayer(:final alpha) => alpha != 255,
        ImageFilterLayer() || ColorFilterLayer() || ShaderMaskLayer() || BackdropFilterLayer() => true,
        ClipRectLayer(:final clipBehavior) ||
        ClipRRectLayer(:final clipBehavior) ||
        ClipRSuperellipseLayer(:final clipBehavior) ||
        ClipPathLayer(:final clipBehavior) =>
          clipBehavior == Clip.antiAliasWithSaveLayer,
        _ => false,
      };

  /// Adds [layer], as far as it shows in [needed] (in the coordinates [layer]
  /// is in). False once [glass] is reached: what follows is in front of it.
  bool _add(Layer layer, _Needed needed) {
    // What is clipped away completely, unless the glass itself is in it.
    bool hidden(Rect clip) => !clip.overlaps(needed.far) && !_around.contains(layer);
    switch (layer) {
      case RedrawnBlurLayer():
        final key = glass.backdropKey;
        if (identical(layer, glass) || (key != null && layer.backdropKey == key)) return false;
        if (!layer.area.overlaps(needed.near)) return true;
        if (_above + 1 == _most) return _giveUp();
        final below = _Steps(layer, _above + 1);
        if (below.forReal) return _giveUp();
        if (below.list.isNotEmpty) _draws = true;
        list.addAll(below.list);
        return true;
      case PictureLayer(:final picture?):
        if (!layer.canvasBounds.overlaps(needed.far)) return true;
        _draws = true;
        list.add((_Do.picture, picture, layer.isComplexHint, layer.willChangeHint));
        return true;
      case TextureLayer(:final rect):
        _draws = true;
        list.add((_Do.texture, layer.textureId, rect, (layer.freeze, layer.filterQuality)));
        return true;
      case ClipRectLayer(:final clipRect?):
        if (hidden(clipRect)) return true;
        list.add((_Do.clipRect, clipRect, layer.clipBehavior, null));
      case ClipRRectLayer(:final clipRRect?):
        if (hidden(clipRRect.outerRect)) return true;
        list.add((_Do.clipRRect, clipRRect, layer.clipBehavior, null));
      case ClipRSuperellipseLayer(:final clipRSuperellipse?):
        if (hidden(clipRSuperellipse.outerRect)) return true;
        list.add((_Do.clipSuperellipse, clipRSuperellipse, layer.clipBehavior, null));
      case ClipPathLayer(:final clipPath?):
        list.add((_Do.clipPath, clipPath, layer.clipBehavior, null));
      case ColorFilterLayer(:final colorFilter?):
        list.add((_Do.colorFilter, colorFilter, null, null));
      case ShaderMaskLayer(:final shader?, :final maskRect?, :final blendMode?):
        list.add((_Do.shaderMask, shader, maskRect, blendMode));
      case ImageFilterLayer() || BackdropFilterLayer():
        return _giveUp();
      case OpacityLayer(:final alpha?, :final offset):
        list.add((_Do.opacity, alpha, offset, null));
        return _inside(layer, needed.shift(-offset));
      case ContainerLayer(firstChild: null):
        return true;
      case ContainerLayer(:final firstChild) when layer is OffsetLayer || layer is LeaderLayer || layer is FollowerLayer:
        final transform = Matrix4.identity();
        layer.applyTransform(firstChild, transform);
        final back = Matrix4.tryInvert(transform);
        if (back == null) return true;
        list.add((_Do.transform, transform, null, null));
        return _inside(layer, needed.through(back));
      case ContainerLayer():
        return _addChildren(layer, needed);
      default:
        return true;
    }
    return _inside(layer as ContainerLayer, needed);
  }

  bool _giveUp() {
    forReal = true;
    return false;
  }

  bool _inside(ContainerLayer layer, _Needed needed) {
    final more = _addChildren(layer, needed);
    list.add(_pop);
    return more;
  }

  bool _addChildren(ContainerLayer layer, _Needed needed) {
    for (Layer? child = layer.firstChild; child != null; child = child.nextSibling) {
      if (!_add(child, needed)) return false;
    }
    return true;
  }
}
