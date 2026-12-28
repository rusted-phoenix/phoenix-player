import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';
import 'package:go_router/go_router.dart';

import 'double_click.dart';

/// Holds back clicks that were meant for what was there before.
///
/// * The second click of a double-click, when the first one changed the page: on a poster
///   it would press Mark watched on the title's page, on Back it would go on to Home.
/// * The same where the first one took something away and the next one slid under the
///   pointer: see [ClickTarget].
/// * A click made before the new page could be seen, on a slow device.
/// * A click just after a page came up by itself, such as a title that had to be looked up
///   first.
///
/// Everything else works from the first moment of a page: a click in another place,
/// scrolling, a long press, the keyboard, the remote and screen readers. Only clicks are
/// held back, and only from what would react to them; the pointer still hovers.
class StrayClicks {
  StrayClicks._() {
    GestureBinding.instance.pointerRouter.addGlobalRoute(_onPointer);
  }

  /// The one guard of the app, as there is one hand. Follows the clicks from here on.
  static final instance = StrayClicks._();

  /// Counts pages, dialogs and menus that opened or closed.
  int _pages = 0;

  /// Whether the last change left nothing of what was there. The bar with the tabs stays.
  bool _allNew = false;

  /// When the page was first drawn; null until then.
  Duration? _drawnAt = Duration.zero;
  bool _cameByItself = false;

  Press? _press;
  Duration? _lastEnd;
  int _seq = 0;
  Press? _doubleFirst;
  Object? _doubleTarget;
  final _targets = <int, Object>{};
  final _held = <int, GestureArenaEntry>{};

  /// The last press of a mouse button or finger.
  Press? get press => _press;

  /// Follows the pages of [router], which must have an observer from [observer].
  void watch(GoRouter router) {
    _press = _lastEnd = null;
    _doubleFirst = _doubleTarget = null;
    _drawnAt = _now();
    _allNew = _cameByItself = false;
    _targets.clear();
    _held.clear();
    final pages = router.routerDelegate;
    var shown = pages.currentConfiguration;
    pages.addListener(() {
      final before = shown;
      shown = pages.currentConfiguration;
      if (before.isEmpty || before == shown) return;
      final added = shown.matches.length - before.matches.length;
      _onPageChanged(allNew: added != 0, back: added < 0);
    });
  }

  /// For the dialogs, menus and sheets above the pages.
  NavigatorObserver observer() => _Observer(this);

  void _onPageChanged({required bool allNew, required bool back}) {
    _doubleFirst = _doubleTarget = null;
    final last = _lastEnd;
    final asked = last != null && _now() - last <= _answer || _press != null && _press!._until == null;
    final page = ++_pages;
    // One change is told more than once until it is drawn, first by whoever made it.
    if (_drawnAt != null) {
      _allNew = false;
      _cameByItself = !back && !asked;
    }
    _allNew = _allNew || allNew;
    _drawnAt = null;
    SchedulerBinding.instance
      ..addPostFrameCallback((_) {
        if (page == _pages) _drawnAt = _now();
      })
      ..ensureVisualUpdate();
  }

  /// What comes this soon after a click is its answer.
  static const _answer = Duration(milliseconds: 100);

  // Runs after everything under the pointer has seen the event and before the click is
  // given to one of them.
  void _onPointer(PointerEvent event) {
    switch (event) {
      case PointerDownEvent():
        _onDown(event);
      case PointerUpEvent():
        _onEnd(event);
        _held.remove(event.pointer)?.resolve(GestureDisposition.accepted);
      case PointerCancelEvent():
        _onCancel(event);
        _onEnd(event);
        _held.remove(event.pointer)?.resolve(GestureDisposition.rejected);
      default:
        _delay(event);
    }
  }

  void _onCancel(PointerCancelEvent event) {
    final press = _press;
    if (press != null && press.pointer == event.pointer) {
      press._cancelled = true;
      if (identical(_doubleFirst, press)) _doubleFirst = _doubleTarget = null;
    }
  }

  void _onEnd(PointerEvent event) {
    _lastEnd = _now();
    final press = _press;
    if (press != null && press.pointer == event.pointer) press._until = _now() - _delay(event);
  }

  void _onDown(PointerDownEvent event) {
    final last = _press;
    final press = _press = Press._(
      event,
      seq: ++_seq,
      at: _now() - _delay(event),
      target: _targets.remove(event.pointer),
    );
    // Back stands in the same place on every page, so that one can go back several quickly.
    final goesOn = press.target == _back && last?.target == _back;
    final stray = press.buttons == kPrimaryButton && !goesOn && _isStray(press, last);
    // What follows a stray click is one too.
    press._page = stray ? _none : _pages;
    if (stray) _held[event.pointer] = GestureBinding.instance.gestureArena.add(event.pointer, const _NoClick());
  }

  static const _none = -1;
  static const _back = 'back';

  bool _isStray(Press press, Press? last) {
    final drawnAt = _drawnAt;
    final unseen = drawnAt == null || (press.at < drawnAt && drawnAt <= _now());
    final onNewPage = last != null && last._page != _pages;
    // A mouse stays where it is but for a tremble; a finger comes down again somewhere near.
    // Not as far as the next tab or button, where those are still there.
    final reach = press.kind == PointerDeviceKind.mouse
        ? kTouchSlop
        : onNewPage && _allNew
        ? kDoubleTapSlop
        : 2 * kTouchSlop;
    final again = last != null && (onNewPage || press.target != last.target) && press._isNear(last, reach);
    return again && (unseen || press.isSoonAfter(last)) ||
        _allNew && (unseen || _cameByItself && _within(doubleClickTime, from: drawnAt, to: press.at));
  }

  // Not the time of day, which can be set.
  static final _sinceStart = Stopwatch()..start();

  Duration _now() {
    final clock = GestureBinding.instance.samplingClock;
    if (clock.runtimeType == SamplingClock) return _sinceStart.elapsed;
    // A test has a clock of its own.
    return Duration(microseconds: clock.now().microsecondsSinceEpoch);
  }

  /// Elapsed time on the same clock since [press] went down.
  Duration elapsedSince(Press press) {
    final now = _now();
    return now >= press.at ? now - press.at : Duration.zero;
  }

  /// Whether the active tap on [target] completes a consecutive, compatible
  /// double-click on the same [target] and page within [doubleClickTime]
  /// (or [maxGap] when shorter).
  bool _isDoubleClick(Object target, {Duration? maxGap}) {
    final press = _press;
    if (press == null || press._cancelled || press._page == _none || press._doubleClaimed) {
      _doubleFirst = _doubleTarget = null;
      return false;
    }
    press._doubleClaimed = true;
    final first = _doubleFirst;
    final firstTarget = _doubleTarget;
    final reach = press.kind == PointerDeviceKind.mouse ? kTouchSlop : 2 * kTouchSlop;
    final second = first != null &&
        !first._cancelled &&
        firstTarget == target &&
        press._seq == first._seq + 1 &&
        press._page == first._page &&
        press._isNear(first, reach) &&
        press.isSoonAfter(first, maxGap: maxGap);
    if (second) {
      _doubleFirst = _doubleTarget = null;
      return true;
    }
    _doubleFirst = press;
    _doubleTarget = target;
    return false;
  }

  /// Retires any pending first click for [target] once its single-click action
  /// has committed or been cancelled, so it cannot pair with a later click.
  void clearDoubleClick(Object target, {Press? onlyIfFirst}) {
    if (_doubleTarget != target) return;
    if (onlyIfFirst != null && !identical(_doubleFirst, onlyIfFirst)) return;
    _doubleFirst = _doubleTarget = null;
  }

  Duration? _leastDelay;

  /// How long ago [event] happened, when the app was busy. Where the system says when, on a
  /// clock of its own, the shortest way ever seen stands for no delay.
  Duration _delay(PointerEvent event) {
    if (event.timeStamp == Duration.zero) return Duration.zero;
    if (event is PointerDownEvent || event is PointerUpEvent) {
      final delay = inputDelay;
      if (delay != null) return delay;
    }
    final delay = _now() - event.timeStamp;
    final least = _leastDelay;
    if (least == null || delay < least || delay - least > longestInputDelay) _leastDelay = delay;
    return delay - _leastDelay!;
  }
}

/// Whether it took no longer than [time]. Never when the clock was set back, as it is
/// between tests.
bool _within(Duration time, {required Duration from, required Duration to}) => from <= to && to - from <= time;

/// A mouse button or finger going down.
class Press {
  Press._(PointerDownEvent event, {required this._seq, required this.at, required this.target})
    : pointer = event.pointer,
      position = event.position,
      kind = event.kind,
      buttons = event.buttons;

  final int _seq;
  final int pointer;
  final Offset position;
  final PointerDeviceKind kind;
  final int buttons;
  final Duration at;

  /// What it was on, if that has a [ClickTarget].
  final Object? target;

  /// When it was let go.
  Duration? _until;

  /// Whether the pointer gesture was cancelled (e.g. turned into a scroll).
  bool _cancelled = false;

  /// Whether [DoubleClicks] already consumed this press.
  bool _doubleClaimed = false;

  /// The page it was made for.
  int _page = 0;

  /// Whether this and [last] are soon enough after each other for a double-click. A
  /// computer counts from press to press, a phone from when the finger was lifted.
  bool isSoonAfter(Press last, {Duration? maxGap}) {
    final from = kind == PointerDeviceKind.touch ? last._until ?? last.at : last.at;
    final limit = maxGap != null && maxGap < doubleClickTime ? maxGap : doubleClickTime;
    return !identical(this, last) && _within(limit, from: from, to: at);
  }

  bool _isNear(Press last, double reach) =>
      kind == last.kind && buttons == last.buttons && (position - last.position).distance <= reach;
}

/// Tells a double-click on a row from two clicks, without holding the first one back until
/// that is certain, as `GestureDetector.onDoubleTap` does.
class DoubleClicks {
  final _guard = StrayClicks.instance;

  /// To be asked once for every click on a row identified by [target]: whether
  /// this click completes a consecutive double-click on that same [target].
  /// When [maxGap] is shorter than [doubleClickTime], it bounds the window.
  bool isSecondOn(Object target, {Duration? maxGap}) => _guard._isDoubleClick(target, maxGap: maxGap);

  /// Retires any pending first click for [target] (optionally only if it is
  /// [onlyIfFirst]), so a committed or cancelled single-click cannot consume
  /// the first click of a later double-click.
  void clear(Object target, {Press? onlyIfFirst}) => _guard.clearDoubleClick(target, onlyIfFirst: onlyIfFirst);

  /// Convenience for a fixed widget whose own instance is its target identity.
  bool get isSecond => isSecondOn(this);
}

class _Observer extends NavigatorObserver {
  _Observer(this.clicks);

  final StrayClicks clicks;

  @override
  void didPush(Route<Object?> route, Route<Object?>? previousRoute) {
    // Not the first page of the app or of a tab.
    if (previousRoute != null) clicks._onPageChanged(allNew: true, back: false);
  }

  @override
  void didPop(Route<Object?> route, Route<Object?>? previousRoute) => clicks._onPageChanged(allNew: true, back: true);

  @override
  void didRemove(Route<Object?> route, Route<Object?>? previousRoute) =>
      clicks._onPageChanged(allNew: true, back: true);

  @override
  void didReplace({Route<Object?>? newRoute, Route<Object?>? oldRoute}) =>
      clicks._onPageChanged(allNew: true, back: false);
}

/// Takes a click for itself, so that nothing else gets it. Whoever wants more than a click,
/// such as a list that is dragged, may have it.
class _NoClick implements GestureArenaMember {
  const _NoClick();

  @override
  void acceptGesture(int pointer) {}

  @override
  void rejectGesture(int pointer) {}
}

/// Says what is clicked in [child], such as one title of many. When it is gone after the
/// first click of a double-click, the second one doesn't go to what took its place.
class ClickTarget extends StatelessWidget {
  const ClickTarget(this.target, {super.key, required this.child});

  /// A Back button: clicking on goes back further, however quickly.
  const ClickTarget.back({super.key, required this.child}) : target = StrayClicks._back;

  /// Equal for the same thing, also when it was built again.
  final Object target;
  final Widget child;

  @override
  Widget build(BuildContext context) => Listener(
    onPointerDown: (event) => StrayClicks.instance._targets.putIfAbsent(event.pointer, () => target),
    child: child,
  );
}
