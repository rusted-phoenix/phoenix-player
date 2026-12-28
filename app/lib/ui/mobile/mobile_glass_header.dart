import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/phoenix_frost_backdrop.dart';
import '../theme/phoenix_glass.dart';
import 'mobile_shell.dart' show kMobileDockHeight, mobileDockBottom;

/// A phone tab page whose list scrolls under its header (title, search,
/// filters) instead of being cut off at the header's bottom edge.
///
/// At the top of the list the header is clear over the page's wallpaper; once
/// content scrolls under it, it turns to frosted glass (like the dock), so the
/// posters stay visible, blurred, behind the controls.
///
/// [body] gets the header's height (status bar included) and must start its
/// content below it: as scroll padding for a list, as plain padding otherwise.
class MobileGlassHeaderPage extends StatefulWidget {
  const MobileGlassHeaderPage({super.key, required this.header, required this.body});

  /// The header's content, without the status bar inset (added here).
  final Widget header;

  final Widget Function(BuildContext context, double headerHeight) body;

  @override
  State<MobileGlassHeaderPage> createState() => _MobileGlassHeaderPageState();
}

class _MobileGlassHeaderPageState extends State<MobileGlassHeaderPage> {
  /// Height of [MobileGlassHeaderPage.header], measured after layout.
  double _headerHeight = 0;

  // A notifier, so scrolling only rebuilds the header's glass, never the page.
  final _scrolledUnder = ValueNotifier<bool>(false);

  /// The list that [_scrolledUnder] is about.
  BuildContext? _list;

  @override
  void didUpdateWidget(MobileGlassHeaderPage oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!_scrolledUnder.value) return;
    // The list may have made way for something that doesn't scroll, such as the
    // note on an empty library.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && !(_list?.mounted ?? false)) _scrolledUnder.value = false;
    });
  }

  @override
  void dispose() {
    _scrolledUnder.dispose();
    super.dispose();
  }

  bool _onScroll(ScrollNotification n) {
    // Only the page's own vertical list, not horizontal strips inside it.
    if (n.depth == 0 && n.metrics.axis == Axis.vertical) {
      _list = n.context;
      _scrolledUnder.value = n.metrics.pixels > n.metrics.minScrollExtent + 0.5;
    }
    return false;
  }

  void _onHeaderSize(Size size) {
    if (size.height != _headerHeight && mounted) {
      setState(() => _headerHeight = size.height);
    }
  }

  @override
  Widget build(BuildContext context) {
    final top = MediaQuery.viewPaddingOf(context).top;
    return Stack(
      fit: StackFit.expand,
      children: [
        // Hidden for the first frame, until the header has been measured, so
        // the list never flashes at the wrong offset.
        Visibility.maintain(
          visible: _headerHeight > 0,
          // A list that gets shorter moves without scrolling.
          child: NotificationListener<ScrollMetricsNotification>(
            onNotification: (n) => _onScroll(n.asScrollUpdate()),
            child: NotificationListener<ScrollNotification>(
              onNotification: _onScroll,
              child: widget.body(context, top + _headerHeight),
            ),
          ),
        ),
        Positioned(
          top: 0,
          left: 0,
          right: 0,
          child: ValueListenableBuilder<bool>(
            valueListenable: _scrolledUnder,
            builder: (context, under, child) => _HeaderGlass(frosted: under, child: child!),
            child: Padding(
              padding: EdgeInsets.only(top: top),
              child: _SizeReporter(onSize: _onHeaderSize, child: widget.header),
            ),
          ),
        ),
      ],
    );
  }
}

/// What a [MobileGlassHeaderPage] shows instead of a list (nothing here, can't load), in the middle
/// below the header. With large text or on a short screen it moves up to stay clear of the dock,
/// and scrolls when it is taller than the room there is.
class MobilePageMessage extends StatelessWidget {
  const MobilePageMessage({super.key, required this.headerHeight, required this.child});

  final double headerHeight;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, box) => SingleChildScrollView(
        padding: EdgeInsets.only(top: headerHeight),
        child: ConstrainedBox(
          constraints: BoxConstraints(minHeight: math.max(0, box.maxHeight - headerHeight)),
          child: _CenteredAbove(free: mobileDockBottom(context) + kMobileDockHeight, child: child),
        ),
      ),
    );
  }
}

/// Centers its child, but always leaves [free] below it.
class _CenteredAbove extends SingleChildRenderObjectWidget {
  const _CenteredAbove({required this.free, required super.child});

  final double free;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderCenteredAbove(free);

  @override
  void updateRenderObject(BuildContext context, _RenderCenteredAbove renderObject) => renderObject.free = free;
}

class _RenderCenteredAbove extends RenderShiftedBox {
  _RenderCenteredAbove(this._free) : super(null);

  double _free;
  set free(double value) {
    if (value == _free) return;
    _free = value;
    markNeedsLayout();
  }

  @override
  void performLayout() {
    final child = this.child!..layout(constraints.loosen(), parentUsesSize: true);
    size = constraints.constrain(Size(constraints.maxWidth, child.size.height + _free));
    (child.parentData! as BoxParentData).offset = Offset(
      (size.width - child.size.width) / 2,
      math.min((size.height - child.size.height) / 2, size.height - _free - child.size.height),
    );
  }
}

/// The header ([child]) on its frost, which fades in and out with [frosted].
class _HeaderGlass extends ImplicitlyAnimatedWidget {
  const _HeaderGlass({required this.frosted, required this.child})
      : super(duration: const Duration(milliseconds: 180), curve: Curves.easeOut);

  final bool frosted;
  final Widget child;

  @override
  ImplicitlyAnimatedWidgetState<_HeaderGlass> createState() => _HeaderGlassState();
}

class _HeaderGlassState extends ImplicitlyAnimatedWidgetState<_HeaderGlass> {
  Tween<double>? _tween;
  late Animation<double> _opacity;

  /// The frost is fully there, so the glass buttons on it need no blur of their
  /// own. Read from what is on screen: the list may cross its top several times
  /// within a frame, or while a fade is still running.
  bool _solid = false;

  /// While the header is clear its glass buttons are blurs of their own. They
  /// sit side by side with the same blur, so one copy of the screen does for all.
  final _buttons = BackdropKey();

  @override
  void initState() {
    super.initState();
    animation.addListener(_onFade);
  }

  @override
  void forEachTween(TweenVisitor<dynamic> visitor) {
    _tween =
        visitor(_tween, widget.frosted ? 1.0 : 0.0, (value) => Tween<double>(begin: value as double))
            as Tween<double>?;
  }

  @override
  void didUpdateTweens() => _opacity = animation.drive(_tween!);

  void _onFade() {
    final solid = _opacity.value == 1;
    if (solid != _solid) setState(() => _solid = solid);
  }

  @override
  Widget build(BuildContext context) {
    return Stack(
      // The frost runs a little past the header and fades out there.
      clipBehavior: Clip.none,
      children: [
        Positioned(
          top: 0,
          left: 0,
          right: 0,
          bottom: -_HeaderFrost.fade,
          child: IgnorePointer(
            child: FadeTransition(opacity: _opacity, child: const _HeaderFrost()),
          ),
        ),
        BackdropGroup(
          backdropKey: _buttons,
          child: PhoenixFrostedBehind(frosted: _solid, child: widget.child),
        ),
      ],
    );
  }
}

/// Full-width frost behind the header, faded in while content is under it.
/// No edge line: its bottom [fade] dissolves into the list, so the page turns
/// into glass instead of growing a bar. Fully faded out, it paints nothing (no
/// blur cost at the top of the list).
class _HeaderFrost extends StatelessWidget {
  const _HeaderFrost();

  /// How far below the header the frost dissolves.
  static const fade = 30.0;

  /// The frost's dark tint (the dock's), so the posters' colours glow through.
  static const _tint = Color(0x99100E13);

  @override
  Widget build(BuildContext context) {
    return const Column(
      children: [
        Expanded(
          child: SizedBox(
            width: double.infinity,
            child: PhoenixFrostBackdrop(
              sigma: 28,
              colorMatrix: PhoenixFrost.saturate,
              decoration: BoxDecoration(color: _tint),
              child: SizedBox.expand(),
            ),
          ),
        ),
        // Below the header only the tint goes on, fading out, so the frost
        // has no edge line. (A mask over a backdrop blur is not drawn by
        // every renderer, and extra blur bands smear into blocks there.)
        SizedBox(
          height: fade,
          width: double.infinity,
          child: DecoratedBox(
            decoration: BoxDecoration(
              gradient: LinearGradient(
                begin: Alignment.topCenter,
                end: Alignment.bottomCenter,
                colors: [_tint, Color(0x00100E13)],
              ),
            ),
          ),
        ),
      ],
    );
  }
}

/// Reports its child's size after each layout that changes it.
class _SizeReporter extends SingleChildRenderObjectWidget {
  const _SizeReporter({required this.onSize, required super.child});

  final ValueChanged<Size> onSize;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderSizeReporter(onSize);

  @override
  void updateRenderObject(BuildContext context, _RenderSizeReporter renderObject) {
    renderObject.onSize = onSize;
  }
}

class _RenderSizeReporter extends RenderProxyBox {
  _RenderSizeReporter(this.onSize);

  ValueChanged<Size> onSize;
  Size? _reported;

  @override
  void performLayout() {
    super.performLayout();
    final s = size;
    if (s == _reported) return;
    _reported = s;
    // Not during layout: the page rebuilds with the new height next frame.
    WidgetsBinding.instance.addPostFrameCallback((_) => onSize(s));
  }
}
