import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../mobile/mobile_platform.dart' show isAndroidTv, isSoftKeyboardShown;
import 'phoenix_theme.dart';

/// Test hook for [isTvUi]; null = follow the device.
@visibleForTesting
bool? debugTvUiOverride;

/// True when the remote-control (D-pad) UI is active: Android TV (ADR 0017).
bool get isTvUi => debugTvUiOverride ?? isAndroidTv;

/// Colour of the remote-control focus ring: plain white reads on any artwork.
const kTvFocusColor = Color(0xFFFFFFFF);

/// Width of the remote-control focus ring.
const double kTvFocusRingWidth = 2.5;

/// Gap between a light control and a ring drawn [TvFocusRing.outside] it.
const double kTvFocusRingGap = 3;

/// How long OK must be held for [TvFocusable.onLongActivate].
const kTvHoldDuration = Duration(milliseconds: 500);

/// Whether [key] is the remote's OK (or a keyboard's Enter).
bool isTvOkKey(LogicalKeyboardKey key) =>
    key == LogicalKeyboardKey.select ||
    key == LogicalKeyboardKey.enter ||
    key == LogicalKeyboardKey.numpadEnter ||
    key == LogicalKeyboardKey.gameButtonA;

/// The focus ring drawn over a focused control or card (inside its bounds).
BoxDecoration tvFocusRing(double radius) => BoxDecoration(
  borderRadius: BorderRadius.circular(radius),
  border: Border.all(color: kTvFocusColor, width: kTvFocusRingWidth),
);

/// Draws the remote-control focus ring around [child] while [focused].
///
/// Inside its bounds by default. [outside] puts it just outside, with a small
/// gap, for light controls where a white ring on top would not show; the
/// parent must leave room for it (nothing clips it).
class TvFocusRing extends StatelessWidget {
  const TvFocusRing({
    super.key,
    required this.focused,
    required this.child,
    this.radius = PhoenixRadius.md,
    this.outside = false,
  });

  final bool focused;
  final Widget child;
  final double radius;
  final bool outside;

  @override
  Widget build(BuildContext context) {
    if (!outside) {
      return DecoratedBox(
        position: DecorationPosition.foreground,
        decoration: focused ? tvFocusRing(radius) : const BoxDecoration(),
        child: child,
      );
    }
    return CustomPaint(foregroundPainter: focused ? _OutsideRingPainter(radius) : null, child: child);
  }
}

class _OutsideRingPainter extends CustomPainter {
  _OutsideRingPainter(this.radius);

  final double radius;

  @override
  void paint(Canvas canvas, Size size) {
    const grow = kTvFocusRingGap + kTvFocusRingWidth / 2;
    final rrect = RRect.fromRectAndRadius((Offset.zero & size).inflate(grow), Radius.circular(radius + grow));
    canvas.drawRRect(
      rrect,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = kTvFocusRingWidth
        ..color = kTvFocusColor,
    );
  }

  @override
  bool shouldRepaint(_OutsideRingPainter old) => old.radius != radius;
}

/// Makes [child] reachable with a TV remote: the D-pad moves focus onto it,
/// OK / Enter calls [onActivate] (holding it calls [onLongActivate] instead,
/// when given; a held OK never activates twice), a focused child is scrolled into view (centred,
/// like a TV launcher row) and gets a ring unless [ring] is false (the child then
/// draws its own focus look from [onFocusChange]).
///
/// Off TV it returns [child] untouched: desktop and phones keep mouse and touch
/// behaviour exactly as before.
class TvFocusable extends StatefulWidget {
  const TvFocusable({
    super.key,
    required this.child,
    required this.onActivate,
    this.onLongActivate,
    this.onFocusChange,
    this.radius = PhoenixRadius.md,
    this.ring = true,
    this.autofocus = false,
    this.focusNode,
    this.scrollIntoView = true,
    this.ringOutside = false,
  });

  final Widget child;

  /// Null = disabled: the remote skips it.
  final VoidCallback? onActivate;

  /// OK held for [kTvHoldDuration] (or until the remote repeats the key):
  /// quick actions. OK then does not also call [onActivate].
  final VoidCallback? onLongActivate;
  final ValueChanged<bool>? onFocusChange;

  /// Corner radius of the ring (match the child's shape).
  final double radius;
  final bool ring;

  /// Take the remote's focus when the screen opens; also when the control only
  /// becomes usable later (Watch Now once streams are found), as long as
  /// nothing else on the screen has focus by then.
  final bool autofocus;
  final FocusNode? focusNode;

  /// Draw the ring outside the child (see [TvFocusRing.outside]).
  final bool ringOutside;

  /// Scroll every enclosing scrollable so the focused child is centred.
  final bool scrollIntoView;

  @override
  State<TvFocusable> createState() => _TvFocusableState();
}

class _TvFocusableState extends State<TvFocusable> {
  bool _focused = false;
  final _ownNode = FocusNode(debugLabel: 'TvFocusable');

  FocusNode get _node => widget.focusNode ?? _ownNode;

  /// OK went down on this control and is not up yet.
  bool _okDown = false;
  bool _longFired = false;
  Timer? _holdTimer;

  @override
  void didUpdateWidget(TvFocusable old) {
    super.didUpdateWidget(old);
    if (isTvUi && widget.autofocus && old.onActivate == null && widget.onActivate != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        final primary = FocusManager.instance.primaryFocus;
        if (mounted && (primary == null || primary is FocusScopeNode) && _node.canRequestFocus) {
          _node.requestFocus();
        }
      });
    }
  }

  @override
  void dispose() {
    _holdTimer?.cancel();
    _ownNode.dispose();
    super.dispose();
  }

  void _activate() {
    widget.onActivate?.call();
    _keepFocusAfterActivate();
  }

  void _fireLong() {
    _holdTimer?.cancel();
    if (!mounted || !_okDown || _longFired) return;
    _longFired = true;
    widget.onLongActivate?.call();
  }

  /// OK with [TvFocusable.onLongActivate]: a short press activates on key up,
  /// a long one fires the long action. Without it, a held OK's repeats are
  /// swallowed so it does not activate again and again.
  KeyEventResult _onOkKey(FocusNode _, KeyEvent event) {
    if (!isTvOkKey(event.logicalKey) || widget.onActivate == null || !_node.hasPrimaryFocus) {
      return KeyEventResult.ignored;
    }
    if (widget.onLongActivate == null) {
      return event is KeyRepeatEvent ? KeyEventResult.handled : KeyEventResult.ignored;
    }
    switch (event) {
      case KeyDownEvent():
        _okDown = true;
        _longFired = false;
        _holdTimer?.cancel();
        _holdTimer = Timer(kTvHoldDuration, _fireLong);
      case KeyRepeatEvent():
        _fireLong();
      case KeyUpEvent():
        _holdTimer?.cancel();
        final shortPress = _okDown && !_longFired;
        _okDown = false;
        if (shortPress) _activate();
    }
    return KeyEventResult.handled;
  }

  void _onFocusChange(bool focused) {
    if (!mounted) return;
    setState(() => _focused = focused);
    widget.onFocusChange?.call(focused);
    if (focused && widget.scrollIntoView) {
      Scrollable.ensureVisible(
        context,
        alignment: 0.5,
        duration: const Duration(milliseconds: 200),
        curve: Curves.easeOutCubic,
      );
    }
  }

  /// OK on a tab or a filter rebuilds the page under it, and the tab's own
  /// navigator (or the rebuilt page) takes the focus away, leaving nothing
  /// focused. Take it back when this control is still on the current screen.
  void _keepFocusAfterActivate() {
    void check(int framesLeft) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted) return;
        final primary = FocusManager.instance.primaryFocus;
        final lost = primary == null || primary is FocusScopeNode;
        if (lost && isOnTopScreen(context) && _node.canRequestFocus) {
          _node.requestFocus();
        } else if (framesLeft > 0) {
          check(framesLeft - 1);
        }
      });
    }

    check(2);
  }

  @override
  Widget build(BuildContext context) {
    if (!isTvUi) return widget.child;
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: _onOkKey,
      child: FocusableActionDetector(
        focusNode: _node,
        autofocus: widget.autofocus,
        enabled: widget.onActivate != null,
        actions: <Type, Action<Intent>>{
          ActivateIntent: CallbackAction<ActivateIntent>(
            onInvoke: (_) {
              _activate();
              return null;
            },
          ),
        },
        onFocusChange: (f) {
          if (!f) {
            _holdTimer?.cancel();
            _okDown = false;
          }
          _onFocusChange(f);
        },
        child: widget.ring
            ? TvFocusRing(focused: _focused, radius: widget.radius, outside: widget.ringOutside, child: widget.child)
            : widget.child,
      ),
    );
  }
}

/// App-wide actions on a TV: the D-pad moves focus with [TvDirectionalFocusAction].
Map<Type, Action<Intent>> get tvAppActions => <Type, Action<Intent>>{
  ...WidgetsApp.defaultActions,
  DirectionalFocusIntent: TvDirectionalFocusAction(),
};

/// Index of the rect in [candidates] that the D-pad should move to from [from]
/// in [direction], or null when there is none that way.
///
/// The same rule as Android's own focus search (`FocusFinder`), so the remote
/// behaves like the rest of the TV. Only rects whose centre lies beyond
/// [from]'s edge in that direction count. One that lines up with [from]
/// (overlaps it sideways) wins over one that does not; going up or down, a
/// lined-up one only loses to a rect that is a whole row closer (its far edge
/// before the lined-up one's near edge), so Down from a button reaches the
/// lone button below it instead of skipping to the rail underneath. Left and
/// Right skip what lies mostly above or below, and what is off [screen] unless
/// it is in the same row. Otherwise
/// the nearest wins: 13 x (gap along the move)^2 + (sideways centre offset)^2.
int? pickTvFocusTarget(Rect from, List<Rect> candidates, TraversalDirection direction, {Rect? screen}) {
  final vertical = direction == TraversalDirection.up || direction == TraversalDirection.down;
  final options = <_TvOption>[];
  for (var i = 0; i < candidates.length; i++) {
    final r = candidates[i];
    final ahead = switch (direction) {
      TraversalDirection.down => r.center.dy > from.bottom - 1,
      TraversalDirection.up => r.center.dy < from.top + 1,
      TraversalDirection.right => r.center.dx > from.right - 1,
      TraversalDirection.left => r.center.dx < from.left + 1,
    };
    if (!ahead) continue;
    final (double near, double far) = switch (direction) {
      TraversalDirection.down => (r.top - from.bottom, r.bottom - from.bottom),
      TraversalDirection.up => (from.top - r.bottom, from.top - r.top),
      TraversalDirection.right => (r.left - from.right, r.right - from.right),
      TraversalDirection.left => (from.left - r.right, from.left - r.left),
    };
    final crossGap = vertical ? _gap(from.left, from.right, r.left, r.right) : _gap(from.top, from.bottom, r.top, r.bottom);
    final inBeam = crossGap == 0;
    // Left / Right move along a row: skip what lies mostly above or below
    // (a button that only pokes out past the edge of a list beside it).
    if (!vertical && crossGap > 2 * math.max(0.0, near) + 24) continue;
    // ...and off-screen ones other than the next in the same row (a rail's
    // next card), so Right at the end of the top bar can't dive into a rail.
    if (!vertical && !inBeam && screen != null && !screen.overlaps(r)) continue;
    final minor = vertical ? (r.center.dx - from.center.dx).abs() : (r.center.dy - from.center.dy).abs();
    final major = math.max(0.0, near);
    options.add(_TvOption(i, inBeam, major, math.max(1.0, far), 13 * major * major + minor * minor, minor));
  }
  _TvOption? best;
  for (final o in options) {
    if (best == null || _tvBeats(o, best, vertical)) best = o;
  }
  return best?.index;
}

class _TvOption {
  _TvOption(this.index, this.inBeam, this.major, this.farMajor, this.score, this.minor);

  final int index;
  final bool inBeam;
  final double major;
  final double farMajor;
  final double score;
  final double minor;
}

/// Whether [a] is a better D-pad target than [b] (see [pickTvFocusTarget]).
bool _tvBeats(_TvOption a, _TvOption b, bool vertical) {
  bool beamBeats(_TvOption x, _TvOption y) =>
      x.inBeam && !y.inBeam && (!vertical || x.major < y.farMajor);
  if (beamBeats(a, b)) return true;
  if (beamBeats(b, a)) return false;
  if (a.score != b.score) return a.score < b.score;
  return a.minor < b.minor;
}

/// Distance between two spans on one axis; zero when they overlap.
double _gap(double aStart, double aEnd, double bStart, double bEnd) {
  if (bEnd < aStart) return aStart - bEnd;
  if (bStart > aEnd) return bStart - aEnd;
  return 0;
}

/// Whether [context] is on the page in front: its route is the top one in
/// its navigator, and so is every route around that navigator (a tab's page
/// stays "current" in the tab's own navigator while a details page covers
/// the whole shell, and a page under another one in a tab stays laid out).
bool isOnTopScreen(BuildContext context) {
  BuildContext? c = context;
  while (c != null) {
    final route = ModalRoute.of(c);
    if (route == null) return true;
    if (!route.isCurrent) return false;
    final navigator = route.navigator;
    if (navigator == null || !navigator.mounted) return true;
    c = navigator.context;
  }
  return true;
}

/// The controls under [root] the remote can move to: focusable, laid out, not
/// empty and on the page in front, leaving out [except] and focus scopes.
List<FocusNode> tvFocusCandidates(FocusNode root, {FocusNode? except}) => <FocusNode>[
  for (final n in root.descendants)
    if (n is! FocusScopeNode &&
        !identical(n, except) &&
        n.canRequestFocus &&
        !n.skipTraversal &&
        n.context != null &&
        n.context!.mounted &&
        n.context!.findRenderObject() is RenderBox &&
        (n.context!.findRenderObject()! as RenderBox).hasSize &&
        !n.rect.isEmpty &&
        isOnTopScreen(n.context!))
      n,
];

/// D-pad focus movement for the TV: picks the nearest control in the pressed
/// direction among everything on the current screen (the open dialog or menu,
/// or the page with its top bar), across nested navigators. Flutter's own
/// traversal treats a tab's page as one block behind the top bar, so Down from
/// the bar landed wherever that page last had focus, not under the cursor.
class TvDirectionalFocusAction extends Action<DirectionalFocusIntent> {
  FocusNode? _cameFrom;
  FocusNode? _wentTo;
  TraversalDirection? _lastDirection;

  /// Where the last focused control was, to pick up from there when the
  /// focus got lost (the control was rebuilt away).
  Rect? _lastRect;
  FocusScopeNode? _lastScope;

  @override
  void invoke(DirectionalFocusIntent intent) {
    final primary = FocusManager.instance.primaryFocus;
    final context = primary?.context;
    if (primary == null || context == null || !context.mounted) return;
    final scope = _screenScope(primary, context) ?? primary.nearestScope;
    if (scope == null) return;
    final candidates = tvFocusCandidates(scope, except: primary);
    if (candidates.isEmpty) return;

    final FocusNode? target;
    final last = _lastRect;
    if (primary is FocusScopeNode && candidates.any((n) => identical(n, _wentTo)) && identical(scope, _lastScope)) {
      // Focus dropped off a control that is still here: show it there again.
      target = _wentTo;
    } else if (primary is FocusScopeNode && last != null && identical(scope, _lastScope)) {
      // The focused control was rebuilt away: show the focus again on what is
      // nearest to where it was, without moving yet.
      candidates.sort((a, b) => (a.rect.center - last.center).distance.compareTo((b.rect.center - last.center).distance));
      target = candidates.first;
    } else if (primary is FocusScopeNode) {
      // Nothing focused on this screen yet: start top-left.
      candidates.sort((a, b) {
        final byTop = a.rect.top.compareTo(b.rect.top);
        return byTop != 0 ? byTop : a.rect.left.compareTo(b.rect.left);
      });
      target = candidates.first;
    } else if (_lastDirection != null &&
        intent.direction == _opposite(_lastDirection!) &&
        identical(primary, _wentTo) &&
        candidates.any((n) => identical(n, _cameFrom))) {
      // Straight back where we came from (Up after Down returns to the same tab).
      target = _cameFrom;
    } else {
      final i = pickTvFocusTarget(
        primary.rect,
        [for (final n in candidates) n.rect],
        intent.direction,
        screen: Offset.zero & MediaQuery.sizeOf(context),
      );
      target = i == null ? null : candidates[i];
    }
    if (target == null) return;
    _cameFrom = primary;
    _wentTo = target;
    _lastDirection = intent.direction;
    _lastRect = target.rect;
    _lastScope = scope;
    target.requestFocus();
  }

  /// The focus scope of the route on the app's root navigator that holds
  /// [node]: a dialog or menu while one is open, else the shell page (top bar
  /// plus the tab's own nested navigator).
  static FocusScopeNode? _screenScope(FocusNode node, BuildContext context) {
    final rootNavigator = Navigator.maybeOf(context, rootNavigator: true);
    if (rootNavigator == null) return null;
    FocusNode? n = node;
    while (n != null) {
      if (n is FocusScopeNode && identical(n.parent, rootNavigator.focusNode)) return n;
      n = n.parent;
    }
    return null;
  }

  static TraversalDirection _opposite(TraversalDirection d) => switch (d) {
    TraversalDirection.up => TraversalDirection.down,
    TraversalDirection.down => TraversalDirection.up,
    TraversalDirection.left => TraversalDirection.right,
    TraversalDirection.right => TraversalDirection.left,
  };
}

/// Whether the TV's on-screen keyboard is up (null = the system can't tell).
/// Tests replace it.
Future<bool?> Function() tvKeyboardShown = isSoftKeyboardShown;

final _arrowDirections = <LogicalKeyboardKey, TraversalDirection>{
  LogicalKeyboardKey.arrowUp: TraversalDirection.up,
  LogicalKeyboardKey.arrowDown: TraversalDirection.down,
  LogicalKeyboardKey.arrowLeft: TraversalDirection.left,
  LogicalKeyboardKey.arrowRight: TraversalDirection.right,
};

/// Set when a Back press ended typing, so its key-up is swallowed too.
bool _swallowBackUp = false;

/// Remote keys for a TV text field while typing (OK opened the TV's keyboard).
///
/// The keyboard sees every key before the app. Gboard moves its highlight on
/// the key press and keeps it, but other TV keyboards act on the release and
/// let the press through to the app: closing the keyboard on that press (as
/// the fields once did on Up / Down) left them with no way to type. So while
/// typing:
///
/// * an arrow that reaches the app never closes the keyboard. Once the
///   keyboard is known to be gone (Back or Done closed it; Android 11+ can
///   tell), typing ends and the focus moves on with that same press;
/// * a Back that reaches the app means the keyboard is already closed (it
///   takes Back while it is up): typing ends, the page stays.
///
/// [stopTyping] puts the focus back on the field as a button.
KeyEventResult tvTypingKeyEvent(
  BuildContext context,
  KeyEvent event, {
  required bool typing,
  required VoidCallback stopTyping,
}) {
  final key = event.logicalKey;
  if (key == LogicalKeyboardKey.goBack && event is KeyUpEvent && _swallowBackUp) {
    _swallowBackUp = false;
    return KeyEventResult.handled;
  }
  if (!isTvUi || !typing) return KeyEventResult.ignored;
  if (key == LogicalKeyboardKey.goBack) {
    if (event is KeyDownEvent) {
      _swallowBackUp = true;
      stopTyping();
    }
    return KeyEventResult.handled;
  }
  final direction = _arrowDirections[key];
  if (direction == null) return KeyEventResult.ignored;
  if (event is KeyDownEvent) unawaited(_leaveIfKeyboardClosed(context, direction, stopTyping));
  return KeyEventResult.handled;
}

Future<void> _leaveIfKeyboardClosed(BuildContext context, TraversalDirection direction, VoidCallback stopTyping) async {
  final shown = await tvKeyboardShown();
  if (shown != false || !context.mounted) return;
  stopTyping();
  // After the focus change lands on the field's box: move on with this press.
  scheduleMicrotask(() {
    if (context.mounted) Actions.maybeInvoke(context, DirectionalFocusIntent(direction));
  });
}
