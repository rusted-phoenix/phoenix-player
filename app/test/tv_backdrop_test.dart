import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart';

void main() {
  testWidgets('the hero artwork paints no band of its own over the wallpaper', (tester) async {
    // A tinted "wallpaper" like the TV shell's, lighter than the page colour.
    const wallpaper = Color(0xFF3050A0);
    final key = GlobalKey();
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: RepaintBoundary(
            key: key,
            child: const ColoredBox(
              color: wallpaper,
              child: SizedBox(width: 400, height: 240, child: TvHeroBackdrop(url: null)),
            ),
          ),
        ),
      ),
    );
    final boundary = key.currentContext!.findRenderObject()! as RenderRepaintBoundary;
    final data = await tester.runAsync(() async {
      final image = await boundary.toImage();
      return image.toByteData();
    });
    Color at(int x, int y) {
      final i = (y * 400 + x) * 4;
      return Color.fromARGB(data!.getUint8(i + 3), data.getUint8(i), data.getUint8(i + 1), data.getUint8(i + 2));
    }

    // Left edge and bottom edge: the wallpaper, not a dark fade colour.
    expect(at(2, 120), wallpaper);
    expect(at(200, 237), wallpaper);
  });
}
