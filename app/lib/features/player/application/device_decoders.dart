/// What video an Android TV box decodes in hardware, and whether a source's
/// video (read from its release name) is among it. TV boxes are far too slow
/// to decode HEVC or AV1 in software, so the TV greys out sources it can't
/// play and never picks them, like sources that won't fit on the drive.
library;

import 'dart:io' show Platform;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../src/rust/api/types.dart';
import '../../../ui/mobile/mobile_platform.dart' show isAndroidTv;
import 'storage_space.dart' show sourceFitsProvider;

/// Video formats told apart by the decoder check.
enum VideoCodec { h264, hevc, vp9, av1, unknown }

/// One format's hardware decoder: 10-bit support and the largest frame.
class CodecSupport {
  const CodecSupport({required this.tenBit, required this.maxWidth, required this.maxHeight, required this.uhd});

  final bool tenBit;
  final int maxWidth;
  final int maxHeight;

  /// Decodes 3840x2160.
  final bool uhd;
}

/// The device's hardware video decoders by format.
class DecoderSupport {
  const DecoderSupport({required this.codecs, this.dolbyVision = false});

  final Map<VideoCodec, CodecSupport> codecs;

  /// Has a Dolby Vision decoder (needed for Dolby Vision without an HDR10 base).
  final bool dolbyVision;

  /// Parses the `videoDecoders` answer of `MainActivity.kt`. `null` when the
  /// answer is empty (no hardware decoder listed means the query failed).
  static DecoderSupport? fromChannel(Map<Object?, Object?>? raw) {
    if (raw == null || raw.isEmpty) return null;
    final codecs = <VideoCodec, CodecSupport>{};
    for (final codec in VideoCodec.values) {
      final e = raw[codec.name];
      if (e is! Map) continue;
      codecs[codec] = CodecSupport(
        tenBit: e['tenBit'] == true,
        maxWidth: (e['maxWidth'] as num?)?.toInt() ?? 0,
        maxHeight: (e['maxHeight'] as num?)?.toInt() ?? 0,
        uhd: e['uhd'] == true,
      );
    }
    return DecoderSupport(codecs: codecs, dolbyVision: raw['dolbyvision'] is Map);
  }
}

/// The video of a release, as far as its name tells.
class ReleaseVideo {
  const ReleaseVideo({
    required this.codec,
    required this.tenBit,
    required this.hdr10,
    required this.dolbyVision,
  });

  final VideoCodec codec;
  final bool tenBit;

  /// HDR10 / HDR10+ (also the base layer some Dolby Vision releases carry).
  final bool hdr10;
  final bool dolbyVision;
}

final _tokenSplit = RegExp(r'[\s._\-\[\]()+,]+');

/// Reads codec, bit depth and HDR from a release name
/// ("Sintel.2010.2160p.WEB-DL.DV.HDR10.HEVC.10bit-GROUP").
ReleaseVideo parseReleaseVideo(String? title) {
  final lower = (title ?? '').toLowerCase();
  final tokens = lower.split(_tokenSplit).where((t) => t.isNotEmpty).toSet();
  bool has(Iterable<String> any) => any.any(tokens.contains);

  var codec = VideoCodec.unknown;
  if (has(['x265', 'h265', 'hevc']) || lower.contains('h.265')) {
    codec = VideoCodec.hevc;
  } else if (has(['av1'])) {
    codec = VideoCodec.av1;
  } else if (has(['vp9'])) {
    codec = VideoCodec.vp9;
  } else if (has(['x264', 'h264', 'avc']) || lower.contains('h.264')) {
    codec = VideoCodec.h264;
  }
  final dolbyVision = has(['dv', 'dovi', 'dolbyvision']) || lower.contains('dolby vision');
  final hdr10 = has(['hdr', 'hdr10', 'hdr10plus', 'hdr10p']) || lower.contains('hdr10+');
  final tenBit =
      has(['10bit', 'hi10', 'hi10p', 'main10']) || lower.contains('10 bit') || lower.contains('10-bit');
  return ReleaseVideo(codec: codec, tenBit: tenBit || hdr10 || dolbyVision, hdr10: hdr10, dolbyVision: dolbyVision);
}

/// Whether the device decodes [source]'s video in hardware. Lenient: without
/// [support] (not a TV, or Android couldn't say) or without a codec in the name,
/// a source counts as playable. HDR or Dolby Vision without a codec named is
/// taken as HEVC, which nearly all such releases are.
bool sourceDecodesOn(SourceItem source, DecoderSupport? support) {
  if (support == null) return true;
  final v = parseReleaseVideo(source.title);
  final codec = v.codec == VideoCodec.unknown && v.tenBit ? VideoCodec.hevc : v.codec;
  if (codec == VideoCodec.unknown) return true;
  final c = support.codecs[codec];
  if (c == null) return false;
  if (v.tenBit && !c.tenBit) return false;
  final height = source.height;
  if (height >= 2000 && !c.uhd) return false;
  if (height > 0 && c.maxHeight > 0 && height > c.maxHeight && height > c.maxWidth) return false;
  // Dolby Vision with no HDR10 base layer only shows right on a Dolby Vision decoder.
  if (v.dolbyVision && !v.hdr10 && !support.dolbyVision) return false;
  return true;
}

const _deviceChannel = MethodChannel('app.phoenix.player/device');

/// The TV's hardware decoders, asked once. `null` off Android TV or on failure.
final decoderSupportProvider = FutureProvider<DecoderSupport?>((ref) async {
  if (kIsWeb || !Platform.isAndroid || !isAndroidTv) return null;
  try {
    final raw = await _deviceChannel.invokeMethod<Map<Object?, Object?>>('videoDecoders');
    return DecoderSupport.fromChannel(raw);
  } catch (_) {
    return null;
  }
});

/// Whether the device decodes a source's video (see [sourceDecodesOn]).
final sourceDecodesProvider = Provider.autoDispose<bool Function(SourceItem)>((ref) {
  final support = ref.watch(decoderSupportProvider).value;
  return (s) => sourceDecodesOn(s, support);
});

/// Sources the device can play: they fit on the drive and the TV decodes them.
/// Used for the automatic pick and switching sources.
final sourcePlayableProvider = Provider.autoDispose<bool Function(SourceItem)>((ref) {
  final fits = ref.watch(sourceFitsProvider);
  final decodes = ref.watch(sourceDecodesProvider);
  return (s) => fits(s) && decodes(s);
});
