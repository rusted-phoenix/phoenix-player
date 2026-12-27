import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/ui/theme/phoenix_frost_backdrop.dart';
import 'package:phoenix/ui/theme/phoenix_glass.dart';
import 'package:phoenix/ui/theme/phoenix_redrawn_blur.dart';

import 'support/live_blurs.dart';

/// Impeller's downsample factor for a blur of [sigma] physical pixels, as in
/// `GaussianBlurFilterContents::ScaleSigma` + `CalculateScale` (engine
/// `impeller/entity/contents/filters/gaussian_blur_filter_contents.cc`),
/// without the 1/8 exception at the 1/16 floor.
double _impellerScale(double sigma) {
  final clamped = math.min(sigma, 500.0);
  final scaled = clamped * (1 - 3.4e-3 * clamped + 3.4e-6 * clamped * clamped);
  if (scaled <= 4) return 1;
  final exponent = math.max(-4.0, (math.log(4 / scaled) / math.ln2).roundToDouble());
  return math.pow(2, exponent).toDouble();
}

/// The live (GPU) blur filters on screen, as text.
List<String> _liveFilters(WidgetTester tester) =>
    tester.widgetList<BackdropFilter>(find.byType(BackdropFilter)).map((b) => b.filter.toString()).toList();

Finder get _still => find.byWidgetPredicate((w) => w.runtimeType.toString() == '_StillBackdrop');

/// An app whose button opens a frosted dialog, inside [PhoenixBackdropRoot]
/// (as the real app); [live] marks the page as moving content (the player).
Widget _app({bool live = false}) {
  Widget page = Builder(
    builder: (context) => Center(
      child: TextButton(
        onPressed: () => showDialog<void>(
          context: context,
          builder: (_) => const PhoenixGlassAlert(title: Text('Title'), content: Text('Body')),
        ),
        child: const Text('open'),
      ),
    ),
  );
  if (live) page = PhoenixLiveBackdrop(child: page);
  return MaterialApp(
    builder: (_, child) => PhoenixBackdropRoot(child: child!),
    home: Scaffold(
      body: DecoratedBox(
        decoration: const BoxDecoration(
          gradient: LinearGradient(colors: [Colors.red, Colors.blue]),
        ),
        child: page,
      ),
    ),
  );
}

/// Opens the dialog and lets the snapshot and the CPU blur finish.
Future<void> _openDialog(WidgetTester tester) async {
  await tester.tap(find.text('open'));
  await tester.runAsync(() async {
    await tester.pump();
    for (var i = 0; i < 40 && _still.evaluate().isEmpty; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 25));
      await tester.pump();
    }
  });
  await tester.pumpAndSettle();
}

void main() {
  group('live blur under Impeller', () {
    test('is capped so Impeller blurs at 1/4 resolution or finer (no blocks)', () {
      for (final dpr in [1.0, 1.5, 2.0, 2.625, 3.0]) {
        for (final sigma in [8.0, 24.0, 28.0, 30.0, 36.0, 60.0]) {
          final live = phoenixLiveSigma(sigma, dpr);
          expect(live, lessThanOrEqualTo(sigma));
          expect(_impellerScale(live * dpr), greaterThanOrEqualTo(0.25), reason: 'sigma $sigma @ ${dpr}x');
        }
      }
      // The old sizes were blurred at 1/8 or 1/16 on Retina screens.
      expect(_impellerScale(36 * 2.0), 1 / 16);
      expect(_impellerScale(24 * 2.0), 1 / 8);
    });

    test('small blurs are left alone', () {
      expect(phoenixLiveSigma(8, 2), 8);
    });

    test('Windows (Skia) keeps the full blur', () {
      debugDefaultTargetPlatformOverride = TargetPlatform.windows;
      try {
        expect(phoenixLiveSigma(36, 2), 36);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });

    test('a capped blur gets a denser tint', () {
      const tint = Color(0x5C121116);
      expect(phoenixLiveTint(tint, 36, 36), tint);
      final denser = phoenixLiveTint(tint, 36, 11);
      expect(denser.a, greaterThan(tint.a));
      expect(denser.a, lessThan(1));
      expect(denser.r, tint.r);
    });
  });

  group('popup frost under Impeller', () {
    testWidgets('a dialog shows a still CPU blur of the page, no live GPU blur', (tester) async {
      tester.view.devicePixelRatio = 2;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(_app());
      await _openDialog(tester);

      expect(_still, findsOneWidget);
      expect(find.byType(BackdropFilter), findsNothing);
      expect(find.text('Body'), findsOneWidget);
    });

    testWidgets('over moving content (the player) a dialog keeps a capped live blur', (tester) async {
      tester.view.devicePixelRatio = 2;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(_app(live: true));
      await _openDialog(tester);

      expect(_still, findsNothing);
      // PhoenixFrost's 36 is capped to 22 px / 2.
      expect(_liveFilters(tester), [contains('blur(11.0, 11.0')]);
    });

    testWidgets('a surface on a page (not a popup) keeps a capped live blur', (tester) async {
      tester.view.devicePixelRatio = 2;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        MaterialApp(
          builder: (_, child) => PhoenixBackdropRoot(child: child!),
          home: const Scaffold(body: PhoenixGlass(blur: true, child: Text('island'))),
        ),
      );
      await tester.pumpAndSettle();

      expect(_still, findsNothing);
      expect(_liveFilters(tester), [contains('blur(11.0, 11.0')]);
    });
  });

  group('live glass', () {
    Future<void> pumpIsland(WidgetTester tester) async {
      tester.view.devicePixelRatio = 2;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        const MaterialApp(home: Scaffold(body: Center(child: PhoenixGlass(blur: true, child: Text('island'))))),
      );
    }

    testWidgets('makes no copy of the screen where Impeller draws', (tester) async {
      redrawBlurs();
      await pumpIsland(tester);
      expect(liveBlurs(tester), 0);
      expect(redrawnBlurs(tester), 1);
      // The capped 22 px (in a window of 2 pixels a point), and the same for a
      // drawing of half the size.
      final PhoenixRedrawnBlur(:filter, :smaller) = tester.widget(find.byType(PhoenixRedrawnBlur));
      expect('$filter', contains('blur(11.0, 11.0, clamp)'));
      final blur = PhoenixRedrawnBlur.smallerSigma(22) / 2;
      expect('$smaller', contains('blur($blur, $blur, clamp)'));
    });

    testWidgets('is a plain backdrop filter where Skia draws, on Windows and Android TVs', (tester) async {
      await pumpIsland(tester);
      expect(liveBlurs(tester), 1);
      expect(redrawnBlurs(tester), 0);
    });

    // Android through OpenGL without a screen of four samples a pixel, as in the emulator: only
    // what goes through a picture first has smooth edges there, and the copy brings that along.
    test('copies the screen where the screen itself would have jagged edges', () {
      expect(redrawsBlur(impeller: true, smoothScreen: true), isTrue);
      expect(redrawsBlur(impeller: true, smoothScreen: false), isFalse);
      expect(redrawsBlur(impeller: false, smoothScreen: true), isFalse);
    });

    testWidgets('on frost has no blur of either kind', (tester) async {
      redrawBlurs();
      await tester.pumpWidget(
        const MaterialApp(home: PhoenixFrostedBehind(frosted: true, child: PhoenixGlass(blur: true, child: Text('button')))),
      );
      expect(liveBlurs(tester) + redrawnBlurs(tester), 0);
    });
  });
}
