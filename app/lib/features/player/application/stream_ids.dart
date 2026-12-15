/// Helpers for `phoenix-torrent` stream ids (`"<torrentId>/<fileIndex>"`).
///
/// Every successful start owns a reference, even for files in the same
/// torrent. Only the final stop can pause or delete that torrent.
library;

/// Transfer an existing preload or acquire one reference for the successor.
/// Keep a shared pack alive until the new file is open. A failed open still
/// relinquishes the outgoing reference.
Future<T?> acquireStream<T extends Object>({
  required Future<T> Function() open,
  required bool Function() current,
  required Future<void> Function(T) release,
  T? preload,
  T? previous,
  bool sharedPack = false,
}) async {
  if (previous != null && !sharedPack) await release(previous);
  T? acquired = preload;
  try {
    if (current()) acquired ??= await open();
  } finally {
    if (previous != null && sharedPack) await release(previous);
  }
  if (acquired != null && !current()) {
    await release(acquired);
    return null;
  }
  return acquired;
}

/// Same playable extensions as the native episode picker.
bool isEpisodeVideo(String path) => const {
  'mkv', 'mp4', 'm4v', 'avi', 'mov', 'wmv', 'webm', 'ts', 'm2ts', 'mpg', 'mpeg', 'flv', 'ogv',
}.contains(path.split('.').last.toLowerCase());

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
