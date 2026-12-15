import '../../../app/serial_queue.dart';

/// The native cast manager has one session across all player routes. Finish
/// cleaning up a late start before allowing a new route to replace it.
class CastLifecycle {
  CastLifecycle(this._stop);

  final Future<void> Function() _stop;
  final _queue = SerialQueue();
  Object? _owner;

  Future<void> start<T>({
    required Object owner,
    required bool Function() current,
    required Future<T> Function() load,
    required void Function(T) attach,
  }) => _queue.run(() async {
    if (!current()) return;
    final session = await load();
    if (!current()) {
      await _stop();
      return;
    }
    _owner = owner;
    attach(session);
  });

  Future<void> stop(Object owner) => _queue.run(() async {
    if (!identical(_owner, owner)) return;
    _owner = null;
    await _stop();
  });
}
