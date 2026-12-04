/// How much of the stream mpv keeps in memory.
///
/// The torrent is already on local disk and reaches mpv over loopback HTTP, so
/// a big cache buys little. On desktops mpv may spill to disk; on phones and
/// TVs its cache stays in RAM (there is no writable temp dir for it there).
/// TV boxes often have 1.5 to 2 GB of RAM shared with the system and the
/// video decoder, and mpv's defaults (200 MiB ahead plus 150 MiB behind) were
/// enough for Android to kill the app in the middle of a film.
Map<String, String> streamCacheProperties({required bool tv, required bool diskCache}) => {
  'cache': 'yes',
  'cache-secs': tv ? '30' : '60',
  'demuxer-max-bytes': tv ? '64MiB' : '200MiB',
  if (tv) 'demuxer-max-back-bytes': '16MiB',
  'demuxer-readahead-secs': tv ? '20' : '30',
  if (!diskCache) 'cache-on-disk': 'no',
};
