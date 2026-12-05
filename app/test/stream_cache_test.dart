import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/stream_cache.dart';

int _mib(String v) => int.parse(v.replaceAll('MiB', ''));

void main() {
  test('on a TV mpv keeps well under 100 MiB of the stream in memory', () {
    final p = streamCacheProperties(tv: true, diskCache: false);
    expect(p['cache-on-disk'], 'no');
    // Ahead and behind both count; mpv's default for "behind" is 150 MiB.
    expect(p['demuxer-max-back-bytes'], isNotNull);
    expect(_mib(p['demuxer-max-bytes']!) + _mib(p['demuxer-max-back-bytes']!), lessThan(100));
  });

  test('desktops and phones keep their larger read-ahead', () {
    final desktop = streamCacheProperties(tv: false, diskCache: true);
    expect(desktop['demuxer-max-bytes'], '200MiB');
    expect(desktop.containsKey('cache-on-disk'), isFalse);
    expect(desktop.containsKey('demuxer-max-back-bytes'), isFalse);
    final phone = streamCacheProperties(tv: false, diskCache: false);
    expect(phone['demuxer-max-bytes'], '200MiB');
    expect(phone['cache-on-disk'], 'no');
  });

  test('precise seeks may drop the frames before the target (fast 4K seeks)', () {
    // media_kit sets hr-seek-framedrop=no; the player must turn it back on.
    expect(seekProperties['hr-seek-framedrop'], 'yes');
    expect(seekProperties['hr-seek'], 'yes');
  });
}
