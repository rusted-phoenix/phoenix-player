import 'package:cached_network_image/cached_network_image.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_cache_manager/flutter_cache_manager.dart';

/// Disk cache for posters and backdrops.
///
/// Keeps the key of `cached_network_image`'s default manager so files cached
/// by earlier versions stay valid, but holds 1000 images instead of 200: with
/// 200, scrolling a long catalog evicted the first posters and downloaded them
/// again on the way back.
final phoenixImageCacheManager = CacheManager(
  Config(
    'libCachedImageData',
    stalePeriod: const Duration(days: 30),
    maxNrOfCacheObjects: 1000,
  ),
);

/// Fade-in for artwork that wasn't already decoded in memory.
const phoenixImageFadeIn = Duration(milliseconds: 160);

/// Remote artwork (poster, backdrop) with the app's disk cache and a short
/// fade. Always pass [memCacheWidth] so the image is decoded at display size,
/// not at its full download size.
///
/// `cached_network_image` fades every image in over 500 ms and fades an
/// invisible empty placeholder out over 1 s by default, which kept a grid
/// animating long after scrolling stopped and made posters look slow to load.
class PhoenixNetworkImage extends StatelessWidget {
  const PhoenixNetworkImage({
    super.key,
    required this.imageUrl,
    required this.memCacheWidth,
    this.fit = BoxFit.cover,
    this.alignment = Alignment.center,
    this.errorWidget,
    this.color,
    this.colorBlendMode,
  });

  /// Image URL.
  final String imageUrl;

  /// Decode width in physical pixels.
  final int memCacheWidth;

  /// How the image fills its box.
  final BoxFit fit;

  /// Where the image sits inside its box when cropped.
  final Alignment alignment;

  /// Shown when the image can't be loaded.
  final LoadingErrorWidgetBuilder? errorWidget;

  /// Blended into the image pixels with [colorBlendMode] (e.g. dimming).
  final Color? color;

  /// How [color] is blended.
  final BlendMode? colorBlendMode;

  @override
  Widget build(BuildContext context) {
    return CachedNetworkImage(
      imageUrl: imageUrl,
      cacheManager: phoenixImageCacheManager,
      memCacheWidth: memCacheWidth,
      fit: fit,
      alignment: alignment,
      fadeInDuration: phoenixImageFadeIn,
      fadeOutDuration: Duration.zero,
      placeholderFadeInDuration: Duration.zero,
      errorWidget: errorWidget,
      color: color,
      colorBlendMode: colorBlendMode,
    );
  }

  /// The provider [PhoenixNetworkImage] decodes for [url] at [memCacheWidth],
  /// for warming the in-memory image cache with `precacheImage`.
  static ImageProvider provider(String url, int memCacheWidth) {
    return ResizeImage.resizeIfNeeded(
      memCacheWidth,
      null,
      CachedNetworkImageProvider(url, cacheManager: phoenixImageCacheManager),
    );
  }
}
