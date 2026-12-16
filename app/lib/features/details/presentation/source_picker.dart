import '../../../l10n/l10n.dart';

/// Preserve both explanations when different providers give different answers.
String emptySourceHint(
  AppLocalizations l,
  List<String> cooling,
  List<String> webOnly, {
  bool compact = false,
}) {
  final hints = [
    if (cooling.isNotEmpty)
      (compact ? l.noTorrentsCooling : l.noSourcesFoundCooling)(cooling.join(', ')),
    if (webOnly.isNotEmpty)
      (compact ? l.noTorrentsWebOnly : l.noSourcesFoundWebOnly)(webOnly.join(', ')),
  ];
  return hints.isEmpty ? (compact ? l.noTorrentsFound : l.noSourcesFound) : hints.join('\n');
}

/// "1.7 GB" style sizes.
String formatBytes(double bytes) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  var v = bytes;
  var i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return '${v.toStringAsFixed(v >= 100 || i == 0 ? 0 : 1)} ${units[i]}';
}
