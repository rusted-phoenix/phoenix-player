// A blurred background whose picture can't be read back from the graphics card, as now and then
// when it is very busy.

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
  _Picture(this.pixels);

  static int held = 0, refusals = 0, reads = 0;
  final ByteData pixels;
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
    return _Picture(pixels);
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

  Future<void> show(WidgetTester tester, {required int refusals}) async {
    _Picture.held = 1;
    _Picture.refusals = refusals;
    _Picture.reads = 0;
    final picture = _Picture(ByteData.view(Uint8List.fromList(List.filled(64, 255)).buffer));
    final key = await PhoenixNetworkImage.provider(url, 96).obtainKey(ImageConfiguration.empty);
    imageCache.putIfAbsent(
      key,
      () => OneFrameImageStreamCompleter(SynchronousFuture<ImageInfo>(ImageInfo(image: picture))),
    );
    addTearDown(imageCache.clear);
    await tester.pumpWidget(
      const Directionality(
        textDirection: TextDirection.ltr,
        child: PhoenixBakedBlur(url: url, decodeWidth: 96, sigma: 60, fallback: Text('plain glow')),
      ),
    );
    for (var i = 0; i < 8; i++) {
      await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 40)));
      await tester.pump(const Duration(milliseconds: 500));
    }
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
}
