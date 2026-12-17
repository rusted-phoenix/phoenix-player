import 'dart:typed_data';

import 'package:material_ui/material_ui.dart';

import '../../../ui/theme/phoenix_theme.dart';

/// How many parts the seek bar splits the file into (see `streamPieces`).
const kSeekBarSlices = 240;

/// Neighbouring parts with the same value, as `(first, end, value)`; zero runs left out.
///
/// [slices] is the file in equal parts, each 0 (nothing downloaded) to 255 (all of it).
List<(int, int, int)> downloadedRuns(Uint8List slices) {
  final runs = <(int, int, int)>[];
  var start = 0;
  for (var i = 1; i <= slices.length; i++) {
    if (i == slices.length || slices[i] != slices[start]) {
      if (slices[start] > 0) runs.add((start, i, slices[start]));
      start = i;
    }
  }
  return runs;
}

/// The seek bar's "downloaded" layer: the parts of the file on disk, including islands
/// after a seek. A part that is only partly downloaded is drawn fainter. Fills its parent.
class DownloadedPartsRail extends StatelessWidget {
  /// Creates the layer.
  const DownloadedPartsRail({super.key, required this.slices, required this.color});

  /// The file in equal parts, 0 to 255 each.
  final Uint8List slices;

  /// Colour of a fully downloaded part.
  final Color color;

  @override
  Widget build(BuildContext context) => ClipRRect(
        borderRadius: BorderRadius.circular(PhoenixRadius.pill),
        child: CustomPaint(painter: _PartsPainter(slices, color), size: Size.infinite),
      );
}

class _PartsPainter extends CustomPainter {
  _PartsPainter(this.slices, this.color);

  final Uint8List slices;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final n = slices.length;
    if (n == 0 || size.isEmpty) return;
    final paint = Paint()..isAntiAlias = false;
    for (final (first, end, value) in downloadedRuns(slices)) {
      paint.color = color.withValues(alpha: color.a * value / 255);
      canvas.drawRect(
        Rect.fromLTRB(size.width * first / n, 0, size.width * end / n, size.height),
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_PartsPainter old) => old.color != color || !_same(old.slices, slices);

  static bool _same(Uint8List a, Uint8List b) {
    if (identical(a, b)) return true;
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (a[i] != b[i]) return false;
    }
    return true;
  }
}
