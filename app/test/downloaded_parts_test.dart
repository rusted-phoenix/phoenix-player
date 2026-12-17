import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/player/presentation/downloaded_parts.dart';

void main() {
  group('downloadedRuns', () {
    test('merges equal neighbours and leaves out what is missing', () {
      final runs = downloadedRuns(Uint8List.fromList([255, 255, 0, 0, 128, 255, 255, 0]));
      expect(runs, [(0, 2, 255), (4, 5, 128), (5, 7, 255)]);
    });

    test('a fully downloaded file is one run, an empty one none', () {
      expect(downloadedRuns(Uint8List.fromList(List.filled(240, 255))), [(0, 240, 255)]);
      expect(downloadedRuns(Uint8List(240)), isEmpty);
      expect(downloadedRuns(Uint8List(0)), isEmpty);
    });

    test('an island at the end of the file is kept', () {
      expect(downloadedRuns(Uint8List.fromList([0, 0, 0, 7])), [(3, 4, 7)]);
    });
  });

  testWidgets('the rail paints each downloaded part where it is in the file', (tester) async {
    const white = Color(0x80FFFFFF);
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: SizedBox(
            width: 400,
            height: 4,
            child: DownloadedPartsRail(
              slices: Uint8List.fromList([255, 0, 0, 0, 0, 0, 0, 0, 0, 255]),
              color: white,
            ),
          ),
        ),
      ),
    );
    final paint = find.descendant(of: find.byType(DownloadedPartsRail), matching: find.byType(CustomPaint));
    expect(
      tester.renderObject(paint),
      paints
        ..rect(rect: const Rect.fromLTRB(0, 0, 40, 4), color: white)
        ..rect(rect: const Rect.fromLTRB(360, 0, 400, 4), color: white),
    );
  });

  testWidgets('a partly downloaded part is drawn fainter', (tester) async {
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: SizedBox(
            width: 100,
            height: 4,
            child: DownloadedPartsRail(slices: Uint8List.fromList([51]), color: const Color(0xFFFFFFFF)),
          ),
        ),
      ),
    );
    final paint = find.descendant(of: find.byType(DownloadedPartsRail), matching: find.byType(CustomPaint));
    expect(
      tester.renderObject(paint),
      paints..rect(rect: const Rect.fromLTRB(0, 0, 100, 4), color: const Color(0x33FFFFFF)),
    );
  });
}
