import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import '../application/pick_activity.dart';

/// Only personal cards count. A cached list child may be mounted well before
/// either its row or its poster enters the viewport.
class VisiblePick extends StatefulWidget {
  const VisiblePick({
    super.key,
    required this.id,
    required this.child,
    this.activity,
  });

  final String id;
  final Widget child;
  final PickActivity? activity;

  @override
  State<VisiblePick> createState() => _VisiblePickState();
}

class _VisiblePickState extends State<VisiblePick> with WidgetsBindingObserver {
  final _positions = <ScrollPosition>[];
  Timer? _timer;
  bool _active = false;
  int? _countedDay;
  int? _countedGen;
  bool _scheduled = false;

  PickActivity get _tracker => widget.activity ?? pickActivity;

  int get _today =>
      DateTime.now().millisecondsSinceEpoch ~/ Duration.millisecondsPerDay;

  bool get _counted =>
      _countedDay == _today && _countedGen == _tracker.generation;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _active =
        TickerMode.valuesOf(context).enabled && (ModalRoute.isCurrentOf(context) ?? true);
    _detach();
    for (final axis in Axis.values) {
      final position = Scrollable.maybeOf(context, axis: axis)?.position;
      if (position == null) continue;
      _positions.add(position);
      position.isScrollingNotifier.addListener(_schedule);
      position.addListener(_schedule);
    }
    _schedule();
  }

  @override
  void didUpdateWidget(VisiblePick oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.id != oldWidget.id) {
      _countedDay = null;
      _countedGen = null;
      _schedule();
    }
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) => _schedule();

  void _detach() {
    for (final position in _positions) {
      position.isScrollingNotifier.removeListener(_schedule);
      position.removeListener(_schedule);
    }
    _positions.clear();
  }

  bool get _eligible {
    final state = WidgetsBinding.instance.lifecycleState;
    return mounted &&
        _active &&
        !_counted &&
        (state == null || state == AppLifecycleState.resumed) &&
        !_positions.any((p) => p.isScrollingNotifier.value);
  }

  void _schedule() {
    _timer?.cancel();
    if (_scheduled || !_eligible) return;
    _scheduled = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _scheduled = false;
      if (!_eligible || !_visible()) return;
      _timer = Timer(const Duration(seconds: 1), () {
        if (!_eligible || !_visible()) return;
        _countedDay = _today;
        _countedGen = _tracker.generation;
        _tracker.note(widget.id);
      });
    });
  }

  bool _visible() {
    final box = context.findRenderObject();
    if (box is! RenderBox || !box.attached || !box.hasSize || box.size.isEmpty) {
      return false;
    }
    final bounds = MatrixUtils.transformRect(
      box.getTransformTo(null),
      Offset.zero & box.size,
    );
    final view = View.of(context);
    var clip = Offset.zero & (view.physicalSize / view.devicePixelRatio);
    for (RenderObject? node = box.parent; node != null; node = node.parent) {
      if (node is RenderAbstractViewport) {
        clip = clip.intersect(
          MatrixUtils.transformRect(
            node.getTransformTo(null),
            node.paintBounds,
          ),
        );
      }
      if (node is RenderOffstage && node.offstage) return false;
    }
    final overlap = bounds.intersect(clip);
    return !overlap.isEmpty &&
        overlap.width * overlap.height >= 0.6 * bounds.width * bounds.height;
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _timer?.cancel();
    _detach();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
