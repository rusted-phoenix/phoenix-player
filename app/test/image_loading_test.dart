import 'dart:io';

import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/ui/desktop/desktop_media_card.dart' show kPosterDecodeWidth;
import 'package:phoenix/ui/theme/phoenix_image.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  late Directory tmp;
  setUpAll(() {
    // The image cache manager opens its index under the app support dir.
    tmp = Directory.systemTemp.createTempSync('phoenix_image_test');
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel('plugins.flutter.io/path_provider'),
      (_) async => tmp.path,
    );
  });
  tearDownAll(() => tmp.deleteSync(recursive: true));

  /// What [PhoenixNetworkImage] hands to the image widget, built without
  /// mounting it (so nothing is downloaded).
  Future<(CachedNetworkImage, dynamic)> resolve(WidgetTester tester, PhoenixNetworkImage w) async {
    late CachedNetworkImage cached;
    // The inner OctoImage (no direct dependency on octo_image here).
    late dynamic octo;
    await tester.pumpWidget(Builder(builder: (context) {
      cached = w.build(context) as CachedNetworkImage;
      octo = cached.build(context);
      return const SizedBox();
    }));
    return (cached, octo);
  }

  const url = 'https://images.example.test/poster/medium/tt0000001/img';

  testWidgets('warm-up provider is the same cache key the poster card decodes', (tester) async {
    final (_, octo) = await resolve(
      tester,
      const PhoenixNetworkImage(imageUrl: url, memCacheWidth: kPosterDecodeWidth),
    );
    expect(octo.image, PhoenixNetworkImage.provider(url, kPosterDecodeWidth));
    expect(octo.image, isNot(PhoenixNetworkImage.provider(url, kPosterDecodeWidth + 1)));
  });

  testWidgets('artwork fades in quickly and uses the shared 1000-image disk cache', (tester) async {
    final (cached, octo) = await resolve(
      tester,
      const PhoenixNetworkImage(imageUrl: url, memCacheWidth: 640),
    );
    expect(identical(cached.cacheManager, phoenixImageCacheManager), isTrue);
    expect(octo.fadeInDuration, lessThanOrEqualTo(const Duration(milliseconds: 200)));
    // cached_network_image always injects an invisible placeholder; fading it
    // out over 1 s kept grids animating after the image had already appeared.
    expect(octo.fadeOutDuration, Duration.zero);
  });
}
