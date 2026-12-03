import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../src/rust/api/stream.dart' as stream_api;
import '../../../src/rust/api/types.dart';
import '../../browse/application/library_providers.dart';

/// Room on the drive that holds the torrent cache.
class StorageRoom {
  const StorageRoom({required this.freeBytes, required this.reclaimableBytes, required this.reserveBytes});

  /// Free bytes on the drive.
  final int freeBytes;

  /// Bytes of earlier streams of this session a new stream may delete to make
  /// room (only when downloaded files aren't kept).
  final int reclaimableBytes;

  /// Bytes always kept free (the engine refuses to go below).
  final int reserveBytes;
}

/// What the engine said when a stream doesn't fit on the drive.
typedef SpaceShortfall = ({int needed, int available});

final _notEnoughSpace = RegExp(r'not enough space: needed (\d+) bytes, available (\d+) bytes');

/// The engine's "not enough space" refusal in [error], or `null` for any other
/// error. The text comes from `TorrentError::NotEnoughSpace` (Rust).
SpaceShortfall? parseNotEnoughSpace(Object error) {
  final m = _notEnoughSpace.firstMatch('$error');
  if (m == null) return null;
  final needed = int.tryParse(m.group(1)!);
  final available = int.tryParse(m.group(2)!);
  if (needed == null || available == null) return null;
  return (needed: needed, available: available);
}

/// Whether [source] fits on the drive: its size (when the addon told it) plus
/// the reserve within the free space, counting what earlier streams of this
/// session hold when [canReclaim] (they are deleted to make room). A torrent
/// already in the cache ([cached]) and a source of unknown size always fit:
/// the engine checks again when it starts.
bool sourceFitsStorage(SourceItem source, StorageRoom? room, {required bool canReclaim, bool cached = false}) {
  final size = source.sizeBytes;
  if (room == null || cached || size == null || size <= 0) return true;
  final usable = room.freeBytes + (canReclaim ? room.reclaimableBytes : 0) - room.reserveBytes;
  return size <= usable;
}

/// Free room on the drive, read again whenever the cache changes (a stream
/// ended, the cache was cleared) and each time a page starts watching it.
/// `null` off a real engine (tests) or when the system can't tell.
final storageRoomProvider = Provider.autoDispose<StorageRoom?>((ref) {
  ref.watch(cacheStatsProvider);
  try {
    final s = stream_api.storageSpace();
    if (s.freeBytes < 0) return null;
    return StorageRoom(freeBytes: s.freeBytes, reclaimableBytes: s.reclaimableBytes, reserveBytes: s.reserveBytes);
  } catch (_) {
    return null;
  }
});

/// Whether a source fits on the drive (see [sourceFitsStorage]), for greying
/// out the source lists and for the automatic pick.
final sourceFitsProvider = Provider.autoDispose<bool Function(SourceItem)>((ref) {
  final room = ref.watch(storageRoomProvider);
  if (room == null) return (_) => true;
  final keep = ref.watch(settingsProvider.select((s) => s.keepCacheAfterPlayback));
  final cached = ref.watch(cachedTorrentHashesProvider).value ?? const <String>{};
  return (s) {
    final hash = extractInfoHash(s.magnet);
    return sourceFitsStorage(s, room, canReclaim: !keep, cached: hash != null && cached.contains(hash));
  };
});
