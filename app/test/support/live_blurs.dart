import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';

/// Copies of the screen that the frame on screen blurs: one for each live blur,
/// or one for all that share a key. They are made again in every frame.
int liveBlurs(WidgetTester tester) {
  final copies = <Object>{};
  void visit(Layer? layer) {
    for (var l = layer; l != null; l = l.nextSibling) {
      if (l is BackdropFilterLayer) copies.add(l.backdropKey ?? l);
      if (l is ContainerLayer) visit(l.firstChild);
    }
  }

  visit(tester.binding.renderViews.first.debugLayer);
  return copies.length;
}
