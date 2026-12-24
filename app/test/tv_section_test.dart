import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/ui/tv/tv_theme.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart';

void main() {
  testWidgets('a section the remote enters stops above the safe margin, not at the screen edge', (tester) async {
    tester.view.physicalSize = const Size(1920, 1080);
    tester.view.devicePixelRatio = 2;
    addTearDown(tester.view.reset);
    final nodes = [FocusNode(), FocusNode()];
    addTearDown(() {
      for (final n in nodes) {
        n.dispose();
      }
    });
    await tester.pumpWidget(
      MaterialApp(
        home: SingleChildScrollView(
          child: Column(
            children: [
              const SizedBox(height: 440),
              for (final n in nodes)
                TvSection(
                  child: Focus(focusNode: n, child: const SizedBox(width: 200, height: 220)),
                ),
            ],
          ),
        ),
      ),
    );
    Rect row(int i) => tester.getRect(find.byType(TvSection).at(i));

    nodes[0].requestFocus();
    await tester.pumpAndSettle();
    expect(row(0).bottom, 540 - TvMetrics.safeBottom);

    // The last one goes as far as the page does.
    nodes[1].requestFocus();
    await tester.pumpAndSettle();
    expect(row(1).bottom, 540);

    // Back up: already in view, so the page stays.
    nodes[0].requestFocus();
    await tester.pumpAndSettle();
    expect(row(1).bottom, 540);
  });
}
