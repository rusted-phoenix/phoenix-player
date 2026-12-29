import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import 'phoenix_baked_blur.dart';
import 'phoenix_redrawn_blur.dart';

/// Frosted glass backdrops that stay smooth on every renderer.
///
/// Windows renders with Skia (ADR 0014), which draws big GPU blurs smoothly.
/// Impeller (macOS, iOS, Android) computes a blur at 1/2 ... 1/16 of the
/// screen's resolution, picked from the blur size, and stretches the result
/// back: from 1/8 down the grid of the small copy shows as blocks. So under
/// Impeller:
///
/// * a popup (dialog, menu, sheet) shows a **still** backdrop: the screen is
///   snapshotted once when the popup opens (the page behind it does not move)
///   and blurred on the CPU like the wallpaper ([PhoenixBakedBlur]);
/// * a surface over moving content (top bar, phone header and dock, player
///   controls, anything over video) keeps a live GPU blur, capped to a size
///   Impeller computes at 1/4 resolution or finer ([phoenixLiveSigma]), with a
///   denser tint to make up for it ([phoenixLiveTint]).
///
/// A [BackdropFilter] makes Impeller stop, copy the screen and blur all of it, in
/// every frame and however small the surface is, and even a single one costs the
/// frame a detour through a picture of its own. That is what makes a phone hot. So
/// under Impeller live glass draws what is behind it a second time instead, only
/// there ([PhoenixRedrawnBlur]), and glass on a surface that is frosted already
/// has no blur ([PhoenixFrostedBehind]). Glass side by side needs a
/// [BackdropGroup] around it, or each would show in its neighbour's blur.

/// Whether GPU blurs are drawn by Impeller (every platform but Windows).
/// `--dart-define=PHOENIX_IMPELLER_BLUR=true` takes the Impeller path on
/// Windows too, to check it there. Android TVs render with Skia
/// (`MainActivity.getFlutterEngineFlags`) but keep this path on purpose: the
/// still popup backdrop and the smaller live blur spare a weak TV GPU.
bool get phoenixImpellerBlur => _forceImpellerBlur || defaultTargetPlatform != TargetPlatform.windows;

const _forceImpellerBlur = bool.fromEnvironment('PHOENIX_IMPELLER_BLUR');

/// Whether live glass is a [PhoenixRedrawnBlur]: where Impeller really draws.
/// Skia (Windows, Android TVs, tests) copies no more than the glass needs, so
/// there it stays a [BackdropFilter].
bool get phoenixRedrawsBlur =>
    debugPhoenixRedrawsBlur ??
    redrawsBlur(impeller: ui.ImageFilter.isShaderFilterSupported, smoothScreen: phoenixSmoothScreen);

/// Whether what is drawn straight onto the screen has smooth edges. Everywhere but on
/// an Android device that draws through OpenGL and offers no screen with several samples
/// a pixel, as the emulator (asked at startup, `detectDevice`).
bool phoenixSmoothScreen = true;

/// [phoenixRedrawsBlur] for a renderer and a screen. Without a [smoothScreen] only what
/// goes through a picture first has smooth edges. The copy a [BackdropFilter] makes takes
/// the whole page there; without it every poster and every pill would show steps.
bool redrawsBlur({required bool impeller, required bool smoothScreen}) => impeller && smoothScreen;

/// Set in tests and measurements to choose the kind of live glass.
bool? debugPhoenixRedrawsBlur;

/// Largest live blur, in physical pixels, that Impeller still computes at 1/4
/// resolution or finer (it switches to 1/8 near 24 px).
const double kImpellerSmoothSigmaPx = 22;

/// Blur radius (logical pixels) for a live backdrop blur on a screen with
/// [devicePixelRatio]: [sigma] under Skia, capped under Impeller so the blur
/// stays smooth.
double phoenixLiveSigma(double sigma, double devicePixelRatio) {
  if (!phoenixImpellerBlur) return sigma;
  return math.min(sigma, kImpellerSmoothSigmaPx / math.max(devicePixelRatio, 1));
}

/// [tint] for a live blur capped from [sigma] to [liveSigma]: denser the more
/// the blur was cut, so the sharper shapes behind still read as frost.
Color phoenixLiveTint(Color tint, double sigma, double liveSigma) {
  if (liveSigma >= sigma || sigma <= 0) return tint;
  final lift = 0.35 * (1 - liveSigma / sigma);
  return tint.withValues(alpha: tint.a + (1 - tint.a) * lift);
}

/// Wraps the whole app, Navigator included: the screen that popups snapshot.
class PhoenixBackdropRoot extends StatelessWidget {
  const PhoenixBackdropRoot({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) => RepaintBoundary(key: _rootKey, child: child);
}

final GlobalKey _rootKey = GlobalKey(debugLabel: 'PhoenixBackdropRoot');

/// Marks a page whose content keeps moving under its popups (the player's
/// video): while one is on screen, popups keep a live blur instead of a still
/// snapshot.
class PhoenixLiveBackdrop extends StatefulWidget {
  const PhoenixLiveBackdrop({super.key, required this.child});

  final Widget child;

  /// How many are mounted.
  static int _count = 0;

  @override
  State<PhoenixLiveBackdrop> createState() => _PhoenixLiveBackdropState();
}

class _PhoenixLiveBackdropState extends State<PhoenixLiveBackdrop> {
  @override
  void initState() {
    super.initState();
    PhoenixLiveBackdrop._count++;
  }

  @override
  void dispose() {
    PhoenixLiveBackdrop._count--;
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

/// Logical pixels per pixel of the screen snapshot (it is blurred anyway).
const double _snapshotSpan = 4;

/// The screen under a popup, taken in the popup's first frame.
class _Snapshot {
  _Snapshot(this.pixels, this.width, this.height, this.logicalSize);

  /// Premultiplied RGBA, [width] x [height].
  final Uint8List pixels;
  final int width;
  final int height;

  /// Size of [PhoenixBackdropRoot] when it was taken.
  final Size logicalSize;
}

/// One snapshot per popup route, shared by every frost in it.
final _snapshots = Expando<Future<_Snapshot?>>('phoenix backdrop snapshot');

Future<_Snapshot?> _snapshotFor(ModalRoute<dynamic> route) => _snapshots[route] ??= _capture(route);

/// Snapshots the screen right after the popup's first frame. The popup's
/// entry animation is still at 0 then (fully transparent dialog and barrier,
/// sheet below the screen), so the picture is the page behind it. Null when
/// the popup was already visible (no entry animation) or nothing could be
/// read.
Future<_Snapshot?> _capture(ModalRoute<dynamic> route) async {
  final frame = Completer<void>();
  SchedulerBinding.instance.addPostFrameCallback((_) => frame.complete());
  SchedulerBinding.instance.ensureVisualUpdate();
  await frame.future;
  final animation = route.animation;
  if (animation == null || animation.value > 0) return null;
  final root = _rootKey.currentContext?.findRenderObject();
  if (root is! RenderRepaintBoundary || !root.attached || !root.hasSize) return null;
  final logicalSize = root.size;
  ui.Image? image;
  try {
    image = await root.toImage(pixelRatio: 1 / _snapshotSpan);
    final data = await image.toByteData();
    if (data == null) return null;
    return _Snapshot(
      data.buffer.asUint8List(data.offsetInBytes, data.lengthInBytes),
      image.width,
      image.height,
      logicalSize,
    );
  } catch (_) {
    // Not readable right now (a debug check on a dirty tree, a lost
    // surface): the popup keeps the live blur.
    return null;
  } finally {
    image?.dispose();
  }
}

/// Says that what lies behind the glass below it is frosted already, as behind
/// the buttons on a frosted header: with [frosted] they keep their tint and rim
/// but blur nothing. A blur of a blur looks the same, and each one costs a phone
/// a blur of the whole screen per frame.
class PhoenixFrostedBehind extends InheritedWidget {
  const PhoenixFrostedBehind({super.key, required this.frosted, required super.child});

  final bool frosted;

  static bool of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<PhoenixFrostedBehind>()?.frosted ?? false;

  @override
  bool updateShouldNotify(PhoenixFrostedBehind oldWidget) => oldWidget.frosted != frosted;
}

/// Frosted glass: [child] on [decoration] over a blur of what is behind,
/// passed through [colorMatrix], clipped to [borderRadius]. Still under popups,
/// live and capped over moving content; see the top of this file.
class PhoenixFrostBackdrop extends StatefulWidget {
  const PhoenixFrostBackdrop({
    super.key,
    required this.sigma,
    required this.decoration,
    required this.child,
    this.colorMatrix,
    this.borderRadius = BorderRadius.zero,
  });

  /// Blur radius (Gaussian sigma) in logical pixels.
  final double sigma;

  /// Optional 4x5 colour matrix applied after the blur.
  final List<double>? colorMatrix;

  /// Tint, rim and shape drawn over the blur; its colour gets denser when a
  /// live blur is capped.
  final BoxDecoration decoration;
  final BorderRadiusGeometry borderRadius;
  final Widget child;

  @override
  State<PhoenixFrostBackdrop> createState() => _PhoenixFrostBackdropState();
}

class _PhoenixFrostBackdropState extends State<PhoenixFrostBackdrop> with SingleTickerProviderStateMixin {
  /// Cross-fade from the live blur to the still one, which arrives a few
  /// frames into the popup's own fade-in.
  late final AnimationController _fade = AnimationController(vsync: this, duration: const Duration(milliseconds: 160));

  ModalRoute<dynamic>? _route;
  _Snapshot? _snapshot;
  ui.Image? _still;
  int _generation = 0;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (!phoenixImpellerBlur) return;
    final route = ModalRoute.of(context);
    if (identical(route, _route)) return;
    _route = route;
    if (route is! PopupRoute || PhoenixLiveBackdrop._count > 0 || _rootKey.currentContext == null) return;
    final gen = ++_generation;
    unawaited(
      _snapshotFor(route).then((snap) {
        if (!mounted || gen != _generation || snap == null) return;
        _snapshot = snap;
        _bake();
      }),
    );
  }

  @override
  void didUpdateWidget(PhoenixFrostBackdrop old) {
    super.didUpdateWidget(old);
    if (old.sigma != widget.sigma || !listEquals(old.colorMatrix, widget.colorMatrix)) _bake();
  }

  Future<void> _bake() async {
    final snap = _snapshot;
    if (snap == null) return;
    final gen = ++_generation;
    final image = await bakeBlur(
      snap.pixels,
      snap.width,
      snap.height,
      sigma: widget.sigma / _snapshotSpan,
      scale: bakeUpscale(_snapshotSpan, widget.sigma),
      colorMatrix: widget.colorMatrix,
    );
    if (!mounted || gen != _generation) {
      image.dispose();
      return;
    }
    final first = _still == null;
    setState(() {
      _still?.dispose();
      _still = image;
    });
    if (first) unawaited(_fade.forward());
  }

  @override
  void dispose() {
    _generation++;
    _fade.dispose();
    _still?.dispose();
    super.dispose();
  }

  ui.ImageFilter _filter(double sigma) {
    final blur = ui.ImageFilter.blur(sigmaX: sigma, sigmaY: sigma, tileMode: ui.TileMode.clamp);
    final m = widget.colorMatrix;
    return m == null ? blur : ui.ImageFilter.compose(outer: ui.ColorFilter.matrix(m), inner: blur);
  }

  Widget _live(double sigma, {required bool enabled, required BackdropKey? sharedKey}) {
    if (!phoenixRedrawsBlur) {
      return BackdropFilter(
        enabled: enabled,
        backdropGroupKey: sharedKey,
        filter: _filter(sigma),
        child: const SizedBox.expand(),
      );
    }
    final pixel = 1 / MediaQuery.devicePixelRatioOf(context);
    return PhoenixRedrawnBlur(
      enabled: enabled,
      backdropKey: sharedKey,
      filter: _filter(sigma),
      smaller: _filter(PhoenixRedrawnBlur.smallerSigma(sigma / pixel) * pixel),
      reach: PhoenixRedrawnBlur.reachOf(sigma / pixel) * pixel,
    );
  }

  @override
  Widget build(BuildContext context) {
    final decoration = widget.decoration;
    final blurs = !PhoenixFrostedBehind.of(context);
    if (!phoenixImpellerBlur) {
      return ClipRRect(
        borderRadius: widget.borderRadius,
        child: BackdropFilter(
          enabled: blurs,
          filter: _filter(widget.sigma),
          child: DecoratedBox(decoration: decoration, child: widget.child),
        ),
      );
    }
    final liveSigma = phoenixLiveSigma(widget.sigma, MediaQuery.devicePixelRatioOf(context));
    final tint = decoration.color;
    final liveTint = tint == null ? null : phoenixLiveTint(tint, widget.sigma, liveSigma);
    final snap = _snapshot;
    // A resized window no longer matches the snapshot: back to the live blur.
    final still = snap != null && snap.logicalSize == MediaQuery.sizeOf(context) ? _still : null;
    final route = _route;
    return ClipRRect(
      borderRadius: widget.borderRadius,
      child: AnimatedBuilder(
        animation: _fade,
        child: widget.child,
        builder: (context, child) {
          final t = still == null ? 0.0 : _fade.value;
          return Stack(
            // The tinted child keeps the constraints it had without the stack.
            fit: StackFit.passthrough,
            children: [
              // The same three slots every frame, so [child] keeps its state
              // when the still backdrop arrives.
              Positioned.fill(
                child: t < 1
                    ? _live(liveSigma, enabled: blurs, sharedKey: BackdropGroup.of(context)?.backdropKey)
                    : const SizedBox.shrink(),
              ),
              Positioned.fill(
                child: still == null
                    ? const SizedBox.shrink()
                    : Opacity(
                        opacity: t,
                        child: _StillBackdrop(
                          image: still,
                          logicalSize: snap!.logicalSize,
                          barrierColor: route?.barrierColor,
                          animation: route?.animation,
                        ),
                      ),
              ),
              DecoratedBox(
                decoration: decoration.copyWith(color: tint == null ? null : Color.lerp(liveTint, tint, t)),
                child: child,
              ),
            ],
          );
        },
      ),
    );
  }
}

/// Draws a blurred screen snapshot ([logicalSize], the root's size when taken)
/// lined up with the screen wherever this box sits, under the popup's
/// [barrierColor] faded with its [animation] (a real backdrop blur sees the
/// barrier too).
class _StillBackdrop extends LeafRenderObjectWidget {
  const _StillBackdrop({
    required this.image,
    required this.logicalSize,
    required this.barrierColor,
    required this.animation,
  });

  final ui.Image image;
  final Size logicalSize;
  final Color? barrierColor;
  final Animation<double>? animation;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderStillBackdrop(image, logicalSize, barrierColor, animation);

  @override
  void updateRenderObject(BuildContext context, _RenderStillBackdrop renderObject) {
    renderObject
      ..image = image
      ..logicalSize = logicalSize
      ..barrierColor = barrierColor
      ..animation = animation;
  }
}

class _RenderStillBackdrop extends RenderBox {
  _RenderStillBackdrop(this._image, this._logicalSize, this._barrierColor, this._animation);

  ui.Image _image;
  set image(ui.Image v) {
    if (identical(v, _image)) return;
    _image = v;
    markNeedsPaint();
  }

  Size _logicalSize;
  set logicalSize(Size v) {
    if (v == _logicalSize) return;
    _logicalSize = v;
    markNeedsPaint();
  }

  Color? _barrierColor;
  set barrierColor(Color? v) {
    if (v == _barrierColor) return;
    _barrierColor = v;
    markNeedsPaint();
  }

  /// The popup's entry/exit animation: it moves and fades the popup (and its
  /// barrier) without always repainting this box, so repaint on each tick.
  Animation<double>? _animation;
  set animation(Animation<double>? v) {
    if (identical(v, _animation)) return;
    if (attached) _animation?.removeListener(markNeedsPaint);
    _animation = v;
    if (attached) _animation?.addListener(markNeedsPaint);
    markNeedsPaint();
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _animation?.addListener(markNeedsPaint);
  }

  @override
  void detach() {
    _animation?.removeListener(markNeedsPaint);
    super.detach();
  }

  @override
  bool get sizedByParent => true;

  @override
  Size computeDryLayout(BoxConstraints constraints) => constraints.biggest;

  @override
  void paint(PaintingContext context, Offset offset) {
    final root = _rootKey.currentContext?.findRenderObject();
    if (root is! RenderBox || !root.attached) return;
    final toScreen = Matrix4.tryInvert(getTransformTo(root));
    if (toScreen == null) return;
    final canvas = context.canvas
      ..save()
      ..translate(offset.dx, offset.dy)
      ..transform(toScreen.storage);
    final screen = Offset.zero & _logicalSize;
    canvas.drawImageRect(
      _image,
      Offset.zero & Size(_image.width.toDouble(), _image.height.toDouble()),
      screen,
      Paint()..filterQuality = FilterQuality.low,
    );
    final barrier = _barrierColor;
    if (barrier != null) {
      final t = (_animation?.value ?? 1).clamp(0.0, 1.0);
      canvas.drawRect(screen, Paint()..color = barrier.withValues(alpha: barrier.a * t));
    }
    canvas.restore();
  }
}
