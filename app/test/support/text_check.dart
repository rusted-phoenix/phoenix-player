// Finds texts on the screen that can't be read whole, by what was really laid out.

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

/// The phones the app's texts are checked on: width, and size of the text.
const textPhones = [(320.0, 1.0), (360.0, 1.0), (320.0, 1.3), (360.0, 1.5), (393.0, 1.75), (320.0, 2.0)];

/// Lays the page out for each of [phones] and returns the [textProblems] and layout errors there,
/// one line each: "[page]: what is wrong  [the phones]".
Future<List<String>> textProblemsOnPhones(
  WidgetTester tester,
  String page, {
  double height = 2600,
  List<(double, double)> phones = textPhones,
  bool wholeWords = false,
  bool Function(String text)? byDesign,
}) async {
  final found = <String, List<String>>{};
  for (final (width, text) in phones) {
    tester.view.physicalSize = Size(width, height) * tester.view.devicePixelRatio;
    tester.platformDispatcher.textScaleFactorTestValue = text;
    for (var i = 0; i < 3; i++) {
      await tester.pump(const Duration(milliseconds: 300));
    }
    final problems = {
      ...textProblems(tester, wholeWords: wholeWords, byDesign: byDesign),
      for (Object? error; (error = tester.takeException()) != null;) '$error'.split('\n').first,
    };
    for (final problem in problems) {
      (found[problem] ??= []).add('${width.round()} at $text');
    }
  }
  return [for (final MapEntry(:key, :value) in found.entries) '$page: $key  [${value.join(', ')}]'];
}

/// What is wrong with the texts the user sees: cut off with dots, higher than the box around
/// them, or past the edge of the screen or of a box that doesn't scroll. [byDesign] names the
/// texts that may be cut, such as titles of any length. [wholeWords]: a word that goes on in the
/// next line is wrong too.
List<String> textProblems(WidgetTester tester, {bool wholeWords = false, bool Function(String text)? byDesign}) {
  final screen = Offset.zero & tester.view.physicalSize / tester.view.devicePixelRatio;
  final problems = <String>[];
  for (final element in find.byType(RichText).evaluate()) {
    final text = element.renderObject;
    if (text is! RenderParagraph || !text.attached || !text.hasSize || text.size.isEmpty) continue;
    final words = text.text.toPlainText();
    // Icons are one letter.
    if (words.trim().length < 2 || (byDesign?.call(words) ?? false)) continue;
    final rect = MatrixUtils.transformRect(text.getTransformTo(null), Offset.zero & text.size);
    if (!rect.overlaps(screen) || !_seen(element)) continue;
    final width = text.size.width;
    // A word longer than the line can break in two ways at almost the same width.
    final height = math.min(_heightOf(text, width), _heightOf(text, width + .5));
    if (text.didExceedMaxLines) {
      problems.add('"$words" is cut off');
    } else if (height > text.size.height + 1) {
      problems.add('"$words" is higher than its box');
    } else if (wholeWords && text.getMinIntrinsicWidth(double.infinity) > text.size.width + 1) {
      problems.add('"$words" breaks in the middle of a word');
    } else if (_edge(text, rect) ?? (_scrollsSideways(element) || rect.right <= screen.right + 1 ? null : screen)
        case final box?) {
      problems.add('"$words" at $rect goes past $box');
    }
  }
  return problems;
}

/// How high [text] is when it is [width] wide. Measured on its own: the paragraph's own answer for
/// a width close to the one it has can count a line too many.
double _heightOf(RenderParagraph text, double width) {
  final painter = TextPainter(
    text: text.text,
    textAlign: text.textAlign,
    textDirection: text.textDirection,
    textScaler: text.textScaler,
    maxLines: text.maxLines,
    strutStyle: text.strutStyle,
    textWidthBasis: text.textWidthBasis,
    textHeightBehavior: text.textHeightBehavior,
    locale: text.locale,
  )..layout(maxWidth: width);
  final height = painter.height;
  painter.dispose();
  return height;
}

/// The box without scrolling that cuts [rect] off, if any.
Rect? _edge(RenderParagraph text, Rect rect) {
  for (RenderObject? at = text.parent; at != null; at = at.parent) {
    if (at is RenderAbstractViewport || at is RenderFittedBox) return null;
    if (at is! RenderClipRect && at is! RenderClipRRect && at is! RenderClipRSuperellipse && at is! RenderPhysicalModel) {
      continue;
    }
    final box = MatrixUtils.transformRect(at.getTransformTo(null), Offset.zero & (at as RenderBox).size);
    if (rect.top < box.top - 1 || rect.bottom > box.bottom + 1 || rect.right > box.right + 1) return box;
  }
  return null;
}

bool _scrollsSideways(Element element) {
  var sideways = false;
  element.visitAncestorElements((at) {
    if (at.widget case Scrollable(axisDirection: AxisDirection.right)) sideways = true;
    return !sideways;
  });
  return sideways;
}

/// Whether [element] is drawn, on the page or sheet in front.
bool _seen(Element element) {
  var seen = true;
  element.visitAncestorElements((at) {
    switch (at.widget) {
      case Opacity(opacity: < .05) || Offstage(offstage: true) || Visibility(visible: false):
        seen = false;
      case FadeTransition(:final opacity) when opacity.value < .05:
        seen = false;
      default:
    }
    return seen;
  });
  BuildContext at = element;
  while (seen) {
    final route = ModalRoute.of(at);
    if (route == null) break;
    seen = route.isCurrent;
    at = route.navigator!.context;
  }
  return seen;
}
