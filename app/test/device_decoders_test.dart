import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/device_decoders.dart';
import 'package:phoenix/src/rust/api/types.dart';

SourceItem _src(String title, int height) => SourceItem(
      magnet: 'magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567',
      quality: '${height}p',
      height: height,
      seeds: 10,
      peers: 1,
      title: title,
    );

/// A typical 1080p box: H.264 and 8-bit HEVC in hardware, nothing else.
final _hd = DecoderSupport.fromChannel({
  'h264': {'tenBit': false, 'maxWidth': 1920, 'maxHeight': 1088, 'uhd': false},
  'hevc': {'tenBit': false, 'maxWidth': 1920, 'maxHeight': 1088, 'uhd': false},
});

/// A 4K HDR box: HEVC and VP9 10-bit up to 4K, AV1 8-bit only, no Dolby Vision.
final _uhd = DecoderSupport.fromChannel({
  'h264': {'tenBit': false, 'maxWidth': 4096, 'maxHeight': 2304, 'uhd': true},
  'hevc': {'tenBit': true, 'maxWidth': 4096, 'maxHeight': 2304, 'uhd': true},
  'vp9': {'tenBit': true, 'maxWidth': 4096, 'maxHeight': 2304, 'uhd': true},
  'av1': {'tenBit': false, 'maxWidth': 4096, 'maxHeight': 2304, 'uhd': true},
});

void main() {
  test('release names tell codec, bit depth and HDR', () {
    final v = parseReleaseVideo('Sintel.2010.2160p.WEB-DL.DV.HDR10.HEVC.10bit-GROUP');
    expect(v.codec, VideoCodec.hevc);
    expect(v.tenBit && v.hdr10 && v.dolbyVision, isTrue);
    expect(parseReleaseVideo('Big Buck Bunny 1080p BluRay x264').codec, VideoCodec.h264);
    expect(parseReleaseVideo('Tears.of.Steel.1080p.H.265').codec, VideoCodec.hevc);
    expect(parseReleaseVideo('Sintel 1080p AV1 Opus').codec, VideoCodec.av1);
    // "dv" or "hdr" inside another word is not Dolby Vision / HDR.
    final rip = parseReleaseVideo('Sintel.2010.Adventure.Hdrive.Edition');
    expect(rip.dolbyVision || rip.hdr10 || rip.tenBit, isFalse);
    expect(rip.codec, VideoCodec.unknown);
  });

  test('a 1080p box skips 10-bit, 4K and formats it has no decoder for', () {
    bool plays(String t, int h) => sourceDecodesOn(_src(t, h), _hd);
    expect(plays('Sintel.1080p.x264', 1080), isTrue);
    expect(plays('Sintel.1080p.x265', 1080), isTrue);
    expect(plays('Sintel.1080p.x265.10bit', 1080), isFalse);
    expect(plays('Sintel.2160p.x265', 2160), isFalse);
    expect(plays('Sintel.1080p.AV1', 1080), isFalse);
    expect(plays('Sintel.1080p.Hi10P.x264', 1080), isFalse);
    // HDR without a codec named is taken as HEVC 10-bit.
    expect(plays('Sintel.2160p.HDR.WEB', 2160), isFalse);
    // Nothing in the name to go by: let it play.
    expect(plays('Sintel 720p', 720), isTrue);
  });

  test('a 4K HDR box plays HDR10 but not Dolby Vision without an HDR10 base', () {
    bool plays(String t, int h) => sourceDecodesOn(_src(t, h), _uhd);
    expect(plays('Sintel.2160p.HDR10.HEVC', 2160), isTrue);
    expect(plays('Sintel.2160p.DV.HDR10.HEVC', 2160), isTrue);
    expect(plays('Sintel.2160p.DV.HEVC', 2160), isFalse);
    expect(plays('Sintel.2160p.AV1.10bit', 2160), isFalse);
    expect(plays('Sintel.2160p.AV1', 2160), isTrue);
  });

  test('no answer from Android means every source counts as playable', () {
    expect(DecoderSupport.fromChannel(null), isNull);
    expect(DecoderSupport.fromChannel({}), isNull);
    expect(sourceDecodesOn(_src('Sintel.2160p.DV.AV1', 2160), null), isTrue);
  });
}
