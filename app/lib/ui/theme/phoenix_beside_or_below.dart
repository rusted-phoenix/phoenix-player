import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

/// The two children of [PhoenixBesideOrBelow].
enum BesideOrBelowPart { name, actions }

/// A name with its buttons at the end of the line, or below it when they would leave it too
/// little room: it would take more than [lines] lines, or break in the middle of a word. Measured
/// with the real text, so it holds for every language, width and text size. Nothing is cut.
class PhoenixBesideOrBelow extends SlottedMultiChildRenderObjectWidget<BesideOrBelowPart, RenderBox> {
  const PhoenixBesideOrBelow({
    super.key,
    required this.name,
    required this.actions,
    this.lines = 2,
    this.gap = 8,
    this.gapBelow = 6,
    this.belowAtEnd = false,
    this.atBottom = false,
    this.nameWidth,
  });

  /// The text, without a limit of lines of its own.
  final Widget name;
  final Widget actions;

  /// How many lines [name] may take beside [actions]; null for a text that may take any number.
  final int? lines;

  /// Between the two, side by side and one above the other.
  final double gap, gapBelow;

  /// Below the name the actions keep to the right edge, as a switch does beside it.
  final bool belowAtEnd;

  /// Side by side, the two stand on one line at the bottom instead of being centered.
  final bool atBottom;

  /// The least room for a [name] that may be cut or scrolls, such as a file's name or a text
  /// field; null measures the name.
  final double? nameWidth;

  @override
  Iterable<BesideOrBelowPart> get slots => BesideOrBelowPart.values;

  @override
  Widget childForSlot(BesideOrBelowPart slot) => switch (slot) {
    BesideOrBelowPart.name => name,
    BesideOrBelowPart.actions => actions,
  };

  @override
  SlottedContainerRenderObjectMixin<BesideOrBelowPart, RenderBox> createRenderObject(BuildContext context) =>
      _RenderBesideOrBelow(this);

  @override
  void updateRenderObject(
    BuildContext context,
    SlottedContainerRenderObjectMixin<BesideOrBelowPart, RenderBox> renderObject,
  ) => (renderObject as _RenderBesideOrBelow).look = this;
}

class _RenderBesideOrBelow extends RenderBox with SlottedContainerRenderObjectMixin<BesideOrBelowPart, RenderBox> {
  _RenderBesideOrBelow(this._look);

  PhoenixBesideOrBelow _look;
  set look(PhoenixBesideOrBelow value) {
    final old = _look;
    _look = value;
    if (old.lines != value.lines ||
        old.gap != value.gap ||
        old.gapBelow != value.gapBelow ||
        old.belowAtEnd != value.belowAtEnd ||
        old.atBottom != value.atBottom ||
        old.nameWidth != value.nameWidth) {
      markNeedsLayout();
    }
  }

  RenderBox get _name => childForSlot(BesideOrBelowPart.name)!;
  RenderBox get _actions => childForSlot(BesideOrBelowPart.actions)!;

  /// The size of all, and where the two go in it.
  ({Size size, Offset name, Offset actions}) _arrange(BoxConstraints constraints, ChildLayouter layout) {
    final width = constraints.maxWidth;
    final actions = layout(_actions, BoxConstraints(maxWidth: width));
    final beside = width - actions.width - _look.gap;
    if (_hasRoom(beside)) {
      final name = layout(_name, BoxConstraints(maxWidth: beside));
      final height = math.max(name.height, actions.height);
      final above = _look.atBottom ? 1 : .5;
      return (
        size: constraints.constrain(Size(width, height)),
        name: Offset(0, (height - name.height) * above),
        actions: Offset(width - actions.width, (height - actions.height) * above),
      );
    }
    final name = layout(_name, BoxConstraints(maxWidth: width));
    return (
      size: constraints.constrain(Size(width, name.height + _look.gapBelow + actions.height)),
      name: Offset.zero,
      actions: Offset(_look.belowAtEnd ? width - actions.width : 0, name.height + _look.gapBelow),
    );
  }

  bool _hasRoom(double width) {
    if (_look.nameWidth case final needed?) return width >= needed;
    if (width <= 0 || _name.getMinIntrinsicWidth(double.infinity) > width) return false;
    final lines = _look.lines;
    if (lines == null) return true;
    return _name.getMaxIntrinsicHeight(width) < _name.getMaxIntrinsicHeight(double.infinity) * (lines + .5);
  }

  @override
  Size computeDryLayout(BoxConstraints constraints) => _arrange(constraints, ChildLayoutHelper.dryLayoutChild).size;

  @override
  void performLayout() {
    final all = _arrange(constraints, ChildLayoutHelper.layoutChild);
    size = all.size;
    (_name.parentData! as BoxParentData).offset = all.name;
    (_actions.parentData! as BoxParentData).offset = all.actions;
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    for (final child in children) {
      context.paintChild(child, offset + (child.parentData! as BoxParentData).offset);
    }
  }

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) {
    for (final child in children) {
      final hit = result.addWithPaintOffset(
        offset: (child.parentData! as BoxParentData).offset,
        position: position,
        hitTest: (result, at) => child.hitTest(result, position: at),
      );
      if (hit) return true;
    }
    return false;
  }
}
