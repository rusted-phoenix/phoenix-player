import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

/// Where the row that has the focus is drawn, grown as it is while focused,
/// and the area its lists let it show in.
({Rect row, Rect visible}) focusedRowOnScreen(WidgetTester tester) {
  final focused = find.byElementPredicate((e) => e == FocusManager.instance.primaryFocus?.context);
  final scaled = find.descendant(of: focused, matching: find.byType(AnimatedScale));
  final box = tester.renderObject<RenderBox>(find.byWidget(tester.widget<AnimatedScale>(scaled.first).child!));
  var visible = Rect.largest;
  RenderObject child = box;
  for (var parent = child.parent; parent != null; parent = child.parent) {
    if (parent.describeApproximatePaintClip(child) case final clip?) {
      visible = visible.intersect(MatrixUtils.transformRect(parent.getTransformTo(null), clip));
    }
    child = parent;
  }
  return (row: MatrixUtils.transformRect(box.getTransformTo(null), Offset.zero & box.size), visible: visible);
}

/// Fails when the left or right edge of the focused row is cut off.
void expectFocusedRowNotCut(WidgetTester tester) {
  final (:row, :visible) = focusedRowOnScreen(tester);
  expect(row.left, greaterThanOrEqualTo(visible.left), reason: 'cut off at the left: $row in $visible');
  expect(row.right, lessThanOrEqualTo(visible.right), reason: 'cut off at the right: $row in $visible');
}
