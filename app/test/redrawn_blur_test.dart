import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/ui/theme/phoenix_redrawn_blur.dart';

import 'support/live_blurs.dart';

/// The glass that draws what is behind it again must look like a real
/// BackdropFilter, whatever lies behind it and wherever it sits.
///
/// `flutter test` draws with Skia, `flutter test --enable-impeller` with what
/// iPhones and Macs have. `tools/check.ps1` runs both.
void main() {
  final impeller = ui.ImageFilter.isShaderFilterSupported;
  // Impeller: the largest live blur of the app. Skia blurs with boxes of whole
  // pixels here; with 7.5 they are exactly twice as wide as with half of it.
  final sigma = impeller ? 22.0 : 7.5;
  final filter = ui.ImageFilter.blur(sigmaX: sigma, sigmaY: sigma, tileMode: TileMode.clamp);
  // Its second drawing is smaller, so the same blur is too.
  final small = impeller ? PhoenixRedrawnBlur.smallerSigma(sigma) : sigma * PhoenixRedrawnBlur.scale;
  final smaller = ui.ImageFilter.blur(sigmaX: small, sigmaY: small, tileMode: TileMode.clamp);
  final reach = impeller ? PhoenixRedrawnBlur.reachOf(sigma) : 3 * sigma;
  // Of 255, with colours far apart. (Posters are at most 7 apart.)
  final tolerance = impeller ? 14 : 4;
  // Pixels that may be further apart: Impeller smooths the edge of a turned clip
  // a little differently.
  final stray = impeller ? 10 : 0;

  Widget glass({required bool redrawn, BackdropKey? sharedKey}) => ClipRRect(
        borderRadius: BorderRadius.circular(12),
        child: redrawn
            ? PhoenixRedrawnBlur(filter: filter, smaller: smaller, reach: reach, backdropKey: sharedKey)
            : BackdropFilter(filter: filter, backdropGroupKey: sharedKey, child: const SizedBox.expand()),
      );

  Future<Uint8List> picture(WidgetTester tester) async {
    final boundary = tester.renderObject<RenderRepaintBoundary>(find.byKey(const ValueKey('screen')));
    return (await tester.runAsync(() async {
      final image = await boundary.toImage();
      final data = await image.toByteData();
      image.dispose();
      return data!.buffer.asUint8List();
    }))!;
  }

  Future<void> show(WidgetTester tester, Widget page) => tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          // At the corner, as on a real screen: Impeller drops what is outside of it.
          child: Align(
            alignment: Alignment.topLeft,
            child: RepaintBoundary(
              key: const ValueKey('screen'),
              child: SizedBox(width: 300, height: 300, child: ClipRect(child: page)),
            ),
          ),
        ),
      );

  /// The largest difference of a pixel, [except] pixels from the edges of the
  /// screen and without the [stray] worst ones.
  int apart(Uint8List a, Uint8List b, {int except = 0, int stray = 0}) {
    expect(a.length, b.length);
    final width = math.sqrt(a.length ~/ 4).round();
    final differences = <int>[];
    for (var i = 0; i < a.length; i += 4) {
      final (x, y) = (i ~/ 4 % width, i ~/ 4 ~/ width);
      if (except > 0 && (math.min(x, y) < except || math.max(x, y) >= width - except)) continue;
      var most = 0;
      for (var c = i; c < i + 4; c++) {
        most = math.max(most, (a[c] - b[c]).abs());
      }
      differences.add(most);
    }
    differences.sort();
    return differences[differences.length - 1 - stray];
  }

  Future<void> looksTheSame(WidgetTester tester, Widget Function({required bool redrawn}) page, {int except = 0, int? within}) async {
    await show(tester, const SizedBox());
    await show(tester, page(redrawn: false));
    final real = await picture(tester);
    await show(tester, const SizedBox());
    await show(tester, page(redrawn: true));
    expect(apart(real, await picture(tester), except: except, stray: stray), lessThanOrEqualTo(within ?? tolerance));
  }

  /// Coloured tiles, each in a layer of its own, like the posters of a grid.
  Widget tiles({int seed = 0}) => ColoredBox(
        color: const Color(0xFF101418),
        child: GridView.count(
          crossAxisCount: 6,
          physics: const NeverScrollableScrollPhysics(),
          children: [
            for (var i = 0; i < 36; i++)
              Padding(
                padding: const EdgeInsets.all(4),
                child: ColoredBox(color: Color(0xFF000000 | ((i + seed) * 2654435 & 0xFFFFFF))),
              ),
          ],
        ),
      );

  Widget under(Widget behind, Widget front) => Stack(
        fit: StackFit.expand,
        children: [behind, Positioned(left: 40, top: 60, width: 200, height: 70, child: front)],
      );

  test("the smaller blur is as wide as the big one by Impeller's own measure", () {
    // Impeller does not use the sigma it is given: `ScaleSigma` in the engine's
    // gaussian_blur_filter_contents.cc.
    double used(double sigma) => sigma * (1 - 3.4e-3 * sigma + 3.4e-6 * sigma * sigma);
    for (var sigma = 1.0; sigma <= 40; sigma += 0.5) {
      expect(used(PhoenixRedrawnBlur.smallerSigma(sigma)), closeTo(used(sigma) * PhoenixRedrawnBlur.scale, 1e-6));
    }
    // Simply half of it would be a little too soft.
    expect(PhoenixRedrawnBlur.smallerSigma(22), closeTo(10.57, 0.01));
    // The kernel of the largest live blur: 1.73 * 20.4 px.
    expect(PhoenixRedrawnBlur.reachOf(22), 36);
  });

  testWidgets('over a grid of posters', (tester) async {
    await looksTheSame(tester, ({required redrawn}) => under(tiles(), glass(redrawn: redrawn)));
  });

  testWidgets('at the edge of the screen', (tester) async {
    await looksTheSame(
      tester,
      ({required redrawn}) => Stack(
        fit: StackFit.expand,
        children: [
          tiles(),
          Positioned(left: 0, top: 0, right: 0, height: 60, child: glass(redrawn: redrawn)),
        ],
      ),
    );
  });

  // An iPhone page slides to the left under the one that opens, and back.
  for (final by in const [Offset(-60, 0), Offset(-150, 0), Offset(0, -40), Offset(-150, -40), Offset(90, 30)]) {
    testWidgets('on a page that is moved by $by, partly off the screen', (tester) async {
      Widget content({required bool redrawn}) => RepaintBoundary(
            child: Stack(
              fit: StackFit.expand,
              children: [
                tiles(),
                Positioned(left: 0, top: 0, right: 0, height: 120, child: glass(redrawn: redrawn)),
              ],
            ),
          );
      Widget moved(Offset by, Widget content) =>
          ColoredBox(color: const Color(0xFF405060), child: Transform.translate(offset: by, child: content));
      // Within reach of the edge a BackdropFilter repeats what is at the edge;
      // the second drawing has what comes next.
      await looksTheSame(
        tester,
        ({required redrawn}) => moved(by, content(redrawn: redrawn)),
        except: reach.ceil(),
      );

      // The same when it slides there, with nothing on it painted again.
      final atOnce = await picture(tester);
      final where = ValueNotifier(Offset.zero);
      addTearDown(where.dispose);
      await show(tester, const SizedBox());
      await show(
        tester,
        ValueListenableBuilder(
          valueListenable: where,
          child: content(redrawn: true),
          builder: (_, at, content) => moved(at, content!),
        ),
      );
      for (final at in [by / 2, by]) {
        where.value = at;
        await tester.pump();
      }
      expect(apart(atOnce, await picture(tester)), 0);

      // Impeller drops what is not on the screen, also from a drawing that is
      // only blurred: what is on it must stay on it at half the size.
      final layer = tester.layers.whereType<RedrawnBlurLayer>().single;
      final steps = buildAgain(layer);
      final drawing = steps.calls.indexOf('pushImageFilter') + 1;
      expect(steps.calls[drawing], 'pushTransform');
      final toScreen = Matrix4.identity();
      final around = <ContainerLayer>[];
      for (ContainerLayer? l = layer.parent; l != null; l = l.parent) {
        around.add(l);
      }
      for (var i = around.length - 1; i >= 0; i--) {
        around[i].applyTransform(i > 0 ? around[i - 1] : layer, toScreen);
      }
      final half = toScreen.multiplied(Matrix4.fromFloat64List(steps.transforms.first));
      for (final at in const [Offset.zero, Offset(300, 300), Offset(12, 200)]) {
        final there = MatrixUtils.transformPoint(half, at) - at * PhoenixRedrawnBlur.scale;
        expect(there.distance, lessThan(0.01), reason: 'at $at');
      }
    });
  }

  testWidgets('moved, turned and scaled with what is around it', (tester) async {
    await looksTheSame(
      tester,
      ({required redrawn}) => ColoredBox(
        color: const Color(0xFF203040),
        child: Transform.translate(
          offset: const Offset(20, 10),
          child: Transform.rotate(angle: 0.2, child: Transform.scale(scale: 0.86, child: under(tiles(), glass(redrawn: redrawn)))),
        ),
      ),
    );
  });

  final behind = <String, Widget Function()>{
    'an opacity': () => Opacity(opacity: 0.5, child: tiles()),
    'a colour filter': () => ColorFiltered(colorFilter: const ColorFilter.mode(Color(0x8000FF00), BlendMode.srcATop), child: tiles()),
    'an image filter': () => ImageFiltered(imageFilter: ui.ImageFilter.blur(sigmaX: 2, sigmaY: 2), child: tiles()),
    'a shader mask': () => ShaderMask(
          shaderCallback: (r) => const LinearGradient(colors: [Color(0xFFFFFFFF), Color(0x00FFFFFF)]).createShader(r),
          child: tiles(),
        ),
    'clips': () => ClipPath(
          clipper: const ShapeBorderClipper(shape: CircleBorder()),
          child: ClipRSuperellipse(
            borderRadius: BorderRadius.circular(40),
            child: ClipRRect(borderRadius: BorderRadius.circular(30), child: RepaintBoundary(child: tiles())),
          ),
        ),
    'a real backdrop filter': () => Stack(
          fit: StackFit.expand,
          children: [
            tiles(),
            Align(
              child: SizedBox(
                width: 152,
                height: 152,
                child: ClipRect(
                  child: BackdropFilter(
                    filter: const ColorFilter.mode(Color(0x80FF0000), BlendMode.srcATop),
                    child: const SizedBox.expand(),
                  ),
                ),
              ),
            ),
          ],
        ),
    // What Android does at the end of a list; a shader where Impeller draws.
    'a list that is stretched': () => StretchEffect(axis: Axis.vertical, stretchStrength: 0.3, child: tiles()),
    'a list that is stretched the other way': () =>
        StretchEffect(axis: Axis.vertical, stretchStrength: -0.3, child: tiles()),
    'a follower of another box': () {
      final link = LayerLink();
      return Stack(
        fit: StackFit.expand,
        children: [
          tiles(),
          Positioned(left: 60, top: 70, child: CompositedTransformTarget(link: link, child: const SizedBox(width: 10, height: 10))),
          CompositedTransformFollower(
            link: link,
            offset: const Offset(30, 10),
            child: const Align(alignment: Alignment.topLeft, child: SizedBox(width: 50, height: 30, child: ColoredBox(color: Color(0xFFFFFFFF)))),
          ),
        ],
      );
    },
  };
  for (final MapEntry(key: name, value: page) in behind.entries) {
    testWidgets('over $name', (tester) async {
      // The first one loads its shader.
      await show(tester, page());
      await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 100)));
      await looksTheSame(
        tester,
        ({required redrawn}) => under(ColoredBox(color: const Color(0xFF446688), child: page()), glass(redrawn: redrawn)),
      );
    });
  }

  testWidgets('in a list that is stretched, together with what is behind it', (tester) async {
    Widget page({required bool redrawn}) =>
        StretchEffect(axis: Axis.vertical, stretchStrength: 0.3, child: under(tiles(), glass(redrawn: redrawn)));
    await show(tester, page(redrawn: false));
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 100)));
    await looksTheSame(tester, page);
  });

  testWidgets('over glass with a stretched list behind it that is itself out of reach', (tester) async {
    Widget page({required bool redrawn}) => Stack(
          fit: StackFit.expand,
          children: [
            const ColoredBox(color: Color(0xFFE0E040)),
            Align(
              alignment: Alignment.centerLeft,
              child: SizedBox(
                width: 60,
                height: 300,
                child: ClipRect(child: StretchEffect(axis: Axis.vertical, stretchStrength: 0.3, child: tiles())),
              ),
            ),
            Positioned(left: 0, top: 40, right: 0, height: 80, child: glass(redrawn: redrawn)),
            Positioned(left: 245, top: 60, right: 0, height: 120, child: glass(redrawn: redrawn)),
          ],
        );
    await looksTheSame(tester, page);
    expect(tester.layers.whereType<RedrawnBlurLayer>().map((l) => l.copiesScreen), [true, true]);
  });

  testWidgets('more than three on top of each other: the next ones copy the screen, not everything twice', (tester) async {
    // Each draws all that is below again, with the glass there and what is below that.
    Widget page({required bool redrawn}) => Stack(
          fit: StackFit.expand,
          children: [
            tiles(),
            for (var i = 0; i < 5; i++)
              Positioned(left: 20.0 + 15 * i, top: 40.0 + 15 * i, width: 160, height: 90, child: glass(redrawn: redrawn)),
          ],
        );
    // What little each is off adds up.
    await looksTheSame(tester, page, within: math.max(tolerance, 8));
    final all = tester.layers.whereType<RedrawnBlurLayer>();
    expect([for (final glass in all) glass.copiesScreen], [false, false, false, true, true]);
  });

  testWidgets('at the edges of a list that is stretched with it', (tester) async {
    Widget page({required bool redrawn}) => ColoredBox(
          color: const Color(0xFFFFFFFF),
          child: Padding(
            padding: const EdgeInsets.fromLTRB(60, 80, 80, 60),
            child: StretchEffect(axis: Axis.vertical, stretchStrength: 0.1, child: under(tiles(), glass(redrawn: redrawn))),
          ),
        );
    await show(tester, page(redrawn: false));
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 100)));
    await looksTheSame(tester, page);
    // Skia, which draws no such glass in the app, ends the list elsewhere.
  }, skip: !impeller);

  testWidgets('it copies the screen only while the list behind it is stretched', (tester) async {
    Widget page(double strength) => under(
          StretchEffect(axis: Axis.vertical, stretchStrength: strength, child: tiles()),
          under(const SizedBox(), glass(redrawn: true)),
        );
    for (final (strength, copies) in const [(0.0, false), (0.2, true), (-0.1, true), (0.0, false)]) {
      await show(tester, page(strength));
      expect(tester.layers.whereType<RedrawnBlurLayer>().single.copiesScreen, copies, reason: 'stretched by $strength');
    }
  });

  testWidgets('while it fades in: a blur sees only what is in its own fade', (tester) async {
    await looksTheSame(
      tester,
      ({required redrawn}) => under(
        tiles(),
        Opacity(
          opacity: 0.6,
          child: Stack(
            fit: StackFit.expand,
            children: [
              glass(redrawn: redrawn),
              const DecoratedBox(decoration: BoxDecoration(color: Color(0x66FF8800))),
            ],
          ),
        ),
      ),
    );
  });

  testWidgets('over the edge of what fades with it, with nothing around that', (tester) async {
    await looksTheSame(
      tester,
      ({required redrawn}) => ColoredBox(
        color: const Color(0xFFFFFFFF),
        child: Opacity(
          opacity: 0.8,
          child: Stack(
            fit: StackFit.expand,
            children: [
              Positioned(left: 100, top: 60, width: 120, height: 90, child: tiles()),
              Positioned(left: 60, top: 110, width: 100, height: 80, child: glass(redrawn: redrawn)),
              Positioned(left: 190, top: 40, width: 90, height: 60, child: glass(redrawn: redrawn)),
            ],
          ),
        ),
      ),
    );
  });

  testWidgets('at the edge of the screen while it fades in with what is behind it', (tester) async {
    tester.view
      ..physicalSize = const Size(300, 300)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await looksTheSame(
      tester,
      ({required redrawn}) => Opacity(
        opacity: 0.6,
        child: Stack(
          fit: StackFit.expand,
          children: [
            tiles(),
            Positioned(right: 0, bottom: 0, width: 200, height: 70, child: glass(redrawn: redrawn)),
          ],
        ),
      ),
    );
  });

  testWidgets('that moves within what fades with it', (tester) async {
    Widget page(Rect at, {required bool redrawn}) => ColoredBox(
          color: const Color(0xFFFFFFFF),
          child: Opacity(
            opacity: 0.8,
            child: Stack(
              fit: StackFit.expand,
              children: [
                Positioned(left: 100, top: 60, width: 60, height: 90, child: tiles()),
                Positioned.fromRect(rect: at, child: glass(redrawn: redrawn)),
              ],
            ),
          ),
        );
    const at = Rect.fromLTRB(20, 80, 280, 130);
    await show(tester, page(at, redrawn: false));
    final real = await picture(tester);
    await show(tester, const SizedBox());
    await show(tester, page(const Rect.fromLTRB(230, 80, 290, 130), redrawn: true));
    await show(tester, page(at, redrawn: true));
    expect(apart(real, await picture(tester), stray: stray), lessThanOrEqualTo(tolerance));
  });

  testWidgets('on a page that fades in with everything on it', (tester) async {
    await looksTheSame(
      tester,
      ({required redrawn}) => ColoredBox(
        color: const Color(0xFFFFFFFF),
        child: Padding(
          padding: const EdgeInsets.all(11),
          child: Opacity(opacity: 0.6, child: under(tiles(), glass(redrawn: redrawn))),
        ),
      ),
    );
  });

  testWidgets('glass over glass', (tester) async {
    await looksTheSame(
      tester,
      ({required redrawn}) => under(
        under(tiles(), Stack(fit: StackFit.expand, children: [glass(redrawn: redrawn), const ColoredBox(color: Color(0x5500FFFF))])),
        Padding(padding: const EdgeInsets.fromLTRB(60, 20, 0, 0), child: glass(redrawn: redrawn)),
      ),
    );
  });

  testWidgets('two that share a key do not blur each other', (tester) async {
    // (The renderer of the tests knows no keys, so there is no real one to compare with.)
    Future<Uint8List> second({required bool first, BackdropKey? sharedKey}) async {
      Widget one(double left) => Positioned(
            left: left,
            top: 60,
            width: 120,
            height: 70,
            child: Stack(
              fit: StackFit.expand,
              children: [PhoenixRedrawnBlur(filter: filter, smaller: smaller, reach: reach, backdropKey: sharedKey), const ColoredBox(color: Color(0x88FFFFFF))],
            ),
          );
      await show(tester, const SizedBox());
      await show(
        tester,
        Stack(
          fit: StackFit.expand,
          children: [tiles(), if (first) one(20), one(144)],
        ),
      );
      final all = await picture(tester);
      final row = 300 * 4;
      return Uint8List.fromList([for (var y = 60; y < 130; y++) ...all.sublist(y * row + 144 * 4, y * row + 264 * 4)]);
    }

    final alone = await second(first: false);
    expect(apart(alone, await second(first: true, sharedKey: BackdropKey())), lessThanOrEqualTo(impeller ? 1 : 0));
    // Without a key it does see its neighbour, like a BackdropFilter.
    expect(apart(alone, await second(first: true)), greaterThan(20));
  });

  testWidgets('it follows what is behind it, also when it is not painted again itself', (tester) async {
    final seed = ValueNotifier(0);
    addTearDown(seed.dispose);
    Widget page({required bool redrawn}) => under(
          RepaintBoundary(child: ValueListenableBuilder(valueListenable: seed, builder: (_, s, _) => tiles(seed: s))),
          RepaintBoundary(child: glass(redrawn: redrawn)),
        );
    await show(tester, page(redrawn: false));
    seed.value = 9;
    await tester.pump();
    final real = await picture(tester);
    seed.value = 0;
    await show(tester, const SizedBox());
    await show(tester, page(redrawn: true));
    final before = await picture(tester);
    seed.value = 9;
    await tester.pump();
    final after = await picture(tester);
    expect(apart(before, after), greaterThan(20));
    expect(apart(real, after), lessThanOrEqualTo(tolerance));
  });

  testWidgets('it is a new layer only when something behind it changed', (tester) async {
    // iPhones and Macs draw only the part of the screen again that has new
    // layers: a spinner far from the glass must not cost the glass too.
    final far = ValueNotifier(0);
    final near = ValueNotifier(0);
    addTearDown(far.dispose);
    addTearDown(near.dispose);
    Widget blinking(ValueNotifier<int> by) => RepaintBoundary(
          child: ValueListenableBuilder(
            valueListenable: by,
            builder: (_, v, _) => ColoredBox(color: Color(0xFF000000 | v * 0x4321), child: const SizedBox.expand()),
          ),
        );
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Stack(
          children: [
            Positioned(left: 0, top: 500, width: 90, height: 90, child: blinking(far)),
            Positioned(left: 300, top: 20, width: 90, height: 90, child: blinking(near)),
            Positioned(left: 0, top: 0, right: 0, height: 60, child: glass(redrawn: true)),
            const Positioned(left: 700, top: 0, width: 9, height: 9, child: ColoredBox(color: Color(0xFFFFFFFF))),
          ],
        ),
      ),
    );
    ui.EngineLayer? drawn() {
      RedrawnBlurLayer? found;
      void visit(Layer? layer) {
        for (var l = layer; l != null; l = l.nextSibling) {
          if (l is RedrawnBlurLayer) found = l;
          if (l is ContainerLayer) visit(l.firstChild);
        }
      }

      visit(tester.binding.renderViews.first.debugLayer);
      // ignore: invalid_use_of_protected_member
      return found!.engineLayer;
    }

    final first = drawn();
    expect(first, isNotNull);
    far.value++;
    await tester.pump();
    expect(drawn(), same(first));
    near.value++;
    await tester.pump();
    final second = drawn();
    expect(second, isNot(same(first)));
    await tester.pump();
    expect(drawn(), same(second));
  });

  /// What the glass on screen asks the engine to draw for it.
  List<String> drawnFor(RedrawnBlurLayer layer) => buildAgain(layer).calls;

  int blursIn(List<String> calls) => calls.where((c) => c == 'pushImageFilter').length;

  testWidgets('glass too far away to show in it is not blurred for it', (tester) async {
    Widget page(double gap) => Stack(
          children: [
            Positioned.fill(child: tiles()),
            Positioned(left: 0, top: 0, width: 300, height: 50, child: glass(redrawn: true)),
            Positioned(left: 0, top: 50 + gap, width: 300, height: 50, child: glass(redrawn: true)),
          ],
        );
    await show(tester, page(5));
    expect(blursIn(drawnFor(tester.layers.whereType<RedrawnBlurLayer>().last)), 2);
    await show(tester, const SizedBox());
    await show(tester, page(60));
    expect(blursIn(drawnFor(tester.layers.whereType<RedrawnBlurLayer>().last)), 1);
  });

  group('on a page that lies over another', () {
    /// A page with glass on it, moved to the side as while it opens.
    Widget pages({required bool redrawn, required double left, double glassAt = 40, bool other = true}) => Stack(
          fit: StackFit.expand,
          children: [
            if (other) under(tiles(), glass(redrawn: redrawn)),
            Transform.translate(
              offset: Offset(left, 0),
              child: PhoenixOpaquePage(
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    RepaintBoundary(child: tiles(seed: 5)),
                    // In a layer of its own, whose coordinates are not the page's.
                    Positioned(
                      left: glassAt,
                      top: 70,
                      width: 120,
                      height: 60,
                      child: RepaintBoundary(child: glass(redrawn: redrawn)),
                    ),
                  ],
                ),
              ),
            ),
          ],
        );

    testWidgets('it draws only its own page', (tester) async {
      await show(tester, pages(redrawn: true, left: 90));
      final calls = drawnFor(tester.layers.whereType<RedrawnBlurLayer>().last);
      expect(blursIn(calls), 1);
      await show(tester, const SizedBox());
      await show(tester, pages(redrawn: true, left: 90, other: false));
      expect(calls, drawnFor(tester.layers.whereType<RedrawnBlurLayer>().last));
      await looksTheSame(tester, ({required redrawn}) => pages(redrawn: redrawn, left: 90));
    });

    testWidgets('it draws the other one too where that shows at its edge', (tester) async {
      await show(tester, pages(redrawn: true, left: 90, glassAt: 3));
      expect(blursIn(drawnFor(tester.layers.whereType<RedrawnBlurLayer>().last)), 2);
      await looksTheSame(tester, ({required redrawn}) => pages(redrawn: redrawn, left: 90, glassAt: 3));
    });

    testWidgets('and also while that fades in', (tester) async {
      await looksTheSame(
        tester,
        ({required redrawn}) => Stack(
          fit: StackFit.expand,
          children: [
            tiles(),
            Opacity(
              opacity: 0.5,
              child: PhoenixOpaquePage(child: under(tiles(seed: 5), glass(redrawn: redrawn))),
            ),
          ],
        ),
      );
    });
  });

  testWidgets('it keeps hold of one engine layer, not of each clip and move in it', (tester) async {
    // Every one of them holds on to the pictures of its frame until it is let go.
    await show(
      tester,
      under(ClipRRect(borderRadius: BorderRadius.circular(9), child: RepaintBoundary(child: tiles())), glass(redrawn: true)),
    );
    final made = buildAgain(tester.layers.whereType<RedrawnBlurLayer>().single).made;
    expect(made.length, greaterThan(3));
    expect(made.where((l) => !l.disposed), [made.first]);
  });

  testWidgets('switched off it draws nothing, and comes back', (tester) async {
    Widget page({required bool on}) => under(tiles(), PhoenixRedrawnBlur(filter: filter, smaller: smaller, reach: reach, enabled: on));
    await show(tester, tiles());
    final bare = await picture(tester);
    await show(tester, page(on: false));
    expect(apart(bare, await picture(tester)), 0);
    await show(tester, page(on: true));
    expect(apart(bare, await picture(tester)), greaterThan(20));
    await show(tester, page(on: false));
    expect(apart(bare, await picture(tester)), 0);
  });
}
