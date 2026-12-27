import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/ui/mobile/mobile_glass_header.dart';
import 'package:phoenix/ui/mobile/mobile_widgets.dart';

import 'support/live_blurs.dart';

void main() {
  Future<void> pumpPage(WidgetTester tester) => tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: MobileGlassHeaderPage(
              header: Row(
                children: [
                  for (var i = 0; i < 4; i++)
                    MobileRoundButton(icon: Icons.favorite_rounded, tooltip: '$i', onTap: () {}),
                ],
              ),
              body: (context, height) => ListView.builder(
                padding: EdgeInsets.only(top: height),
                itemExtent: 100,
                itemCount: 60,
                itemBuilder: (_, i) => Text('$i'),
              ),
            ),
          ),
        ),
      );

  testWidgets('while a phone page scrolls, only its header blurs, not each button on it too', (tester) async {
    await pumpPage(tester);
    await tester.pumpAndSettle();
    // At the top there is no frost behind the buttons: they are glass
    // themselves, but all of them from one copy.
    expect(liveBlurs(tester), 1);
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(4));

    await tester.drag(find.byType(ListView), const Offset(0, -300));
    await tester.pumpAndSettle();
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(1));

    await tester.drag(find.byType(ListView), const Offset(0, 600));
    await tester.pumpAndSettle();
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(4));
  });

  testWidgets('the buttons stay glass until the header is frosted, and are again as it clears', (tester) async {
    await pumpPage(tester);
    await tester.pumpAndSettle();
    tester.state<ScrollableState>(find.byType(Scrollable)).position.jumpTo(300);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 90));
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(5), reason: 'the frost is only half there');
    expect(liveBlurs(tester), 2);
    await tester.pump(const Duration(milliseconds: 120));
    await tester.pump();
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(1));

    tester.state<ScrollableState>(find.byType(Scrollable)).position.jumpTo(0);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 90));
    expect(tester.layers.whereType<BackdropFilterLayer>(), hasLength(5), reason: 'the frost is going');
  });
}
