import 'dart:async';

import '../../../src/rust/api/discover.dart' as discover;

/// Collect a screenful in one write. Rust deduplicates across restarts and
/// computes the preference adjustment only when picks are next requested.
class PickActivity {
  PickActivity({this.record = discover.recordPickActivity});

  final Future<void> Function({
    required List<String> shown,
    required List<String> opened,
  })
  record;
  final _shown = <String>{};
  final _opened = <String>{};
  final _sent = <String>{};
  final _sentOpens = <String>{};
  Timer? _timer;
  int? _day;
  int _gen = 0;
  Future<void> _pending = Future.value();

  /// Monotonic generation bumped on [discard] so mounted visibility trackers
  /// know when to reset their per-mount impression gate.
  int get generation => _gen;

  void note(String id, {bool opened = false}) {
    final day =
        DateTime.now().millisecondsSinceEpoch ~/ Duration.millisecondsPerDay;
    if (_day != day || _sent.length >= 512) {
      _sent.clear();
      _sentOpens.clear();
      _day = day;
    }
    final fresh = _sent.add(id);
    if (fresh) _shown.add(id);
    if (opened && _sentOpens.add(id)) _opened.add(id);
    if (_shown.isEmpty && _opened.isEmpty) return;
    _timer ??= Timer(const Duration(milliseconds: 500), _flush);
  }

  void _flush() {
    _timer = null;
    final shown = _shown.toList();
    final opened = _opened.toList();
    _shown.clear();
    _opened.clear();
    if (shown.isEmpty && opened.isEmpty) return;
    final gen = _gen;
    _pending = _pending.then((_) async {
      if (gen != _gen) return;
      try {
        await record(shown: shown, opened: opened);
      } catch (_) {
        // Optional feedback must never block opening a title.
        if (gen == _gen) {
          _sent.removeAll(shown);
          _sentOpens.removeAll(opened);
        }
      }
    });
  }

  Future<void> discard() async {
    _gen++;
    _timer?.cancel();
    _timer = null;
    _shown.clear();
    _opened.clear();
    _sent.clear();
    _sentOpens.clear();
    await _pending;
  }
}

final pickActivity = PickActivity();
