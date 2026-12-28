// A blurred background whose picture can't be read back from the graphics card, as now and then
// when it is very busy.

import 'dart:async';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/ui/theme/phoenix_baked_blur.dart';
import 'package:phoenix/ui/theme/phoenix_image.dart';

/// Refuses to be read the first [refusals] times; [held] counts who has it.
class _Picture implements ui.Image {
  _Picture(this.pixels, {this.readable});

  static int held = 0, refusals = 0, reads = 0;
  final ByteData pixels;

  /// Reading waits for this.
  final Future<void>? readable;
  bool _gone = false;

  @override
  int get width => 4;
  @override
  int get height => 4;
  @override
  bool get debugDisposed => _gone;
  @override
  List<StackTrace> debugGetOpenHandleStackTraces() => [StackTrace.empty];
  @override
  ui.Image clone() {
    held++;
    return _Picture(pixels, readable: readable);
  }

  @override
  bool isCloneOf(ui.Image other) => other is _Picture && identical(other.pixels, pixels);
  @override
  void dispose() {
    expect(_gone, isFalse);
    _gone = true;
    held--;
  }

  @override
  Future<ByteData?> toByteData({ui.ImageByteFormat format = ui.ImageByteFormat.rawRgba}) async {
    await readable;
    if (reads++ < refusals) throw Exception('Missing raster image.');
    return pixels;
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

void main() {
  const url = 'https://images.example.test/backdrop.jpg';
  const paths = MethodChannel('plugins.flutter.io/path_provider');

  setUp(() {
    // The picture cache on the disk asks where it may write.
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      paths,
      (_) async => Directory.systemTemp.path,
    );
  });

  /// Puts [picture] where the background looks for the one at [url].
  Future<void> load(String url, _Picture picture) async {
    _Picture.held++;
    final key = await PhoenixNetworkImage.provider(url, 96).obtainKey(ImageConfiguration.empty);
    imageCache.putIfAbsent(
      key,
      () => OneFrameImageStreamCompleter(SynchronousFuture<ImageInfo>(ImageInfo(image: picture))),
    );
    addTearDown(imageCache.clear);
  }

  _Picture grey(int level, {Future<void>? readable}) => _Picture(
    ByteData.view(Uint8List.fromList([for (var i = 0; i < 64; i++) i % 4 == 3 ? 255 : level]).buffer),
    readable: readable,
  );

  Widget background(String url, {double width = 800}) => Directionality(
    textDirection: TextDirection.ltr,
    child: Center(
      child: SizedBox(
        width: width,
        height: 300,
        child: PhoenixBakedBlur(url: url, decodeWidth: 96, sigma: 60, fallback: const Text('plain glow')),
      ),
    ),
  );

  Future<void> settle(WidgetTester tester) async {
    for (var i = 0; i < 8; i++) {
      await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 40)));
      await tester.pump(const Duration(milliseconds: 500));
    }
  }

  Future<void> show(WidgetTester tester, {required int refusals}) async {
    _Picture.held = 0;
    _Picture.refusals = refusals;
    _Picture.reads = 0;
    await load(url, grey(255));
    await tester.pumpWidget(background(url));
    await settle(tester);
  }

  testWidgets('one refusal is no reason to go without the background', (tester) async {
    await show(tester, refusals: 1);
    expect(tester.takeException(), isNull);
    expect(find.byType(RawImage), findsOneWidget);
    expect(find.text('plain glow'), findsNothing);
    expect(_Picture.held, 1, reason: 'only the picture cache has it now');
  });

  testWidgets('one that is never readable leaves the plain glow, and lets go of the picture', (tester) async {
    await show(tester, refusals: 1000);
    expect(tester.takeException(), isNull);
    expect(find.text('plain glow'), findsOneWidget);
    expect(_Picture.held, 1, reason: 'only the picture cache has it now');
  });

  testWidgets('a new picture shows, also when the window changes its size while it is read', (tester) async {
    await show(tester, refusals: 0);
    const next = 'https://images.example.test/next.jpg';
    final readable = Completer<void>();
    await load(next, grey(40, readable: readable.future));
    await tester.pumpWidget(background(next));
    await tester.pumpWidget(background(next, width: 400));
    await settle(tester);
    readable.complete();
    await settle(tester);
    final shown = tester.widget<RawImage>(find.byType(RawImage)).image!;
    final pixels = await tester.runAsync(shown.toByteData);
    expect(pixels!.getUint8(0), closeTo(40, 1));
  });
}
