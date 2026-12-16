import 'package:flutter_riverpod/flutter_riverpod.dart';

/// What kind of file the user dropped onto the app window.
enum DroppedFileKind { torrent, subtitle, unsupported }

const _subtitleExtensions = {'.srt', '.vtt', '.ass', '.ssa', '.sub'};

/// Classifies a dropped file path by its extension.
DroppedFileKind classifyDroppedPath(String path) {
  final trimmed = path.trim();
  final dot = trimmed.lastIndexOf('.');
  if (dot < 0) return DroppedFileKind.unsupported;
  final ext = trimmed.substring(dot).toLowerCase();
  if (ext == '.torrent') return DroppedFileKind.torrent;
  if (_subtitleExtensions.contains(ext)) return DroppedFileKind.subtitle;
  return DroppedFileKind.unsupported;
}

/// Picks the most relevant dropped file (preferring `.torrent`, then subtitles).
({String path, DroppedFileKind kind})? pickDroppedFile(Iterable<String> paths) {
  String? firstSubtitle;
  String? firstOther;
  for (final raw in paths) {
    final p = raw.trim();
    if (p.isEmpty) continue;
    final kind = classifyDroppedPath(p);
    if (kind == DroppedFileKind.torrent) {
      return (path: p, kind: DroppedFileKind.torrent);
    }
    if (kind == DroppedFileKind.subtitle) {
      firstSubtitle ??= p;
    } else {
      firstOther ??= p;
    }
  }
  if (firstSubtitle != null) return (path: firstSubtitle, kind: DroppedFileKind.subtitle);
  if (firstOther != null) return (path: firstOther, kind: DroppedFileKind.unsupported);
  return null;
}

/// Parses a `.torrent` file path passed on the command line (either `--open-torrent <path>`
/// or a standalone positional `.torrent` argument from Windows "Open with").
String? parseLaunchTorrentPath(List<String> args) {
  final flagIdx = args.indexOf('--open-torrent');
  if (flagIdx >= 0 && flagIdx + 1 < args.length) {
    final v = args[flagIdx + 1].trim();
    return v.isEmpty ? null : v;
  }
  const flagsWithValues = {'--play', '--title', '--imdb', '--season', '--episode', '--open-movie', '--open-show'};
  for (var i = 0; i < args.length; i++) {
    final arg = args[i].trim();
    if (flagsWithValues.contains(arg)) {
      i++; // skip flag's value
      continue;
    }
    if (arg.startsWith('--')) continue;
    if (classifyDroppedPath(arg) == DroppedFileKind.torrent) {
      return arg;
    }
  }
  return null;
}

/// A `.torrent` path dropped onto the window (or launched via OS "Open with").
class DroppedTorrentRequest {
  const DroppedTorrentRequest({required this.path, required this.seq});

  final String path;
  final int seq;
}

class DroppedTorrentNotifier extends Notifier<DroppedTorrentRequest?> {
  int _seq = 0;

  @override
  DroppedTorrentRequest? build() => null;

  /// Submits a `.torrent` path for [DesktopDownloadsScreen] to load & inspect.
  void submit(String path) {
    final trimmed = path.trim();
    if (trimmed.isEmpty) return;
    state = DroppedTorrentRequest(path: trimmed, seq: ++_seq);
  }
}

/// Latest `.torrent` dropped onto the desktop window.
final droppedTorrentProvider =
    NotifierProvider<DroppedTorrentNotifier, DroppedTorrentRequest?>(DroppedTorrentNotifier.new);

/// Active player's local subtitle drop handler (plain callback so `PlayerScreen.dispose`
/// never touches Riverpod `ref`).
Future<void> Function(String path)? activePlayerSubtitleDropHandler;

/// `.torrent` file path passed via CLI / Windows "Open with", consumed once on startup.
String? launchTorrentPath;
