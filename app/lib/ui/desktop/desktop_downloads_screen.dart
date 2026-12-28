import 'dart:async';

import 'package:file_selector/file_selector.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/stray_clicks.dart';
import '../../app/top_route.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/details/presentation/source_picker.dart' show formatBytes;
import '../../features/downloads/application/drop_providers.dart';
import '../../features/player/application/storage_space.dart';
import '../../features/player/presentation/player_screen.dart';
import '../../src/rust/api/app.dart' as rust_app;
import '../../src/rust/api/stream.dart' as stream;
import '../../src/rust/api/types.dart';
import '../theme/phoenix_beside_or_below.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_controls.dart';
import '../theme/phoenix_theme.dart';
import '../mobile/mobile_widgets.dart' show MobileAndroidNavScrim;
import 'window_chrome.dart';
import '../../l10n/l10n.dart';
import '../../features/diagnostics/application/error_report.dart';
import '../../features/diagnostics/presentation/phoenix_error_text.dart';

XTypeGroup get _torrentTypeGroup => XTypeGroup(label: currentL10n.torrentFilesType, extensions: const ['torrent']);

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

typedef _TorrentKey = (int id, String infoHash);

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
  int _mutationSeq = 0;
  final _removingKeys = <_TorrentKey>{};
  final _removedAt = <_TorrentKey, int>{};
  final _pausingKeys = <_TorrentKey>{};
  final _optimisticState = <_TorrentKey, ({int seq, String state})>{};

  static _TorrentKey _keyOf(ManagedTorrentItem t) => (t.torrentId, t.infoHash);

  static ManagedTorrentItem _withState(ManagedTorrentItem t, String state) => ManagedTorrentItem(
    torrentId: t.torrentId,
    infoHash: t.infoHash,
    name: t.name,
    state: state,
    downloadedBytes: t.downloadedBytes,
    totalBytes: t.totalBytes,
    downloadBps: t.downloadBps,
    uploadBps: t.uploadBps,
    peersLive: t.peersLive,
    peersSeen: t.peersSeen,
    error: t.error,
    files: t.files,
  );

  @override
  void initState() {
    super.initState();
    unawaited(_refresh());
    _poll = Timer.periodic(const Duration(milliseconds: 1500), (_) => unawaited(_refresh()));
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
        setState(
          () => _inspectError = reportError('downloads.pick', e, describe: context.l10n.couldNotOpenFileDialog, notify: false),
        );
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
          x.infoHash != y.infoHash ||
          x.name != y.name ||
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

  /// True while a listing is running, so a slow disk check never stacks polls.
  bool _refreshing = false;

  /// A refresh was asked for (e.g. after Pause) while one was running: run once more.
  bool _refreshAgain = false;

  Future<void> _refresh() async {
    if (_refreshing) {
      _refreshAgain = true;
      return;
    }
    _refreshing = true;
    final startedSeq = _mutationSeq;
    try {
      final raw = await stream.listActiveTorrents();
      // Reconcile against mutations that succeeded while this fetch was in flight,
      // so a stale poll never resurrects a deleted row or reverts a pause/resume.
      final list = <ManagedTorrentItem>[];
      for (final t in raw) {
        final key = _keyOf(t);
        final removedSeq = _removedAt[key];
        if (removedSeq != null && removedSeq > startedSeq) continue;
        final opt = _optimisticState[key];
        if (opt != null && opt.seq > startedSeq) {
          list.add(_withState(t, opt.state));
        } else {
          list.add(t);
        }
      }
      // Every mutation committed before this refresh started is reflected by `raw`.
      _removedAt.removeWhere((_, seq) => seq <= startedSeq);
      _optimisticState.removeWhere((_, opt) => opt.seq <= startedSeq);
      final nextCached = {
        for (final t in list)
          if (t.downloadedBytes > 0 && t.infoHash.isNotEmpty) t.infoHash.toLowerCase(),
      };
      final cacheChanged = nextCached.length != _lastCachedHashes.length || !nextCached.containsAll(_lastCachedHashes);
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
    } catch (_) {
    } finally {
      _refreshing = false;
    }
    if (_refreshAgain && mounted) {
      _refreshAgain = false;
      await _refresh();
    }
  }

  /// Counts the torrents looked into: one that answers late must not put its
  /// files under the next one.
  int _inspection = 0;

  Future<void> _inspectFiles() async {
    final raw = _inputCtrl.text.trim();
    if (raw.isEmpty) return;
    final inspection = ++_inspection;
    setState(() {
      _inspecting = true;
      _inspectError = null;
      _listing = null;
      _listedInput = raw;
    });
    try {
      final listed = await stream.listTorrentFiles(magnetOrPath: raw);
      if (mounted && inspection == _inspection) {
        setState(() {
          _listing = listed;
          _inspecting = false;
        });
      }
    } catch (e) {
      if (mounted && inspection == _inspection) {
        setState(() {
          _inspectError = reportError('downloads.inspect', e, notify: false);
          _inspecting = false;
        });
      }
    }
  }

  void _playCustom(String magnetOrPath, {String? title, int? fileIndex}) {
    final raw = magnetOrPath.trim();
    if (raw.isEmpty) return;
    openPlayer(
      GoRouter.of(context),
      PlayRequest(
        title: title?.isNotEmpty == true ? title! : context.l10n.customStream,
        source: SourceItem(magnet: raw, quality: 'Custom', height: 1080, seeds: 0, peers: 0),
        fileIndex: fileIndex,
      ),
    );
  }

  Future<void> _downloadCustomFile(String magnetOrPath, {int? fileIndex}) async {
    final raw = magnetOrPath.trim();
    if (raw.isEmpty) return;
    try {
      final name = await stream.queueDownload(magnet: raw, fileIndex: fileIndex);
      unawaited(_refresh());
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
            backgroundColor: PhoenixColors.glassPopover,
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
        // Not enough space already says what failed; anything else gets "Download failed:".
        final describe = parseNotEnoughSpace(e) == null ? context.l10n.downloadFailed : null;
        setState(() => _inspectError = reportError('downloads.queue', e, describe: describe, notify: false));
      }
    }
  }

  void _openCacheFolder() {
    try {
      rust_app.openCacheDir();
    } catch (e) {
      reportError('downloads.folder', e, describe: context.l10n.couldNotOpenFolder);
    }
  }

  Future<void> _togglePause(ManagedTorrentItem t) async {
    final key = _keyOf(t);
    if (_removingKeys.contains(key) || _removedAt.containsKey(key) || !_pausingKeys.add(key)) return;
    final wasPaused = t.state == 'paused';
    final nextState = wasPaused ? 'live' : 'paused';
    try {
      if (wasPaused) {
        await stream.resumeTorrent(torrentId: t.torrentId);
      } else {
        await stream.pauseTorrent(torrentId: t.torrentId);
      }
      if (_removingKeys.contains(key) || _removedAt.containsKey(key)) return;
      final seq = ++_mutationSeq;
      _optimisticState[key] = (seq: seq, state: nextState);
      if (mounted) {
        setState(() {
          _torrents = [
            for (final x in _torrents)
              _keyOf(x) == key ? _withState(x, nextState) : x,
          ];
        });
      }
      unawaited(_refresh());
    } catch (e) {
      // Suppress a spurious pause/resume error if a removal superseded it in flight.
      if (mounted && !_removingKeys.contains(key) && !_removedAt.containsKey(key)) {
        reportError(wasPaused ? 'downloads.resume' : 'downloads.pause', e);
      }
    } finally {
      _pausingKeys.remove(key);
    }
  }

  Future<void> _remove(ManagedTorrentItem t, {required bool deleteFiles}) async {
    final key = _keyOf(t);
    if (_removedAt.containsKey(key) || !_removingKeys.add(key)) return;
    try {
      await stream.removeTorrent(torrentId: t.torrentId, deleteFiles: deleteFiles);
      final seq = ++_mutationSeq;
      _removedAt[key] = seq;
      _optimisticState.remove(key);
      if (mounted) {
        setState(() => _torrents = [for (final x in _torrents) if (_keyOf(x) != key) x]);
        ref.invalidate(cachedTorrentHashesProvider);
        ref.invalidate(cacheStatsProvider);
      }
      unawaited(_refresh());
    } catch (e) {
      if (mounted) reportError('downloads.remove', e);
    } finally {
      _removingKeys.remove(key);
    }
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

  /// Width from which the page splits into two columns.
  static const _wideAt = 1180.0;

  /// The least width of the magnet field beside its buttons; with less room they go below it.
  static const _fieldRoom = 160.0;

  /// The magnet / .torrent input and its buttons; [stacked] for the narrow
  /// left column of the wide layout.
  Widget _streamCard({required bool stacked}) {
    final field = PhoenixTextField(
      controller: _inputCtrl,
      hintText: context.l10n.magnetInputHint,
      onSubmitted: (_) => _inspectFiles(),
    );
    final browse = OutlinedButton.icon(
      onPressed: _inspecting ? null : _browseTorrentFile,
      icon: const Icon(Icons.file_open_outlined, size: 15),
      label: Text(context.l10n.browseTorrent),
      style: phoenixOutlinedButtonStyle(),
    );
    final inspect = OutlinedButton.icon(
      onPressed: _inspecting ? null : _inspectFiles,
      icon: _inspecting
          ? const SizedBox(
              width: 13,
              height: 13,
              child: CircularProgressIndicator(strokeWidth: 1.8, color: PhoenixColors.accent),
            )
          : const Icon(Icons.list_alt_rounded, size: 15),
      label: Text(_inspecting ? context.l10n.resolving : context.l10n.inspectFiles),
      style: phoenixOutlinedButtonStyle(),
    );
    final stream = PhoenixGoldButton(
      label: context.l10n.streamNow,
      icon: Icons.play_arrow_rounded,
      compact: true,
      onPressed: () => _playCustom(_inputCtrl.text),
    );
    return Container(
      padding: const EdgeInsets.all(18),
      decoration: phoenixPanelDecoration(),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (stacked) ...[
            field,
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(child: browse),
                const SizedBox(width: 8),
                Expanded(child: inspect),
              ],
            ),
            const SizedBox(height: 8),
            PhoenixGoldButton(
              label: context.l10n.streamNow,
              icon: Icons.play_arrow_rounded,
              compact: true,
              expand: true,
              onPressed: () => _playCustom(_inputCtrl.text),
            ),
          ] else ...[
            PhoenixBesideOrBelow(
              name: field,
              nameWidth: _fieldRoom,
              gap: 10,
              gapBelow: 10,
              actions: Wrap(
                spacing: 8,
                runSpacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [browse, inspect, stream],
              ),
            ),
            const SizedBox(height: 10),
            Row(
              children: [
                // A tip, not a handle: the grip icon looked draggable.
                const Icon(Icons.lightbulb_outline_rounded, size: 14, color: PhoenixColors.textDim),
                const SizedBox(width: 6),
                Expanded(
                  child: Text(
                    context.l10n.dropTip,
                    style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                  ),
                ),
              ],
            ),
          ],
          if (_inspectError != null) ...[
            const SizedBox(height: 12),
            PhoenixErrorText(_inspectError!),
          ],
        ],
      ),
    );
  }

  /// Wide layout: a roomy target for dropping a .torrent file on the window.
  Widget _dropZone() {
    return Container(
      constraints: const BoxConstraints(minHeight: 168),
      padding: const EdgeInsets.symmetric(horizontal: 24, vertical: 16),
      decoration: phoenixInsetDecoration(radius: PhoenixRadius.xl),
      child: Column(
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          Container(
            width: 44,
            height: 44,
            decoration: BoxDecoration(
              color: const Color(0x14FFFFFF),
              borderRadius: BorderRadius.circular(PhoenixRadius.md),
            ),
            child: const Icon(Icons.file_download_outlined, size: 22, color: PhoenixColors.textSecondary),
          ),
          const SizedBox(height: 12),
          Text(
            context.l10n.dropTip,
            textAlign: TextAlign.center,
            style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small, height: 1.45),
          ),
        ],
      ),
    );
  }

  /// Files of the inspected torrent, each with Download / Play.
  Widget _listingPanel() {
    return Container(
      padding: const EdgeInsets.all(18),
      decoration: phoenixPanelDecoration(),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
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
                style: const TextStyle(color: PhoenixColors.textDim, fontSize: PhoenixType.small),
              ),
            ],
          ),
          const SizedBox(height: 10),
          ConstrainedBox(
            constraints: const BoxConstraints(maxHeight: 280),
            child: Container(
              decoration: phoenixInsetDecoration(radius: PhoenixRadius.md),
              child: ListView.separated(
                shrinkWrap: true,
                itemCount: _listing!.files.length,
                separatorBuilder: (_, _) => const Divider(height: 1, color: PhoenixColors.borderSubtle),
                itemBuilder: (_, i) {
                  final f = _listing!.files[i];
                  final isVid = _isVideoFile(f.path);
                  return ListTile(
                    dense: true,
                    leading: Icon(
                      isVid ? Icons.movie_outlined : Icons.insert_drive_file_outlined,
                      size: 17,
                      color: isVid ? PhoenixColors.accent : PhoenixColors.textDim,
                    ),
                    title: PhoenixBesideOrBelow(
                      name: Text(
                        f.path,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          color: isVid ? PhoenixColors.textPrimary : PhoenixColors.textMuted,
                          fontSize: PhoenixType.small,
                        ),
                      ),
                      nameWidth: 160,
                      gap: 16,
                      belowAtEnd: true,
                      actions: Wrap(
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: [
                          Padding(
                            padding: const EdgeInsets.only(right: 8),
                            child: Text(
                              formatBytes(f.size.toDouble()),
                              style: const TextStyle(
                                color: PhoenixColors.textDim,
                                fontSize: PhoenixType.caption,
                                fontFeatures: [FontFeature.tabularFigures()],
                              ),
                            ),
                          ),
                          TextButton(
                            style: phoenixTextButtonStyle(height: 30),
                            onPressed: () =>
                                unawaited(_downloadCustomFile(_listedInput ?? _inputCtrl.text, fileIndex: f.index)),
                            child: Text(context.l10n.download),
                          ),
                          TextButton(
                            style: phoenixTextButtonStyle(height: 30, foregroundColor: PhoenixColors.accent),
                            onPressed: () => _playCustom(
                              _listedInput ?? _inputCtrl.text,
                              title: f.path.split('/').last,
                              fileIndex: f.index,
                            ),
                            child: Text(context.l10n.play, style: const TextStyle(fontWeight: FontWeight.w600)),
                          ),
                        ],
                      ),
                    ),
                  );
                },
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _downloadsHeader() {
    return Padding(
      padding: const EdgeInsets.only(bottom: 10),
      child: PhoenixBesideOrBelow(
        name: Padding(
          padding: const EdgeInsets.only(left: 2),
          child: PhoenixEyebrow(context.l10n.activeDownloads(_torrents.length)),
        ),
        actions: OutlinedButton.icon(
          onPressed: _openCacheFolder,
          icon: const Icon(Icons.folder_open_rounded, size: 14),
          label: Text(context.l10n.openCacheFolder),
          style: phoenixOutlinedButtonStyle(
            height: 30,
            foregroundColor: PhoenixColors.textSecondary,
            padding: const EdgeInsets.symmetric(horizontal: 11),
          ),
        ),
      ),
    );
  }

  /// Active downloads: one list on narrow windows, a grid of cards on wide.
  Widget _downloads({required bool grid}) {
    if (_torrents.isEmpty) {
      return Container(
        width: double.infinity,
        padding: const EdgeInsets.symmetric(vertical: 42, horizontal: 24),
        decoration: phoenixPanelDecoration(),
        child: Column(
          children: [
            Icon(Icons.downloading_rounded, size: 32, color: PhoenixColors.textDim),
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
      );
    }
    Widget card(ManagedTorrentItem t) {
      final pct = t.totalBytes > 0 ? (t.downloadedBytes / t.totalBytes).clamp(0.0, 1.0) : 0.0;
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
                ClickTarget(
                  ('download-pause', t.torrentId, t.infoHash, paused),
                  child: IconButton(
                    tooltip: paused ? context.l10n.resume : context.l10n.pause,
                    icon: Icon(
                      paused ? Icons.play_arrow_rounded : Icons.pause_rounded,
                      size: 18,
                      color: PhoenixColors.textPrimary,
                    ),
                    onPressed: () => _togglePause(t),
                  ),
                ),
                IconButton(
                  tooltip: context.l10n.removeKeepFiles,
                  icon: const Icon(Icons.close_rounded, size: 17, color: PhoenixColors.textSecondary),
                  onPressed: () => _remove(t, deleteFiles: false),
                ),
                IconButton(
                  tooltip: context.l10n.deleteTorrentAndFiles,
                  icon: const Icon(Icons.delete_outline_rounded, size: 17, color: Colors.redAccent),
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
    }

    if (!grid) {
      return Container(
        decoration: phoenixPanelDecoration(),
        child: Column(
          children: [
            for (var i = 0; i < _torrents.length; i++) ...[
              if (i > 0) const Divider(height: 1, color: PhoenixColors.borderSubtle),
              ClickTarget((_torrents[i].torrentId, _torrents[i].infoHash), child: card(_torrents[i])),
            ],
          ],
        ),
      );
    }
    return LayoutBuilder(
      builder: (context, c) {
        const gap = 14.0;
        final cols = (c.maxWidth / 440).floor().clamp(1, 3);
        final w = (c.maxWidth - gap * (cols - 1)) / cols;
        return Wrap(
          spacing: gap,
          runSpacing: gap,
          children: [
            for (final t in _torrents)
              SizedBox(
                width: w,
                child: ClickTarget(
                  (t.torrentId, t.infoHash),
                  child: _DownloadCard(item: t, actions: _cardActions(t)),
                ),
              ),
          ],
        );
      },
    );
  }

  /// Pause / resume, remove, delete: the same actions as the list rows.
  List<Widget> _cardActions(ManagedTorrentItem t) {
    final paused = t.state == 'paused';
    return [
      ClickTarget(
        ('download-pause', t.torrentId, t.infoHash, paused),
        child: PhoenixIconButton(
          size: 34,
          icon: paused ? Icons.play_arrow_rounded : Icons.pause_rounded,
          tooltip: paused ? context.l10n.resume : context.l10n.pause,
          onTap: () => _togglePause(t),
        ),
      ),
      PhoenixIconButton(
        size: 34,
        icon: Icons.close_rounded,
        tooltip: context.l10n.removeKeepFiles,
        onTap: () => _remove(t, deleteFiles: false),
      ),
      PhoenixIconButton(
        size: 34,
        icon: Icons.delete_outline_rounded,
        tooltip: context.l10n.deleteTorrentAndFiles,
        onTap: () => _remove(t, deleteFiles: true),
      ),
    ];
  }

  @override
  Widget build(BuildContext context) {
    // Phones: narrow margin, and clear the Android navigation bar.
    final desktop = isDesktopHost;
    final gutter = desktop ? PhoenixMetrics.pageGutter : PhoenixMetrics.phoneGutter;
    return DesktopSubpage(
      title: context.l10n.downloadsTitle,
      onBack: () => context.pop(),
      overlay: desktop ? null : const Positioned(left: 0, right: 0, bottom: 0, child: MobileAndroidNavScrim()),
      // Builder: on phones the page scrolls under the top bar, so it starts
      // below it (DesktopSubpage.topInsetOf).
      child: Builder(
        builder: (context) => SingleChildScrollView(
        padding: EdgeInsets.only(
          top: desktop ? 30 : DesktopSubpage.topInsetOf(context) + 20,
          bottom: 56 + MediaQuery.viewPaddingOf(context).bottom,
        ),
        // Content centred like Settings on large windows.
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: PhoenixMetrics.utilityPageMax),
            child: Padding(
              padding: EdgeInsets.symmetric(horizontal: gutter),
              child: LayoutBuilder(
                builder: (context, c) {
                  if (c.maxWidth < _wideAt) {
                    // One column: input on top, downloads below.
                    return Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        _SectionLabel(title: context.l10n.streamMagnetOrTorrent),
                        _streamCard(stacked: false),
                        if (_listing != null) ...[const SizedBox(height: 14), _listingPanel()],
                        const SizedBox(height: 30),
                        _downloadsHeader(),
                        _downloads(grid: false),
                      ],
                    );
                  }
                  // Wide: a fixed input column on the left (with a drop
                  // target), the downloads as a grid of cards on the right.
                  return Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      SizedBox(
                        width: 440,
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            _SectionLabel(title: context.l10n.streamMagnetOrTorrent),
                            _streamCard(stacked: true),
                            const SizedBox(height: 14),
                            _dropZone(),
                            const SizedBox(height: 14),
                            OutlinedButton.icon(
                              onPressed: _openCacheFolder,
                              icon: const Icon(Icons.folder_open_rounded, size: 15),
                              label: Text(context.l10n.openCacheFolder),
                              style: phoenixOutlinedButtonStyle(foregroundColor: PhoenixColors.textSecondary),
                            ),
                          ],
                        ),
                      ),
                      const SizedBox(width: 32),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            if (_listing != null) ...[
                              _SectionLabel(title: context.l10n.filesInTorrent),
                              _listingPanel(),
                              const SizedBox(height: 30),
                            ],
                            _SectionLabel(title: context.l10n.activeDownloads(_torrents.length)),
                            _downloads(grid: true),
                          ],
                        ),
                      ),
                    ],
                  );
                },
              ),
            ),
          ),
        ),
        ),
      ),
    );
  }
}

/// A download as a card (wide layout): name, a solid progress line and its
/// numbers as icon-led stats.
class _DownloadCard extends StatelessWidget {
  const _DownloadCard({required this.item, required this.actions});

  final ManagedTorrentItem item;
  final List<Widget> actions;

  @override
  Widget build(BuildContext context) {
    final t = item;
    final pct = t.totalBytes > 0 ? (t.downloadedBytes / t.totalBytes).clamp(0.0, 1.0) : 0.0;
    final paused = t.state == 'paused';
    Widget stat(IconData icon, String value) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(icon, size: 14, color: PhoenixColors.textMuted),
        const SizedBox(width: 6),
        Text(
          value,
          style: const TextStyle(
            color: PhoenixColors.textSecondary,
            fontSize: PhoenixType.small,
            fontWeight: FontWeight.w600,
            fontFeatures: [FontFeature.tabularFigures()],
          ),
        ),
      ],
    );
    return Container(
      padding: const EdgeInsets.fromLTRB(18, 14, 10, 18),
      decoration: phoenixPanelDecoration(),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              _StatePill(state: t.state),
              const Spacer(),
              ...actions,
            ],
          ),
          const SizedBox(height: 8),
          Padding(
            padding: const EdgeInsets.only(right: 8),
            child: Text(
              t.name,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.bodyLarge,
                fontWeight: FontWeight.w700,
                height: 1.3,
              ),
            ),
          ),
          const SizedBox(height: 16),
          Padding(
            padding: const EdgeInsets.only(right: 8),
            child: ClipRRect(
              borderRadius: BorderRadius.circular(PhoenixRadius.pill),
              child: SizedBox(
                height: 6,
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    const ColoredBox(color: Color(0x1FFFFFFF)),
                    FractionallySizedBox(
                      alignment: Alignment.centerLeft,
                      widthFactor: pct,
                      child: ColoredBox(color: paused ? PhoenixColors.textMuted : PhoenixColors.accent),
                    ),
                  ],
                ),
              ),
            ),
          ),
          const SizedBox(height: 14),
          Wrap(
            spacing: 18,
            runSpacing: 8,
            children: [
              stat(Icons.donut_large_rounded, '${(pct * 100).toStringAsFixed(1)}%'),
              stat(
                Icons.save_outlined,
                '${formatBytes(t.downloadedBytes.toDouble())} / ${formatBytes(t.totalBytes.toDouble())}',
              ),
              stat(Icons.south_rounded, '${formatBytes(t.downloadBps)}/s'),
              stat(Icons.north_rounded, '${formatBytes(t.uploadBps)}/s'),
              stat(Icons.people_outline_rounded, context.l10n.peersLiveSeen(t.peersLive, t.peersSeen)),
            ],
          ),
        ],
      ),
    );
  }
}

class _SectionLabel extends StatelessWidget {
  const _SectionLabel({required this.title});

  final String title;

  @override
  Widget build(BuildContext context) {
    return Padding(padding: const EdgeInsets.only(left: 2, bottom: 12), child: PhoenixEyebrow(title));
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
        style: TextStyle(color: color, fontSize: PhoenixType.micro, fontWeight: FontWeight.w700, letterSpacing: 0.8),
      ),
    );
  }
}
