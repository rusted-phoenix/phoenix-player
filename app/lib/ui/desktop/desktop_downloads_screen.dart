import 'dart:async';

import 'package:file_selector/file_selector.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/library_providers.dart';
import '../../features/details/presentation/source_picker.dart' show formatBytes;
import '../../features/downloads/application/drop_providers.dart';
import '../../features/player/presentation/player_screen.dart';
import '../../src/rust/api/app.dart' as rust_app;
import '../../src/rust/api/stream.dart' as stream;
import '../../src/rust/api/types.dart';
import '../theme/phoenix_theme.dart';
import 'window_chrome.dart';
import '../../l10n/l10n.dart';

XTypeGroup get _torrentTypeGroup =>
    XTypeGroup(label: currentL10n.torrentFilesType, extensions: const ['torrent']);

Future<String?> _openNativeTorrentDialog() async {
  final file = await openFile(acceptedTypeGroups: [_torrentTypeGroup]);
  return file?.path;
}

/// Cinema Noir Downloads list, custom Magnet / `.torrent` opener, and multi-file picker.
class DesktopDownloadsScreen extends ConsumerStatefulWidget {
  const DesktopDownloadsScreen({super.key, this.pickTorrentFile});

  /// Optional override for the native OS `.torrent` file picker (for tests).
  final Future<String?> Function()? pickTorrentFile;

  @override
  ConsumerState<DesktopDownloadsScreen> createState() => _DesktopDownloadsScreenState();
}

class _DesktopDownloadsScreenState extends ConsumerState<DesktopDownloadsScreen> {
  final _inputCtrl = TextEditingController();
  Timer? _poll;
  List<ManagedTorrentItem> _torrents = const [];
  Set<String> _lastCachedHashes = const {};
  ProviderSubscription<DroppedTorrentRequest?>? _dropSub;
  int _lastHandledDropSeq = 0;

  bool _inspecting = false;
  String? _inspectError;
  TorrentListingItem? _listing;
  String? _listedInput;

  @override
  void initState() {
    super.initState();
    _refresh();
    _poll = Timer.periodic(const Duration(milliseconds: 1500), (_) => _refresh());
    _dropSub = ref.listenManual<DroppedTorrentRequest?>(
      droppedTorrentProvider,
      (_, next) => _consumeDrop(next),
      fireImmediately: true,
    );
  }

  @override
  void dispose() {
    _dropSub?.close();
    _poll?.cancel();
    _inputCtrl.dispose();
    super.dispose();
  }

  void _consumeDrop(DroppedTorrentRequest? req) {
    if (req == null || req.seq == _lastHandledDropSeq) return;
    _lastHandledDropSeq = req.seq;
    _inputCtrl.text = req.path;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) unawaited(_inspectFiles());
    });
  }

  Future<void> _browseTorrentFile() async {
    try {
      final path = await (widget.pickTorrentFile ?? _openNativeTorrentDialog)();
      if (path == null || path.trim().isEmpty || !mounted) return;
      _inputCtrl.text = path.trim();
      setState(() {});
      await _inspectFiles();
    } catch (e) {
      if (mounted) {
        setState(() => _inspectError = context.l10n.couldNotOpenFileDialog('$e'));
      }
    }
  }

  static bool _sameTorrentSnapshot(List<ManagedTorrentItem> a, List<ManagedTorrentItem> b) {
    if (identical(a, b)) return true;
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      final x = a[i];
      final y = b[i];
      if (x.torrentId != y.torrentId ||
          x.state != y.state ||
          x.downloadedBytes != y.downloadedBytes ||
          x.totalBytes != y.totalBytes ||
          x.downloadBps != y.downloadBps ||
          x.uploadBps != y.uploadBps ||
          x.peersLive != y.peersLive ||
          x.peersSeen != y.peersSeen ||
          x.error != y.error) {
        return false;
      }
    }
    return true;
  }

  void _refresh() {
    try {
      final list = stream.listActiveTorrents();
      final nextCached = {
        for (final t in list)
          if (t.downloadedBytes > 0 && t.infoHash.isNotEmpty) t.infoHash.toLowerCase(),
      };
      final cacheChanged = nextCached.length != _lastCachedHashes.length ||
          !nextCached.containsAll(_lastCachedHashes);
      _lastCachedHashes = nextCached;
      if (mounted) {
        if (!_sameTorrentSnapshot(_torrents, list)) {
          setState(() => _torrents = list);
        }
        if (cacheChanged) {
          ref.invalidate(cachedTorrentHashesProvider);
          ref.invalidate(cacheStatsProvider);
        }
      }
    } catch (_) {}
  }

  Future<void> _pasteClipboard() async {
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    final text = data?.text?.trim();
    if (text != null && text.isNotEmpty) {
      _inputCtrl.text = text;
      setState(() {});
    }
  }

  Future<void> _inspectFiles() async {
    final raw = _inputCtrl.text.trim();
    if (raw.isEmpty) return;
    setState(() {
      _inspecting = true;
      _inspectError = null;
      _listing = null;
      _listedInput = raw;
    });
    try {
      final listed = await stream.listTorrentFiles(magnetOrPath: raw);
      if (mounted) {
        setState(() {
          _listing = listed;
          _inspecting = false;
        });
      }
    } catch (e) {
      if (mounted) {
        setState(() {
          _inspectError = '$e';
          _inspecting = false;
        });
      }
    }
  }

  void _playCustom(String magnetOrPath, {String? title, int? fileIndex}) {
    final raw = magnetOrPath.trim();
    if (raw.isEmpty) return;
    context.push(
      '/player',
      extra: PlayRequest(
        title: title?.isNotEmpty == true ? title! : context.l10n.customStream,
        source: SourceItem(
          magnet: raw,
          quality: 'Custom',
          height: 1080,
          seeds: 0,
          peers: 0,
        ),
        fileIndex: fileIndex,
      ),
    );
  }

  Future<void> _downloadCustomFile(String magnetOrPath, {int? fileIndex}) async {
    final raw = magnetOrPath.trim();
    if (raw.isEmpty) return;
    try {
      final name = await stream.queueDownload(magnet: raw, fileIndex: fileIndex);
      _refresh();
      if (mounted) {
        ref.invalidate(cachedTorrentHashesProvider);
        ref.invalidate(cacheStatsProvider);
      }
      if (!mounted) return;
      ScaffoldMessenger.maybeOf(context)
        ?..hideCurrentSnackBar()
        ..showSnackBar(
          SnackBar(
            duration: const Duration(seconds: 3),
            backgroundColor: PhoenixColors.bgSurface,
            behavior: SnackBarBehavior.floating,
            content: Text(
              context.l10n.queuedForDownload(name),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
            ),
          ),
        );
    } catch (e) {
      if (mounted) {
        setState(() => _inspectError = context.l10n.downloadFailed('$e'));
      }
    }
  }

  void _openCacheFolder() {
    try {
      rust_app.openCacheDir();
    } catch (_) {}
  }

  Future<void> _togglePause(ManagedTorrentItem t) async {
    try {
      if (t.state == 'paused') {
        await stream.resumeTorrent(torrentId: t.torrentId);
      } else {
        await stream.pauseTorrent(torrentId: t.torrentId);
      }
      _refresh();
    } catch (_) {}
  }

  Future<void> _remove(ManagedTorrentItem t, {required bool deleteFiles}) async {
    try {
      await stream.removeTorrent(torrentId: t.torrentId, deleteFiles: deleteFiles);
      _refresh();
      if (mounted) {
        ref.invalidate(cachedTorrentHashesProvider);
        ref.invalidate(cacheStatsProvider);
      }
    } catch (_) {}
  }

  bool _isVideoFile(String path) {
    final lower = path.toLowerCase();
    return lower.endsWith('.mkv') ||
        lower.endsWith('.mp4') ||
        lower.endsWith('.m4v') ||
        lower.endsWith('.avi') ||
        lower.endsWith('.mov') ||
        lower.endsWith('.webm') ||
        lower.endsWith('.ts');
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      body: PhoenixBackdropCanvas(
        child: Column(
          children: [
            DesktopDetailTopBar(
              title: context.l10n.downloadsTitle,
              onBack: () => context.pop(),
            ),
            const Divider(height: 1, color: PhoenixColors.borderSubtle),
            Expanded(
              child: SingleChildScrollView(
                padding: const EdgeInsets.fromLTRB(36, 28, 36, 56),
                child: Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 960),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        _SectionLabel(title: context.l10n.streamMagnetOrTorrent.toUpperCase()),
                        Container(
                          padding: const EdgeInsets.all(18),
                          decoration: BoxDecoration(
                            color: PhoenixColors.bgElevated,
                            borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                            border: Border.all(color: PhoenixColors.borderSubtle),
                          ),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              Row(
                                crossAxisAlignment: CrossAxisAlignment.center,
                                children: [
                                  Expanded(
                                    child: PhoenixTextField(
                                      controller: _inputCtrl,
                                      hintText:
                                          context.l10n.magnetInputHint,
                                      fillColor: const Color(0x88070709),
                                      borderColor: PhoenixColors.borderSubtle,
                                      focusedBorderColor: PhoenixColors.borderStrong,
                                      onSubmitted: (_) => _inspectFiles(),
                                    ),
                                  ),
                                  const SizedBox(width: 10),
                                  OutlinedButton.icon(
                                    onPressed: _inspecting ? null : _browseTorrentFile,
                                    icon: const Icon(Icons.file_open_outlined, size: 15),
                                    label: Text(context.l10n.browseTorrent),
                                    style: phoenixOutlinedButtonStyle(),
                                  ),
                                  const SizedBox(width: 8),
                                  OutlinedButton.icon(
                                    onPressed: _pasteClipboard,
                                    icon: const Icon(Icons.content_paste_rounded, size: 15),
                                    label: Text(context.l10n.paste),
                                    style: phoenixOutlinedButtonStyle(),
                                  ),
                                  const SizedBox(width: 8),
                                  OutlinedButton.icon(
                                    onPressed: _inspecting ? null : _inspectFiles,
                                    icon: _inspecting
                                        ? const SizedBox(
                                            width: 13,
                                            height: 13,
                                            child: CircularProgressIndicator(
                                              strokeWidth: 1.8,
                                              color: PhoenixColors.accent,
                                            ),
                                          )
                                        : const Icon(Icons.list_alt_rounded, size: 15),
                                    label: Text(_inspecting ? context.l10n.resolving : context.l10n.inspectFiles),
                                    style: phoenixOutlinedButtonStyle(),
                                  ),
                                  const SizedBox(width: 8),
                                  PhoenixGoldButton(
                                    label: context.l10n.streamNow,
                                    icon: Icons.play_arrow_rounded,
                                    compact: true,
                                    onPressed: () => _playCustom(_inputCtrl.text),
                                  ),
                                ],
                              ),
                              const SizedBox(height: 10),
                              Row(
                                children: [
                                  Icon(
                                    Icons.drag_indicator_rounded,
                                    size: 14,
                                    color: PhoenixColors.textDim,
                                  ),
                                  SizedBox(width: 6),
                                  Expanded(
                                    child: Text(
                                      context.l10n.dropTip,
                                      style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                                    ),
                                  ),
                                ],
                              ),
                              if (_inspectError != null) ...[
                                const SizedBox(height: 12),
                                Text(
                                  _inspectError!,
                                  style: const TextStyle(color: Colors.redAccent, fontSize: PhoenixType.small),
                                ),
                              ],
                              if (_listing != null) ...[
                                const SizedBox(height: 16),
                                const Divider(height: 1, color: PhoenixColors.borderSubtle),
                                const SizedBox(height: 12),
                                Row(
                                  children: [
                                    Expanded(
                                      child: Text(
                                        _listing!.name ?? context.l10n.filesInTorrent,
                                        style: const TextStyle(
                                          color: Colors.white,
                                          fontSize: PhoenixType.bodyLarge,
                                          fontWeight: FontWeight.w600,
                                        ),
                                      ),
                                    ),
                                    Text(
                                      context.l10n.fileCount(_listing!.files.length),
                                      style: const TextStyle(
                                        color: PhoenixColors.textDim,
                                        fontSize: PhoenixType.small,
                                      ),
                                    ),
                                  ],
                                ),
                                const SizedBox(height: 10),
                                ConstrainedBox(
                                  constraints: const BoxConstraints(maxHeight: 280),
                                  child: Container(
                                    decoration: BoxDecoration(
                                      color: const Color(0x88070709),
                                      borderRadius: BorderRadius.circular(PhoenixRadius.md),
                                      border: Border.all(color: PhoenixColors.borderSubtle),
                                    ),
                                    child: ListView.separated(
                                      shrinkWrap: true,
                                      itemCount: _listing!.files.length,
                                      separatorBuilder: (_, _) => const Divider(
                                        height: 1,
                                        color: PhoenixColors.borderSubtle,
                                      ),
                                      itemBuilder: (_, i) {
                                        final f = _listing!.files[i];
                                        final isVid = _isVideoFile(f.path);
                                        return ListTile(
                                          dense: true,
                                          leading: Icon(
                                            isVid
                                                ? Icons.movie_outlined
                                                : Icons.insert_drive_file_outlined,
                                            size: 17,
                                            color: isVid
                                                ? PhoenixColors.accent
                                                : PhoenixColors.textDim,
                                          ),
                                          title: Text(
                                            f.path,
                                            maxLines: 1,
                                            overflow: TextOverflow.ellipsis,
                                            style: TextStyle(
                                              color: isVid
                                                  ? PhoenixColors.textPrimary
                                                  : PhoenixColors.textMuted,
                                              fontSize: PhoenixType.small,
                                            ),
                                          ),
                                          trailing: Row(
                                            mainAxisSize: MainAxisSize.min,
                                            children: [
                                              Text(
                                                formatBytes(f.size.toDouble()),
                                                style: const TextStyle(
                                                  color: PhoenixColors.textDim,
                                                  fontSize: PhoenixType.caption,
                                                  fontFeatures: [FontFeature.tabularFigures()],
                                                ),
                                              ),
                                              const SizedBox(width: 8),
                                              TextButton(
                                                style: phoenixTextButtonStyle(
                                                  height: 30,
                                                  foregroundColor: PhoenixColors.textSecondary,
                                                ),
                                                onPressed: () => unawaited(
                                                  _downloadCustomFile(
                                                    _listedInput ?? _inputCtrl.text,
                                                    fileIndex: f.index,
                                                  ),
                                                ),
                                                child: Text(context.l10n.download),
                                              ),
                                              TextButton(
                                                style: phoenixTextButtonStyle(
                                                  height: 30,
                                                  foregroundColor: PhoenixColors.accent,
                                                ),
                                                onPressed: () => _playCustom(
                                                  _listedInput ?? _inputCtrl.text,
                                                  title: f.path.split('/').last,
                                                  fileIndex: f.index,
                                                ),
                                                child: Text(
                                                  context.l10n.play,
                                                  style: const TextStyle(fontWeight: FontWeight.w600),
                                                ),
                                              ),
                                            ],
                                          ),
                                        );
                                      },
                                    ),
                                  ),
                                ),
                              ],
                            ],
                          ),
                        ),
                        const SizedBox(height: 30),
                        Padding(
                          padding: const EdgeInsets.only(bottom: 10),
                          child: Row(
                            crossAxisAlignment: CrossAxisAlignment.center,
                            children: [
                              Padding(
                                padding: const EdgeInsets.only(left: 2),
                                child: Text(
                                  context.l10n.activeDownloads(_torrents.length).toUpperCase(),
                                  style: const TextStyle(
                                    color: PhoenixColors.textMuted,
                                    fontSize: PhoenixType.caption,
                                    fontWeight: FontWeight.w600,
                                    letterSpacing: 1.2,
                                  ),
                                ),
                              ),
                              const Spacer(),
                              OutlinedButton.icon(
                                onPressed: _openCacheFolder,
                                icon: const Icon(Icons.folder_open_rounded, size: 14),
                                label: Text(context.l10n.openCacheFolder),
                                style: phoenixOutlinedButtonStyle(
                                  height: 30,
                                  foregroundColor: PhoenixColors.textSecondary,
                                  padding: const EdgeInsets.symmetric(horizontal: 11),
                                ),
                              ),
                            ],
                          ),
                        ),
                        if (_torrents.isEmpty)
                          Container(
                            width: double.infinity,
                            padding: const EdgeInsets.symmetric(vertical: 42, horizontal: 24),
                            decoration: BoxDecoration(
                              color: PhoenixColors.bgElevated,
                              borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                              border: Border.all(color: PhoenixColors.borderSubtle),
                            ),
                            child: Column(
                              children: [
                                Icon(
                                  Icons.downloading_rounded,
                                  size: 32,
                                  color: PhoenixColors.textDim,
                                ),
                                SizedBox(height: 10),
                                Text(
                                  context.l10n.noActiveTorrents,
                                  style: TextStyle(
                                    color: PhoenixColors.textSecondary,
                                    fontSize: PhoenixType.bodyLarge,
                                    fontWeight: FontWeight.w500,
                                  ),
                                ),
                                SizedBox(height: 4),
                                Text(
                                  context.l10n.noActiveTorrentsHint,
                                  style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                                ),
                              ],
                            ),
                          )
                        else
                          Container(
                            decoration: BoxDecoration(
                              color: PhoenixColors.bgElevated,
                              borderRadius: BorderRadius.circular(PhoenixRadius.lg),
                              border: Border.all(color: PhoenixColors.borderSubtle),
                            ),
                            child: ListView.separated(
                              shrinkWrap: true,
                              physics: const NeverScrollableScrollPhysics(),
                              itemCount: _torrents.length,
                              separatorBuilder: (_, _) =>
                                  const Divider(height: 1, color: PhoenixColors.borderSubtle),
                              itemBuilder: (_, i) {
                                final t = _torrents[i];
                                final pct = t.totalBytes > 0
                                    ? (t.downloadedBytes / t.totalBytes).clamp(0.0, 1.0)
                                    : 0.0;
                                final paused = t.state == 'paused';
                                return Padding(
                                  padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
                                  child: Column(
                                    crossAxisAlignment: CrossAxisAlignment.start,
                                    children: [
                                      Row(
                                        children: [
                                          _StatePill(state: t.state),
                                          const SizedBox(width: 10),
                                          Expanded(
                                            child: Text(
                                              t.name,
                                              maxLines: 1,
                                              overflow: TextOverflow.ellipsis,
                                              style: const TextStyle(
                                                color: Colors.white,
                                                fontSize: PhoenixType.body,
                                                fontWeight: FontWeight.w600,
                                              ),
                                            ),
                                          ),
                                          IconButton(
                                            tooltip: paused ? context.l10n.resume : context.l10n.pause,
                                            icon: Icon(
                                              paused
                                                  ? Icons.play_arrow_rounded
                                                  : Icons.pause_rounded,
                                              size: 18,
                                              color: PhoenixColors.textPrimary,
                                            ),
                                            onPressed: () => _togglePause(t),
                                          ),
                                          IconButton(
                                            tooltip: context.l10n.removeKeepFiles,
                                            icon: const Icon(
                                              Icons.close_rounded,
                                              size: 17,
                                              color: PhoenixColors.textSecondary,
                                            ),
                                            onPressed: () => _remove(t, deleteFiles: false),
                                          ),
                                          IconButton(
                                            tooltip: context.l10n.deleteTorrentAndFiles,
                                            icon: const Icon(
                                              Icons.delete_outline_rounded,
                                              size: 17,
                                              color: Colors.redAccent,
                                            ),
                                            onPressed: () => _remove(t, deleteFiles: true),
                                          ),
                                        ],
                                      ),
                                      const SizedBox(height: 8),
                                      ClipRRect(
                                        borderRadius: BorderRadius.circular(PhoenixRadius.xs),
                                        child: LinearProgressIndicator(
                                          value: pct,
                                          minHeight: 3.5,
                                          backgroundColor: const Color(0x1EFFFFFF),
                                          color: paused ? PhoenixColors.textMuted : PhoenixColors.accent,
                                        ),
                                      ),
                                      const SizedBox(height: 7),
                                      Text(
                                        '${(pct * 100).toStringAsFixed(1)}%  ·  '
                                        '${formatBytes(t.downloadedBytes.toDouble())} / '
                                        '${formatBytes(t.totalBytes.toDouble())}  ·  '
                                        '↓ ${formatBytes(t.downloadBps)}/s  ·  '
                                        '↑ ${formatBytes(t.uploadBps)}/s  ·  '
                                        '${context.l10n.peersLiveSeen(t.peersLive, t.peersSeen)}',
                                        style: const TextStyle(
                                          color: PhoenixColors.textMuted,
                                          fontSize: PhoenixType.small,
                                          fontFeatures: [FontFeature.tabularFigures()],
                                        ),
                                      ),
                                    ],
                                  ),
                                );
                              },
                            ),
                          ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _SectionLabel extends StatelessWidget {
  const _SectionLabel({required this.title});

  final String title;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(left: 2, bottom: 10),
      child: Text(
        title,
        style: const TextStyle(
          color: PhoenixColors.textMuted,
          fontSize: PhoenixType.caption,
          fontWeight: FontWeight.w600,
          letterSpacing: 1.2,
        ),
      ),
    );
  }
}

class _StatePill extends StatelessWidget {
  const _StatePill({required this.state});

  final String state;

  @override
  Widget build(BuildContext context) {
    final (label, color) = switch (state) {
      'live' => (context.l10n.torrentStateLive, PhoenixColors.accent),
      'paused' => (context.l10n.torrentStatePaused, PhoenixColors.textMuted),
      'error' => (context.l10n.torrentStateError, Colors.redAccent),
      _ => (context.l10n.torrentStateInit, PhoenixColors.textSecondary),
    };
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.14),
        borderRadius: BorderRadius.circular(PhoenixRadius.sm),
        border: Border.all(color: color.withValues(alpha: 0.4)),
      ),
      child: Text(
        label,
        style: TextStyle(
          color: color,
          fontSize: PhoenixType.micro,
          fontWeight: FontWeight.w700,
          letterSpacing: 0.8,
        ),
      ),
    );
  }
}
