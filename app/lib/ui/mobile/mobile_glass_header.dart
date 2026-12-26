import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/phoenix_frost_backdrop.dart';
import '../theme/phoenix_glass.dart';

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

  /// The frost is fully there, so the glass buttons on it need no blur of their own.
  final _frosted = ValueNotifier<bool>(false);

  /// While the header is clear its glass buttons are blurs of their own. They
  /// sit side by side with the same blur, so one copy of the screen does for all.
  final _buttons = BackdropKey();

  @override
  void dispose() {
    _scrolledUnder.dispose();
    _frosted.dispose();
    super.dispose();
  }

  bool _onScroll(ScrollNotification n) {
    // Only the page's own vertical list, not horizontal strips inside it.
    if (n.depth == 0 && n.metrics.axis == Axis.vertical) {
      final under = n.metrics.pixels > n.metrics.minScrollExtent + 0.5;
      _scrolledUnder.value = under;
      if (!under) _frosted.value = false;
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
          child: NotificationListener<ScrollNotification>(
            onNotification: _onScroll,
            child: widget.body(context, top + _headerHeight),
          ),
        ),
        Positioned(
          top: 0,
          left: 0,
          right: 0,
          child: ValueListenableBuilder<bool>(
            valueListenable: _scrolledUnder,
            builder: (context, under, child) => Stack(
              // The frost runs a little past the header and fades out there.
              clipBehavior: Clip.none,
              children: [
                Positioned(
                  top: 0,
                  left: 0,
                  right: 0,
                  bottom: -_HeaderFrost.fade,
                  child: _HeaderFrost(visible: under, onShown: () => _frosted.value = _scrolledUnder.value),
                ),
                child!,
              ],
            ),
            child: Padding(
              padding: EdgeInsets.only(top: top),
              child: _SizeReporter(
                onSize: _onHeaderSize,
                child: BackdropGroup(
                  backdropKey: _buttons,
                  child: ValueListenableBuilder<bool>(
                    valueListenable: _frosted,
                    builder: (context, frosted, child) => PhoenixFrostedBehind(frosted: frosted, child: child!),
                    child: widget.header,
                  ),
                ),
              ),
            ),
          ),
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
  const _HeaderFrost({required this.visible, required this.onShown});

  final bool visible;

  /// The fade in or out is over.
  final VoidCallback onShown;

  /// How far below the header the frost dissolves.
  static const fade = 30.0;

  /// The frost's dark tint (the dock's), so the posters' colours glow through.
  static const _tint = Color(0x99100E13);

  @override
  Widget build(BuildContext context) {
    return IgnorePointer(
      child: AnimatedOpacity(
        opacity: visible ? 1 : 0,
        duration: const Duration(milliseconds: 180),
        curve: Curves.easeOut,
        onEnd: onShown,
        child: Column(
          children: [
            const Expanded(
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
            const SizedBox(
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
        ),
      ),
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
