import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart' show BrowseEndListener;

/// A list of [initial] 100 px rows in the 600 px test window; each load adds 6.
Future<({int Function() rows, int Function() loads})> _pumpList(WidgetTester tester, int initial) async {
  var rows = initial;
  var loads = 0;
  var loading = false;
  await tester.pumpWidget(
    Directionality(
      textDirection: TextDirection.ltr,
      child: StatefulBuilder(
        builder: (context, setState) => BrowseEndListener(
          ahead: (_) => 300,
          onNearEnd: () {
            if (loading) return;
            loading = true;
            loads++;
            // Like the real loader: results arrive later, not during layout.
            unawaited(Future<void>.delayed(const Duration(milliseconds: 10), () {
              loading = false;
              setState(() => rows += 6);
            }));
          },
          child: ListView(children: [for (var i = 0; i < rows; i++) const SizedBox(height: 100)]),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return (rows: () => rows, loads: () => loads);
}

void main() {
  testWidgets('a list that does not fill the window loads until it reaches past it', (tester) async {
    // 3 rows (300 px) can't scroll, so no scroll event would ever come.
    final r = await _pumpList(tester, 3);
    // One load: 9 rows end 300 px below the window, which is enough ahead.
    expect(r.loads(), 1);
    expect(r.rows(), 9);
  });

  testWidgets('a list that already reaches far enough is not extended', (tester) async {
    final r = await _pumpList(tester, 20);
    expect(r.loads(), 0);
    expect(r.rows(), 20);
  });
}
