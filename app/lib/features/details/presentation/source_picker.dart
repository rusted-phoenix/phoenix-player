import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/types.dart';

/// Choice chips for the available torrents (quality · language · seeds).
class SourcePicker extends StatelessWidget {
  const SourcePicker({
    super.key,
    required this.sources,
    required this.selected,
    required this.onChanged,
  });

  final List<SourceItem> sources;
  final SourceItem? selected;
  final ValueChanged<SourceItem> onChanged;

  @override
  Widget build(BuildContext context) {
    if (sources.isEmpty) {
      return const Text('No torrents available');
    }
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      children: [
        for (final s in sources)
          ChoiceChip(
            selected: identical(s, selected) || s.magnet == selected?.magnet,
            onSelected: (_) => onChanged(s),
            label: Text([
              s.quality,
              if (s.language != null) s.language!.toUpperCase(),
              '${s.seeds} seeds',
              if (s.sizeBytes != null) formatBytes(s.sizeBytes!.toDouble()),
            ].join(' · ')),
            tooltip: s.title,
          ),
      ],
    );
  }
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
