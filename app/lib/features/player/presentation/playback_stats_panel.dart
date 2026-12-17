import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../details/presentation/source_picker.dart' show formatBytes;
import '../application/playback_stats.dart';

/// The desktop player's stats panel (key I). [stats] is `null` until the first reading.
class PlaybackStatsPanel extends StatelessWidget {
  /// Creates the panel.
  const PlaybackStatsPanel({super.key, required this.stats});

  /// Latest reading.
  final PlaybackStats? stats;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final rows = playbackStatsRows(l, stats ?? const PlaybackStats());
    const labelStyle = TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small);
    const valueStyle = TextStyle(
      color: PhoenixColors.textPrimary,
      fontSize: PhoenixType.small,
      fontFeatures: [FontFeature.tabularFigures()],
    );
    return PhoenixFrost(
      radius: PhoenixRadius.lg,
      sigma: 24,
      dark: true,
      shadow: false,
      backdropDim: 0.35,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(14, 10, 14, 12),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              l.playbackStatsTitle,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.small,
                fontWeight: FontWeight.w600,
              ),
            ),
            const SizedBox(height: 6),
            Table(
              defaultColumnWidth: const IntrinsicColumnWidth(),
              children: [
                for (final (label, value) in rows)
                  TableRow(children: [
                    Padding(
                      padding: const EdgeInsets.only(right: 16, top: 2),
                      child: Text(label, style: labelStyle),
                    ),
                    Padding(
                      padding: const EdgeInsets.only(top: 2),
                      child: Text(value, style: valueStyle),
                    ),
                  ]),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

/// The panel's rows as (label, value), in display order; `—` where a value is unknown.
List<(String, String)> playbackStatsRows(AppLocalizations l, PlaybackStats s) {
  const unknown = '—';
  String or(Object? v, String Function() text) => v == null ? unknown : text();
  final w = s.width, h = s.height;
  final codec = [?s.codec, ?s.pixelFormat].join(' · ');
  final cache = s.cacheAheadSecs;
  final buffered = cache == null ? unknown : l.playbackStatsSeconds(cache);
  return [
    (l.playbackStatsResolution, w != null && h != null ? '$w × $h' : unknown),
    (l.playbackStatsFrameRate, or(s.fps, () => l.playbackStatsFps(s.fps!))),
    (l.playbackStatsVideo, codec.isEmpty ? unknown : codec),
    (
      l.playbackStatsDecoder,
      s.hwdec ?? (s.softwareDecoding ? l.playbackStatsSoftwareDecoder : unknown),
    ),
    (l.playbackStatsDropped, or(s.droppedFrames, () => '${s.droppedFrames}')),
    (l.playbackStatsDecoderDropped, or(s.decoderDroppedFrames, () => '${s.decoderDroppedFrames}')),
    (
      l.playbackStatsBuffered,
      s.waitingForData ? '$buffered · ${l.playbackStatsWaiting}' : buffered,
    ),
    (l.playbackStatsDownload, or(s.downloadBps, () => '${formatBytes(s.downloadBps!)}/s')),
    (
      l.playbackStatsPeers,
      s.peersLive == null ? unknown : '${s.peersLive} / ${s.peersSeen ?? 0}',
    ),
    (
      l.playbackStatsOnDisk,
      or(s.downloadedFraction, () => l.playbackStatsPercent((s.downloadedFraction! * 100).floor())),
    ),
  ];
}
