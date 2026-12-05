/// How mpv seeks.
///
/// media_kit turns `hr-seek-framedrop` off, so a precise seek fully decodes
/// every frame from the key frame before the target. 4K HEVC often has key
/// frames 5 to 10 s apart: on a downloaded 2160p film this made seeks about
/// 1.5x slower (414 vs 268 ms on average, worst 881 vs 611 ms). mpv's own
/// default lets the decoder drop those frames.
const Map<String, String> seekProperties = {
  'hr-seek': 'yes',
  'hr-seek-framedrop': 'yes',
};

/// How much of the stream mpv keeps in memory.
///
/// The torrent is already on local disk and reaches mpv over loopback HTTP, so
/// a big cache buys little. On desktops mpv may spill to disk; on phones and
/// TVs its cache stays in RAM (there is no writable temp dir for it there).
/// TV boxes often have 1.5 to 2 GB of RAM shared with the system and the
/// video decoder, and mpv's defaults (200 MiB ahead plus 150 MiB behind) were
/// enough for Android to kill the app in the middle of a film.
Map<String, String> streamCacheProperties({
  required bool tv,
  required bool diskCache,
}) => {
  'cache': 'yes',
  'cache-secs': tv ? '30' : '60',
  'demuxer-max-bytes': tv ? '64MiB' : '200MiB',
  if (tv) 'demuxer-max-back-bytes': '16MiB',
  'demuxer-readahead-secs': tv ? '20' : '30',
  if (!diskCache) 'cache-on-disk': 'no',
};
