import 'dart:io';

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

/// Preview artwork must never trigger a download, including a stale-file
/// refresh. Read the cached file directly and leave missing artwork blank.
///
/// See [PhoenixPosterFile] for its sharpness.
class PhoenixCachedPoster extends StatefulWidget {
  const PhoenixCachedPoster({super.key, required this.imageUrl});

  final String imageUrl;

  @override
  State<PhoenixCachedPoster> createState() => _PhoenixCachedPosterState();
}

class _PhoenixCachedPosterState extends State<PhoenixCachedPoster> {
  late Future<FileInfo?> _file = phoenixImageCacheManager.getFileFromCache(widget.imageUrl);

  @override
  void didUpdateWidget(PhoenixCachedPoster oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.imageUrl != widget.imageUrl) {
      _file = phoenixImageCacheManager.getFileFromCache(widget.imageUrl);
    }
  }

  @override
  Widget build(BuildContext context) => FutureBuilder<FileInfo?>(
    future: _file,
    builder: (context, snapshot) {
      final info = snapshot.data;
      if (snapshot.connectionState != ConnectionState.done || info == null) {
        return const SizedBox.expand();
      }
      return PhoenixPosterFile(file: File(info.file.path));
    },
  );
}

/// A poster file, decoded at twice the width it is drawn at: like the posters
/// on Home, that keeps small lettering sharp.
class PhoenixPosterFile extends StatelessWidget {
  const PhoenixPosterFile({super.key, required this.file});

  final File file;

  /// In steps, so resizing the window doesn't decode the poster every frame.
  static int? _decodeWidth(double pixels) =>
      pixels.isFinite && pixels > 0 ? (pixels / 60).ceil() * 60 : null;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) => Image.file(
      file,
      fit: BoxFit.cover,
      cacheWidth: _decodeWidth(2 * box.maxWidth * MediaQuery.devicePixelRatioOf(context)),
      gaplessPlayback: true,
      errorBuilder: (_, _, _) => const SizedBox.expand(),
    ),
  );
}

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
