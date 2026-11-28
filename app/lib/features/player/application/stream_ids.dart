/// Helpers for `phoenix-torrent` stream ids (`"<torrentId>/<fileIndex>"`).
///
/// Stopping a stream stops (or deletes) its whole torrent, so a stream must not be
/// finalized while another stream of the same torrent (another episode of a season
/// pack) is still playing or preloaded.
library;

/// The torrent part of a stream id (`"3/7"` → `"3"`).
String torrentOfStream(String streamId) {
  final slash = streamId.indexOf('/');
  return slash < 0 ? streamId : streamId.substring(0, slash);
}

/// True when [streamId] belongs to the same torrent as any id in [inUse].
bool sharesTorrentWith(String streamId, Iterable<String?> inUse) {
  final torrent = torrentOfStream(streamId);
  return inUse.any((other) => other != null && torrentOfStream(other) == torrent);
}
